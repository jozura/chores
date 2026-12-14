//! Choosing what to add to the diary: a recipe or a food (autocomplete over both),
//! then servings or an amount. Shared by the diary screens.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;

use super::model::{Item, NewEntry, parse_servings, servings};
use crate::db::Db;
use crate::foods::model::{available_units, parse_amount, to_grams};
use crate::foods::search::FoodIndex;
use crate::recipes::model::Recipe;
use crate::recipes::screen::food_suggestions;
use crate::ui::render_prompt;
use crate::widgets::autocomplete::{Autocomplete, Event, Suggestion};
use crate::widgets::line_edit::LineEdit;

/// Suggestion ids: recipes are stored negated so both kinds fit one list.
fn suggestions(foods: &FoodIndex, recipes: &[Recipe], query: &str) -> Vec<Suggestion> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut out: Vec<Suggestion> = recipes
        .iter()
        .filter(|r| {
            let name = r.name.to_lowercase();
            terms.iter().all(|t| name.contains(t))
        })
        .map(|r| {
            let kcal = r.nutrients().kcal / f64::from(r.servings);
            Suggestion { id: -r.id, label: r.name.clone(), detail: format!("recipe · {kcal:.0} kcal/serving") }
        })
        .collect();
    out.extend(food_suggestions(foods, query));
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Search(Autocomplete),
    Servings { recipe_id: i64, name: String, grams_per_serving: f64, line: LineEdit },
    Amount { food_id: i64, name: String, units: Vec<(String, f64)>, line: LineEdit },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Still choosing.
    Continue,
    Cancel,
    Done(NewEntry),
    /// A bad value; the picker stays open.
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub stage: Stage,
}

impl Picker {
    pub fn new(foods: &FoodIndex, recipes: &[Recipe]) -> Self {
        Picker { stage: Stage::Search(Autocomplete::new("", |q| suggestions(foods, recipes, q))) }
    }

    /// To change an existing entry's amount: starts at the servings/amount step.
    pub fn edit_amount(db: &Db, recipes: &[Recipe], item: &Item, current: &str) -> anyhow::Result<Self> {
        let stage = match item {
            Item::Recipe { id, name } => {
                let r = recipes.iter().find(|r| r.id == *id);
                let grams_per_serving = r.map_or(0.0, |r| r.grams() / f64::from(r.servings));
                Stage::Servings { recipe_id: *id, name: name.clone(), grams_per_serving, line: LineEdit::new(current) }
            }
            Item::Food { id, name } => {
                Stage::Amount { food_id: *id, name: name.clone(), units: db.food_units(*id)?, line: LineEdit::new(current) }
            }
        };
        Ok(Picker { stage })
    }

