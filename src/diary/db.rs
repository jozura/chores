//! Food diary queries.

use std::collections::HashMap;

use anyhow::{Result, bail};
use chrono::{Days, NaiveDate};
use rusqlite::{OptionalExtension, params};

use super::model::{Entry, Item, Meal, NewEntry};
use crate::chores::model::{DATE_FORMAT, parse_date};
use crate::db::{Db, bad_column};
use crate::fineli::display_name;
use crate::foods::model::{Amount, NUTRIENT_CODES, Nutrients};

fn day_sql(d: NaiveDate) -> String {
    d.format(DATE_FORMAT).to_string()
}

impl Db {
    /// Entries of `days` days from `from`, in order: day, meal, position.
    pub fn load_diary(&self, from: NaiveDate, days: u64) -> Result<Vec<Entry>> {
        let to = from + Days::new(days);
        let recipes: HashMap<i64, crate::recipes::model::Recipe> =
            self.load_recipes()?.into_iter().map(|r| (r.id, r)).collect();

        let mut stmt = self.conn.prepare(
            "SELECT e.id, e.day, e.meal, e.position, e.recipe_id, e.food_id, e.quantity, e.unit, e.grams, f.name, f.source
             FROM diary_entries e LEFT JOIN foods f ON f.id = e.food_id
             WHERE e.day >= ?1 AND e.day < ?2",
        )?;
        let rows = stmt
            .query_map(params![day_sql(from), day_sql(to)], |r| {
                let day: String = r.get(1)?;
                let meal: String = r.get(2)?;
                Ok((
                    r.get::<_, i64>(0)?,
                    parse_date(&day).ok_or_else(|| bad_column(1, format!("invalid date {day:?}")))?,
                    Meal::from_code(&meal).ok_or_else(|| bad_column(2, format!("invalid meal {meal:?}")))?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    Amount { quantity: r.get(6)?, unit: r.get(7)? },
                    r.get::<_, f64>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Nutrition per 100 g of the foods used directly.
        let food_ids: Vec<i64> = rows.iter().filter_map(|r| r.5).collect();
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

        let mut entries: Vec<(i64, Entry)> = Vec::new();
        for (id, day, meal, position, recipe_id, food_id, amount, grams, food_name, source) in rows {
            let entry = match (recipe_id, food_id) {
                (Some(rid), _) => {
                    let Some(r) = recipes.get(&rid) else { continue };
                    let per_serving = 1.0 / f64::from(r.servings);
                    Entry {
                        id,
                        day,
                        meal,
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
                        meal,
                        item: Item::Food { id: fid, name },
                        nutrients: per_100g.get(&fid).copied().unwrap_or_default().scaled(grams / 100.0),
                        grams,
                        amount,
                    }
                }
                (None, None) => continue,
            };
            entries.push((position, entry));
        }
        entries.sort_by_key(|(pos, e)| (e.day, e.meal, *pos, e.id));
        Ok(entries.into_iter().map(|(_, e)| e).collect())
    }

    /// Adds an entry last in its day's meal. Returns its id.
    pub fn insert_diary_entry(&mut self, day: NaiveDate, meal: Meal, e: &NewEntry) -> Result<i64> {
        let position: i64 = self.conn.query_row(
            "SELECT coalesce(max(position), 0) + 1 FROM diary_entries WHERE day = ?1 AND meal = ?2",
            params![day_sql(day), meal.code()],
            |r| r.get(0),
        )?;
        let (recipe_id, food_id) = match e.item {
            Item::Recipe { id, .. } => (Some(id), None),
            Item::Food { id, .. } => (None, Some(id)),
        };
        self.conn.execute(
            "INSERT INTO diary_entries (day, meal, position, recipe_id, food_id, quantity, unit, grams)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![day_sql(day), meal.code(), position, recipe_id, food_id, e.amount.quantity, e.amount.unit, e.grams],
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

    /// Moves an entry to (the end of) another day and meal.
    pub fn move_diary_entry(&mut self, id: i64, day: NaiveDate, meal: Meal) -> Result<()> {
        self.transaction(|tx| {
            let position: i64 = tx.query_row(
                "SELECT coalesce(max(position), 0) + 1 FROM diary_entries WHERE day = ?1 AND meal = ?2",
                params![day_sql(day), meal.code()],
                |r| r.get(0),
            )?;
            tx.execute(
                "UPDATE diary_entries SET day = ?2, meal = ?3, position = ?4 WHERE id = ?1",
                params![id, day_sql(day), meal.code(), position],
            )?;
            Ok(())
        })
    }

    pub fn delete_diary_entry(&mut self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM diary_entries WHERE id = ?1", [id])?;
        Ok(())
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
            bail!("that is the same week");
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
                "SELECT day, meal, position, recipe_id, food_id, quantity, unit, grams FROM diary_entries
                 WHERE day >= ?1 AND day < ?2 ORDER BY day, meal, position, id",
            )?;
            type Row = (String, String, i64, Option<i64>, Option<i64>, f64, String, f64);
            let source: Vec<Row> = stmt
                .query_map(params![day_sql(from), day_sql(from + Days::new(days))], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            // Appended copies go after the entries already in each target meal.
            let mut offsets: HashMap<(String, String), i64> = HashMap::new();
            for (day, meal, position, recipe_id, food_id, quantity, unit, grams) in &source {
                let day = parse_date(day).ok_or_else(|| anyhow::anyhow!("invalid date {day:?}"))? + shift;
                let day = day_sql(day);
                let offset = match offsets.get(&(day.clone(), meal.clone())) {
                    Some(&o) => o,
                    None => {
                        let o: i64 = tx
                            .query_row(
                                "SELECT max(position) FROM diary_entries WHERE day = ?1 AND meal = ?2",
                                params![day, meal],
                                |r| r.get::<_, Option<i64>>(0),
                            )
                            .optional()?
                            .flatten()
                            .unwrap_or(0);
                        offsets.insert((day.clone(), meal.clone()), o);
                        o
                    }
                };
                tx.execute(
                    "INSERT INTO diary_entries (day, meal, position, recipe_id, food_id, quantity, unit, grams)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![day, meal, offset + position, recipe_id, food_id, quantity, unit, grams],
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

    #[test]
    fn entries_with_nutrition_in_order() {
        let (mut db, letut, milk) = setup();
        let mon = d("2026-12-14");
        db.insert_diary_entry(mon, Meal::Dinner, &recipe(letut, 2.0)).unwrap();
        db.insert_diary_entry(mon, Meal::Breakfast, &food(milk, "2 dl", 206.0)).unwrap();
        db.insert_diary_entry(d("2026-12-21"), Meal::Lunch, &food(milk, "1 dl", 103.0)).unwrap();

        let week = db.load_diary(mon, 7).unwrap();
        assert_eq!(week.len(), 2, "next week's entry is not included");
        assert_eq!((week[0].meal, week[0].item.name()), (Meal::Breakfast, "Maito, rasvaton, d-vitamiinia 1 ug"));
        assert!((week[0].nutrients.kcal - 140.0 * 2.06 / 4.184).abs() < 1e-6);
        let dinner = &week[1];
        assert_eq!((dinner.item.name(), dinner.amount.unit.as_str()), ("Letut", SERVINGS));
        assert!((dinner.grams - 206.0).abs() < 1e-9, "2 of 4 servings of a 412 g recipe");
        assert!((dinner.nutrients.kcal - 140.0 * 2.06 / 4.184).abs() < 1e-6);
    }

    #[test]
    fn copy_week_append_and_replace() {
        let (mut db, letut, milk) = setup();
        let (this, next) = (d("2026-12-14"), d("2026-12-21"));
        db.insert_diary_entry(this, Meal::Dinner, &recipe(letut, 1.0)).unwrap();
        db.insert_diary_entry(d("2026-12-20"), Meal::Snack, &food(milk, "1 dl", 103.0)).unwrap();
        db.insert_diary_entry(next, Meal::Dinner, &food(milk, "3 dl", 309.0)).unwrap();

        assert_eq!(db.copy_diary(this, next, 7, false).unwrap(), 2);
        let copied = db.load_diary(next, 7).unwrap();
        let names: Vec<_> = copied.iter().map(|e| (e.day, e.meal, e.item.name().to_string())).collect();
        assert_eq!(names[0].2, "Maito, rasvaton, d-vitamiinia 1 ug", "existing entry stays first");
        assert_eq!(names[1], (next, Meal::Dinner, "Letut".to_string()), "copy appended after it");
        assert_eq!((names[2].0, names[2].1), (d("2026-12-27"), Meal::Snack), "Sunday stays Sunday");

        assert_eq!(db.copy_diary(this, next, 7, true).unwrap(), 2);
        assert_eq!(db.diary_count(next, 7).unwrap(), 2, "replaced");
        assert_eq!(db.diary_count(this, 7).unwrap(), 2, "source untouched");
        assert!(db.copy_diary(this, this, 7, false).is_err());
    }

    #[test]
    fn update_move_delete_and_recipe_cascade() {
        let (mut db, letut, milk) = setup();
        let mon = d("2026-12-14");
        let e = db.insert_diary_entry(mon, Meal::Lunch, &food(milk, "1 dl", 103.0)).unwrap();
        db.update_diary_amount(e, &parse_amount("2 dl").unwrap(), 206.0).unwrap();
        db.move_diary_entry(e, d("2026-12-15"), Meal::Snack).unwrap();
        let week = db.load_diary(mon, 7).unwrap();
        assert_eq!((week[0].day, week[0].meal, week[0].grams), (d("2026-12-15"), Meal::Snack, 206.0));
        db.delete_diary_entry(e).unwrap();
        assert_eq!(db.diary_count(mon, 7).unwrap(), 0);

        db.insert_diary_entry(mon, Meal::Dinner, &recipe(letut, 1.0)).unwrap();
        db.delete_recipe(letut).unwrap();
        assert_eq!(db.diary_count(mon, 7).unwrap(), 0, "deleting a recipe removes its diary entries");
    }

    #[test]
    fn foods_in_the_diary_cannot_be_deleted() {
        let (mut db, _, _) = setup();
        let id = db
            .insert_custom_food(&crate::foods::db::FoodDraft { name: "Oma".into(), ..Default::default() })
            .unwrap();
        db.insert_diary_entry(d("2026-12-14"), Meal::Snack, &food(id, "100 g", 100.0)).unwrap();
        let err = db.delete_custom_food(id).unwrap_err().to_string();
        assert!(err.contains("diary"), "{err}");
    }
}
