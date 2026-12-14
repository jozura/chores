//! Food diary: what is (planned to be) eaten on which day and meal.

use chrono::{Datelike, Days, NaiveDate, Weekday};

use crate::foods::model::{Amount, Nutrients, format_number};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Meal {
    Breakfast,
    Lunch,
    Dinner,
    Snack,
}

impl Meal {
    pub const ALL: [Meal; 4] = [Meal::Breakfast, Meal::Lunch, Meal::Dinner, Meal::Snack];

    /// As stored in the database.
    pub fn code(self) -> &'static str {
        match self {
            Meal::Breakfast => "breakfast",
            Meal::Lunch => "lunch",
            Meal::Dinner => "dinner",
            Meal::Snack => "snack",
        }
    }

    pub fn from_code(s: &str) -> Option<Meal> {
        Meal::ALL.into_iter().find(|m| m.code() == s)
    }

    pub fn title(self) -> &'static str {
        match self {
            Meal::Breakfast => "Breakfast",
            Meal::Lunch => "Lunch",
            Meal::Dinner => "Dinner",
            Meal::Snack => "Snack",
        }
    }

    /// Key that picks the meal in prompts.
    pub fn key(self) -> char {
        match self {
            Meal::Breakfast => 'b',
            Meal::Lunch => 'l',
            Meal::Dinner => 'd',
            Meal::Snack => 's',
        }
    }

    pub fn from_key(c: char) -> Option<Meal> {
        Meal::ALL.into_iter().find(|m| m.key() == c.to_ascii_lowercase())
    }
}

/// What an entry is: a recipe (eaten in servings) or a single food.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Recipe { id: i64, name: String },
    Food { id: i64, name: String },
}

impl Item {
    pub fn name(&self) -> &str {
        match self {
            Item::Recipe { name, .. } | Item::Food { name, .. } => name,
        }
    }

    pub fn is_recipe(&self) -> bool {
        matches!(self, Item::Recipe { .. })
    }
}

/// Unit of a recipe entry's amount.
pub const SERVINGS: &str = "serv";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: i64,
    pub day: NaiveDate,
    pub meal: Meal,
    pub item: Item,
    /// Servings (`serv`) of a recipe, or the amount of a food.
    pub amount: Amount,
    pub grams: f64,
    /// Nutrition of this entry (not per 100 g).
    pub nutrients: Nutrients,
}

/// An entry to add.
#[derive(Clone, Debug, PartialEq)]
pub struct NewEntry {
    pub item: Item,
    pub amount: Amount,
    pub grams: f64,
}

/// Total grams and nutrition of some entries.
pub fn totals<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> (f64, Nutrients) {
    entries.into_iter().fold((0.0, Nutrients::default()), |(g, n), e| (g + e.grams, n + e.nutrients))
}

// ---------------------------------------------------------------- weeks

/// Monday of the week `d` is in.
pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Days::new(u64::from(d.weekday().num_days_from_monday()))
}

pub fn week_days(monday: NaiveDate) -> [NaiveDate; 7] {
    std::array::from_fn(|i| monday + Days::new(i as u64))
}

/// "Week 51 · 15.12.–21.12.2026"
pub fn week_title(monday: NaiveDate) -> String {
    let sunday = monday + Days::new(6);
    format!("Week {} · {}–{}", monday.iso_week().week(), monday.format("%-d.%-m."), sunday.format("%-d.%-m.%Y"))
}

/// "Mon 15.12."
pub fn day_title(d: NaiveDate) -> String {
    let wd = match d.weekday() {
        Weekday::Mon => "Mon",
        Weekday::Tue => "Tue",
        Weekday::Wed => "Wed",
        Weekday::Thu => "Thu",
        Weekday::Fri => "Fri",
        Weekday::Sat => "Sat",
        Weekday::Sun => "Sun",
    };
    format!("{wd} {}", d.format("%-d.%-m."))
}

/// Parses which week to copy from, relative to the shown week's `monday`:
/// `-1` (one week back), `+2`, a date in that week (`2026-12-01`), or an ISO week number of the
/// shown year (`50`, `w50`). Returns that week's Monday.
pub fn parse_week_ref(s: &str, monday: NaiveDate) -> Result<NaiveDate, String> {
    let s = s.trim().to_lowercase();
    let err = || format!("\"{s}\": use -1 (last week), a date like 2026-12-01, or a week number like 50");
    if let Some(d) = crate::chores::model::parse_date(&s) {
        return Ok(week_start(d));
    }
    if s.starts_with(['-', '+']) {
        let n: i64 = s.parse().map_err(|_| err())?;
        let days = n.checked_mul(7).ok_or_else(err)?;
        return monday.checked_add_signed(chrono::Duration::days(days)).ok_or_else(err);
    }
    let n: u32 = s.trim_start_matches('w').parse().map_err(|_| err())?;
    NaiveDate::from_isoywd_opt(monday.iso_week().year(), n, Weekday::Mon).ok_or_else(err)
}

/// Parses servings of a recipe, e.g. `1`, `0,5`.
pub fn parse_servings(s: &str) -> Result<f64, String> {
    s.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|q| q.is_finite() && *q > 0.0)
        .ok_or_else(|| format!("\"{}\" is not a number of servings greater than 0", s.trim()))
}

pub fn servings(q: f64) -> Amount {
    Amount { quantity: q, unit: SERVINGS.to_string() }
}

/// "1 serv", "0.5 serv", "2 dl"
pub fn amount_text(a: &Amount) -> String {
    format!("{} {}", format_number(a.quantity), a.unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        crate::chores::model::parse_date(s).unwrap()
    }

    #[test]
    fn weeks() {
        assert_eq!(week_start(d("2026-12-17")), d("2026-12-14"));
        assert_eq!(week_start(d("2026-12-14")), d("2026-12-14"));
        assert_eq!(week_start(d("2026-12-20")), d("2026-12-14"));
        assert_eq!(week_days(d("2026-12-14"))[6], d("2026-12-20"));
        assert_eq!(week_title(d("2026-12-14")), "Week 51 · 14.12.–20.12.2026");
        assert_eq!(day_title(d("2026-12-17")), "Thu 17.12.");
    }

    #[test]
    fn week_refs() {
        let mon = d("2026-12-14");
        assert_eq!(parse_week_ref("-1", mon), Ok(d("2026-12-07")));
        assert_eq!(parse_week_ref("+2", mon), Ok(d("2026-12-28")));
        assert_eq!(parse_week_ref("2026-12-03", mon), Ok(d("2026-11-30")));
        assert_eq!(parse_week_ref("w50", mon), Ok(d("2026-12-07")));
        assert_eq!(parse_week_ref("50", mon), Ok(d("2026-12-07")));
        assert!(parse_week_ref("last", mon).is_err());
        assert!(parse_week_ref("60", mon).is_err());
    }

    #[test]
    fn meals_and_servings() {
        assert_eq!(Meal::from_code("dinner"), Some(Meal::Dinner));
        assert_eq!(Meal::from_key('S'), Some(Meal::Snack));
        assert_eq!(parse_servings("0,5"), Ok(0.5));
        assert!(parse_servings("0").is_err());
        assert_eq!(amount_text(&servings(1.5)), "1.5 serv");
    }
}
