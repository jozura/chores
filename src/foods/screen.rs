//! Ingredients screen: every food (Fineli and own) with nutrition per 100 g;
//! own foods can be added, copied from any food, edited and deleted.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use super::db::FoodDraft;
use super::model::{Nutrient, format_measures, format_number, measures_file, parse_measures, parse_value};
use super::search::{Food, FoodIndex};
use crate::app::{Ctx, EditRequest, EditTarget};
use crate::widgets::line_edit::LineEdit;

pub const COLUMNS: [&str; 10] = ["Name", "Source", "kcal", "Protein", "Carbs", "Fat", "Fibre", "Salt", "Measures", "Used"];
/// Index of the Measures column, which opens in the editor.
pub const MEASURES_COL: usize = 8;

pub const HELP: &[&str] = &[
    "Ingredients (nutrition per 100 g)",
    "  /                   search Finnish and English names (Esc clears the search)",
    "  f                   show all foods / only your own / only foods used in recipes",
    "  a                   add your own food: name, nutrients per 100 g, measures",
    "  c                   copy the food under the cursor as your own, editable food",
    "  e                   edit the cell under the cursor (own foods only)",
    "  o                   open the measures in $EDITOR (also e on Measures; Fineli ones are view-only)",
    "  d                   delete an own food that no recipe uses",
    "  PgUp / PgDn         move a page;  Measures: e.g. \"dl 85, kpl 60\" = grams per dl / piece",
];

/// What a prompt sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Nutrient(Nutrient),
    Measures,
}

/// Order in which `a` asks for the fields.
pub const ADD_FIELDS: [Field; 8] = [
    Field::Name,
    Field::Nutrient(Nutrient::Kcal),
    Field::Nutrient(Nutrient::Protein),
    Field::Nutrient(Nutrient::Carbs),
    Field::Nutrient(Nutrient::Fat),
    Field::Nutrient(Nutrient::Fibre),
    Field::Nutrient(Nutrient::Salt),
    Field::Measures,
];

impl Field {
    /// The field shown in a table column, if it can be edited.
    fn of_column(col: usize) -> Option<Field> {
        match col {
            0 => Some(Field::Name),
            2..=7 => Some(Field::Nutrient(Nutrient::ALL[col - 2])),
            8 => Some(Field::Measures),
            _ => None,
        }
    }

