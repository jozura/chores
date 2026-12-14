//! SQLite persistence.
//!
//! The schema is defined by `MIGRATIONS`, applied in order and tracked with
//! `PRAGMA user_version`. To change the schema (or add tables for new features,
//! e.g. recipes), append a migration; never edit one that has shipped.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{NaiveDate, NaiveDateTime, Timelike};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::model::{Chore, DATE_FORMAT, Done, Repeat, Store, parse_date};

const DATETIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

const MIGRATIONS: &[&str] = &[
    // 1: chores
    "
    CREATE TABLE chores (
        id          INTEGER PRIMARY KEY,
        name        TEXT    NOT NULL CHECK (name <> ''),
        description TEXT    NOT NULL DEFAULT '',
        due         TEXT,                     -- YYYY-MM-DD, NULL = no due date
        priority    INTEGER NOT NULL DEFAULT 50 CHECK (priority BETWEEN 1 AND 99),
        repeat      TEXT,                     -- e.g. '2w', NULL = one-off
        -- active: on the list; done: one-off chore that was completed;
        -- deleted: removed by the user but kept for its completion history.
        status      TEXT    NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'done', 'deleted')),
        created_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
    );
    CREATE TABLE chore_completions (
        id           INTEGER PRIMARY KEY,
        chore_id     INTEGER NOT NULL REFERENCES chores(id) ON DELETE CASCADE,
        completed_at TEXT    NOT NULL,        -- YYYY-MM-DD HH:MM:SS, local time
        due_before   TEXT                     -- the chore's due date when it was completed
    );
    CREATE INDEX chore_completions_chore_id ON chore_completions(chore_id);
    ",
];

pub struct Db {
    conn: Connection,
    path: PathBuf,
}

pub fn default_path() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".chores.db"))
}

