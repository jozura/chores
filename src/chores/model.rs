//! Chore data model: chores, repeats, completion records, sorting and field parsing.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use chrono::{Days, Months, NaiveDate, NaiveDateTime};

pub const MIN_PRIORITY: u8 = 1;
pub const MAX_PRIORITY: u8 = 99;
pub const DEFAULT_PRIORITY: u8 = 50;
pub const DATE_FORMAT: &str = "%Y-%m-%d";
pub const STAMP_FORMAT: &str = "%Y-%m-%d %H:%M";

// ---------------------------------------------------------------- repeat

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

/// How often a chore recurs, written as `<n><d|w|m|y>`, e.g. `3d`, `2w`, `1m`, `1y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repeat {
    pub n: u32,
    pub unit: Unit,
}

impl Repeat {
    /// Adds the repeat to `date`. Month/year steps clamp to the end of the month.
    pub fn apply(self, date: NaiveDate) -> NaiveDate {
        let next = match self.unit {
            Unit::Day => date.checked_add_days(Days::new(self.n.into())),
            Unit::Week => date.checked_add_days(Days::new(7 * u64::from(self.n))),
            Unit::Month => date.checked_add_months(Months::new(self.n)),
            Unit::Year => date.checked_add_months(Months::new(12 * self.n)),
        };
        next.unwrap_or(date)
    }

    /// Approximate length in days, used for sorting.
    pub fn approx_days(self) -> u32 {
        let mult = match self.unit {
            Unit::Day => 1,
            Unit::Week => 7,
            Unit::Month => 30,
            Unit::Year => 365,
        };
        mult * self.n
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseRepeatError;

impl fmt::Display for ParseRepeatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid repeat: use a number and d/w/m/y, e.g. 2w")
    }
}

impl std::error::Error for ParseRepeatError {}

impl FromStr for Repeat {
    type Err = ParseRepeatError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let last = s.chars().last().ok_or(ParseRepeatError)?;
        let digits = &s[..s.len() - last.len_utf8()];
        let unit = match last.to_ascii_lowercase() {
            'd' => Unit::Day,
            'w' => Unit::Week,
            'm' => Unit::Month,
            'y' => Unit::Year,
            _ => return Err(ParseRepeatError),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ParseRepeatError);
        }
        match digits.parse::<u32>() {
            Ok(n @ 1..=9999) => Ok(Repeat { n, unit }),
            _ => Err(ParseRepeatError),
        }
    }
}

impl fmt::Display for Repeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.unit {
            Unit::Day => 'd',
            Unit::Week => 'w',
            Unit::Month => 'm',
            Unit::Year => 'y',
        };
        write!(f, "{}{}", self.n, unit)
    }
}

// ---------------------------------------------------------------- chores

#[derive(Clone, Debug, PartialEq)]
pub struct Chore {
    /// Database row id (0 for a chore that hasn't been saved yet).
    pub id: i64,
    pub name: String,
    pub instructions: String,
    pub due: Option<NaiveDate>,
    pub priority: u8,
    pub repeat: Option<Repeat>,
}

impl Chore {
    /// A new, unsaved chore with the defaults used when adding one.
    pub fn draft(today: NaiveDate) -> Self {
        Chore {
            id: 0,
            name: String::new(),
            instructions: String::new(),
            due: Some(today),
            priority: DEFAULT_PRIORITY,
            repeat: None,
        }
    }
}

/// A completion record.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// Database row id of the completion.
    pub id: i64,
    /// The chore as it is now, except `due`, which is the due date it had when completed.
    pub chore: Chore,
    pub completed_at: NaiveDateTime,
}

// ---------------------------------------------------------------- fields

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Instructions,
    Due,
    Priority,
    Repeat,
    Completed,
}