    pub fn prompt(self) -> &'static str {
        match self {
            Field::Name => "Name: ",
            Field::Nutrient(n) => n.prompt(),
            Field::Measures => "Measures, grams per unit, e.g. dl 85, kpl 60 (optional): ",
        }
    }

    fn value(self, d: &FoodDraft) -> String {
        match self {
            Field::Name => d.name.clone(),
            Field::Nutrient(n) => format_number(d.per_100g.get(n)),
            Field::Measures => format_measures(&d.units),
        }
    }

    fn set(self, d: &mut FoodDraft, text: &str) -> Result<(), String> {
        match self {
            Field::Name if text.trim().is_empty() => return Err("Name cannot be empty".into()),
            Field::Name => d.name = text.trim().to_string(),
            Field::Nutrient(n) => d.per_100g.set(n, parse_value(text)?),
            Field::Measures => d.units = parse_measures(text)?,
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Own,
    Used,
}

impl Filter {
    pub fn title(self) -> &'static str {
        match self {
            Filter::All => "all foods",
            Filter::Own => "own foods",
            Filter::Used => "foods used in recipes",
        }
    }

    fn next(self) -> Filter {
        match self {
            Filter::All => Filter::Own,
            Filter::Own => Filter::Used,
            Filter::Used => Filter::All,
        }
    }

    fn keeps(self, f: &Food) -> bool {
        match self {
            Filter::All => true,
            Filter::Own => f.custom,
            Filter::Used => f.used > 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// Adding an own food, one field at a time.
    Add { draft: FoodDraft, field: Field },
    Edit { id: i64, field: Field },
    CopyName { from: i64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    /// Typing a search; the list filters as you type.
    Search(LineEdit),
    Input { prompt: Prompt, line: LineEdit },
    ConfirmDelete,
}

pub struct FoodsScreen {
    pub filter: Filter,
    pub query: String,
    /// Ids of the listed foods, in order.
    pub visible: Vec<i64>,
    pub table: TableState,
    pub mode: Mode,
    /// Food to select after the next refresh (e.g. one just added).
    focus: Option<i64>,
}

const PAGE: usize = 20;

impl FoodsScreen {
    pub fn new(foods: &FoodIndex) -> Self {
        let mut s = FoodsScreen {
            filter: Filter::All,
            query: String::new(),
            visible: Vec::new(),
            table: TableState::default().with_selected(0).with_selected_column(0),
            mode: Mode::Normal,
            focus: None,
        };
        s.refresh(foods);
        s
    }

    /// True when no prompt is open, so app-wide keys may be used.
    pub fn is_idle(&self) -> bool {
        self.mode == Mode::Normal
    }

    pub fn row(&self) -> usize {
        self.table.selected().unwrap_or(0)
    }

    pub fn col(&self) -> usize {
        self.table.selected_column().unwrap_or(0)
    }

    pub fn selected_id(&self) -> Option<i64> {
        self.visible.get(self.row()).copied()
    }

    /// Recomputes the list (after a search, filter or data change), keeping the selection.
    pub fn refresh(&mut self, foods: &FoodIndex) {
        let keep = self.focus.take().or_else(|| self.selected_id());
        let listed: Vec<&Food> =
            if self.query.trim().is_empty() { foods.all().iter().collect() } else { foods.search(&self.query, usize::MAX) };
        self.visible = listed.into_iter().filter(|f| self.filter.keeps(f)).map(|f| f.id).collect();
        let row = keep.and_then(|id| self.visible.iter().position(|&v| v == id)).unwrap_or(self.row());
        self.table.select(Some(row.min(self.visible.len().saturating_sub(1))));
    }

    fn move_rows(&mut self, delta: isize) {
        let last = self.visible.len().saturating_sub(1);
        self.table.select(Some(self.row().saturating_add_signed(delta).min(last)));
    }

    // ------------------------------------------------------------ keys

    pub fn handle_key(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::ConfirmDelete => match key.code {
                KeyCode::Char('y' | 'Y') => self.delete(ctx),
                _ => ctx.info("Delete cancelled"),
            },
            Mode::Search(line) => self.handle_search(ctx, line, key),
            Mode::Input { prompt, line } => self.handle_input(ctx, prompt, line, key),
            Mode::Normal => self.handle_normal(ctx, key),
        }
    }

    fn handle_normal(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        ctx.clear();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = PAGE as isize;
        match key.code {
            KeyCode::Char('d') if ctrl => self.move_rows(page),
            KeyCode::Char('u') if ctrl => self.move_rows(-page),
            _ if ctrl => {}
            KeyCode::Char('j') | KeyCode::Down => self.move_rows(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_rows(-1),
            KeyCode::PageDown => self.move_rows(page),
            KeyCode::PageUp => self.move_rows(-page),
            KeyCode::Char('h') | KeyCode::Left => self.table.select_column(Some(self.col().saturating_sub(1))),
            KeyCode::Char('l') | KeyCode::Right => {
                self.table.select_column(Some((self.col() + 1).min(COLUMNS.len() - 1)))
            }
            KeyCode::Char('0') => self.table.select_column(Some(0)),
            KeyCode::Char('$') => self.table.select_column(Some(COLUMNS.len() - 1)),
            KeyCode::Char('g') | KeyCode::Home => self.table.select(Some(0)),
            KeyCode::Char('G') | KeyCode::End => self.move_rows(isize::MAX),
            KeyCode::Char('/') => self.mode = Mode::Search(LineEdit::new(self.query.clone())),
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refresh(ctx.foods);
            }
            KeyCode::Char('f') => {
                self.filter = self.filter.next();
                self.refresh(ctx.foods);
                ctx.info(format!("Showing {}", self.filter.title()));
            }
            KeyCode::Char('a') => {
                let draft = FoodDraft::default();
                self.mode = Mode::Input { line: LineEdit::default(), prompt: Prompt::Add { draft, field: Field::Name } };
            }
            KeyCode::Char('c') => {
                if let Some(f) = self.selected_id().and_then(|id| ctx.foods.get(id)) {
                    let line = LineEdit::new(f.name.clone());
                    self.mode = Mode::Input { prompt: Prompt::CopyName { from: f.id }, line };
                }
            }
            KeyCode::Char('e') => self.start_edit(ctx),
            KeyCode::Char('o') => self.open_measures(ctx),
            KeyCode::Char('d') => match self.selected_id().and_then(|id| ctx.foods.get(id)) {
                None => {}
                Some(f) if !f.custom => ctx.error("Fineli foods can't be deleted"),
                Some(f) if f.used > 0 => {
                    ctx.error(format!("\"{}\" is used in {} recipe(s); remove it from them first", f.name, f.used))
                }
                Some(_) => self.mode = Mode::ConfirmDelete,
            },
            _ => {}
        }
    }

    fn handle_search(&mut self, ctx: &mut Ctx, mut line: LineEdit, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => {}
            KeyCode::Esc => {
                self.query.clear();
                self.refresh(ctx.foods);
            }
            KeyCode::Down => {
                self.move_rows(1);
                self.mode = Mode::Search(line);
            }
            KeyCode::Up => {
                self.move_rows(-1);
                self.mode = Mode::Search(line);
            }
            _ => {
                line.handle(key);
                if line.text() != self.query {
                    self.query = line.text().to_string();
                    self.table.select(Some(0));
                    self.refresh(ctx.foods);
                    self.table.select(Some(0));
                }
                self.mode = Mode::Search(line);
            }
        }
    }

    /// Asks the app to open the selected food's measures in the editor.
    fn open_measures(&mut self, ctx: &mut Ctx) {
        let Some(food) = self.selected_id().and_then(|id| ctx.foods.get(id)) else { return };
        ctx.edit_request = Some(EditRequest {
            target: EditTarget::FoodMeasures(food.id),
            title: food.name.clone(),
            text: measures_file(&food.name, &food.units, !food.custom),
        });
    }

    fn start_edit(&mut self, ctx: &mut Ctx) {
        if self.col() == MEASURES_COL {
            return self.open_measures(ctx);
        }
        let Some(food) = self.selected_id().and_then(|id| ctx.foods.get(id)) else { return };
        if !food.custom {
            return ctx.error("Fineli foods are read-only; press c to make your own editable copy");
        }
        let Some(field) = Field::of_column(self.col()) else {
            return ctx.error("This column is not editable");
        };
        let line = LineEdit::new(field.value(&draft_of(food)));
        self.mode = Mode::Input { prompt: Prompt::Edit { id: food.id, field }, line };
    }

    fn handle_input(&mut self, ctx: &mut Ctx, prompt: Prompt, mut line: LineEdit, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => ctx.info("Cancelled"),
            KeyCode::Char('c') if ctrl => ctx.info("Cancelled"),
            KeyCode::Enter => self.commit(ctx, prompt, line),
            _ => {
                line.handle(key);
                self.mode = Mode::Input { prompt, line };
            }
        }
    }

    /// Applies a prompt's value. A bad value is reported and the prompt stays open.
    fn commit(&mut self, ctx: &mut Ctx, prompt: Prompt, line: LineEdit) {
        let text = line.text();
        match prompt {
            Prompt::Add { mut draft, field } => {
                if let Err(msg) = field.set(&mut draft, text) {
                    return self.reopen(ctx, msg, Prompt::Add { draft, field }, line);
                }
                let pos = ADD_FIELDS.iter().position(|f| *f == field).unwrap_or(ADD_FIELDS.len());
                if let Some(&next) = ADD_FIELDS.get(pos + 1) {
                    ctx.clear();
                    let line = LineEdit::new(next.value(&draft));
                    self.mode = Mode::Input { prompt: Prompt::Add { draft, field: next }, line };
                    return;
                }
                if let Some(id) = ctx.write(|db| db.insert_custom_food(&draft)) {
                    ctx.info(format!("Added own food \"{}\"", draft.name));
                    self.show_new(ctx, id);
                }
            }
            Prompt::Edit { id, field } => {
                let Some(food) = ctx.foods.get(id) else { return };
                let mut draft = draft_of(food);
                if let Err(msg) = field.set(&mut draft, text) {
                    return self.reopen(ctx, msg, Prompt::Edit { id, field }, line);
                }
                if ctx.write(|db| db.update_custom_food(id, &draft)).is_some() {
                    ctx.info(format!("Updated \"{}\"", draft.name));
                    ctx.foods_changed = true;
                }
            }
            Prompt::CopyName { from } => {
                let name = text.trim();
                if name.is_empty() {
                    return self.reopen(ctx, "Name cannot be empty".into(), Prompt::CopyName { from }, line);
                }
                if let Some(id) = ctx.write(|db| db.copy_food(from, name)) {
                    ctx.info(format!("Copied as own food \"{name}\"; edit its values with e"));
                    self.show_new(ctx, id);
                }
            }
        }
    }

    fn reopen(&mut self, ctx: &mut Ctx, msg: String, prompt: Prompt, line: LineEdit) {
        ctx.error(msg);
        self.mode = Mode::Input { prompt, line };
    }

    /// Selects a newly created food once the catalog reloads (clearing filters that would hide it).
    fn show_new(&mut self, ctx: &mut Ctx, id: i64) {
        self.query.clear();
        if self.filter == Filter::Used {
            self.filter = Filter::All;
        }
        self.focus = Some(id);
        ctx.foods_changed = true;
    }

    fn delete(&mut self, ctx: &mut Ctx) {
        let Some(food) = self.selected_id().and_then(|id| ctx.foods.get(id)) else { return };
        let (id, name) = (food.id, food.name.clone());
        if ctx.write(|db| db.delete_custom_food(id)).is_some() {
            ctx.info(format!("Deleted \"{name}\""));
            ctx.foods_changed = true;
        }
    }
}

