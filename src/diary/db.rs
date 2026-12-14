//! Food diary queries.

use std::collections::HashMap;

use anyhow::{Result, bail};
use chrono::{Days, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};

use super::model::{Entry, Item, NewEntry};
use crate::chores::model::{DATE_FORMAT, parse_date};
use crate::db::{Db, bad_column};
use crate::fineli::display_name;
use crate::foods::model::{Amount, NUTRIENT_CODES, Nutrients};

fn day_sql(d: NaiveDate) -> String {
    d.format(DATE_FORMAT).to_string()
}

/// The position after the last entry of `day`.
fn next_position(conn: &Connection, day: &str) -> Result<i64> {
    Ok(conn.query_row("SELECT coalesce(max(position), 0) + 1 FROM diary_entries WHERE day = ?1", [day], |r| {
        r.get(0)
    })?)
}

impl Db {
    /// Entries of `days` days from `from`, in order: day, then position.
    pub fn load_diary(&self, from: NaiveDate, days: u64) -> Result<Vec<Entry>> {
        let to = from + Days::new(days);
        let recipes: HashMap<i64, crate::recipes::model::Recipe> =
            self.load_recipes()?.into_iter().map(|r| (r.id, r)).collect();

        let mut stmt = self.conn.prepare(
            "SELECT e.id, e.day, e.recipe_id, e.food_id, e.quantity, e.unit, e.grams, f.name, f.source
             FROM diary_entries e LEFT JOIN foods f ON f.id = e.food_id
             WHERE e.day >= ?1 AND e.day < ?2
             ORDER BY e.day, e.position, e.id",
        )?;
        let rows = stmt
            .query_map(params![day_sql(from), day_sql(to)], |r| {
                let day: String = r.get(1)?;
                Ok((
                    r.get::<_, i64>(0)?,
                    parse_date(&day).ok_or_else(|| bad_column(1, format!("invalid date {day:?}")))?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    Amount { quantity: r.get(4)?, unit: r.get(5)? },
                    r.get::<_, f64>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Nutrition per 100 g of the foods used directly.
        let food_ids: Vec<i64> = rows.iter().filter_map(|r| r.3).collect();
        let mut per_100g: HashMap<i64, Nutrients> = HashMap::new();
        if !food_ids.is_empty() {
            let codes = NUTRIENT_CODES.map(|c| format!("'{c}'")).join(", ");
            let ids = food_ids.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
            let mut stmt = self.conn.prepare(&format!(
                "SELECT food_id, nutrient, value FROM food_values WHERE nutrient IN ({codes}) AND food_id IN ({ids})"
            ))?;
            let mut values = stmt.query([])?;
            while let Some(r) = values.next()? {
                per_100g.entry(r.get(0)?).or_default().set_fineli(&r.get::<_, String>(1)?, r.get(2)?);
            }
        }

        let mut entries = Vec::new();
        for (id, day, recipe_id, food_id, amount, grams, food_name, source) in rows {
            entries.push(match (recipe_id, food_id) {
                (Some(rid), _) => {
                    let Some(r) = recipes.get(&rid) else { continue };
                    let per_serving = 1.0 / f64::from(r.servings);
                    Entry {
                        id,
                        day,
                        item: Item::Recipe { id: rid, name: r.name.clone() },
                        grams: r.grams() * per_serving * amount.quantity,
                        nutrients: r.nutrients().scaled(per_serving * amount.quantity),
                        amount,
                    }
                }
                (None, Some(fid)) => {
                    let raw = food_name.unwrap_or_default();
                    let name = if source.as_deref() == Some("fineli") { display_name(&raw) } else { raw };
                    Entry {
                        id,
                        day,
                        item: Item::Food { id: fid, name },
                        nutrients: per_100g.get(&fid).copied().unwrap_or_default().scaled(grams / 100.0),
                        grams,
                        amount,
                    }
                }
                (None, None) => continue,
            });
        }
        Ok(entries)
    }

    /// Adds an entry last on its day. Returns its id.
    pub fn insert_diary_entry(&mut self, day: NaiveDate, e: &NewEntry) -> Result<i64> {
        let day = day_sql(day);
        let position = next_position(&self.conn, &day)?;
        let (recipe_id, food_id) = match e.item {
            Item::Recipe { id, .. } => (Some(id), None),
            Item::Food { id, .. } => (None, Some(id)),
        };
        self.conn.execute(
            "INSERT INTO diary_entries (day, position, recipe_id, food_id, quantity, unit, grams)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![day, position, recipe_id, food_id, e.amount.quantity, e.amount.unit, e.grams],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_diary_amount(&mut self, id: i64, amount: &Amount, grams: f64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE diary_entries SET quantity = ?2, unit = ?3, grams = ?4 WHERE id = ?1",
            params![id, amount.quantity, amount.unit, grams],
        )?;
        if n == 0 {
            bail!("the entry no longer exists");
        }
        Ok(())
    }

    /// Swaps an entry with its neighbour above (`up`) or below on the same day.
    /// Returns false at the edge.
    pub fn move_diary_entry(&mut self, id: i64, up: bool) -> Result<bool> {
        self.transaction(|tx| {
            let (day, pos): (String, i64) =
                tx.query_row("SELECT day, position FROM diary_entries WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let sql = if up {
                "SELECT id, position FROM diary_entries WHERE day = ?1 AND position < ?2 ORDER BY position DESC LIMIT 1"
            } else {
                "SELECT id, position FROM diary_entries WHERE day = ?1 AND position > ?2 ORDER BY position LIMIT 1"
            };
            let Some((other, other_pos)): Option<(i64, i64)> =
                tx.query_row(sql, params![day, pos], |r| Ok((r.get(0)?, r.get(1)?))).optional()?
            else {
                return Ok(false);
            };
            tx.execute("UPDATE diary_entries SET position = ?2 WHERE id = ?1", params![id, other_pos])?;
            tx.execute("UPDATE diary_entries SET position = ?2 WHERE id = ?1", params![other, pos])?;
            Ok(true)
        })
    }

    pub fn delete_diary_entry(&mut self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM diary_entries WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Deletes every entry of a day.
    pub fn clear_diary_day(&mut self, day: NaiveDate) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM diary_entries WHERE day = ?1", [day_sql(day)])?)
    }

    /// Number of entries in `days` days from `from`.
    pub fn diary_count(&self, from: NaiveDate, days: u64) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM diary_entries WHERE day >= ?1 AND day < ?2",
            params![day_sql(from), day_sql(from + Days::new(days))],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// Copies `days` days of entries starting at `from` to the same days starting at `to`.
    /// With `replace`, the target days are emptied first; otherwise the copies are added after
    /// what's there. Returns the number of entries copied.
    pub fn copy_diary(&mut self, from: NaiveDate, to: NaiveDate, days: u64, replace: bool) -> Result<usize> {
        if from == to {
            bail!("that is the same day or week");
        }
        let shift = to.signed_duration_since(from);
        self.transaction(|tx| {
            if replace {
                tx.execute(
                    "DELETE FROM diary_entries WHERE day >= ?1 AND day < ?2",
                    params![day_sql(to), day_sql(to + Days::new(days))],
                )?;
            }
            let mut stmt = tx.prepare(
                "SELECT day, recipe_id, food_id, quantity, unit, grams FROM diary_entries
                 WHERE day >= ?1 AND day < ?2 ORDER BY day, position, id",
            )?;
            type Row = (String, Option<i64>, Option<i64>, f64, String, f64);
            let source: Vec<Row> = stmt
                .query_map(params![day_sql(from), day_sql(from + Days::new(days))], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            for (day, recipe_id, food_id, quantity, unit, grams) in &source {
                let day = parse_date(day).ok_or_else(|| anyhow::anyhow!("invalid date {day:?}"))? + shift;
                let day = day_sql(day);
                // Each copy goes last, so the order is kept and existing entries stay first.
                let position = next_position(tx, &day)?;
                tx.execute(
                    "INSERT INTO diary_entries (day, position, recipe_id, food_id, quantity, unit, grams)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![day, position, recipe_id, food_id, quantity, unit, grams],
                )?;
            }
            Ok(source.len())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diary::model::{SERVINGS, servings};
    use crate::fineli::import;
    use crate::fineli::tests::{food_id, sample};
    use crate::foods::model::parse_amount;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    fn setup() -> (Db, i64, i64) {
        let mut db = Db::open_in_memory();
        import(&mut db, &sample()).unwrap();
        let milk = food_id(&db, 606);
        let recipe = db.insert_recipe("Letut", 4).unwrap();
        db.insert_ingredient(recipe, None, milk, &parse_amount("4 dl").unwrap(), 412.0).unwrap();
        (db, recipe, milk)
    }

    fn food(id: i64, amount: &str, grams: f64) -> NewEntry {
        NewEntry { item: Item::Food { id, name: String::new() }, amount: parse_amount(amount).unwrap(), grams }
    }

    fn recipe(id: i64, q: f64) -> NewEntry {
        NewEntry { item: Item::Recipe { id, name: String::new() }, amount: servings(q), grams: 0.0 }
    }

    fn names(db: &Db, from: NaiveDate, days: u64) -> Vec<(NaiveDate, String)> {
        db.load_diary(from, days).unwrap().into_iter().map(|e| (e.day, e.item.name().to_string())).collect()
    }

    #[test]
    fn entries_with_nutrition_in_order() {
        let (mut db, letut, milk) = setup();
        let mon = d("2026-12-14");
        db.insert_diary_entry(mon, &recipe(letut, 2.0)).unwrap();
        db.insert_diary_entry(mon, &food(milk, "2 dl", 206.0)).unwrap();
        db.insert_diary_entry(d("2026-12-21"), &food(milk, "1 dl", 103.0)).unwrap();

        let week = db.load_diary(mon, 7).unwrap();
        assert_eq!(week.len(), 2, "next week's entry is not included");
        let (letut_e, milk_e) = (&week[0], &week[1]);
        assert_eq!((letut_e.item.name(), letut_e.amount.unit.as_str()), ("Letut", SERVINGS), "in the order added");
        assert!((letut_e.grams - 206.0).abs() < 1e-9, "2 of 4 servings of a 412 g recipe");
        assert!((letut_e.nutrients.kcal - 140.0 * 2.06 / 4.184).abs() < 1e-6);
        assert_eq!(milk_e.item.name(), "Maito, rasvaton, d-vitamiinia 1 ug");
        assert!((milk_e.nutrients.kcal - 140.0 * 2.06 / 4.184).abs() < 1e-6);
    }

    #[test]
    fn reorder_within_a_day() {
        let (mut db, letut, milk) = setup();
        let mon = d("2026-12-14");
        let a = db.insert_diary_entry(mon, &recipe(letut, 1.0)).unwrap();
        db.insert_diary_entry(mon, &food(milk, "1 dl", 103.0)).unwrap();
        db.insert_diary_entry(d("2026-12-15"), &food(milk, "1 dl", 103.0)).unwrap();
        assert!(db.move_diary_entry(a, false).unwrap());
        assert_eq!(names(&db, mon, 1)[1].1, "Letut");
        assert!(!db.move_diary_entry(a, false).unwrap(), "last on its day; Tuesday doesn't count");
        assert!(db.move_diary_entry(a, true).unwrap());
        assert_eq!(names(&db, mon, 1)[0].1, "Letut");
    }

    #[test]
    fn copy_week_append_and_replace() {
        let (mut db, letut, milk) = setup();
        let (this, next) = (d("2026-12-14"), d("2026-12-21"));
        db.insert_diary_entry(this, &recipe(letut, 1.0)).unwrap();
        db.insert_diary_entry(d("2026-12-20"), &food(milk, "1 dl", 103.0)).unwrap();
        db.insert_diary_entry(next, &food(milk, "3 dl", 309.0)).unwrap();

        assert_eq!(db.copy_diary(this, next, 7, false).unwrap(), 2);
        let copied = names(&db, next, 7);
        assert_eq!(copied[0].1, "Maito, rasvaton, d-vitamiinia 1 ug", "existing entry stays first");
        assert_eq!(copied[1], (next, "Letut".to_string()), "copy appended after it");
        assert_eq!(copied[2].0, d("2026-12-27"), "Sunday stays Sunday");

        assert_eq!(db.copy_diary(this, next, 7, true).unwrap(), 2);
        assert_eq!(db.diary_count(next, 7).unwrap(), 2, "replaced");
        assert_eq!(db.diary_count(this, 7).unwrap(), 2, "source untouched");
        assert!(db.copy_diary(this, this, 7, false).is_err());
    }

    #[test]
    fn update_delete_clear_and_recipe_cascade() {
        let (mut db, letut, milk) = setup();
        let mon = d("2026-12-14");
        let e = db.insert_diary_entry(mon, &food(milk, "1 dl", 103.0)).unwrap();
        db.update_diary_amount(e, &parse_amount("2 dl").unwrap(), 206.0).unwrap();
        assert_eq!(db.load_diary(mon, 1).unwrap()[0].grams, 206.0);
        db.delete_diary_entry(e).unwrap();
        assert_eq!(db.diary_count(mon, 7).unwrap(), 0);

        db.insert_diary_entry(mon, &food(milk, "1 dl", 103.0)).unwrap();
        db.insert_diary_entry(mon, &food(milk, "1 dl", 103.0)).unwrap();
        assert_eq!(db.clear_diary_day(mon).unwrap(), 2);

        db.insert_diary_entry(mon, &recipe(letut, 1.0)).unwrap();
        db.delete_recipe(letut).unwrap();
        assert_eq!(db.diary_count(mon, 7).unwrap(), 0, "deleting a recipe removes its diary entries");
    }

    #[test]
    fn foods_in_the_diary_cannot_be_deleted() {
        let (mut db, _, _) = setup();
        let id = db
            .insert_custom_food(&crate::foods::db::FoodDraft { name: "Oma".into(), ..Default::default() })
            .unwrap();
        db.insert_diary_entry(d("2026-12-14"), &food(id, "100 g", 100.0)).unwrap();
        let err = db.delete_custom_food(id).unwrap_err().to_string();
        assert!(err.contains("diary"), "{err}");
    }
}
