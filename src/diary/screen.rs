//! Diary screen, prototype "tree": the week as foldable days (with totals), each day's
//! entries as indented sub-rows — like the Recipes tab.

use std::collections::HashSet;

use anyhow::Result;
use chrono::{Days, NaiveDate};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use super::model::{Entry, Meal, amount_text, day_title, parse_week_ref, week_days, week_start, week_title};
use super::picker::{Outcome, Picker};
use crate::app::Ctx;
use crate::db::Db;
use crate::foods::model::format_number;
use crate::recipes::model::Recipe;
use crate::widgets::line_edit::LineEdit;

pub const COLUMNS: [&str; 10] = ["Name", "Meal", "Amount", "g", "kcal", "Protein", "Carbs", "Fat", "Fibre", "Salt"];
const MEAL_COL: usize = 1;
const AMOUNT_COL: usize = 2;

pub const HELP: &[&str] = &[
    "Diary (days as foldable rows, entries below them)",
    "  a                   add a recipe or food: pick the meal (b/l/d/s), then search",
    "  e                   Meal column: move to another meal;  Amount column: change servings/amount",
    "  d                   delete an entry (on a day: clear the whole day)",
    "  Space / Enter       fold or unfold a day;  + / -  all",
    "  y / p               copy (yank) a day / paste it onto the day under the cursor",
    "  [ / ]  t            previous / next week;  this week",
    "  C                   copy another week into this one (-1 = last week, a date, or a week number)",
];

/// A visible row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRef {
    /// Day index 0..7 of the shown week.
    Day(usize),
    /// Index into `entries`.
    Entry(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Normal,
    /// Which meal to add to (or move an entry to).
    ChooseMeal { day: NaiveDate, moving: Option<i64> },
    Add { day: NaiveDate, meal: Meal, picker: Picker },
    Amount { entry_id: i64, picker: Picker },
    ConfirmClearDay(NaiveDate),
    CopyFrom(LineEdit),
    CopyHow { from: NaiveDate, existing: usize },
}

pub struct DiaryScreen {
    /// Monday of the shown week.
    pub monday: NaiveDate,
    pub entries: Vec<Entry>,
    /// For adding recipes.
    pub recipes: Vec<Recipe>,
    /// Folded days.
    pub folded: HashSet<NaiveDate>,
    pub table: TableState,
    pub mode: Mode,
    /// A day copied with `y`.
    pub yanked: Option<NaiveDate>,
}

impl DiaryScreen {
    pub fn new(db: &Db, today: NaiveDate) -> Result<Self> {
        let monday = week_start(today);
        let mut s = DiaryScreen {
            monday,
            entries: db.load_diary(monday, 7)?,
            recipes: db.load_recipes()?,
            folded: HashSet::new(),
            table: TableState::default().with_selected(0).with_selected_column(0),
            mode: Mode::Normal,
            yanked: None,
        };
        s.select_day(today);
        Ok(s)
    }

    pub fn is_idle(&self) -> bool {
        self.mode == Mode::Normal
    }

    pub fn days(&self) -> [NaiveDate; 7] {
        week_days(self.monday)
    }