fn draft_of(f: &Food) -> FoodDraft {
    FoodDraft { name: f.name.clone(), per_100g: f.per_100g, units: f.units.clone() }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::Harness;

    fn h() -> Harness {
        let mut h = Harness::with_foods();
        h.chars("4");
        h
    }

    fn names(h: &Harness) -> Vec<String> {
        let s = &h.app.foods_screen;
        s.visible.iter().map(|id| h.app.foods.get(*id).unwrap().name.clone()).collect()
    }

    fn selected(h: &Harness) -> &Food {
        h.app.foods.get(h.app.foods_screen.selected_id().unwrap()).unwrap()
    }

    #[test]
    fn lists_search_and_filter() {
        let mut h = h();
        assert_eq!(names(&h).len(), 4);
        assert_eq!(names(&h)[0], "Kananmuna, kuorimaton", "sorted by name");
        h.chars("/milk");
        assert_eq!(names(&h), ["Maito, rasvaton, d-vitamiinia 1 ug"], "filters while typing");
        h.key(KeyCode::Enter);
        assert_eq!(h.app.foods_screen.query, "milk", "Enter keeps the search");
        h.key(KeyCode::Esc);
        assert_eq!(names(&h).len(), 4, "Esc clears it");
        h.chars("f");
        assert!(names(&h).is_empty(), "no own foods yet");
    }

    #[test]
    fn add_own_food_then_use_it_in_a_recipe() {
        let mut h = h();
        h.chars("a").enter("Kaurajuoma, Oatly").enter("59").enter("1,1").enter("6.6").enter("3").enter("0.8");
        h.enter("0,1").enter("dl 103");
        let f = selected(&h).clone();
        assert!(f.custom);
        assert_eq!(f.name, "Kaurajuoma, Oatly");
        assert!((f.per_100g.kcal - 59.0).abs() < 1e-9 && (f.per_100g.protein - 1.1).abs() < 1e-9);
        assert_eq!(f.units, [("DL".to_string(), 103.0)]);

        // Available in the recipe autocomplete right away.
        h.chars("3a").enter("Kahvi").enter("1").chars("oatly").key(KeyCode::Enter).enter("1 dl").key(KeyCode::Esc);
        let i = &h.app.recipes.recipes[0].ingredients[0];
        assert_eq!((i.food_name.as_str(), i.grams), ("Kaurajuoma, Oatly", 103.0));

        // Now in use: can't be deleted, and the "used" filter shows it.
        h.chars("4");
        assert_eq!(selected(&h).used, 1);
        h.chars("d");
        assert!(h.app.message.as_ref().unwrap().error);
        h.chars("ff");
        assert_eq!(names(&h), ["Kaurajuoma, Oatly"]);
    }

    #[test]
    fn measures_open_in_the_editor() {
        use crate::app::EditOutcome;
        let mut h = h();
        h.chars("a").enter("Oma").enter("50");
        for _ in 1..Nutrient::ALL.len() {
            h.enter("");
        }
        h.enter("dl 100");
        h.chars("$h"); // the Measures column
        h.chars("e");
        let req = h.app.edit_request.take().expect("editor requested");
        assert!(req.text.ends_with("\ndl 100\n"), "{}", req.text);
        let edited = format!("{}kpl 60\n", req.text);
        h.app.finish_edit(req, Ok(EditOutcome::Changed(edited)));
        assert_eq!(selected(&h).units.len(), 2, "{:?}", h.app.message);

        // A typo is reported and nothing changes.
        h.chars("o");
        let req = h.app.edit_request.take().unwrap();
        h.app.finish_edit(req, Ok(EditOutcome::Changed("cup 5\n".into())));
        assert!(h.app.message.as_ref().unwrap().error);
        assert_eq!(selected(&h).units.len(), 2);

        // Fineli measures are view-only.
        h.chars("/sokeri").key(KeyCode::Enter).chars("o");
        let req = h.app.edit_request.take().unwrap();
        assert!(req.text.contains("can't be changed"));
        h.app.finish_edit(req, Ok(EditOutcome::Changed("dl 1\n".into())));
        assert!(h.app.message.as_ref().unwrap().text.contains("read-only"));
        assert_eq!(selected(&h).units.len(), 3);
    }

    #[test]
    fn bad_values_keep_the_prompt_open() {
        let mut h = h();
        h.chars("a").key(KeyCode::Enter);
        assert!(h.app.message.as_ref().unwrap().error, "name is required");
        h.enter("X").enter("lots");
        let Mode::Input { prompt: Prompt::Add { field, .. }, .. } = &h.app.foods_screen.mode else { panic!() };
        assert_eq!(*field, Field::Nutrient(Nutrient::Kcal));
        for _ in Nutrient::ALL {
            h.enter("");
        }
        h.enter("cup 5");
        assert!(h.app.message.as_ref().unwrap().error, "unknown measure");
        h.enter("").key(KeyCode::Esc);
        assert_eq!(selected(&h).name, "X");
    }

    #[test]
    fn edit_own_copy_but_not_fineli() {
        let mut h = h();
        h.chars("/sokeri").key(KeyCode::Enter);
        h.chars("$0lle");
        assert!(h.app.message.as_ref().unwrap().error, "Fineli is read-only");
        h.chars("c").enter("Sokeri, oma");
        let copy = selected(&h).clone();
        assert!(copy.custom && copy.name == "Sokeri, oma");
        assert_eq!(copy.units.len(), 3, "measures copied");
        assert_eq!(h.app.foods_screen.query, "", "search cleared to show the copy");
        h.chars("e").enter("380"); // cursor still on the kcal column
        assert!((selected(&h).per_100g.kcal - 380.0).abs() < 1e-9);
        h.chars("dy");
        assert!(!names(&h).contains(&"Sokeri, oma".to_string()));
    }
}
