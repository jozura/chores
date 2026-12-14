//! Recipes screen: a collapsible list of recipes with their ingredients as sub-rows.

use std::collections::HashSet;

use anyhow::Result;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use super::model::{Ingredient, Recipe, parse_servings};
use crate::foods::model::{parse_amount, to_grams};
use crate::app::{Ctx, EditRequest, EditTarget};
use crate::db::Db;
use crate::foods::search::FoodIndex;
use crate::widgets::autocomplete::{Autocomplete, Event, Suggestion};
use crate::widgets::line_edit::LineEdit;

pub const COLUMNS: [&str; 10] =
    ["Name", "Amount", "g", "kcal", "Protein", "Carbs", "Fat", "Fibre", "Salt", "Instructions"];
/// Index of the Instructions column.
pub const INSTRUCTIONS_COL: usize = 9;

pub const HELP: &[&str] = &[
    "Recipes",
    "  a                   add a recipe, then its ingredients one by one (Esc when done)",
    "  i                   add an ingredient (after the one under the cursor)",
    "  Space / Enter       expand or collapse a recipe;  + / -  expand / collapse all",
    "  e                   edit: recipe name or servings; ingredient food or amount",
    "  J / K               move an ingredient down / up",
    "  d                   delete the recipe or ingredient under the cursor",
    "  o                   open the recipe's instructions in $EDITOR (quit the editor to return)",
    "  p                   show nutrition per serving / for the whole recipe",
    "  Amounts: 200 g, 1,5 dl, 1 l, 2 rkl, 1 tl, 3 kpl, 1 annos (converted with Fineli measures)",
];

/// A visible table row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRef {
    /// Index into `recipes`.
    Recipe(usize),
    /// Recipe index and ingredient index.
    Ingredient(usize, usize),
}

