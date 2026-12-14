//! Top-level application state: tabs, app-wide keys, help and the message line.
//! Each feature's screen handles its own keys (see `chores::screen`, `recipes::screen`).

use anyhow::Result;
use chrono::{NaiveDate, NaiveDateTime};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::chores::screen::{ChoresScreen, View};
use crate::db::Db;
use crate::diary::screen::DiaryScreen;
use crate::foods::db::FoodWrite;
use crate::foods::model::parse_measures_file;
use crate::foods::screen::FoodsScreen;
use crate::foods::search::FoodIndex;
use crate::recipes::screen::RecipesScreen;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

/// Text to edit in the user's editor ($EDITOR), outside the TUI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRequest {
    pub target: EditTarget,
    /// Shown in messages and used in the temporary file's name.
    pub title: String,
    pub text: String,
}

/// Where edited text is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    ChoreInstructions(i64),
    RecipeInstructions(i64),
    /// Household measures of a food, one `unit grams` per line.
    FoodMeasures(i64),
}

impl EditTarget {
    /// What is being edited, for messages.
    fn what(self) -> &'static str {
        match self {
            EditTarget::ChoreInstructions(_) | EditTarget::RecipeInstructions(_) => "instructions",
            EditTarget::FoodMeasures(_) => "measures",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOutcome {
    Changed(String),
    Unchanged,
    /// The editor exited with an error; nothing is saved.
    Failed(String),
}

/// What a screen gets to work with while handling a key.
pub struct Ctx<'a> {
    pub db: &'a mut Db,
    pub message: &'a mut Option<Message>,
    pub foods: &'a FoodIndex,
    pub now: NaiveDateTime,
    /// Set by a screen that changed foods, so the app reloads the catalog afterwards.
    pub foods_changed: bool,
    /// Set by a screen to have the main loop open text in the user's editor.
    pub edit_request: Option<EditRequest>,
}

impl Ctx<'_> {
    pub fn today(&self) -> NaiveDate {
        self.now.date()
    }

    pub fn info(&mut self, text: impl Into<String>) {
        *self.message = Some(Message { text: text.into(), error: false });
    }

    pub fn error(&mut self, text: impl Into<String>) {
        *self.message = Some(Message { text: text.into(), error: true });
    }

    pub fn clear(&mut self) {
        *self.message = None;
    }

    /// Runs a database operation. On failure shows the error and returns `None`.
    pub fn write<T>(&mut self, op: impl FnOnce(&mut Db) -> Result<T>) -> Option<T> {
        match op(self.db) {
            Ok(v) => Some(v),
            Err(e) => {
                self.error(format!("Database error: {e:#}"));
                None
            }
        }
    }
}

/// The tabs, in order. Number keys select them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Chores,
    Completed,
    Recipes,
    Ingredients,
    Diary,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Chores, Tab::Diary, Tab::Recipes, Tab::Ingredients, Tab::Completed];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Chores => "Chores",
            Tab::Completed => "Completed",
            Tab::Recipes => "Recipes",
            Tab::Ingredients => "Ingredients",
            Tab::Diary => "Diary",
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }
}

/// Which screen has the keyboard. (Chores and completed chores are one screen.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Chores,
    Recipes,
    Foods,
    Diary,
}

pub struct App {
    pub db: Db,
    /// The food catalog, shared by the recipes and ingredients screens.
    pub foods: FoodIndex,
    pub chores: ChoresScreen,
    pub recipes: RecipesScreen,
    pub foods_screen: FoodsScreen,
    pub diary: DiaryScreen,
    pub screen: Screen,
    pub help: bool,
    pub message: Option<Message>,
    pub quit: bool,
    /// Text the main loop should open in the editor (see `finish_edit`).
    pub edit_request: Option<EditRequest>,
    clock: fn() -> NaiveDateTime,
}

impl App {
    pub fn new(db: Db) -> Result<Self> {
        Self::with_clock(db, || chrono::Local::now().naive_local())
    }

