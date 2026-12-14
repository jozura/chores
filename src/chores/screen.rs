//! Chores screen: state, key handling and actions (drawing is in `ui`).

use anyhow::Result;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use super::model::{Chore, DATE_FORMAT, Field, Sort, Store, field_value, set_field};
use crate::app::{Ctx, EditRequest, EditTarget};
use crate::db::Db;
use crate::widgets::line_edit::LineEdit;

/// Columns of the active chores table, left to right.
pub const ACTIVE_COLUMNS: [Field; 5] = [Field::Name, Field::Due, Field::Priority, Field::Repeat, Field::Instructions];
/// Columns of the completed chores table, left to right.
pub const DONE_COLUMNS: [Field; 5] = [Field::Name, Field::Completed, Field::Due, Field::Priority, Field::Repeat];
/// Order in which `a` prompts for fields. (Instructions are edited in $EDITOR with `o`.)
pub const ADD_FIELDS: [Field; 4] = [Field::Name, Field::Due, Field::Priority, Field::Repeat];

pub const HELP: &[&str] = &[
    "Active chores",
    "  a                   add a chore (Enter accepts each default, Esc cancels)",
    "  e                   edit the cell under the cursor",
    "  c / Space           complete; repeating chores come back due <repeat> from today",
    "  o                   open the chore's instructions in $EDITOR (quit the editor to return)",
    "  d                   delete",
    "  s                   sort by the current column (again to reverse)",
    "Completed chores",
    "  u                   uncomplete (restore the chore and its old due date)",
    "  d                   delete the record",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Active,
    Done,
}