impl Field {
    pub fn title(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::Instructions => "Instructions",
            Field::Due => "Due",
            Field::Priority => "Pri",
            Field::Repeat => "Repeat",
            Field::Completed => "Completed",
        }
    }

    pub fn prompt(self) -> &'static str {
        match self {
            Field::Name => "Name: ",
            Field::Instructions => "Instructions: ",
            Field::Due => "Due date YYYY-MM-DD (empty = none): ",
            Field::Priority => "Priority 1-99 (99 = highest): ",
            Field::Repeat => "Repeat, e.g. 3d 2w 1m 1y (empty = none): ",
            Field::Completed => "",
        }
    }

    /// Whether `s` sorts this field descending on first press.
    pub fn default_desc(self) -> bool {
        matches!(self, Field::Priority | Field::Completed)
    }
}

/// The field's value as shown in the table and pre-filled when editing.
pub fn field_value(c: &Chore, field: Field) -> String {
    match field {
        Field::Name => c.name.clone(),
        Field::Instructions => c.instructions.clone(),
        Field::Due => c.due.map(|d| d.format(DATE_FORMAT).to_string()).unwrap_or_default(),
        Field::Priority => c.priority.to_string(),
        Field::Repeat => c.repeat.map(|r| r.to_string()).unwrap_or_default(),
        Field::Completed => String::new(),
    }
}

/// Parses a strict ISO date `YYYY-MM-DD`.
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shape_ok {
        return None;
    }
    NaiveDate::parse_from_str(s, DATE_FORMAT).ok()
}

pub fn parse_priority(s: &str) -> Option<u8> {
    s.trim().parse::<u8>().ok().filter(|p| (MIN_PRIORITY..=MAX_PRIORITY).contains(p))
}

/// Parses user input for `field` and stores it in `c`. Returns a user-facing message on error.
pub fn set_field(c: &mut Chore, field: Field, raw: &str) -> Result<(), &'static str> {
    let s = raw.trim();
    match field {
        Field::Name if s.is_empty() => return Err("Name cannot be empty"),
        Field::Name => c.name = s.to_string(),
        Field::Instructions => c.instructions = s.to_string(),
        Field::Due if s.is_empty() => c.due = None,
        Field::Due => {
            c.due = Some(parse_date(s).ok_or("Invalid date: use YYYY-MM-DD, e.g. 2026-12-31")?)
        }
        Field::Priority => {
            c.priority = parse_priority(s).ok_or("Priority must be a whole number from 1 to 99")?
        }
        Field::Repeat if s.is_empty() => c.repeat = None,
        Field::Repeat => {
            c.repeat = Some(s.parse().map_err(|_| "Invalid repeat: use a number and d/w/m/y, e.g. 2w")?)
        }
        Field::Completed => {}
    }
    Ok(())
}

// ---------------------------------------------------------------- sorting

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub field: Field,
    pub desc: bool,
}

fn dir(o: Ordering, desc: bool) -> Ordering {
    if desc { o.reverse() } else { o }
}

/// Missing values always sort last, regardless of direction.
fn cmp_opt<T: Ord>(a: Option<T>, b: Option<T>, desc: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => dir(a.cmp(&b), desc),
    }
}

fn cmp_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

fn cmp_field(a: &Chore, b: &Chore, field: Field, desc: bool) -> Ordering {
    match field {
        Field::Name => dir(cmp_text(&a.name, &b.name), desc),
        Field::Instructions => {
            let opt = |s: &str| (!s.is_empty()).then(|| s.to_lowercase());
            cmp_opt(opt(&a.instructions), opt(&b.instructions), desc)
        }
        Field::Due => cmp_opt(a.due, b.due, desc),
        Field::Priority => dir(a.priority.cmp(&b.priority), desc),
        Field::Repeat => cmp_opt(a.repeat.map(Repeat::approx_days), b.repeat.map(Repeat::approx_days), desc),
        Field::Completed => Ordering::Equal,
    }
}