/// Identifies a row across reloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKey {
    Recipe(i64),
    Ingredient(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Add a new ingredient after this one (or last).
    New { after: Option<i64> },
    /// Change an existing ingredient.
    Edit { ingredient_id: i64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    NewRecipeName,
    NewRecipeServings { name: String },
    RecipeName { id: i64 },
    Servings { id: i64 },
    Amount { recipe_id: i64, food_id: i64, food_name: String, units: Vec<(String, f64)>, target: Target },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    ConfirmDelete,
    Input { prompt: Prompt, line: LineEdit },
    /// Choosing a food with autocomplete.
    Food { recipe_id: i64, target: Target, ac: Autocomplete },
}

pub struct RecipesScreen {
    pub recipes: Vec<Recipe>,
    /// Ids of expanded recipes.
    pub expanded: HashSet<i64>,
    pub table: TableState,
    pub per_serving: bool,
    pub mode: Mode,
}

pub fn food_suggestions(foods: &FoodIndex, query: &str) -> Vec<Suggestion> {
    foods
        .search(query, 50)
        .into_iter()
        .map(|f| Suggestion {
            id: f.id,
            label: f.name.clone(),
            detail: match (f.custom, f.is_dish, f.archived) {
                (true, _, _) => "own".to_string(),
                (false, _, true) => format!("{} · discontinued", f.name_en),
                (false, true, _) => format!("{} · dish", f.name_en),
                (false, false, _) => f.name_en.clone(),
            },
        })
        .collect()
}

impl RecipesScreen {
    pub fn new(db: &Db) -> Result<Self> {
        Ok(RecipesScreen {
            recipes: db.load_recipes()?,
            expanded: HashSet::new(),
            table: TableState::default().with_selected(0).with_selected_column(0),
            per_serving: false,
            mode: Mode::Normal,
        })
    }

    /// True when no prompt is open, so app-wide keys may be used.
    pub fn is_idle(&self) -> bool {
        self.mode == Mode::Normal
    }

    pub fn rows(&self) -> Vec<RowRef> {
        let mut rows = Vec::new();
        for (ri, r) in self.recipes.iter().enumerate() {
            rows.push(RowRef::Recipe(ri));
            if self.expanded.contains(&r.id) {
                rows.extend((0..r.ingredients.len()).map(|ii| RowRef::Ingredient(ri, ii)));
            }
        }
        rows
    }

    pub fn row(&self) -> usize {
        self.table.selected().unwrap_or(0)
    }

    pub fn col(&self) -> usize {
        self.table.selected_column().unwrap_or(0)
    }

    pub fn current(&self) -> Option<RowRef> {
        self.rows().get(self.row()).copied()
    }

    fn key_of(&self, r: RowRef) -> RowKey {
        match r {
            RowRef::Recipe(ri) => RowKey::Recipe(self.recipes[ri].id),
            RowRef::Ingredient(ri, ii) => RowKey::Ingredient(self.recipes[ri].ingredients[ii].id),
        }
    }

    fn select(&mut self, key: RowKey) {
        if let Some(i) = self.rows().iter().position(|&r| self.key_of(r) == key) {
            self.table.select(Some(i));
        }
    }

    fn clamp(&mut self) {
        let n = self.rows().len();
        self.table.select(Some(self.row().min(n.saturating_sub(1))));
    }

    fn reload(&mut self, ctx: &mut Ctx, focus: Option<RowKey>) {
        let keep = focus.or_else(|| self.current().map(|r| self.key_of(r)));
        match ctx.db.load_recipes() {
            Ok(recipes) => self.recipes = recipes,
            Err(e) => ctx.error(format!("Database error: {e:#}")),
        }
        if let Some(key) = keep {
            self.select(key);
        }
        self.clamp();
    }

    /// Reloads after foods changed elsewhere (names, nutrition), keeping the selection.
    pub fn refresh(&mut self, db: &Db) -> Result<()> {
        let keep = self.current().map(|r| self.key_of(r));
        self.recipes = db.load_recipes()?;
        if let Some(key) = keep {
            self.select(key);
        }
        self.clamp();
        Ok(())
    }

    fn ingredient(&self, id: i64) -> Option<&Ingredient> {
        self.recipes.iter().flat_map(|r| &r.ingredients).find(|i| i.id == id)
    }

    fn recipe(&self, id: i64) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.id == id)
    }

    /// Text for the delete confirmation.
    pub fn delete_question(&self) -> String {
        match self.current() {
            Some(RowRef::Recipe(ri)) => {
                let r = &self.recipes[ri];
                format!("Delete recipe \"{}\" and its {} ingredients? (y/n)", r.name, r.ingredients.len())
            }
            Some(RowRef::Ingredient(ri, ii)) => format!(
                "Remove {} from \"{}\"? (y/n)",
                self.recipes[ri].ingredients[ii].food_name, self.recipes[ri].name
            ),
            None => String::new(),
        }
    }

    // ------------------------------------------------------------ keys

    pub fn handle_key(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::ConfirmDelete => match key.code {
                KeyCode::Char('y' | 'Y') => self.delete(ctx),
                _ => ctx.info("Delete cancelled"),
            },
            Mode::Input { prompt, line } => self.handle_input(ctx, prompt, line, key),
            Mode::Food { recipe_id, target, ac } => self.handle_food(ctx, recipe_id, target, ac, key),
            Mode::Normal => self.handle_normal(ctx, key),
        }
    }

    fn handle_normal(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        ctx.clear();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        let n = self.rows().len();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.table.select(Some((self.row() + 1).min(n.saturating_sub(1)))),
            KeyCode::Char('k') | KeyCode::Up => self.table.select(Some(self.row().saturating_sub(1))),
            KeyCode::Char('h') | KeyCode::Left => self.table.select_column(Some(self.col().saturating_sub(1))),
            KeyCode::Char('l') | KeyCode::Right => {
                self.table.select_column(Some((self.col() + 1).min(COLUMNS.len() - 1)))
            }
            KeyCode::Char('0') => self.table.select_column(Some(0)),
            KeyCode::Char('$') => self.table.select_column(Some(COLUMNS.len() - 1)),
            KeyCode::Char('g') | KeyCode::Home => self.table.select(Some(0)),
            KeyCode::Char('G') | KeyCode::End => self.table.select(Some(n.saturating_sub(1))),
            KeyCode::Char(' ') | KeyCode::Enter => self.toggle(),
            KeyCode::Char('+' | '=') => self.expanded = self.recipes.iter().map(|r| r.id).collect(),
            KeyCode::Char('-') => {
                let key = self.current().map(|r| match r {
                    RowRef::Ingredient(ri, _) | RowRef::Recipe(ri) => RowKey::Recipe(self.recipes[ri].id),
                });
                self.expanded.clear();
                if let Some(k) = key {
                    self.select(k);
                }
            }
            KeyCode::Char('a') => self.mode = Mode::Input { prompt: Prompt::NewRecipeName, line: LineEdit::default() },
            KeyCode::Char('i') => self.start_add_ingredient(ctx),
            KeyCode::Char('e') => self.start_edit(ctx),
            KeyCode::Char('d') if n > 0 => self.mode = Mode::ConfirmDelete,
            KeyCode::Char('o') => self.open_instructions(ctx),
            KeyCode::Char('p') => {
                self.per_serving = !self.per_serving;
                ctx.info(if self.per_serving { "Showing nutrition per serving" } else { "Showing nutrition per recipe" });
            }
            KeyCode::Char('J') => self.move_ingredient(ctx, false),
            KeyCode::Char('K') => self.move_ingredient(ctx, true),
            _ => {}
        }
    }

    fn toggle(&mut self) {
        match self.current() {
            Some(RowRef::Recipe(ri)) => {
                let id = self.recipes[ri].id;
                if !self.expanded.remove(&id) {
                    self.expanded.insert(id);
                }
            }
            Some(RowRef::Ingredient(ri, _)) => {
                let id = self.recipes[ri].id;
                self.expanded.remove(&id);
                self.select(RowKey::Recipe(id));
            }
            None => {}
        }
    }

    fn start_food(&mut self, ctx: &mut Ctx, recipe_id: i64, target: Target, text: &str) {
        if ctx.foods.is_empty() {
            ctx.error("No Fineli food data in the database");
            return;
        }
        let foods = ctx.foods;
        self.mode = Mode::Food { recipe_id, target, ac: Autocomplete::new(text, |q| food_suggestions(foods, q)) };
    }

    fn start_add_ingredient(&mut self, ctx: &mut Ctx) {
        let (recipe_id, after) = match self.current() {
            None => return ctx.error("Add a recipe first (a)"),
            Some(RowRef::Recipe(ri)) => {
                let r = &self.recipes[ri];
                (r.id, r.ingredients.last().map(|i| i.id))
            }
            Some(RowRef::Ingredient(ri, ii)) => (self.recipes[ri].id, Some(self.recipes[ri].ingredients[ii].id)),
        };
        self.expanded.insert(recipe_id);
        self.start_food(ctx, recipe_id, Target::New { after }, "");
    }

    /// Asks the app to open the instructions of the recipe under the cursor in an editor.
    fn open_instructions(&mut self, ctx: &mut Ctx) {
        let Some(row) = self.current() else { return ctx.error("Add a recipe first (a)") };
        let (RowRef::Recipe(ri) | RowRef::Ingredient(ri, _)) = row;
        let r = &self.recipes[ri];
        ctx.edit_request = Some(EditRequest {
            target: EditTarget::RecipeInstructions(r.id),
            title: r.name.clone(),
            text: r.instructions.clone(),
        });
    }

    fn start_edit(&mut self, ctx: &mut Ctx) {
        let Some(row) = self.current() else { return };
        if self.col() == INSTRUCTIONS_COL {
            return self.open_instructions(ctx);
        }
        match (row, self.col()) {
            (RowRef::Recipe(ri), 0) => {
                let r = &self.recipes[ri];
                self.mode = Mode::Input { prompt: Prompt::RecipeName { id: r.id }, line: LineEdit::new(r.name.clone()) };
            }
            (RowRef::Recipe(ri), 1) => {
                let r = &self.recipes[ri];
                let line = LineEdit::new(r.servings.to_string());
                self.mode = Mode::Input { prompt: Prompt::Servings { id: r.id }, line };
            }
            (RowRef::Ingredient(ri, ii), 0) => {
                let (recipe_id, ing) = (self.recipes[ri].id, self.recipes[ri].ingredients[ii].clone());
                self.start_food(ctx, recipe_id, Target::Edit { ingredient_id: ing.id }, &ing.food_name);
            }
            (RowRef::Ingredient(ri, ii), 1) => {
                let (recipe_id, ing) = (self.recipes[ri].id, self.recipes[ri].ingredients[ii].clone());
                let Some(units) = ctx.write(|db| db.food_units(ing.food_id)) else { return };
                let prompt = Prompt::Amount {
                    recipe_id,
                    food_id: ing.food_id,
                    food_name: ing.food_name.clone(),
                    units,
                    target: Target::Edit { ingredient_id: ing.id },
                };
                self.mode = Mode::Input { prompt, line: LineEdit::new(ing.amount.to_string()) };
            }
            _ => ctx.error("Nutrition is calculated from Fineli: edit the Name (food) or the Amount"),
        }
    }

    fn handle_food(&mut self, ctx: &mut Ctx, recipe_id: i64, target: Target, mut ac: Autocomplete, key: KeyEvent) {
        let foods = ctx.foods;
        match ac.handle(key, |q| food_suggestions(foods, q)) {
            Event::None => self.mode = Mode::Food { recipe_id, target, ac },
            Event::Cancel => ctx.info(match target {
                Target::New { .. } => "Done adding ingredients",
                Target::Edit { .. } => "Edit cancelled",
            }),
            Event::Accept(food) => {
                let Some(units) = ctx.write(|db| db.food_units(food.id)) else { return };
                let initial = match target {
                    Target::Edit { ingredient_id } => self.ingredient(ingredient_id).map(|i| i.amount.to_string()),
                    Target::New { .. } => None,
                };
                ctx.clear();
                let prompt = Prompt::Amount { recipe_id, food_id: food.id, food_name: food.label, units, target };
                self.mode = Mode::Input { prompt, line: LineEdit::new(initial.unwrap_or_else(|| "100 g".into())) };
            }
        }
    }

    fn handle_input(&mut self, ctx: &mut Ctx, prompt: Prompt, mut line: LineEdit, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => ctx.info("Cancelled"),
            KeyCode::Char('c') if ctrl => ctx.info("Cancelled"),
            KeyCode::Enter => {
                if let Err(msg) = self.commit(ctx, &prompt, line.text().trim()) {
                    ctx.error(msg);
                    self.mode = Mode::Input { prompt, line };
                }
            }
            _ => {
                line.handle(key);
                self.mode = Mode::Input { prompt, line };
            }
        }
    }

    /// Applies a prompt's value. An `Err` is shown and the prompt stays open.
    fn commit(&mut self, ctx: &mut Ctx, prompt: &Prompt, text: &str) -> Result<(), String> {
        match prompt {
            Prompt::NewRecipeName => {
                if text.is_empty() {
                    return Err("Name cannot be empty".into());
                }
                ctx.clear();
                let prompt = Prompt::NewRecipeServings { name: text.to_string() };
                self.mode = Mode::Input { prompt, line: LineEdit::new("4") };
            }
            Prompt::NewRecipeServings { name } => {
                let servings = parse_servings(text)?;
                let Some(id) = ctx.write(|db| db.insert_recipe(name, servings)) else { return Ok(()) };
                self.expanded.insert(id);
                self.reload(ctx, Some(RowKey::Recipe(id)));
                ctx.info(format!("Added \"{name}\". Now add its ingredients; Esc when done"));
                self.start_food(ctx, id, Target::New { after: None }, "");
            }
            Prompt::RecipeName { id } => {
                if text.is_empty() {
                    return Err("Name cannot be empty".into());
                }
                let Some(servings) = self.recipe(*id).map(|r| r.servings) else { return Ok(()) };
                if ctx.write(|db| db.update_recipe(*id, text, servings)).is_some() {
                    ctx.info(format!("Renamed to \"{text}\""));
                    self.reload(ctx, Some(RowKey::Recipe(*id)));
                }
            }
            Prompt::Servings { id } => {
                let servings = parse_servings(text)?;
                let Some(name) = self.recipe(*id).map(|r| r.name.clone()) else { return Ok(()) };
                if ctx.write(|db| db.update_recipe(*id, &name, servings)).is_some() {
                    ctx.info(format!("\"{name}\" now makes {servings} servings"));
                    self.reload(ctx, Some(RowKey::Recipe(*id)));
                }
            }
            Prompt::Amount { recipe_id, food_id, food_name, units, target } => {
                let amount = parse_amount(text)?;
                let grams = to_grams(&amount, units)?;
                match *target {
                    Target::New { after } => {
                        let Some(new_id) = ctx.write(|db| db.insert_ingredient(*recipe_id, after, *food_id, &amount, grams))
                        else {
                            return Ok(());
                        };
                        self.reload(ctx, Some(RowKey::Ingredient(new_id)));
                        ctx.info(format!("Added {amount} {food_name}. Next ingredient, or Esc when done"));
                        self.start_food(ctx, *recipe_id, Target::New { after: Some(new_id) }, "");
                    }
                    Target::Edit { ingredient_id } => {
                        if ctx.write(|db| db.update_ingredient(ingredient_id, *food_id, &amount, grams)).is_some() {
                            ctx.info(format!("Updated to {amount} {food_name}"));
                            self.reload(ctx, Some(RowKey::Ingredient(ingredient_id)));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn delete(&mut self, ctx: &mut Ctx) {
        let done = match self.current() {
            Some(RowRef::Recipe(ri)) => {
                let r = &self.recipes[ri];
                let (id, msg) = (r.id, format!("Deleted recipe \"{}\"", r.name));
                ctx.write(|db| db.delete_recipe(id)).map(|_| msg)
            }
            Some(RowRef::Ingredient(ri, ii)) => {
                let (r, i) = (&self.recipes[ri], &self.recipes[ri].ingredients[ii]);
                let (id, msg) = (i.id, format!("Removed {} from \"{}\"", i.food_name, r.name));
                ctx.write(|db| db.delete_ingredient(id)).map(|_| msg)
            }
            None => None,
        };
        if let Some(msg) = done {
            ctx.info(msg);
            self.reload(ctx, None);
        }
    }

    fn move_ingredient(&mut self, ctx: &mut Ctx, up: bool) {
        let Some(RowRef::Ingredient(ri, ii)) = self.current() else {
            return ctx.error("Only ingredients can be moved");
        };
        let id = self.recipes[ri].ingredients[ii].id;
        if ctx.write(|db| db.move_ingredient(id, up)) == Some(true) {
            self.reload(ctx, Some(RowKey::Ingredient(id)));
        }
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::EditOutcome;
    use crate::app::testing::Harness;

    fn h() -> Harness {
        let mut h = Harness::with_foods();
        h.chars("3");
        h
    }

    fn screen(h: &Harness) -> &RecipesScreen {
        &h.app.recipes
    }

    /// Adds a recipe and ingredients given as (search text, amount).
    fn add_recipe(h: &mut Harness, name: &str, servings: &str, ingredients: &[(&str, &str)]) {
        h.chars("a").enter(name).enter(servings);
        for (food, amount) in ingredients {
            h.chars(food).key(KeyCode::Enter).enter(amount);
        }
        h.key(KeyCode::Esc);
    }

    #[test]
    fn add_recipe_with_ingredients_via_autocomplete() {
        let mut h = h();
        add_recipe(&mut h, "Letut", "4", &[("maito", "5 dl"), ("egg", "2 kpl")]);
        let s = screen(&h);
        assert_eq!(s.mode, Mode::Normal);
        assert_eq!(s.recipes.len(), 1);
        let r = &s.recipes[0];
        assert_eq!((r.name.as_str(), r.servings), ("Letut", 4));
        let foods: Vec<_> = r.ingredients.iter().map(|i| (i.food_name.as_str(), i.grams)).collect();
        assert_eq!(foods, [("Maito, rasvaton, d-vitamiinia 1 ug", 515.0), ("Kananmuna, kuorimaton", 120.0)]);
        assert!(s.expanded.contains(&r.id), "a new recipe is shown expanded");
        assert_eq!(s.rows().len(), 3);
    }

    #[test]
    fn bad_amount_keeps_prompt_open() {
        let mut h = h();
        h.chars("a").enter("Tea").enter("1");
        h.chars("sokeri").key(KeyCode::Enter).enter("2 kpl");
        assert!(h.app.message.as_ref().unwrap().error);
        assert!(h.app.message.as_ref().unwrap().text.contains("rkl"), "lists the units that work");
        let Mode::Input { prompt: Prompt::Amount { .. }, .. } = &screen(&h).mode else { panic!("prompt closed") };
        h.enter("1 tl").key(KeyCode::Esc);
        assert_eq!(screen(&h).recipes[0].ingredients[0].grams, 4.0);
    }

    #[test]
    fn collapse_and_expand() {
        let mut h = h();
        add_recipe(&mut h, "B", "2", &[("maito", "1 dl")]);
        add_recipe(&mut h, "A", "2", &[("sokeri", "1 rkl"), ("muna", "1 kpl")]);
        assert_eq!(screen(&h).rows().len(), 5);
        h.chars("-");
        assert_eq!(screen(&h).rows(), [RowRef::Recipe(0), RowRef::Recipe(1)]);
        h.chars("g ");
        assert_eq!(screen(&h).rows().len(), 4, "A expanded");
        h.chars("j "); // on A's first ingredient: collapses A, cursor back on A
        assert_eq!(screen(&h).rows().len(), 2);
        assert_eq!(screen(&h).current(), Some(RowRef::Recipe(0)));
        h.chars("+");
        assert_eq!(screen(&h).rows().len(), 5);
    }

    #[test]
    fn insert_after_cursor_and_reorder() {
        let mut h = h();
        add_recipe(&mut h, "R", "1", &[("maito", "1 dl"), ("sokeri", "1 tl")]);
        h.chars("gj"); // milk
        h.chars("i").chars("muna").key(KeyCode::Enter).enter("1 kpl").key(KeyCode::Esc);
        let names = |h: &Harness| -> Vec<String> {
            screen(h).recipes[0].ingredients.iter().map(|i| i.food_name.split(',').next().unwrap().to_string()).collect()
        };
        assert_eq!(names(&h), ["Maito", "Kananmuna", "Sokeri"]);
        h.chars("K"); // cursor follows the egg
        assert_eq!(names(&h), ["Kananmuna", "Maito", "Sokeri"]);
        assert_eq!(screen(&h).current(), Some(RowRef::Ingredient(0, 0)));
    }

    #[test]
    fn edit_servings_amount_and_food() {
        let mut h = h();
        add_recipe(&mut h, "R", "4", &[("maito", "1 dl")]);
        h.chars("gle").enter("2");
        assert_eq!(screen(&h).recipes[0].servings, 2);
        h.chars("je").enter("3 dl");
        assert_eq!(screen(&h).recipes[0].ingredients[0].grams, 309.0);
        // Change the food: the amount prompt is pre-filled with the old amount.
        h.chars("he").ctrl('u').chars("sokeri").key(KeyCode::Enter);
        let Mode::Input { line, .. } = &screen(&h).mode else { panic!() };
        assert_eq!(line.text(), "3 dl");
        h.key(KeyCode::Enter);
        let i = &screen(&h).recipes[0].ingredients[0];
        assert_eq!((i.food_name.as_str(), i.grams), ("Sokeri", 255.0));
        // Nutrition columns aren't editable.
        h.chars("llle");
        assert!(h.app.message.as_ref().unwrap().error);
    }

    #[test]
    fn delete_ingredient_then_recipe() {
        let mut h = h();
        add_recipe(&mut h, "R", "1", &[("maito", "1 dl"), ("sokeri", "1 tl")]);
        h.chars("Gdy");
        assert_eq!(screen(&h).recipes[0].ingredients.len(), 1);
        h.chars("gdn");
        assert_eq!(screen(&h).recipes.len(), 1);
        h.chars("dy");
        assert!(screen(&h).recipes.is_empty());
    }

    #[test]
    fn o_requests_the_instructions_editor() {
        let mut h = h();
        add_recipe(&mut h, "Letut", "4", &[("maito", "5 dl")]);
        h.chars("G"); // on the ingredient row: opens its recipe
        h.chars("o");
        let req = h.app.edit_request.clone().expect("edit requested");
        let id = screen(&h).recipes[0].id;
        assert_eq!((req.target, req.title.as_str(), req.text.as_str()), (EditTarget::RecipeInstructions(id), "Letut", ""));

        h.app.finish_edit(req, Ok(EditOutcome::Changed("Paista pannulla.\n".into())));
        assert_eq!(screen(&h).recipes[0].instructions, "Paista pannulla.");
        assert!(!h.app.message.as_ref().unwrap().error);

        // e on the Instructions column does the same.
        h.app.edit_request = None;
        h.chars("g$e"); // Instructions is the last column
        assert_eq!(h.app.edit_request.as_ref().unwrap().text, "Paista pannulla.");
    }

    #[test]
    fn global_keys_are_text_inside_the_food_prompt() {
        let mut h = h();
        h.chars("a").enter("R").enter("1");
        h.chars("q1?");
        assert!(!h.app.quit);
        let Mode::Food { ac, .. } = &screen(&h).mode else { panic!("left the food prompt") };
        assert_eq!(ac.line.text(), "q1?");
    }
}
