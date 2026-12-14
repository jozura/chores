//! Top-level application state: tabs, app-wide keys, help and the message line.
//! Each feature's screen handles its own keys (see `chores::screen`, `recipes::screen`).

use anyhow::Result;
use chrono::{NaiveDate, NaiveDateTime};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::chores::screen::{ChoresScreen, View};
use crate::db::Db;
use crate::fineli::search::FoodIndex;
use crate::recipes::screen::RecipesScreen;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

/// What a screen gets to work with while handling a key.
pub struct Ctx<'a> {
    pub db: &'a mut Db,
    pub message: &'a mut Option<Message>,
    pub foods: &'a FoodIndex,
    pub now: NaiveDateTime,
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
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Chores, Tab::Completed, Tab::Recipes];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Chores => "Chores",
            Tab::Completed => "Completed",
            Tab::Recipes => "Recipes",
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }
}

pub struct App {
    pub db: Db,
    pub foods: FoodIndex,
    pub chores: ChoresScreen,
    pub recipes: RecipesScreen,
    pub show_recipes: bool,
    pub help: bool,
    pub message: Option<Message>,
    pub quit: bool,
    clock: fn() -> NaiveDateTime,
}

impl App {
    pub fn new(db: Db) -> Result<Self> {
        Self::with_clock(db, || chrono::Local::now().naive_local())
    }

    pub fn with_clock(db: Db, clock: fn() -> NaiveDateTime) -> Result<Self> {
        Ok(App {
            foods: FoodIndex::load(&db)?,
            chores: ChoresScreen::new(&db)?,
            recipes: RecipesScreen::new(&db)?,
            db,
            show_recipes: false,
            help: false,
            message: None,
            quit: false,
            clock,
        })
    }

    pub fn now(&self) -> NaiveDateTime {
        (self.clock)()
    }

    pub fn tab(&self) -> Tab {
        match (self.show_recipes, self.chores.view) {
            (true, _) => Tab::Recipes,
            (false, View::Active) => Tab::Chores,
            (false, View::Done) => Tab::Completed,
        }
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.message = None;
        self.show_recipes = tab == Tab::Recipes;
        match tab {
            Tab::Chores => self.chores.view = View::Active,
            Tab::Completed => self.chores.view = View::Done,
            Tab::Recipes => {}
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if self.help {
            self.help = false;
            return;
        }
        let idle = if self.show_recipes { self.recipes.is_idle() } else { self.chores.is_idle() };
        if idle && self.handle_global(key) {
            return;
        }
        let mut ctx = Ctx { db: &mut self.db, message: &mut self.message, foods: &self.foods, now: (self.clock)() };
        if self.show_recipes {
            self.recipes.handle_key(&mut ctx, key);
        } else {
            self.chores.handle_key(&mut ctx, key);
        }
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
        assert_eq!(h.app.tab(), Tab::Completed);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Recipes);
        h.key(KeyCode::Tab);
        assert_eq!(h.app.tab(), Tab::Chores);
        h.key(KeyCode::BackTab);
        assert_eq!(h.app.tab(), Tab::Recipes);
        h.chars("2");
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