/// Primary key from `sort`, then: due (soonest first), priority (highest first), name, id.
pub fn cmp_chores(a: &Chore, b: &Chore, sort: Sort) -> Ordering {
    cmp_field(a, b, sort.field, sort.desc)
        .then_with(|| cmp_field(a, b, Field::Due, false))
        .then_with(|| cmp_field(a, b, Field::Priority, true))
        .then_with(|| cmp_field(a, b, Field::Name, false))
        .then(a.id.cmp(&b.id))
}

/// Primary key from `sort`, then most recently completed first.
pub fn cmp_done(a: &Done, b: &Done, sort: Sort) -> Ordering {
    let primary = match sort.field {
        Field::Completed => dir(a.completed_at.cmp(&b.completed_at), sort.desc),
        f => cmp_field(&a.chore, &b.chore, f, sort.desc),
    };
    primary.then(b.completed_at.cmp(&a.completed_at)).then(b.id.cmp(&a.id))
}

// ---------------------------------------------------------------- store

/// In-memory view of the chores data, loaded from the database.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub chores: Vec<Chore>,
    pub done: Vec<Done>,
}

impl Store {
    pub fn index_of(&self, id: i64) -> Option<usize> {
        self.chores.iter().position(|c| c.id == id)
    }

    pub fn sort(&mut self, chores: Sort, done: Sort) {
        self.chores.sort_by(|a, b| cmp_chores(a, b, chores));
        self.done.sort_by(|a, b| cmp_done(a, b, done));
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    fn chore(name: &str) -> Chore {
        Chore { name: name.into(), due: None, ..Chore::draft(d("2026-01-01")) }
    }

    #[test]
    fn repeat_parse_and_display() {
        assert_eq!("2w".parse(), Ok(Repeat { n: 2, unit: Unit::Week }));
        assert_eq!("1Y".parse::<Repeat>().unwrap().to_string(), "1y");
        for bad in ["", "d", "0d", "3x", "-1d", "+1d", "1.5w", "3ä"] {
            assert!(bad.parse::<Repeat>().is_err(), "{bad:?} should be invalid");
        }
    }

    #[test]
    fn repeat_apply_clamps_to_month_end() {
        let r = |s: &str| s.parse::<Repeat>().unwrap();
        assert_eq!(r("1m").apply(d("2027-01-31")), d("2027-02-28"));
        assert_eq!(r("1m").apply(d("2028-01-31")), d("2028-02-29"));
        assert_eq!(r("2w").apply(d("2027-01-31")), d("2027-02-14"));
        assert_eq!(r("1y").apply(d("2028-02-29")), d("2029-02-28"));
    }

    #[test]
    fn strict_iso_dates() {
        assert!(parse_date("2026-12-14").is_some());
        for bad in ["2026-1-01", "2026-02-30", "+026-01-01", "2026/01/01", "20260101"] {
            assert!(parse_date(bad).is_none(), "{bad:?} should be invalid");
        }
    }

    #[test]
    fn set_field_validates() {
        let mut c = chore("x");
        assert!(set_field(&mut c, Field::Name, "  ").is_err());
        assert!(set_field(&mut c, Field::Priority, "100").is_err());
        assert!(set_field(&mut c, Field::Priority, "0").is_err());
        set_field(&mut c, Field::Priority, " 99 ").unwrap();
        assert_eq!(c.priority, 99);
        set_field(&mut c, Field::Due, "2026-12-31").unwrap();
        assert_eq!(c.due, Some(d("2026-12-31")));
        set_field(&mut c, Field::Due, "").unwrap();
        assert_eq!(c.due, None);
    }

    #[test]
    fn missing_values_sort_last_in_both_directions() {
        let mut s = Store {
            chores: vec![
                chore("b"),
                Chore { due: Some(d("2026-01-05")), ..chore("a") },
                Chore { due: Some(d("2026-01-09")), ..chore("c") },
            ],
            done: Vec::new(),
        };
        let done = Sort { field: Field::Completed, desc: true };
        s.sort(Sort { field: Field::Due, desc: false }, done);
        assert_eq!(s.chores.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
        s.sort(Sort { field: Field::Due, desc: true }, done);
        assert_eq!(s.chores.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
    }
}