    pub fn rows(&self) -> Vec<RowRef> {
        let mut rows = Vec::new();
        for (i, day) in self.days().into_iter().enumerate() {
            rows.push(RowRef::Day(i));
            if !self.folded.contains(&day) {
                rows.extend(self.entries.iter().enumerate().filter(|(_, e)| e.day == day).map(|(j, _)| RowRef::Entry(j)));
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

    /// The day of the row under the cursor.
    pub fn current_day(&self) -> NaiveDate {
        match self.current() {
            Some(RowRef::Day(i)) => self.days()[i],
            Some(RowRef::Entry(j)) => self.entries[j].day,
            None => self.monday,
        }
    }

    fn select_day(&mut self, day: NaiveDate) {
        if let Some(i) = self.rows().iter().position(|r| matches!(r, RowRef::Day(d) if self.days()[*d] == day)) {
            self.table.select(Some(i));
        }
    }

    fn select_entry(&mut self, id: i64) {
        if let Some(i) = self.rows().iter().position(|r| matches!(r, RowRef::Entry(j) if self.entries[*j].id == id)) {
            self.table.select(Some(i));
        }
    }

    pub fn refresh(&mut self, db: &Db) -> Result<()> {
        self.entries = db.load_diary(self.monday, 7)?;
        self.recipes = db.load_recipes()?;
        self.clamp();
        Ok(())
    }

    fn clamp(&mut self) {
        let n = self.rows().len();
        self.table.select(Some(self.row().min(n.saturating_sub(1))));
    }

    fn reload(&mut self, ctx: &mut Ctx) {
        match ctx.db.load_diary(self.monday, 7) {
            Ok(entries) => self.entries = entries,
            Err(e) => ctx.error(format!("Database error: {e:#}")),
        }
        self.clamp();
    }

    fn show_week(&mut self, ctx: &mut Ctx, monday: NaiveDate, day: NaiveDate) {
        self.monday = monday;
        self.reload(ctx);
        self.select_day(day);
    }

    // ------------------------------------------------------------ keys

    pub fn handle_key(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Normal => self.handle_normal(ctx, key),
            Mode::ChooseMeal { day, moving } => {
                let meal = match key.code {
                    KeyCode::Char(c) => Meal::from_key(c),
                    _ => None,
                };
                match (meal, moving) {
                    (None, _) => ctx.info("Cancelled"),
                    (Some(meal), None) => {
                        let picker = Picker::new(ctx.foods, &self.recipes);
                        self.mode = Mode::Add { day, meal, picker };
                    }
                    (Some(meal), Some(id)) => {
                        if ctx.write(|db| db.move_diary_entry(id, day, meal)).is_some() {
                            ctx.info(format!("Moved to {}", meal.title().to_lowercase()));
                            self.reload(ctx);
                            self.select_entry(id);
                        }
                    }
                }
            }
            Mode::Add { day, meal, mut picker } => match picker.handle(key, ctx.db, ctx.foods, &self.recipes) {
                Outcome::Continue => self.mode = Mode::Add { day, meal, picker },
                Outcome::Error(msg) => {
                    ctx.error(msg);
                    self.mode = Mode::Add { day, meal, picker };
                }
                Outcome::Cancel => ctx.clear(),
                Outcome::Done(entry) => {
                    if let Some(id) = ctx.write(|db| db.insert_diary_entry(day, meal, &entry)) {
                        ctx.info(format!("Added {} to {} {}", entry.item.name(), day_title(day), meal.title().to_lowercase()));
                        self.folded.remove(&day);
                        self.reload(ctx);
                        self.select_entry(id);
                    }
                }
            },
            Mode::Amount { entry_id, mut picker } => match picker.handle(key, ctx.db, ctx.foods, &self.recipes) {
                Outcome::Continue => self.mode = Mode::Amount { entry_id, picker },
                Outcome::Error(msg) => {
                    ctx.error(msg);
                    self.mode = Mode::Amount { entry_id, picker };
                }
                Outcome::Cancel => ctx.clear(),
                Outcome::Done(entry) => {
                    if ctx.write(|db| db.update_diary_amount(entry_id, &entry.amount, entry.grams)).is_some() {
                        ctx.info(format!("Changed {} to {}", entry.item.name(), amount_text(&entry.amount)));
                        self.reload(ctx);
                    }
                }
            },
            Mode::ConfirmClearDay(day) => {
                if key.code == KeyCode::Char('y') {
                    let ids: Vec<i64> = self.entries.iter().filter(|e| e.day == day).map(|e| e.id).collect();
                    let ok = ctx.write(|db| {
                        db.transaction(|tx| {
                            for id in &ids {
                                tx.execute("DELETE FROM diary_entries WHERE id = ?1", [id])?;
                            }
                            Ok(())
                        })
                    });
                    if ok.is_some() {
                        ctx.info(format!("Cleared {}", day_title(day)));
                        self.reload(ctx);
                    }
                } else {
                    ctx.info("Cancelled");
                }
            }
            Mode::CopyFrom(mut line) => match key.code {
                KeyCode::Esc => ctx.info("Copy cancelled"),
                KeyCode::Enter => self.start_copy(ctx, line),
                _ => {
                    line.handle(key);
                    self.mode = Mode::CopyFrom(line);
                }
            },
            Mode::CopyHow { from, .. } => match key.code {
                KeyCode::Char('r') => self.copy_week(ctx, from, true),
                KeyCode::Char('a') => self.copy_week(ctx, from, false),
                _ => ctx.info("Copy cancelled"),
            },
        }
    }

    fn handle_normal(&mut self, ctx: &mut Ctx, key: KeyEvent) {
        ctx.clear();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        let n = self.rows().len();
        let last_col = COLUMNS.len() - 1;
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.table.select(Some((self.row() + 1).min(n.saturating_sub(1)))),
            KeyCode::Char('k') | KeyCode::Up => self.table.select(Some(self.row().saturating_sub(1))),
            KeyCode::Char('h') | KeyCode::Left => self.table.select_column(Some(self.col().saturating_sub(1))),
            KeyCode::Char('l') | KeyCode::Right => self.table.select_column(Some((self.col() + 1).min(last_col))),
            KeyCode::Char('0') => self.table.select_column(Some(0)),
            KeyCode::Char('$') => self.table.select_column(Some(last_col)),
            KeyCode::Char('g') | KeyCode::Home => self.table.select(Some(0)),
            KeyCode::Char('G') | KeyCode::End => self.table.select(Some(n.saturating_sub(1))),
            KeyCode::Char(' ') | KeyCode::Enter => {
                let day = self.current_day();
                if !self.folded.remove(&day) {
                    self.folded.insert(day);
                }
                self.select_day(day);
            }
            KeyCode::Char('+' | '=') => self.folded.clear(),
            KeyCode::Char('-') => {
                let day = self.current_day();
                self.folded = self.days().into_iter().collect();
                self.select_day(day);
            }
            KeyCode::Char('[') => self.show_week(ctx, self.monday - Days::new(7), self.current_day() - Days::new(7)),
            KeyCode::Char(']') => self.show_week(ctx, self.monday + Days::new(7), self.current_day() + Days::new(7)),
            KeyCode::Char('t') => {
                let today = ctx.today();
                self.show_week(ctx, week_start(today), today);
            }
            KeyCode::Char('a') => self.mode = Mode::ChooseMeal { day: self.current_day(), moving: None },
            KeyCode::Char('e') => self.start_edit(ctx),
            KeyCode::Char('d') => match self.current() {
                Some(RowRef::Entry(j)) => {
                    let e = self.entries[j].clone();
                    if ctx.write(|db| db.delete_diary_entry(e.id)).is_some() {
                        ctx.info(format!("Removed {} from {}", e.item.name(), day_title(e.day)));
                        self.reload(ctx);
                    }
                }
                Some(RowRef::Day(i)) => {
                    let day = self.days()[i];
                    if self.entries.iter().any(|e| e.day == day) {
                        self.mode = Mode::ConfirmClearDay(day);
                    }
                }
                None => {}
            },
            KeyCode::Char('y') => {
                let day = self.current_day();
                self.yanked = Some(day);
                ctx.info(format!("Copied {}; move to another day and press p to paste it there", day_title(day)));
            }
            KeyCode::Char('p') => self.paste_day(ctx),
            KeyCode::Char('C') => self.mode = Mode::CopyFrom(LineEdit::new("-1")),
            _ => {}
        }
    }

    fn start_edit(&mut self, ctx: &mut Ctx) {
        let Some(RowRef::Entry(j)) = self.current() else {
            return ctx.error("Move to an entry to edit it (a adds one)");
        };
        let e = self.entries[j].clone();
        match self.col() {
            MEAL_COL => self.mode = Mode::ChooseMeal { day: e.day, moving: Some(e.id) },
            AMOUNT_COL => {
                let current =
                    if e.item.is_recipe() { format_number(e.amount.quantity) } else { amount_text(&e.amount) };
                match Picker::edit_amount(ctx.db, &self.recipes, &e.item, &current) {
                    Ok(picker) => self.mode = Mode::Amount { entry_id: e.id, picker },
                    Err(err) => ctx.error(format!("Database error: {err:#}")),
                }
            }
            _ => ctx.error("Edit the Meal or Amount column; to change the dish, delete it and add another"),
        }
    }

    fn paste_day(&mut self, ctx: &mut Ctx) {
        let Some(from) = self.yanked else { return ctx.error("Nothing copied: press y on a day first") };
        let to = self.current_day();
        if from == to {
            return ctx.error("Move to another day to paste");
        }
        if let Some(n) = ctx.write(|db| db.copy_diary(from, to, 1, false)) {
            ctx.info(format!("Pasted {n} entries from {} to {}", day_title(from), day_title(to)));
            self.folded.remove(&to);
            self.reload(ctx);
        }
    }

    fn start_copy(&mut self, ctx: &mut Ctx, line: LineEdit) {
        let from = match parse_week_ref(line.text(), self.monday) {
            Ok(from) if from != self.monday => from,
            Ok(_) => {
                ctx.error("That is the week shown; give another week");
                self.mode = Mode::CopyFrom(line);
                return;
            }
            Err(msg) => {
                ctx.error(msg);
                self.mode = Mode::CopyFrom(line);
                return;
            }
        };
        match ctx.db.diary_count(self.monday, 7) {
            Ok(0) => self.copy_week(ctx, from, false),
            Ok(existing) => self.mode = Mode::CopyHow { from, existing },
            Err(e) => ctx.error(format!("Database error: {e:#}")),
        }
    }

    fn copy_week(&mut self, ctx: &mut Ctx, from: NaiveDate, replace: bool) {
        let to = self.monday;
        if let Some(n) = ctx.write(|db| db.copy_diary(from, to, 7, replace)) {
            let verb = if replace { "Replaced this week with" } else { "Copied" };
            ctx.info(format!("{verb} {n} entries from {}", week_title(from)));
            self.reload(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::Harness;
    use crate::chores::model::parse_date;

    fn h() -> Harness {
        let mut h = Harness::with_foods();
        h.chars("3a").enter("Letut").enter("4").chars("maito").key(KeyCode::Enter).enter("4 dl").key(KeyCode::Esc);
        h.chars("5");
        h
    }

    fn diary(h: &Harness) -> &DiaryScreen {
        &h.app.diary
    }

    #[test]
    fn add_choose_meal_then_item() {
        let mut h = h();
        assert_eq!(diary(&h).current_day(), parse_date("2026-12-14").unwrap());
        h.chars("ad").chars("letut").key(KeyCode::Enter).enter("2");
        h.chars("ab").chars("skimmed").key(KeyCode::Enter).enter("2 dl");
        let e = &diary(&h).entries;
        assert_eq!((e[0].meal, e[1].meal), (Meal::Breakfast, Meal::Dinner), "ordered by meal");
        assert_eq!(diary(&h).rows().len(), 7 + 2);
        assert_eq!(diary(&h).current(), Some(RowRef::Entry(0)), "cursor on the new entry");
        h.chars("ax");
        assert_eq!(diary(&h).mode, Mode::Normal, "not a meal key: cancelled");
    }

    #[test]
    fn move_meal_change_amount_delete() {
        let mut h = h();
        h.chars("ab").chars("skimmed").key(KeyCode::Enter).enter("1 dl");
        h.chars("le").chars("s"); // Meal column → snack
        assert_eq!(diary(&h).entries[0].meal, Meal::Snack);
        h.chars("le").enter("3 dl"); // Amount column
        assert_eq!(diary(&h).entries[0].grams, 309.0);
        h.chars("d");
        assert!(diary(&h).entries.is_empty());
    }

    #[test]
    fn fold_yank_paste_and_clear_day() {
        let mut h = h();
        h.chars("ab").chars("skimmed").key(KeyCode::Enter).enter("1 dl");
        h.chars("ad").chars("letut").key(KeyCode::Enter).enter("1");
        h.chars(" ");
        assert_eq!(diary(&h).rows().len(), 7, "Monday folded");
        h.chars("yjp"); // copy Monday to Tuesday
        let tue = parse_date("2026-12-15").unwrap();
        assert_eq!(diary(&h).entries.iter().filter(|e| e.day == tue).count(), 2);
        h.chars("dn");
        assert_eq!(diary(&h).entries.len(), 4);
        h.chars("dy");
        assert_eq!(diary(&h).entries.len(), 2, "Tuesday cleared, Monday kept");
    }

    #[test]
    fn copy_week() {
        let mut h = h();
        h.chars("ab").chars("skimmed").key(KeyCode::Enter).enter("1 dl");
        h.chars("]C").key(KeyCode::Enter);
        assert_eq!(diary(&h).entries.len(), 1);
        assert_eq!(diary(&h).entries[0].day, parse_date("2026-12-21").unwrap());
        h.chars("C").key(KeyCode::Enter).chars("r");
        assert_eq!(diary(&h).entries.len(), 1);
    }
}