impl Db {
    /// Opens (creating if needed) the database at `path` and brings its schema up to date.
    /// Also returns whether the database was newly created.
    pub fn open(path: &Path) -> Result<(Db, bool)> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
        }
        let conn = Connection::open(path)?;
        Db::init(conn, path.to_path_buf())
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Db {
        Db::init(Connection::open_in_memory().unwrap(), PathBuf::from(":memory:")).unwrap().0
    }

    fn init(mut conn: Connection, path: PathBuf) -> Result<(Db, bool)> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let version = usize::try_from(version).unwrap_or(usize::MAX);
        if version > MIGRATIONS.len() {
            bail!(
                "database schema version {version} is newer than this app supports ({})",
                MIGRATIONS.len()
            );
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql).with_context(|| format!("migration {} failed", i + 1))?;
            tx.pragma_update(None, "user_version", i64::try_from(i + 1)?)?;
            tx.commit()?;
        }
        Ok((Db { conn, path }, version == 0))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Store> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, due, priority, repeat FROM chores WHERE status = 'active'",
        )?;
        let chores = stmt.query_map([], chore_from_row)?.collect::<rusqlite::Result<_>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name, c.description, k.due_before, c.priority, c.repeat, k.id, k.completed_at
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
            "UPDATE chores SET name = ?2, description = ?3, due = ?4, priority = ?5, repeat = ?6 WHERE id = ?1",
            params![c.id, c.name, c.description, date_sql(c.due), c.priority, c.repeat.map(|r| r.to_string())],
        )?;
        Ok(())
    }

    /// Removes a chore from the active list. It is kept (as `deleted`) if it has completion history.
    pub fn delete_chore(&mut self, id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE chores SET status = 'deleted' WHERE id = ?1", [id])?;
        delete_if_unused(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Logs a completion. A repeating chore stays active with its next due date counted
    /// from the completion day (returned); a one-off chore is marked done.
    pub fn complete(&mut self, id: i64, now: NaiveDateTime) -> Result<Option<NaiveDate>> {
        let now = now.with_nanosecond(0).unwrap_or(now);
        let tx = self.conn.transaction()?;
        let (due, repeat) = tx.query_row(
            "SELECT due, repeat FROM chores WHERE id = ?1 AND status = 'active'",
            [id],
            |row| Ok((date_col(row, 0)?, repeat_col(row, 1)?)),
        )?;
        tx.execute(
            "INSERT INTO chore_completions (chore_id, completed_at, due_before) VALUES (?1, ?2, ?3)",
            params![id, now.format(DATETIME_FORMAT).to_string(), date_sql(due)],
        )?;
        let next = repeat.map(|r| r.apply(now.date()));
        match next {
            Some(d) => tx.execute("UPDATE chores SET due = ?2 WHERE id = ?1", params![id, date_sql(Some(d))])?,
            None => tx.execute("UPDATE chores SET status = 'done' WHERE id = ?1", [id])?,
        };
        tx.commit()?;
        Ok(next)
    }

    /// Reverts a completion: the chore becomes active again with the due date it had
    /// before. Returns the chore id.
    pub fn uncomplete(&mut self, completion_id: i64) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let (chore_id, due_before): (i64, Option<String>) = tx.query_row(
            "SELECT chore_id, due_before FROM chore_completions WHERE id = ?1",
            [completion_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        tx.execute("DELETE FROM chore_completions WHERE id = ?1", [completion_id])?;
        tx.execute(
            "UPDATE chores SET due = ?2, status = 'active' WHERE id = ?1",
            params![chore_id, due_before],
        )?;
        tx.commit()?;
        Ok(chore_id)
    }

    /// Deletes a completion record (and its chore, if that was only kept for its history).
    pub fn delete_completion(&mut self, completion_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let chore_id: Option<i64> = tx
            .query_row("SELECT chore_id FROM chore_completions WHERE id = ?1", [completion_id], |r| r.get(0))
            .optional()?;
        tx.execute("DELETE FROM chore_completions WHERE id = ?1", [completion_id])?;
        if let Some(id) = chore_id {
            delete_if_unused(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Runs `f` in a transaction (used by the JSON import).
    pub fn transaction<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction()?;
        let v = f(&tx)?;
        tx.commit()?;
        Ok(v)
    }
}

pub fn insert_chore(conn: &Connection, c: &Chore, status: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO chores (name, description, due, priority, repeat, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![c.name, c.description, date_sql(c.due), c.priority, c.repeat.map(|r| r.to_string()), status],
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

fn bad_column(idx: usize, msg: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, msg.into())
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

/// Reads `id, name, description, due, priority, repeat` from columns 0..6.
fn chore_from_row(row: &Row) -> rusqlite::Result<Chore> {
    Ok(Chore {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        due: date_col(row, 3)?,
        priority: row.get(4)?,
        repeat: repeat_col(row, 5)?,
    })
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::STAMP_FORMAT;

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

    #[test]
    fn insert_update_load() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Dishes äö", Some("2026-12-14"), Some("1d"))).unwrap();
        let mut c = db.load().unwrap().chores[0].clone();
        assert_eq!(c.id, id);
        assert_eq!(c.repeat.unwrap().to_string(), "1d");
        c.description = "Kitchen".into();
        c.priority = 99;
        c.due = None;
        db.update_chore(&c).unwrap();
        assert_eq!(db.load().unwrap().chores, vec![c]);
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
        assert_eq!(db.complete(id, at("2026-12-14 10:30")).unwrap(), Some(d("2026-12-21")));
        let s = db.load().unwrap();
        assert_eq!(s.chores[0].due, Some(d("2026-12-21")));
        assert_eq!(s.done.len(), 1);
        assert_eq!(s.done[0].chore.due, Some(d("2026-12-01")), "completed view shows the old due date");

        assert_eq!(db.uncomplete(s.done[0].id).unwrap(), id);
        let s = db.load().unwrap();
        assert_eq!(s.chores[0].due, Some(d("2026-12-01")));
        assert!(s.done.is_empty());
    }

    #[test]
    fn one_off_chore_moves_to_done_and_back() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Oven", None, None)).unwrap();
        assert_eq!(db.complete(id, at("2026-12-14 10:30")).unwrap(), None);
        let s = db.load().unwrap();
        assert!(s.chores.is_empty());
        assert_eq!(s.done[0].chore.name, "Oven");
        db.uncomplete(s.done[0].id).unwrap();
        assert_eq!(db.load().unwrap().chores[0].name, "Oven");
    }

    #[test]
    fn deleting_keeps_history_until_records_are_gone() {
        let mut db = Db::open_in_memory();
        let id = db.insert_chore(&chore("Vacuum", None, Some("1w"))).unwrap();
        db.complete(id, at("2026-12-14 10:30")).unwrap();
        db.delete_chore(id).unwrap();
        let s = db.load().unwrap();
        assert!(s.chores.is_empty());
        assert_eq!(s.done[0].chore.name, "Vacuum");

        db.delete_completion(s.done[0].id).unwrap();
        let rows: i64 = db.conn.query_row("SELECT count(*) FROM chores", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0, "orphaned chore is removed");

        // A chore without history is deleted outright.
        let id = db.insert_chore(&chore("Oven", None, None)).unwrap();
        db.delete_chore(id).unwrap();
        let rows: i64 = db.conn.query_row("SELECT count(*) FROM chores", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn file_database_persists_and_reports_creation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/chores.db");
        let (mut db, created) = Db::open(&path).unwrap();
        assert!(created);
        db.insert_chore(&chore("Dishes", None, None)).unwrap();
        drop(db);
        let (db, created) = Db::open(&path).unwrap();
        assert!(!created);
        assert_eq!(db.load().unwrap().chores.len(), 1);
    }

    #[test]
    fn refuses_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chores.db");
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        drop(conn);
        assert!(Db::open(&path).is_err());
    }
}
