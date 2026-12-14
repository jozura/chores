//! Application state and key handling (no drawing; see `ui`).

use anyhow::Result;
use chrono::{NaiveDate, NaiveDateTime};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use crate::db::Db;
use crate::line_edit::LineEdit;
use crate::model::{Chore, DATE_FORMAT, Field, Sort, Store, field_value, set_field};

/// Columns of the active chores table, left to right.
pub const ACTIVE_COLUMNS: [Field; 5] = [Field::Name, Field::Due, Field::Priority, Field::Repeat, Field::Description];
/// Columns of the completed chores table, left to right.
pub const DONE_COLUMNS: [Field; 5] = [Field::Name, Field::Completed, Field::Due, Field::Priority, Field::Repeat];
/// Order in which `a` prompts for fields.
pub const ADD_FIELDS: [Field; 5] = [Field::Name, Field::Description, Field::Due, Field::Priority, Field::Repeat];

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

    fn other(self) -> View {
        match self {
            View::Active => View::Done,
            View::Done => View::Active,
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
    Help,
    ConfirmDelete,
    Input(Input),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

pub struct App {
    pub db: Db,
    /// What's shown: loaded from `db` after every change.
    pub store: Store,
    pub view: View,
    /// Cursor (row, column) and scroll offset per view.
    pub tables: [TableState; 2],
    pub sort: [Sort; 2],
    pub mode: Mode,
    pub message: Option<Message>,
    pub quit: bool,
    clock: fn() -> NaiveDateTime,
}

impl App {
    pub fn new(db: Db) -> Result<Self> {
        Self::with_clock(db, || chrono::Local::now().naive_local())
    }

    pub fn with_clock(db: Db, clock: fn() -> NaiveDateTime) -> Result<Self> {
        let cursor = || TableState::default().with_selected(0).with_selected_column(0);
        let mut app = App {
            store: db.load()?,
            db,
            view: View::Active,
            tables: [cursor(), cursor()],
            sort: [
                Sort { field: Field::Due, desc: false },
                Sort { field: Field::Completed, desc: true },
            ],
            mode: Mode::Normal,
            message: None,
            quit: false,
            clock,
        };
        app.resort(None);
        Ok(app)
    }

    pub fn today(&self) -> NaiveDate {
        (self.clock)().date()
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

    fn info(&mut self, text: impl Into<String>) {
        self.message = Some(Message { text: text.into(), error: false });
    }

    fn error(&mut self, text: impl Into<String>) {
        self.message = Some(Message { text: text.into(), error: true });
    }

    /// Runs a database write. On failure shows the error and returns `None`.
    fn write<T>(&mut self, op: impl FnOnce(&mut Db) -> Result<T>) -> Option<T> {
        match op(&mut self.db) {
            Ok(v) => Some(v),
            Err(e) => {
                self.error(format!("Database error: {e:#}"));
                None
            }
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

    /// Reloads from the database, like `resort`.
    fn reload(&mut self, focus: Option<i64>) {
        let (chore, done) = self.selection();
        match self.db.load() {
            Ok(store) => self.store = store,
            Err(e) => self.error(format!("Database error: {e:#}")),
        }
        self.sort_and_select((focus.or(chore), done));
    }

    // ------------------------------------------------------------ keys

    pub fn handle_key(&mut self, key: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Help => {}
            Mode::ConfirmDelete => match key.code {
                KeyCode::Char('y' | 'Y') => self.delete(),
                _ => self.info("Delete cancelled"),
            },
            Mode::Input(input) => self.handle_input(input, key),
            Mode::Normal => self.handle_normal(key),
        }
    }

    fn handle_input(&mut self, mut input: Input, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.cancel_input(&input),
            KeyCode::Char('c') if ctrl => self.cancel_input(&input),
            KeyCode::Enter => self.commit_input(input),
            _ => {
                input.line.handle(key);
                self.mode = Mode::Input(input);
            }
        }
    }

    fn cancel_input(&mut self, input: &Input) {
        self.info(match input.kind {
            InputKind::Add(_) => "Add cancelled",
            InputKind::Edit(_) => "Edit cancelled",
        });
    }

    fn handle_normal(&mut self, key: KeyEvent) {
        self.message = None;
        let n = self.row_count();
        let ncols = self.view.columns().len();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => self.quit = true,
            _ if ctrl => {}
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('j') | KeyCode::Down => self.set_row((self.row() + 1).min(n.saturating_sub(1))),
            KeyCode::Char('k') | KeyCode::Up => self.set_row(self.row().saturating_sub(1)),
            KeyCode::Char('h') | KeyCode::Left => self.set_col(self.col().saturating_sub(1)),
            KeyCode::Char('l') | KeyCode::Right => self.set_col((self.col() + 1).min(ncols - 1)),
            KeyCode::Char('g') | KeyCode::Home => self.set_row(0),
            KeyCode::Char('G') | KeyCode::End => self.set_row(n.saturating_sub(1)),
            KeyCode::Tab | KeyCode::BackTab => self.view = self.view.other(),
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('s') => self.sort_by_column(),
            KeyCode::Char('d') if n > 0 => self.mode = Mode::ConfirmDelete,
            KeyCode::Char('a') => self.start_add(),
            KeyCode::Char('e') => match self.view {
                View::Active => self.start_edit(),
                View::Done => self.error("Completed records can't be edited (u restores the chore)"),
            },
            KeyCode::Char('c' | ' ') => match self.view {
                View::Active => self.complete(),
                View::Done => self.error("Already completed; press u to restore"),
            },
            KeyCode::Char('u') => match self.view {
                View::Done => self.uncomplete(),
                View::Active => self.error("Press Tab to see completed chores, then u to restore"),
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ actions

    fn start_add(&mut self) {
        self.view = View::Active;
        let draft = Chore::draft(self.today());
        self.mode = Mode::Input(Input {
            line: LineEdit::new(field_value(&draft, ADD_FIELDS[0])),
            kind: InputKind::Add(draft),
            field: ADD_FIELDS[0],
        });
    }

    fn start_edit(&mut self) {
        let Some(chore) = self.store.chores.get(self.row()) else { return };
        let field = ACTIVE_COLUMNS[self.col()];
        self.mode = Mode::Input(Input {
            line: LineEdit::new(field_value(chore, field)),
            kind: InputKind::Edit(chore.id),
            field,
        });
    }

    fn commit_input(&mut self, input: Input) {
        let Input { kind, field, line } = input;
        match kind {
            InputKind::Add(mut draft) => {
                if let Err(msg) = set_field(&mut draft, field, line.text()) {
                    self.error(msg);
                    self.mode = Mode::Input(Input { kind: InputKind::Add(draft), field, line });
                    return;
                }
                let pos = ADD_FIELDS.iter().position(|f| *f == field).unwrap_or(ADD_FIELDS.len());
                if let Some(&next) = ADD_FIELDS.get(pos + 1) {
                    self.message = None;
                    self.mode = Mode::Input(Input {
                        line: LineEdit::new(field_value(&draft, next)),
                        kind: InputKind::Add(draft),
                        field: next,
                    });
                    return;
                }
                let Some(id) = self.write(|db| db.insert_chore(&draft)) else { return };
                self.info(format!("Added \"{}\"", draft.name));
                self.reload(Some(id));
            }
            InputKind::Edit(id) => {
                let Some(i) = self.store.index_of(id) else { return };
                let mut chore = self.store.chores[i].clone();
                if let Err(msg) = set_field(&mut chore, field, line.text()) {
                    self.error(msg);
                    self.mode = Mode::Input(Input { kind: InputKind::Edit(id), field, line });
                    return;
                }
                if self.write(|db| db.update_chore(&chore)).is_none() {
                    return;
                }
                self.info(format!("Updated {} of \"{}\"", field.title(), chore.name));
                self.reload(Some(id));
            }
        }
    }

    fn complete(&mut self) {
        let row = self.row();
        let Some(chore) = self.store.chores.get(row).cloned() else { return };
        let now = (self.clock)();
        let Some(next) = self.write(|db| db.complete(chore.id, now)) else { return };
        self.info(match next {
            Some(d) => format!("Completed \"{}\", next due {}", chore.name, d.format(DATE_FORMAT)),
            None => format!("Completed \"{}\"", chore.name),
        });
        // Keep the cursor at the same row position rather than following a repeating chore.
        self.reload(None);
        self.set_row(row);
        self.clamp_rows();
    }

    fn uncomplete(&mut self) {
        let Some(done) = self.store.done.get(self.row()).cloned() else { return };
        let Some(id) = self.write(|db| db.uncomplete(done.id)) else { return };
        self.info(format!("Restored \"{}\" to active chores", done.chore.name));
        self.reload(Some(id));
    }

    fn delete(&mut self) {
        let row = self.row();
        let ok = match self.view {
            View::Active => {
                let Some(c) = self.store.chores.get(row).cloned() else { return };
                self.write(|db| db.delete_chore(c.id)).inspect(|_| self.info(format!("Deleted \"{}\"", c.name)))
            }
            View::Done => {
                let Some(d) = self.store.done.get(row).cloned() else { return };
                self.write(|db| db.delete_completion(d.id))
                    .inspect(|_| self.info(format!("Deleted completion record of \"{}\"", d.chore.name)))
            }
        };
        if ok.is_some() {
            self.reload(None);
        }
    }

    fn sort_by_column(&mut self) {
        let i = self.view.index();
        let field = self.view.columns()[self.col()];
        self.sort[i] = if self.sort[i].field == field {
            Sort { field, desc: !self.sort[i].desc }
        } else {
            Sort { field, desc: field.default_desc() }
        };
        self.resort(None);
        let dir = if self.sort[i].desc { "descending" } else { "ascending" };
        self.info(format!("Sorted by {} {dir}", field.title()));
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{STAMP_FORMAT, parse_date};

    fn clock() -> NaiveDateTime {
        NaiveDateTime::parse_from_str("2026-12-14 09:00", STAMP_FORMAT).unwrap()
    }

    struct Harness {
        app: App,
    }

    impl Harness {
        fn new() -> Self {
            Harness { app: App::with_clock(Db::open_in_memory(), clock).unwrap() }
        }

        fn key(&mut self, code: KeyCode) -> &mut Self {
            self.app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
            self
        }

        fn ctrl(&mut self, c: char) -> &mut Self {
            self.app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
            self
        }

        fn chars(&mut self, s: &str) -> &mut Self {
            for c in s.chars() {
                self.key(KeyCode::Char(c));
            }
            self
        }

        /// Types a value for the current prompt (replacing the default) and presses Enter.
        fn enter(&mut self, s: &str) -> &mut Self {
            self.ctrl('u').chars(s).key(KeyCode::Enter)
        }

        fn add(&mut self, name: &str, due: &str, priority: &str, repeat: &str) -> &mut Self {
            self.key(KeyCode::Char('a')).enter(name).enter("").enter(due).enter(priority).enter(repeat)
        }

        fn names(&self) -> Vec<&str> {
            self.app.store.chores.iter().map(|c| c.name.as_str()).collect()
        }
    }

    #[test]
    fn add_with_defaults() {
        let mut h = Harness::new();
        h.chars("aDishes");
        for _ in 0..5 {
            h.key(KeyCode::Enter);
        }
        let c = &h.app.store.chores[0];
        assert_eq!(c.name, "Dishes");
        assert_eq!(c.due, Some(parse_date("2026-12-14").unwrap()));
        assert_eq!(c.priority, 50);
        assert_eq!(c.repeat, None);
        assert_eq!(h.app.mode, Mode::Normal);
        // Saved to the database.
        assert_eq!(h.app.db.load().unwrap().chores, h.app.store.chores);
    }

    #[test]
    fn invalid_input_stays_on_field() {
        let mut h = Harness::new();
        h.chars("a").key(KeyCode::Enter);
        assert!(h.app.message.as_ref().unwrap().error, "empty name must be rejected");
        h.enter("Dishes").enter("").enter("2026-13-01");
        let Mode::Input(input) = &h.app.mode else { panic!("left input mode") };
        assert_eq!(input.field, Field::Due);
        h.enter("").enter("150");
        let Mode::Input(input) = &h.app.mode else { panic!("left input mode") };
        assert_eq!(input.field, Field::Priority);
        h.enter("99").enter("2w");
        assert_eq!(h.app.store.chores[0].due, None);
        assert_eq!(h.app.store.chores[0].priority, 99);
    }

    #[test]
    fn escape_cancels_add() {
        let mut h = Harness::new();
        h.chars("aDishes").key(KeyCode::Enter).key(KeyCode::Esc);
        assert!(h.app.store.chores.is_empty());
        assert_eq!(h.app.mode, Mode::Normal);
    }

    #[test]
    fn edit_cell_under_cursor() {
        let mut h = Harness::new();
        h.add("Dishes", "2026-12-20", "50", "");
        // Column 2 is priority.
        h.chars("lle").enter("75");
        assert_eq!(h.app.store.chores[0].priority, 75);
        // Last column is description.
        h.chars("lle").enter("Kitchen");
        assert_eq!(h.app.store.chores[0].description, "Kitchen");
    }

    #[test]
    fn complete_and_uncomplete() {
        let mut h = Harness::new();
        h.add("Vacuum", "2026-12-01", "80", "1w").add("Oven", "2026-12-02", "50", "");
        assert_eq!(h.names(), ["Vacuum", "Oven"]);

        h.chars("gc"); // Vacuum: repeats, due today + 1w
        assert_eq!(h.app.store.chores.iter().find(|c| c.name == "Vacuum").unwrap().due, parse_date("2026-12-21"));
        assert_eq!(h.names(), ["Oven", "Vacuum"]);
        assert_eq!(h.app.row(), 0, "cursor stays on the same row");

        h.chars("c"); // Oven: one-off, moves to completed
        assert_eq!(h.names(), ["Vacuum"]);

        h.key(KeyCode::Tab);
        let done: Vec<_> = h.app.store.done.iter().map(|d| d.chore.name.as_str()).collect();
        assert_eq!(done, ["Oven", "Vacuum"], "newest first");
        h.chars("Gu");
        assert_eq!(h.app.store.chores[0].due, parse_date("2026-12-01"));
        h.chars("u");
        assert_eq!(h.names(), ["Vacuum", "Oven"]);
        assert!(h.app.store.done.is_empty());
    }

    #[test]
    fn delete_asks_first() {
        let mut h = Harness::new();
        h.add("Dishes", "", "50", "");
        h.chars("dn");
        assert_eq!(h.names(), ["Dishes"]);
        h.chars("dy");
        assert!(h.names().is_empty());
    }

    #[test]
    fn sort_by_column_and_reverse() {
        let mut h = Harness::new();
        h.add("A", "2026-12-20", "10", "").add("B", "2026-12-25", "90", "").add("C", "", "50", "");
        assert_eq!(h.names(), ["A", "B", "C"]);
        h.chars("ls"); // due, reversed: missing still last
        assert_eq!(h.names(), ["B", "A", "C"]);
        h.chars("ls"); // priority: highest first
        assert_eq!(h.names(), ["B", "C", "A"]);
        h.chars("s");
        assert_eq!(h.names(), ["A", "C", "B"]);
    }
}
