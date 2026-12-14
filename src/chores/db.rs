//! Chore queries.

use anyhow::Result;
use chrono::{NaiveDate, NaiveDateTime, Timelike};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::model::{Chore, DATE_FORMAT, Done, Repeat, Store, parse_date};
use crate::db::{Db, bad_column};

const DATETIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

impl Db {
    pub fn load_chores(&self) -> Result<Store> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, instructions, due, priority, repeat FROM chores WHERE status = 'active'",
        )?;
        let chores = stmt.query_map([], chore_from_row)?.collect::<rusqlite::Result<_>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name, c.instructions, k.due_before, c.priority, c.repeat, k.id, k.completed_at
             FROM chore_completions k JOIN chores c ON c.id = k.chore_id",
        )?;
        let done = stmt
            .query_map([], |row| {
                Ok(Done { chore: chore_from_row(row)?, id: row.get(6)?, completed_at: datetime_col(row, 7)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Store { chores, done })
    }

    /// Inserts a new active chore and returns its id.
    pub fn insert_chore(&mut self, c: &Chore) -> Result<i64> {
        insert_chore(&self.conn, c, "active")
    }

    pub fn update_chore(&mut self, c: &Chore) -> Result<()> {
        self.conn.execute(
            "UPDATE chores SET name = ?2, instructions = ?3, due = ?4, priority = ?5, repeat = ?6 WHERE id = ?1",
            params![c.id, c.name, c.instructions, date_sql(c.due), c.priority, c.repeat.map(|r| r.to_string())],
        )?;
        Ok(())
    }

    pub fn set_chore_instructions(&mut self, id: i64, instructions: &str) -> Result<()> {
        if self.conn.execute("UPDATE chores SET instructions = ?2 WHERE id = ?1", params![id, instructions])? == 0 {
            anyhow::bail!("chore {id} no longer exists");
        }
        Ok(())
    }

    /// Removes a chore from the active list. It is kept (as `deleted`) if it has completion history.
    pub fn delete_chore(&mut self, id: i64) -> Result<()> {
        self.transaction(|tx| {
            tx.execute("UPDATE chores SET status = 'deleted' WHERE id = ?1", [id])?;
            delete_if_unused(tx, id)
        })
    }

    /// Logs a completion. A repeating chore stays active with its next due date counted
    /// from the completion day (returned); a one-off chore is marked done.
    pub fn complete_chore(&mut self, id: i64, now: NaiveDateTime) -> Result<Option<NaiveDate>> {
        let now = now.with_nanosecond(0).unwrap_or(now);
        self.transaction(|tx| {
            let (due, repeat) = tx.query_row(
                "SELECT due, repeat FROM chores WHERE id = ?1 AND status = 'active'",
                [id],
                |row| Ok((date_col(row, 0)?, repeat_col(row, 1)?)),
            )?;
            insert_completion(tx, id, now, due)?;
            let next = repeat.map(|r| r.apply(now.date()));
            match next {
                Some(d) => tx.execute("UPDATE chores SET due = ?2 WHERE id = ?1", params![id, date_sql(Some(d))])?,
                None => tx.execute("UPDATE chores SET status = 'done' WHERE id = ?1", [id])?,
            };
            Ok(next)
        })
    }

    /// Reverts a completion: the chore becomes active again with the due date it had
    /// before. Returns the chore id.
    pub fn uncomplete_chore(&mut self, completion_id: i64) -> Result<i64> {
        self.transaction(|tx| {
            let (chore_id, due_before): (i64, Option<String>) = tx.query_row(
                "SELECT chore_id, due_before FROM chore_completions WHERE id = ?1",
                [completion_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            tx.execute("DELETE FROM chore_completions WHERE id = ?1", [completion_id])?;
            tx.execute("UPDATE chores SET due = ?2, status = 'active' WHERE id = ?1", params![chore_id, due_before])?;
            Ok(chore_id)
        })
    }

    /// Deletes a completion record (and its chore, if that was only kept for its history).
    pub fn delete_completion(&mut self, completion_id: i64) -> Result<()> {
        self.transaction(|tx| {
            let chore_id: Option<i64> = tx
                .query_row("SELECT chore_id FROM chore_completions WHERE id = ?1", [completion_id], |r| r.get(0))
                .optional()?;
            tx.execute("DELETE FROM chore_completions WHERE id = ?1", [completion_id])?;
            if let Some(id) = chore_id {
                delete_if_unused(tx, id)?;
            }
            Ok(())
        })
    }
}

pub fn insert_chore(conn: &Connection, c: &Chore, status: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO chores (name, instructions, due, priority, repeat, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![c.name, c.instructions, date_sql(c.due), c.priority, c.repeat.map(|r| r.to_string()), status],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn insert_completion(conn: &Connection, chore_id: i64, at: NaiveDateTime, due_before: Option<NaiveDate>) -> Result<()> {
    conn.execute(
        "INSERT INTO chore_completions (chore_id, completed_at, due_before) VALUES (?1, ?2, ?3)",
        params![chore_id, at.format(DATETIME_FORMAT).to_string(), date_sql(due_before)],
    )?;
    Ok(())
}

/// Deletes a non-active chore that no completion refers to any more.
fn delete_if_unused(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM chores WHERE id = ?1 AND status <> 'active'
         AND NOT EXISTS (SELECT 1 FROM chore_completions WHERE chore_id = ?1)",
        [id],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- column conversion

fn date_sql(d: Option<NaiveDate>) -> Option<String> {
    d.map(|d| d.format(DATE_FORMAT).to_string())
}

fn date_col(row: &Row, idx: usize) -> rusqlite::Result<Option<NaiveDate>> {
    let s: Option<String> = row.get(idx)?;
    s.map(|s| parse_date(&s).ok_or_else(|| bad_column(idx, format!("invalid date {s:?}")))).transpose()
}

fn repeat_col(row: &Row, idx: usize) -> rusqlite::Result<Option<Repeat>> {
    let s: Option<String> = row.get(idx)?;
    s.map(|s| s.parse::<Repeat>().map_err(|_| bad_column(idx, format!("invalid repeat {s:?}")))).transpose()
}

fn datetime_col(row: &Row, idx: usize) -> rusqlite::Result<NaiveDateTime> {
    let s: String = row.get(idx)?;
    NaiveDateTime::parse_from_str(&s, DATETIME_FORMAT).map_err(|_| bad_column(idx, format!("invalid time {s:?}")))
}

/// Reads `id, name, instructions, due, priority, repeat` from columns 0..6.
fn chore_from_row(row: &Row) -> rusqlite::Result<Chore> {
    Ok(Chore {
        id: row.get(0)?,
        name: row.get(1)?,
        instructions: row.get(2)?,
        due: date_col(row, 3)?,
        priority: row.get(4)?,
        repeat: repeat_col(row, 5)?,
    })
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chores::model::STAMP_FORMAT;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, STAMP_FORMAT).unwrap()
    }

    fn chore(name: &str, due: Option<&str>, repeat: Option<&str>) -> Chore {
        Chore {
            name: name.into(),
            due: due.map(d),
            repeat: repeat.map(|r| r.parse().unwrap()),
            ..Chore::draft(d("2026-01-01"))
        }
    }

    fn count(db: &Db) -> i64 {
        db.conn.query_row("SELECT count(*) FROM chores", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn insert_update_load() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Dishes äö", Some("2026-12-14"), Some("1d"))).unwrap();
        let mut c = db.load_chores().unwrap().chores[0].clone();
        assert_eq!(c.id, id);
        assert_eq!(c.repeat.unwrap().to_string(), "1d");
        c.instructions = "Kitchen".into();
        c.priority = 99;
        c.due = None;
        db.update_chore(&c).unwrap();
        assert_eq!(db.load_chores().unwrap().chores, vec![c]);
    }

    #[test]
    fn constraints_reject_bad_data() {
        let mut db = Db::open_in_memory();
        assert!(db.insert_chore(&Chore { priority: 100, ..chore("x", None, None) }).is_err());
        assert!(db.insert_chore(&chore("", None, None)).is_err());
    }

    #[test]
    fn repeating_chore_is_rescheduled_from_completion_day() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Vacuum", Some("2026-12-01"), Some("1w"))).unwrap();
        assert_eq!(db.complete_chore(id, at("2026-12-14 10:30")).unwrap(), Some(d("2026-12-21")));
        let s = db.load_chores().unwrap();
        assert_eq!(s.chores[0].due, Some(d("2026-12-21")));
        assert_eq!(s.done.len(), 1);
        assert_eq!(s.done[0].chore.due, Some(d("2026-12-01")), "completed view shows the old due date");

        assert_eq!(db.uncomplete_chore(s.done[0].id).unwrap(), id);
        let s = db.load_chores().unwrap();
        assert_eq!(s.chores[0].due, Some(d("2026-12-01")));
        assert!(s.done.is_empty());
    }

    #[test]
    fn one_off_chore_moves_to_done_and_back() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Oven", None, None)).unwrap();
        assert_eq!(db.complete_chore(id, at("2026-12-14 10:30")).unwrap(), None);
        let s = db.load_chores().unwrap();
        assert!(s.chores.is_empty());
        assert_eq!(s.done[0].chore.name, "Oven");
        db.uncomplete_chore(s.done[0].id).unwrap();
        assert_eq!(db.load_chores().unwrap().chores[0].name, "Oven");
    }

    #[test]
    fn deleting_keeps_history_until_records_are_gone() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Vacuum", None, Some("1w"))).unwrap();
        db.complete_chore(id, at("2026-12-14 10:30")).unwrap();
        db.delete_chore(id).unwrap();
        let s = db.load_chores().unwrap();
        assert!(s.chores.is_empty());
        assert_eq!(s.done[0].chore.name, "Vacuum");

        db.delete_completion(s.done[0].id).unwrap();
        assert_eq!(count(&db), 0, "orphaned chore is removed");

        // A chore without history is deleted outright.
        let id = db.insert_chore(&chore("Oven", None, None)).unwrap();
        db.delete_chore(id).unwrap();
        assert_eq!(count(&db), 0);
    }
}
