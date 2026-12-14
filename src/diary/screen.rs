//! Diary screen. The base branch has a read-only placeholder; the prototypes
//! (branches `diary/grid`, `diary/tree`, `diary/day`) replace this file and `ui.rs`.

use anyhow::Result;
use chrono::NaiveDate;
use ratatui::crossterm::event::KeyEvent;

use super::model::{Entry, week_start};
use crate::app::Ctx;
use crate::db::Db;
use crate::recipes::model::Recipe;

pub const HELP: &[&str] = &["Diary", "  (placeholder: the diary prototypes are on the diary/* branches)"];

pub struct DiaryScreen {
    /// Monday of the shown week.
    pub monday: NaiveDate,
    pub entries: Vec<Entry>,
    /// For adding recipes.
    pub recipes: Vec<Recipe>,
}

impl DiaryScreen {
    pub fn new(db: &Db, today: NaiveDate) -> Result<Self> {
        let monday = week_start(today);
        Ok(DiaryScreen { monday, entries: db.load_diary(monday, 7)?, recipes: db.load_recipes()? })
    }

    pub fn is_idle(&self) -> bool {
        true
    }

    /// Reloads after changes elsewhere (recipes, foods).
    pub fn refresh(&mut self, db: &Db) -> Result<()> {
        self.entries = db.load_diary(self.monday, 7)?;
        self.recipes = db.load_recipes()?;
        Ok(())
    }

    pub fn handle_key(&mut self, _ctx: &mut Ctx, _key: KeyEvent) {}
}
