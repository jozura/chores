//! SQLite connection and schema.
//!
//! The schema is defined by `MIGRATIONS`, applied in order and tracked with
//! `PRAGMA user_version`. To change the schema (or add tables for a new feature),
//! append a migration; never edit one that has shipped.
//!
//! Queries live next to their feature (`chores/db.rs`, `recipes/db.rs`, `fineli/`)
//! as further `impl Db` blocks.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Transaction};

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
    // 2: Fineli food composition data and recipes
    "
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    -- Fineli tables mirror the Fineli open data (https://fineli.fi), imported by the app.
    CREATE TABLE fineli_foods (
        id      INTEGER PRIMARY KEY,          -- Fineli FOODID
        name_fi TEXT NOT NULL,
        name_en TEXT NOT NULL DEFAULT '',
        type    TEXT NOT NULL DEFAULT ''      -- FOOD (ingredient) or DISH
    );
    CREATE TABLE fineli_nutrients (
        code    TEXT PRIMARY KEY,             -- Fineli EUFDNAME, e.g. ENERC, PROT
        unit    TEXT NOT NULL,                -- KJ, G, MG, UG
        name_fi TEXT NOT NULL DEFAULT '',
        name_en TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE fineli_values (              -- per 100 g of the edible part
        food_id  INTEGER NOT NULL REFERENCES fineli_foods(id),
        nutrient TEXT    NOT NULL REFERENCES fineli_nutrients(code),
        value    REAL    NOT NULL,
        PRIMARY KEY (food_id, nutrient)
    ) WITHOUT ROWID;
    CREATE TABLE fineli_units (               -- household measures, e.g. 1 DL = 85 g
        food_id INTEGER NOT NULL REFERENCES fineli_foods(id),
        unit    TEXT    NOT NULL,             -- Fineli FOODUNIT, e.g. DL, KPL_M
        grams   REAL    NOT NULL,
        PRIMARY KEY (food_id, unit)
    ) WITHOUT ROWID;

    CREATE TABLE recipes (
        id         INTEGER PRIMARY KEY,
        name       TEXT    NOT NULL CHECK (name <> ''),
        servings   INTEGER NOT NULL DEFAULT 4 CHECK (servings > 0),
        created_at TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
    );
    CREATE TABLE recipe_ingredients (
        id        INTEGER PRIMARY KEY,
        recipe_id INTEGER NOT NULL REFERENCES recipes(id) ON DELETE CASCADE,
        position  INTEGER NOT NULL,           -- order within the recipe
        food_id   INTEGER NOT NULL REFERENCES fineli_foods(id),
        quantity  REAL    NOT NULL CHECK (quantity > 0),
        unit      TEXT    NOT NULL,           -- as typed, e.g. 'dl', 'g', 'kpl'
        grams     REAL    NOT NULL CHECK (grams >= 0)
    );
    CREATE INDEX recipe_ingredients_recipe ON recipe_ingredients(recipe_id, position);
    ",
];

pub struct Db {
    pub(crate) conn: Connection,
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

    /// Runs `f` in a transaction: all of its writes are kept, or none.
    pub fn transaction<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction()?;
        let v = f(&tx)?;
        tx.commit()?;
        Ok(v)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }
}

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

/// Error for a column whose text can't be parsed.
pub fn bad_column(idx: usize, msg: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, msg.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_database_persists_and_reports_creation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/chores.db");
        let (db, created) = Db::open(&path).unwrap();
        assert!(created);
        set_meta(&db.conn, "k", "v").unwrap();
        drop(db);
        let (db, created) = Db::open(&path).unwrap();
        assert!(!created);
        assert_eq!(db.meta("k").unwrap().as_deref(), Some("v"));
    }

    #[test]
    fn upgrades_version_1_databases() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chores.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute("INSERT INTO chores (name) VALUES ('Dishes')", []).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        drop(conn);
        let (db, created) = Db::open(&path).unwrap();
        assert!(!created);
        let version: i64 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        let n: i64 = db.conn.query_row("SELECT count(*) FROM chores", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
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