    pub fn with_clock(db: Db, clock: fn() -> NaiveDateTime) -> Result<Self> {
        let foods = FoodIndex::load(&db)?;
        Ok(App {
            foods_screen: FoodsScreen::new(&foods),
            foods,
            chores: ChoresScreen::new(&db)?,
            recipes: RecipesScreen::new(&db)?,
            diary: DiaryScreen::new(&db, clock().date())?,
            db,
            screen: Screen::Chores,
            help: false,
            message: None,
            quit: false,
            edit_request: None,
            clock,
        })
    }

    pub fn now(&self) -> NaiveDateTime {
        (self.clock)()
    }

    pub fn tab(&self) -> Tab {
        match (self.screen, self.chores.view) {
            (Screen::Recipes, _) => Tab::Recipes,
            (Screen::Foods, _) => Tab::Ingredients,
            (Screen::Diary, _) => Tab::Diary,
            (Screen::Chores, View::Active) => Tab::Chores,
            (Screen::Chores, View::Done) => Tab::Completed,
        }
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.message = None;
        self.screen = match tab {
            Tab::Chores => {
                self.chores.view = View::Active;
                Screen::Chores
            }
            Tab::Completed => {
                self.chores.view = View::Done;
                Screen::Chores
            }
            Tab::Recipes => Screen::Recipes,
            Tab::Ingredients => {
                // Recipe edits change how often each food is used.
                self.reload_foods();
                Screen::Foods
            }
            Tab::Diary => {
                // Recipes and foods may have changed since the diary was loaded.
                if let Err(e) = self.diary.refresh(&self.db) {
                    self.message = Some(Message { text: format!("Database error: {e:#}"), error: true });
                }
                Screen::Diary
            }
        };
    }

    /// Reloads the food catalog and everything showing foods.
    fn reload_foods(&mut self) {
        let result = FoodIndex::load(&self.db).and_then(|foods| {
            self.foods = foods;
            self.recipes.refresh(&self.db)
        });
        if let Err(e) = result {
            self.message = Some(Message { text: format!("Database error: {e:#}"), error: true });
        }
        self.foods_screen.refresh(&self.foods);
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if self.help {
            self.help = false;
            return;
        }
        let idle = match self.screen {
            Screen::Chores => self.chores.is_idle(),
            Screen::Recipes => self.recipes.is_idle(),
            Screen::Foods => self.foods_screen.is_idle(),
            Screen::Diary => self.diary.is_idle(),
        };
        if idle && self.handle_global(key) {
            return;
        }
        let mut ctx = Ctx {
            db: &mut self.db,
            message: &mut self.message,
            foods: &self.foods,
            now: (self.clock)(),
            foods_changed: false,
            edit_request: None,
        };
        match self.screen {
            Screen::Chores => self.chores.handle_key(&mut ctx, key),
            Screen::Recipes => self.recipes.handle_key(&mut ctx, key),
            Screen::Foods => self.foods_screen.handle_key(&mut ctx, key),
            Screen::Diary => self.diary.handle_key(&mut ctx, key),
        }
        let (foods_changed, edit_request) = (ctx.foods_changed, ctx.edit_request.take());
        if foods_changed {
            self.reload_foods();
        }
        if edit_request.is_some() {
            self.edit_request = edit_request;
        }
    }

    /// Saves the result of editing `req` in the external editor.
    pub fn finish_edit(&mut self, req: EditRequest, result: Result<EditOutcome>) {
        let (text, error) = match result {
            Err(e) => (format!("Could not edit: {e:#}"), true),
            Ok(EditOutcome::Failed(why)) => (format!("{why}; \"{}\" not changed", req.title), true),
            Ok(EditOutcome::Unchanged) => (format!("No changes to \"{}\"", req.title), false),
            Ok(EditOutcome::Changed(new)) => {
                let new = new.trim_end();
                let saved = match req.target {
                    EditTarget::ChoreInstructions(id) => self
                        .db
                        .set_chore_instructions(id, new)
                        .and_then(|()| self.chores.refresh(&self.db)),
                    EditTarget::RecipeInstructions(id) => self
                        .db
                        .set_recipe_instructions(id, new)
                        .and_then(|()| self.recipes.refresh(&self.db)),
                    EditTarget::FoodMeasures(id) => self.save_measures(id, new),
                };
                let what = req.target.what();
                // Measures files have `#` comment lines; instructions are Markdown, where `#` is a heading.
                let removed = match req.target {
                    EditTarget::FoodMeasures(_) => parse_measures_file(new).is_ok_and(|m| m.is_empty()),
                    _ => new.is_empty(),
                };
                match saved {
                    Err(e) => (format!("{e:#}; \"{}\" not changed", req.title), true),
                    Ok(()) if removed => (format!("Removed the {what} of \"{}\"", req.title), false),
                    Ok(()) => (format!("Saved the {what} of \"{}\"", req.title), false),
                }
            }
        };
        self.message = Some(Message { text, error });
    }