    pub fn handle(&mut self, key: KeyEvent, db: &Db, foods: &FoodIndex, recipes: &[Recipe]) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code == KeyCode::Esc || (ctrl && key.code == KeyCode::Char('c')) {
            return Outcome::Cancel;
        }
        match &mut self.stage {
            Stage::Search(ac) => match ac.handle(key, |q| suggestions(foods, recipes, q)) {
                Event::None => Outcome::Continue,
                Event::Cancel => Outcome::Cancel,
                Event::Accept(s) if s.id < 0 => {
                    let Some(r) = recipes.iter().find(|r| r.id == -s.id) else { return Outcome::Cancel };
                    self.stage = Stage::Servings {
                        recipe_id: r.id,
                        name: r.name.clone(),
                        grams_per_serving: r.grams() / f64::from(r.servings),
                        line: LineEdit::new("1"),
                    };
                    Outcome::Continue
                }
                Event::Accept(s) => match db.food_units(s.id) {
                    Ok(units) => {
                        self.stage =
                            Stage::Amount { food_id: s.id, name: s.label, units, line: LineEdit::new("100 g") };
                        Outcome::Continue
                    }
                    Err(e) => Outcome::Error(format!("Database error: {e:#}")),
                },
            },
            Stage::Servings { recipe_id, name, grams_per_serving, line } => {
                if key.code != KeyCode::Enter {
                    line.handle(key);
                    return Outcome::Continue;
                }
                match parse_servings(line.text()) {
                    Err(msg) => Outcome::Error(msg),
                    Ok(q) => Outcome::Done(NewEntry {
                        item: Item::Recipe { id: *recipe_id, name: name.clone() },
                        amount: servings(q),
                        grams: *grams_per_serving * q,
                    }),
                }
            }
            Stage::Amount { food_id, name, units, line } => {
                if key.code != KeyCode::Enter {
                    line.handle(key);
                    return Outcome::Continue;
                }
                let parsed = parse_amount(line.text()).and_then(|a| to_grams(&a, units).map(|g| (a, g)));
                match parsed {
                    Err(msg) => Outcome::Error(msg),
                    Ok((amount, grams)) => {
                        Outcome::Done(NewEntry { item: Item::Food { id: *food_id, name: name.clone() }, amount, grams })
                    }
                }
            }
        }
    }

    /// Rows the suggestion popup wants (0 when not searching).
    pub fn popup_height(&self) -> u16 {
        match &self.stage {
            Stage::Search(ac) => ac.popup_height(),
            _ => 0,
        }
    }

    pub fn render_popup(&self, frame: &mut Frame, area: Rect) {
        if let Stage::Search(ac) = &self.stage {
            ac.render_popup(frame, area, "Recipes and foods");
        }
    }

    /// Draws the prompt line; `context` says where the entry goes (e.g. "Mon 15.12. dinner").
    pub fn render_prompt(&self, frame: &mut Frame, area: Rect, context: &str) {
        match &self.stage {
            Stage::Search(ac) => render_prompt(frame, area, &format!("Add to {context}: "), &ac.line),
            Stage::Servings { name, line, .. } => render_prompt(frame, area, &format!("Servings of {name}: "), line),
            Stage::Amount { name, units, line, .. } => render_prompt(
                frame,
                area,
                &format!("Amount of {name} ({}): ", available_units(units).join(", ")),
                line,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fineli::import;
    use crate::fineli::tests::{food_id, sample};

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn typed(p: &mut Picker, text: &str, db: &Db, foods: &FoodIndex, recipes: &[Recipe]) -> Outcome {
        let mut out = Outcome::Continue;
        for c in text.chars() {
            out = p.handle(key(KeyCode::Char(c)), db, foods, recipes);
        }
        out
    }

    #[test]
    fn picks_recipes_and_foods() {
        let mut db = Db::open_in_memory();
        import(&mut db, &sample()).unwrap();
        let milk = food_id(&db, 606);
        let id = db.insert_recipe("Maitokeitto", 4).unwrap();
        db.insert_ingredient(id, None, milk, &parse_amount("4 dl").unwrap(), 412.0).unwrap();
        let recipes = db.load_recipes().unwrap();
        let foods = FoodIndex::load(&db).unwrap();

        // "maito" finds the recipe first, then the food.
        let mut p = Picker::new(&foods, &recipes);
        typed(&mut p, "maito", &db, &foods, &recipes);
        let Stage::Search(ac) = &p.stage else { panic!() };
        assert_eq!(ac.items[0].label, "Maitokeitto");
        assert!(ac.items[0].detail.starts_with("recipe"));
        assert_eq!(ac.items[1].label, "Maito, rasvaton, d-vitamiinia 1 ug");

        p.handle(key(KeyCode::Enter), &db, &foods, &recipes);
        p.handle(key(KeyCode::Char('2')), &db, &foods, &recipes); // replaces the default "1"
        let Outcome::Done(e) = p.handle(key(KeyCode::Enter), &db, &foods, &recipes) else { panic!() };
        assert_eq!((e.item.name(), e.amount.quantity, e.grams), ("Maitokeitto", 2.0, 206.0));

        // A food, with an amount in its measures.
        let mut p = Picker::new(&foods, &recipes);
        typed(&mut p, "skimmed", &db, &foods, &recipes);
        p.handle(key(KeyCode::Enter), &db, &foods, &recipes);
        assert!(matches!(typed(&mut p, "2 kpl", &db, &foods, &recipes), Outcome::Continue));
        let Outcome::Error(msg) = p.handle(key(KeyCode::Enter), &db, &foods, &recipes) else { panic!() };
        assert!(msg.contains("dl"), "lists usable units: {msg}");
        for _ in 0..5 {
            p.handle(key(KeyCode::Backspace), &db, &foods, &recipes);
        }
        typed(&mut p, "2 dl", &db, &foods, &recipes);
        let Outcome::Done(e) = p.handle(key(KeyCode::Enter), &db, &foods, &recipes) else { panic!() };
        assert_eq!((e.item.name(), e.grams), ("Maito, rasvaton, d-vitamiinia 1 ug", 206.0));
        assert_eq!(p.handle(key(KeyCode::Esc), &db, &foods, &recipes), Outcome::Cancel);
    }
}
