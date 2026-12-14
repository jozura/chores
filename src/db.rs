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
    // 3: one food catalog for Fineli foods and the user's own foods
    "
    CREATE TABLE nutrients (
        code    TEXT PRIMARY KEY,             -- Fineli EUFDNAME, e.g. ENERC, PROT
        unit    TEXT NOT NULL,                -- KJ, G, MG, UG
        name_fi TEXT NOT NULL DEFAULT '',
        name_en TEXT NOT NULL DEFAULT ''
    );
    INSERT INTO nutrients (code, unit, name_fi, name_en) SELECT code, unit, name_fi, name_en FROM fineli_nutrients;

    CREATE TABLE foods (
        id        INTEGER PRIMARY KEY,
        source    TEXT    NOT NULL CHECK (source IN ('fineli', 'custom')),
        fineli_id INTEGER UNIQUE,             -- Fineli FOODID, set exactly for Fineli foods
        name      TEXT    NOT NULL CHECK (name <> ''),  -- Fineli foods: Finnish name as published
        name_en   TEXT    NOT NULL DEFAULT '',
        type      TEXT    NOT NULL DEFAULT 'FOOD',      -- FOOD (ingredient) or DISH
        CHECK ((source = 'fineli') = (fineli_id IS NOT NULL))
    );
    INSERT INTO foods (source, fineli_id, name, name_en, type)
        SELECT 'fineli', id, name_fi, name_en, type FROM fineli_foods ORDER BY id;

    CREATE TABLE food_values (                -- per 100 g of the edible part, in the nutrient's unit
        food_id  INTEGER NOT NULL REFERENCES foods(id) ON DELETE CASCADE,
        nutrient TEXT    NOT NULL REFERENCES nutrients(code),
        value    REAL    NOT NULL,
        PRIMARY KEY (food_id, nutrient)
    ) WITHOUT ROWID;
    INSERT INTO food_values (food_id, nutrient, value)
        SELECT f.id, v.nutrient, v.value FROM fineli_values v JOIN foods f ON f.fineli_id = v.food_id;

    CREATE TABLE food_units (                 -- household measures, e.g. DL = 85 g
        food_id INTEGER NOT NULL REFERENCES foods(id) ON DELETE CASCADE,
        unit    TEXT    NOT NULL,             -- Fineli FOODUNIT code, e.g. DL, KPL_M
        grams   REAL    NOT NULL CHECK (grams > 0),
        PRIMARY KEY (food_id, unit)
    ) WITHOUT ROWID;
    INSERT INTO food_units (food_id, unit, grams)
        SELECT f.id, u.unit, u.grams FROM fineli_units u JOIN foods f ON f.fineli_id = u.food_id;

    -- Point recipe ingredients at foods instead of fineli_foods (SQLite can't alter a foreign key).
    CREATE TABLE recipe_ingredients_new (
        id        INTEGER PRIMARY KEY,
        recipe_id INTEGER NOT NULL REFERENCES recipes(id) ON DELETE CASCADE,
        position  INTEGER NOT NULL,
        food_id   INTEGER NOT NULL REFERENCES foods(id),
        quantity  REAL    NOT NULL CHECK (quantity > 0),
        unit      TEXT    NOT NULL,
        grams     REAL    NOT NULL CHECK (grams >= 0)
    );
    INSERT INTO recipe_ingredients_new (id, recipe_id, position, food_id, quantity, unit, grams)
        SELECT i.id, i.recipe_id, i.position, f.id, i.quantity, i.unit, i.grams
        FROM recipe_ingredients i JOIN foods f ON f.fineli_id = i.food_id;
    DROP TABLE recipe_ingredients;
    ALTER TABLE recipe_ingredients_new RENAME TO recipe_ingredients;
    CREATE INDEX recipe_ingredients_recipe ON recipe_ingredients(recipe_id, position);
    CREATE INDEX recipe_ingredients_food ON recipe_ingredients(food_id);

    DROP TABLE fineli_values;
    DROP TABLE fineli_units;
    DROP TABLE fineli_foods;
    DROP TABLE fineli_nutrients;
    ",
    // 4: where an own food's values came from (e.g. a package label or a web page)
    "
    ALTER TABLE foods ADD COLUMN note TEXT NOT NULL DEFAULT '';
    ",
    // 5: free-form cooking instructions for recipes (edited in $EDITOR)
    "
    ALTER TABLE recipes ADD COLUMN instructions TEXT NOT NULL DEFAULT '';
    ",
    // 6: a chore's description becomes its instructions, edited in $EDITOR like a recipe's
    "
    ALTER TABLE chores RENAME COLUMN description TO instructions;
    ",
    // 7: food diary / meal plan
    "
    CREATE TABLE diary_entries (
        id        INTEGER PRIMARY KEY,
        day       TEXT    NOT NULL,           -- YYYY-MM-DD
        meal      TEXT    NOT NULL CHECK (meal IN ('breakfast', 'lunch', 'dinner', 'snack')),
        position  INTEGER NOT NULL,           -- order within the day's meal
        recipe_id INTEGER REFERENCES recipes(id) ON DELETE CASCADE,
        food_id   INTEGER REFERENCES foods(id),
        quantity  REAL    NOT NULL CHECK (quantity > 0),  -- servings of a recipe, or the food amount
        unit      TEXT    NOT NULL,           -- 'serv' for recipes; g, dl, kpl… for foods
        grams     REAL    NOT NULL CHECK (grams >= 0),
        CHECK ((recipe_id IS NULL) <> (food_id IS NULL))
    );
    CREATE INDEX diary_entries_day ON diary_entries(day);
    CREATE INDEX diary_entries_recipe ON diary_entries(recipe_id);
    CREATE INDEX diary_entries_food ON diary_entries(food_id);
    ",
    // 8: the diary is a plain ordered list per day, without meals. Positions were per meal;
    // renumber each day in the old order (breakfast, lunch, dinner, snack) before dropping it.
    "
    CREATE TEMP TABLE diary_order AS
        SELECT id, row_number() OVER (
            PARTITION BY day
            ORDER BY CASE meal WHEN 'breakfast' THEN 1 WHEN 'lunch' THEN 2 WHEN 'dinner' THEN 3 ELSE 4 END,
                     position, id
        ) AS position
        FROM diary_entries;
    UPDATE diary_entries SET position = (SELECT o.position FROM diary_order o WHERE o.id = diary_entries.id);
    DROP TABLE diary_order;
    ALTER TABLE diary_entries DROP COLUMN meal;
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

    /// Runs `f` in a transaction that is always rolled back: checks writes without keeping them.
    pub fn dry_run<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction()?;
        f(&tx)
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
        conn.execute("INSERT INTO chores (name, description) VALUES ('Dishes', 'Kitchen first')", []).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        drop(conn);
        let (db, created) = Db::open(&path).unwrap();
        assert!(!created);
        let version: i64 = db.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        let text: String = db.conn.query_row("SELECT instructions FROM chores", [], |r| r.get(0)).unwrap();
        assert_eq!(text, "Kitchen first", "descriptions become instructions");
    }

    /// Recipes made before the food catalog (migration 3) keep their ingredients.
    #[test]
    fn migration_3_moves_fineli_foods_and_remaps_recipes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch(MIGRATIONS[1]).unwrap();
        conn.execute_batch(
            "INSERT INTO fineli_nutrients VALUES ('ENERC', 'KJ', 'energia', 'energy');
             INSERT INTO fineli_foods VALUES (606, 'MAITO', 'MILK', 'FOOD'), (1, 'SOKERI', 'SUGAR', 'FOOD');
             INSERT INTO fineli_values VALUES (606, 'ENERC', 140.0);
             INSERT INTO fineli_units VALUES (606, 'DL', 103.0);
             INSERT INTO recipes (id, name) VALUES (7, 'Letut');
             INSERT INTO recipe_ingredients VALUES (1, 7, 1, 606, 5, 'dl', 515);",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        let (db, _) = Db::init(conn, PathBuf::from(":memory:")).unwrap();

        let (name, fineli_id, value, grams): (String, i64, f64, f64) = db
            .conn
            .query_row(
                "SELECT f.name, f.fineli_id, v.value, u.grams FROM recipe_ingredients i
                 JOIN foods f ON f.id = i.food_id
                 JOIN food_values v ON v.food_id = f.id JOIN food_units u ON u.food_id = f.id",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!((name.as_str(), fineli_id, value, grams), ("MAITO", 606, 140.0, 103.0));
        let fk_errors: i64 =
            db.conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(fk_errors, 0);
    }

    /// Diary entries planned per meal (migration 7) keep their order as one list per day.
    #[test]
    fn migration_8_orders_days_by_the_old_meals() {
        let conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..7] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO foods (source, name) VALUES ('custom', 'x');
             INSERT INTO diary_entries (id, day, meal, position, food_id, quantity, unit, grams) VALUES
                 (1, '2026-12-14', 'dinner', 1, 1, 1, 'g', 1),
                 (2, '2026-12-14', 'breakfast', 2, 1, 1, 'g', 1),
                 (3, '2026-12-14', 'breakfast', 1, 1, 1, 'g', 1),
                 (4, '2026-12-15', 'snack', 1, 1, 1, 'g', 1);",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 7).unwrap();
        let (db, _) = Db::init(conn, PathBuf::from(":memory:")).unwrap();
        let mut stmt = db.conn.prepare("SELECT id, position FROM diary_entries ORDER BY day, position").unwrap();
        let order: Vec<(i64, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(order, [(3, 1), (2, 2), (1, 3), (4, 1)]);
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