    /// Saves an edited measures file (own foods only) and reloads the catalog.
    fn save_measures(&mut self, id: i64, text: &str) -> Result<()> {
        let Some(food) = self.foods.get(id) else { anyhow::bail!("the food no longer exists") };
        if !food.custom {
            anyhow::bail!("Fineli data is read-only; press c to make an editable copy");
        }
        let units = parse_measures_file(text).map_err(anyhow::Error::msg)?;
        let write = FoodWrite { units: Some(units), ..FoodWrite::default() };
        crate::foods::db::update_custom_food(&self.db.conn, id, &write)?;
        self.reload_foods();
        Ok(())
    }

    /// App-wide keys, available when no prompt is open. Returns whether the key was used.
    fn handle_global(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let n = Tab::ALL.len();
        let i = self.tab().index();
        match key.code {
            KeyCode::Char('c') if ctrl => self.quit = true,
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.help = true,
            KeyCode::Tab => self.set_tab(Tab::ALL[(i + 1) % n]),
            KeyCode::BackTab => self.set_tab(Tab::ALL[(i + n - 1) % n]),
            KeyCode::Char(c @ '1'..='9') => match Tab::ALL.get(c as usize - '1' as usize) {
                Some(&t) => self.set_tab(t),
                None => return false,
            },
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
pub mod testing {
    //! Drives an `App` with key presses, for screen tests.

    use super::*;
    use crate::chores::model::STAMP_FORMAT;

    fn clock() -> NaiveDateTime {
        NaiveDateTime::parse_from_str("2026-12-14 09:00", STAMP_FORMAT).unwrap()
    }

    pub struct Harness {
        pub app: App,
    }

    impl Harness {
        pub fn new() -> Self {
            Harness { app: App::with_clock(Db::open_in_memory(), clock).unwrap() }
        }

        /// With the small sample Fineli data set imported.
        pub fn with_foods() -> Self {
            let mut db = Db::open_in_memory();
            crate::fineli::import(&mut db, &crate::fineli::tests::sample()).unwrap();
            Harness { app: App::with_clock(db, clock).unwrap() }
        }

        pub fn key(&mut self, code: KeyCode) -> &mut Self {
            self.app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
            self
        }

        pub fn ctrl(&mut self, c: char) -> &mut Self {
            self.app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
            self
        }

        pub fn chars(&mut self, s: &str) -> &mut Self {
            for c in s.chars() {
                self.key(KeyCode::Char(c));
            }
            self
        }

        /// Types a value for the current prompt (replacing the default) and presses Enter.
        pub fn enter(&mut self, s: &str) -> &mut Self {
            self.ctrl('u').chars(s).key(KeyCode::Enter)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Harness;
    use super::*;

    #[test]
    fn switching_tabs() {
        let mut h = Harness::new();
        assert_eq!(h.app.tab(), Tab::Chores);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Diary);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Recipes);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Ingredients);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Completed);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Chores);
        h.key(KeyCode::BackTab);
        assert_eq!(h.app.tab(), Tab::Completed);
        h.chars("2");
        assert_eq!(h.app.tab(), Tab::Diary);
        h.chars("5");
        assert_eq!(h.app.tab(), Tab::Completed);
        h.chars("9");
        assert_eq!(h.app.tab(), Tab::Completed, "no such tab");
    }

    #[test]
    fn help_and_quit() {
        let mut h = Harness::new();
        h.chars("?");
        assert!(h.app.help);
        h.chars("q");
        assert!(!h.app.help && !h.app.quit, "any key closes help");
        h.chars("q");
        assert!(h.app.quit);
    }
}