impl View {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn columns(self) -> &'static [Field] {
        match self {
            View::Active => &ACTIVE_COLUMNS,
            View::Done => &DONE_COLUMNS,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InputKind {
    /// Adding a new chore; holds the fields entered so far.
    Add(Chore),
    /// Editing the chore with this id.
    Edit(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub kind: InputKind,
    pub field: Field,
    pub line: LineEdit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    ConfirmDelete,
    Input(Input),
}

pub struct ChoresScreen {
    /// What's shown: loaded from the database after every change.
    pub store: Store,
    pub view: View,
    /// Cursor (row, column) and scroll offset per view.
    pub tables: [TableState; 2],
    pub sort: [Sort; 2],
    pub mode: Mode,
}

impl ChoresScreen {
    pub fn new(db: &Db) -> Result<Self> {
        let cursor = || TableState::default().with_selected(0).with_selected_column(0);
        let mut screen = ChoresScreen {
            store: db.load_chores()?,
            view: View::Active,
            tables: [cursor(), cursor()],
            sort: [
                Sort { field: Field::Due, desc: false },
                Sort { field: Field::Completed, desc: true },
            ],
            mode: Mode::Normal,
        };
        screen.resort(None);
        Ok(screen)
    }

    /// True when no prompt is open, so app-wide keys may be used.
    pub fn is_idle(&self) -> bool {
        self.mode == Mode::Normal
    }

    pub fn row(&self) -> usize {
        self.tables[self.view.index()].selected().unwrap_or(0)
    }

    pub fn col(&self) -> usize {
        self.tables[self.view.index()].selected_column().unwrap_or(0)
    }

    fn set_row(&mut self, row: usize) {
        self.tables[self.view.index()].select(Some(row));
    }

    fn set_col(&mut self, col: usize) {
        self.tables[self.view.index()].select_column(Some(col));
    }

    pub fn row_count(&self) -> usize {
        match self.view {
            View::Active => self.store.chores.len(),
            View::Done => self.store.done.len(),
        }
    }

    /// Name of the chore on the selected row, if any.
    pub fn selected_name(&self) -> Option<&str> {
        match self.view {
            View::Active => self.store.chores.get(self.row()).map(|c| c.name.as_str()),
            View::Done => self.store.done.get(self.row()).map(|d| d.chore.name.as_str()),
        }
    }

    fn clamp_rows(&mut self) {
        let lens = [self.store.chores.len(), self.store.done.len()];
        for (state, len) in self.tables.iter_mut().zip(lens) {
            let row = state.selected().unwrap_or(0).min(len.saturating_sub(1));
            state.select(Some(row));
        }
    }

    /// Ids of the selected chore and completion record.
    fn selection(&self) -> (Option<i64>, Option<i64>) {
        let sel = |i: usize| self.tables[i].selected().unwrap_or(0);
        (self.store.chores.get(sel(0)).map(|c| c.id), self.store.done.get(sel(1)).map(|d| d.id))
    }

    /// Sorts both lists and moves the cursors back onto the given items (if still present).
    fn sort_and_select(&mut self, (chore, done): (Option<i64>, Option<i64>)) {
        self.store.sort(self.sort[0], self.sort[1]);
        if let Some(i) = chore.and_then(|id| self.store.index_of(id)) {
            self.tables[0].select(Some(i));
        }
        if let Some(i) = done.and_then(|id| self.store.done.iter().position(|d| d.id == id)) {
            self.tables[1].select(Some(i));
        }
        self.clamp_rows();
    }

    /// Re-sorts. The active cursor follows `focus` (a chore id) if given, otherwise
    /// each cursor stays on the item it was on.
    fn resort(&mut self, focus: Option<i64>) {
        let (chore, done) = self.selection();
        self.sort_and_select((focus.or(chore), done));
    }

    /// Reloads after a change made outside the screen (e.g. instructions saved from the editor).
    pub fn refresh(&mut self, db: &Db) -> Result<()> {
        let (chore, done) = self.selection();
        self.store = db.load_chores()?;
        self.sort_and_select((chore, done));
        Ok(())
    }

    /// Reloads from the database, like `resort`.
    fn reload(&mut self, ctx: &mut Ctx, focus: Option<i64>) {
        let (chore, done) = self.selection();
        match ctx.db.load_chores() {
            Ok(store) => self.store = store,
            Err(e) => ctx.error(format!("Database error: {e:#}")),
        }
        self.sort_and_select((focus.or(chore), done));
    }

    // ------------------------------------------------------------ keys

    pub fn handle_key(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::ConfirmDelete => match key.code {
                KeyCode::Char('y' | 'Y') => self.delete(ctx),
                _ => ctx.info("Delete cancelled"),
            },
            Mode::Input(input) => self.handle_input(ctx, input, key),
            Mode::Normal => self.handle_normal(ctx, key),
        }
    }

    fn handle_input(&mut self, ctx: &mut Ctx, mut input: Input, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => cancel_input(ctx, &input),
            KeyCode::Char('c') if ctrl => cancel_input(ctx, &input),
            KeyCode::Enter => self.commit_input(ctx, input),
            _ => {
                input.line.handle(key);
                self.mode = Mode::Input(input);
            }
        }
    }

    fn handle_normal(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        ctx.clear();
        let n = self.row_count();
        let ncols = self.view.columns().len();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.set_row((self.row() + 1).min(n.saturating_sub(1))),
            KeyCode::Char('k') | KeyCode::Up => self.set_row(self.row().saturating_sub(1)),
            KeyCode::Char('h') | KeyCode::Left => self.set_col(self.col().saturating_sub(1)),
            KeyCode::Char('l') | KeyCode::Right => self.set_col((self.col() + 1).min(ncols - 1)),
            KeyCode::Char('0') => self.set_col(0),
            KeyCode::Char('$') => self.set_col(ncols - 1),
            KeyCode::Char('g') | KeyCode::Home => self.set_row(0),
            KeyCode::Char('G') | KeyCode::End => self.set_row(n.saturating_sub(1)),
            KeyCode::Char('s') => self.sort_by_column(ctx),
            KeyCode::Char('d') if n > 0 => self.mode = Mode::ConfirmDelete,
            KeyCode::Char('a') => self.start_add(ctx),
            KeyCode::Char('e') => match self.view {
                View::Active => self.start_edit(ctx),
                View::Done => ctx.error("Completed records can't be edited (u restores the chore)"),
            },
            KeyCode::Char('o') => self.open_instructions(ctx),
            KeyCode::Char('c' | ' ') => match self.view {
                View::Active => self.complete(ctx),
                View::Done => ctx.error("Already completed; press u to restore"),
            },
            KeyCode::Char('u') => match self.view {
                View::Done => self.uncomplete(ctx),
                View::Active => ctx.error("Press 5 to see completed chores, then u to restore"),
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ actions

    fn start_add(&mut self, ctx: &Ctx) {
        self.view = View::Active;
        let draft = Chore::draft(ctx.today());
        self.mode = Mode::Input(Input {
            line: LineEdit::new(field_value(&draft, ADD_FIELDS[0])),
            kind: InputKind::Add(draft),
            field: ADD_FIELDS[0],
        });
    }

    /// Asks the app to open the selected chore's instructions in the editor.
    /// Works in both views: a completion record opens its chore's instructions.
    fn open_instructions(&mut self, ctx: &mut Ctx) {
        let chore = match self.view {
            View::Active => self.store.chores.get(self.row()),
            View::Done => self.store.done.get(self.row()).map(|d| &d.chore),
        };
        let Some(chore) = chore else { return ctx.error("No chore selected") };
        ctx.edit_request = Some(EditRequest {
            target: EditTarget::ChoreInstructions(chore.id),
            title: chore.name.clone(),
            text: chore.instructions.clone(),
        });
    }

    fn start_edit(&mut self, ctx: &mut Ctx) {
        let Some(chore) = self.store.chores.get(self.row()) else { return };
        let field = ACTIVE_COLUMNS[self.col()];
        if field == Field::Instructions {
            return self.open_instructions(ctx);
        }
        self.mode = Mode::Input(Input {
            line: LineEdit::new(field_value(chore, field)),
            kind: InputKind::Edit(chore.id),
            field,
        });
    }

    fn commit_input(&mut self, ctx: &mut Ctx, input: Input) {
        let Input { kind, field, line } = input;
        match kind {
            InputKind::Add(mut draft) => {
                if let Err(msg) = set_field(&mut draft, field, line.text()) {
                    ctx.error(msg);
                    self.mode = Mode::Input(Input { kind: InputKind::Add(draft), field, line });
                    return;
                }
                let pos = ADD_FIELDS.iter().position(|f| *f == field).unwrap_or(ADD_FIELDS.len());
                if let Some(&next) = ADD_FIELDS.get(pos + 1) {
                    ctx.clear();
                    self.mode = Mode::Input(Input {
                        line: LineEdit::new(field_value(&draft, next)),
                        kind: InputKind::Add(draft),
                        field: next,
                    });
                    return;
                }
                let Some(id) = ctx.write(|db| db.insert_chore(&draft)) else { return };
                ctx.info(format!("Added \"{}\"", draft.name));
                self.reload(ctx, Some(id));
            }
            InputKind::Edit(id) => {
                let Some(i) = self.store.index_of(id) else { return };
                let mut chore = self.store.chores[i].clone();
                if let Err(msg) = set_field(&mut chore, field, line.text()) {
                    ctx.error(msg);
                    self.mode = Mode::Input(Input { kind: InputKind::Edit(id), field, line });
                    return;
                }
                if ctx.write(|db| db.update_chore(&chore)).is_none() {
                    return;
                }
                ctx.info(format!("Updated {} of \"{}\"", field.title(), chore.name));
                self.reload(ctx, Some(id));
            }
        }
    }

    fn complete(&mut self, ctx: &mut Ctx) {
        let row = self.row();
        let Some(chore) = self.store.chores.get(row).cloned() else { return };
        let now = ctx.now;
        let Some(next) = ctx.write(|db| db.complete_chore(chore.id, now)) else { return };
        ctx.info(match next {
            Some(d) => format!("Completed \"{}\", next due {}", chore.name, d.format(DATE_FORMAT)),
            None => format!("Completed \"{}\"", chore.name),
        });
        // Keep the cursor at the same row position rather than following a repeating chore.
        self.reload(ctx, None);
        self.set_row(row);
        self.clamp_rows();
    }

    fn uncomplete(&mut self, ctx: &mut Ctx) {
        let Some(done) = self.store.done.get(self.row()).cloned() else { return };
        let Some(id) = ctx.write(|db| db.uncomplete_chore(done.id)) else { return };
        ctx.info(format!("Restored \"{}\" to active chores", done.chore.name));
        self.reload(ctx, Some(id));
    }

    fn delete(&mut self, ctx: &mut Ctx) {
        let row = self.row();
        let ok = match self.view {
            View::Active => {
                let Some(c) = self.store.chores.get(row).cloned() else { return };
                ctx.write(|db| db.delete_chore(c.id)).map(|_| format!("Deleted \"{}\"", c.name))
            }
            View::Done => {
                let Some(d) = self.store.done.get(row).cloned() else { return };
                ctx.write(|db| db.delete_completion(d.id))
                    .map(|_| format!("Deleted completion record of \"{}\"", d.chore.name))
            }
        };
        if let Some(msg) = ok {
            ctx.info(msg);
            self.reload(ctx, None);
        }
    }

    fn sort_by_column(&mut self, ctx: &mut Ctx) {
        let i = self.view.index();
        let field = self.view.columns()[self.col()];
        self.sort[i] = if self.sort[i].field == field {
            Sort { field, desc: !self.sort[i].desc }
        } else {
            Sort { field, desc: field.default_desc() }
        };
        self.resort(None);
        let dir = if self.sort[i].desc { "descending" } else { "ascending" };
        ctx.info(format!("Sorted by {} {dir}", field.title()));
    }
}

fn cancel_input(ctx: &mut Ctx, input: &Input) {
    ctx.info(match input.kind {
        InputKind::Add(_) => "Add cancelled",
        InputKind::Edit(_) => "Edit cancelled",
    });
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::Harness;
    use crate::chores::model::parse_date;

    fn add<'a>(h: &'a mut Harness, name: &str, due: &str, priority: &str, repeat: &str) -> &'a mut Harness {
        h.key(KeyCode::Char('a')).enter(name).enter(due).enter(priority).enter(repeat)
    }

    fn names(h: &Harness) -> Vec<&str> {
        h.app.chores.store.chores.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn add_with_defaults() {
        let mut h = Harness::new();
        h.chars("aDishes");
        for _ in ADD_FIELDS {
            h.key(KeyCode::Enter);
        }
        let c = &h.app.chores.store.chores[0];
        assert_eq!(c.name, "Dishes");
        assert_eq!(c.due, Some(parse_date("2026-12-14").unwrap()));
        assert_eq!(c.priority, 50);
        assert_eq!(c.repeat, None);
        assert_eq!(h.app.chores.mode, Mode::Normal);
        // Saved to the database.
        assert_eq!(h.app.db.load_chores().unwrap().chores, h.app.chores.store.chores);
    }

    #[test]
    fn invalid_input_stays_on_field() {
        let mut h = Harness::new();
        h.chars("a").key(KeyCode::Enter);
        assert!(h.app.message.as_ref().unwrap().error, "empty name must be rejected");
        h.enter("Dishes").enter("2026-13-01");
        let Mode::Input(input) = &h.app.chores.mode else { panic!("left input mode") };
        assert_eq!(input.field, Field::Due);
        h.enter("").enter("150");
        let Mode::Input(input) = &h.app.chores.mode else { panic!("left input mode") };
        assert_eq!(input.field, Field::Priority);
        h.enter("99").enter("2w");
        assert_eq!(h.app.chores.store.chores[0].due, None);
        assert_eq!(h.app.chores.store.chores[0].priority, 99);
    }

    #[test]
    fn typing_q_in_a_prompt_does_not_quit() {
        let mut h = Harness::new();
        h.chars("aq");
        assert!(!h.app.quit);
        let Mode::Input(input) = &h.app.chores.mode else { panic!("left input mode") };
        assert_eq!(input.line.text(), "q");
    }

    #[test]
    fn escape_cancels_add() {
        let mut h = Harness::new();
        h.chars("aDishes").key(KeyCode::Enter).key(KeyCode::Esc);
        assert!(h.app.chores.store.chores.is_empty());
        assert_eq!(h.app.chores.mode, Mode::Normal);
    }

    #[test]
    fn edit_cell_under_cursor() {
        let mut h = Harness::new();
        add(&mut h, "Dishes", "2026-12-20", "50", "");
        // Column 2 is priority.
        h.chars("lle").enter("75");
        assert_eq!(h.app.chores.store.chores[0].priority, 75);
        // The last column, Instructions, opens the editor instead of a prompt.
        h.chars("$e");
        let req = h.app.edit_request.take().expect("editor requested");
        let id = h.app.chores.store.chores[0].id;
        assert_eq!((req.target, req.title.as_str()), (EditTarget::ChoreInstructions(id), "Dishes"));
        h.app.finish_edit(req, Ok(crate::app::EditOutcome::Changed("Kitchen first.\n".into())));
        assert_eq!(h.app.chores.store.chores[0].instructions, "Kitchen first.");
        assert_eq!(h.app.chores.mode, Mode::Normal);

        // o works in the completed view too, on the record's chore.
        h.chars("c5o");
        let req = h.app.edit_request.take().expect("editor requested");
        assert_eq!((req.target, req.text.as_str()), (EditTarget::ChoreInstructions(id), "Kitchen first."));
    }

    #[test]
    fn zero_and_dollar_jump_to_first_and_last_column() {
        let mut h = Harness::new();
        h.chars("$");
        assert_eq!(h.app.chores.col(), ACTIVE_COLUMNS.len() - 1);
        h.chars("0");
        assert_eq!(h.app.chores.col(), 0);
        assert_eq!(h.app.tab(), crate::app::Tab::Chores, "0 is not a tab key");
    }

    #[test]
    fn complete_and_uncomplete() {
        let mut h = Harness::new();
        add(&mut h, "Vacuum", "2026-12-01", "80", "1w");
        add(&mut h, "Oven", "2026-12-02", "50", "");
        assert_eq!(names(&h), ["Vacuum", "Oven"]);

        h.chars("gc"); // Vacuum: repeats, due today + 1w
        let vacuum = h.app.chores.store.chores.iter().find(|c| c.name == "Vacuum").unwrap();
        assert_eq!(vacuum.due, parse_date("2026-12-21"));
        assert_eq!(names(&h), ["Oven", "Vacuum"]);
        assert_eq!(h.app.chores.row(), 0, "cursor stays on the same row");

        h.chars("c"); // Oven: one-off, moves to completed
        assert_eq!(names(&h), ["Vacuum"]);

        h.chars("5");
        let done: Vec<_> = h.app.chores.store.done.iter().map(|d| d.chore.name.as_str()).collect();
        assert_eq!(done, ["Oven", "Vacuum"], "newest first");
        h.chars("Gu");
        assert_eq!(h.app.chores.store.chores[0].due, parse_date("2026-12-01"));
        h.chars("u");
        assert_eq!(names(&h), ["Vacuum", "Oven"]);
        assert!(h.app.chores.store.done.is_empty());
    }

    #[test]
    fn delete_asks_first() {
        let mut h = Harness::new();
        add(&mut h, "Dishes", "", "50", "");
        h.chars("dn");
        assert_eq!(names(&h), ["Dishes"]);
        h.chars("dy");
        assert!(names(&h).is_empty());
    }

    #[test]
    fn sort_by_column_and_reverse() {
        let mut h = Harness::new();
        add(&mut h, "A", "2026-12-20", "10", "");
        add(&mut h, "B", "2026-12-25", "90", "");
        add(&mut h, "C", "", "50", "");
        assert_eq!(names(&h), ["A", "B", "C"]);
        h.chars("ls"); // due, reversed: missing still last
        assert_eq!(names(&h), ["B", "A", "C"]);
        h.chars("ls"); // priority: highest first
        assert_eq!(names(&h), ["B", "C", "A"]);
        h.chars("s");
        assert_eq!(names(&h), ["A", "C", "B"]);
    }
}
