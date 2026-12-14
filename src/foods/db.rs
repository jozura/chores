//! Food catalog queries.

use std::collections::HashMap;

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::model::{NUTRIENT_CODES, Nutrients};
use super::search::Food;
use crate::db::Db;
use crate::fineli::display_name;

/// An own food as entered by the user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoodDraft {
    pub name: String,
    pub per_100g: Nutrients,
    /// Grams per household measure (Fineli codes), e.g. `[("DL", 85.0)]`.
    pub units: Vec<(String, f64)>,
}

impl Db {
    /// Every food with its main nutrients, measures and how many recipes use it.
    pub fn load_foods(&self) -> Result<Vec<Food>> {
        let mut stmt = self.conn.prepare("SELECT id, source, name, name_en, type FROM foods")?;
        let mut foods: Vec<Food> = stmt
            .query_map([], |r| {
                let custom = r.get::<_, String>(1)? == "custom";
                let (name, name_en): (String, String) = (r.get(2)?, r.get(3)?);
                let (name, name_en) = if custom { (name, name_en) } else { (display_name(&name), display_name(&name_en)) };
                let mut food = Food::new(r.get(0)?, name, name_en);
                food.custom = custom;
                food.is_dish = r.get::<_, String>(4)? == "DISH";
                Ok(food)
            })?
            .collect::<rusqlite::Result<_>>()?;
        let index: HashMap<i64, usize> = foods.iter().enumerate().map(|(i, f)| (f.id, i)).collect();

        let codes = NUTRIENT_CODES.map(|c| format!("'{c}'")).join(", ");
        let mut stmt =
            self.conn.prepare(&format!("SELECT food_id, nutrient, value FROM food_values WHERE nutrient IN ({codes})"))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(&i) = index.get(&r.get(0)?) {
                foods[i].per_100g.set_fineli(&r.get::<_, String>(1)?, r.get(2)?);
            }
        }

        let mut stmt = self.conn.prepare("SELECT food_id, unit, grams FROM food_units")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(&i) = index.get(&r.get(0)?) {
                foods[i].units.push((r.get(1)?, r.get(2)?));
            }
        }

        let mut stmt =
            self.conn.prepare("SELECT food_id, count(DISTINCT recipe_id) FROM recipe_ingredients GROUP BY food_id")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(&i) = index.get(&r.get(0)?) {
                foods[i].used = usize::try_from(r.get::<_, i64>(1)?).unwrap_or(0);
            }
        }
        Ok(foods)
    }

    /// Every nutrient value (per 100 g, Fineli units) of the given foods.
    pub fn all_food_values(&self, ids: &[i64]) -> Result<HashMap<i64, Vec<(String, f64)>>> {
        let mut out: HashMap<i64, Vec<(String, f64)>> = HashMap::new();
        let mut stmt = self.conn.prepare("SELECT nutrient, value FROM food_values WHERE food_id = ?1")?;
        for &id in ids {
            let values = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            out.insert(id, values);
        }
        Ok(out)
    }

    /// Grams per household measure of a food, e.g. `[("DL", 85.0), ("RKL", 12.0)]`.
    pub fn food_units(&self, food_id: i64) -> Result<Vec<(String, f64)>> {
        let mut stmt = self.conn.prepare("SELECT unit, grams FROM food_units WHERE food_id = ?1")?;
        Ok(stmt.query_map([food_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_custom_food(&mut self, draft: &FoodDraft) -> Result<i64> {
        self.transaction(|tx| {
            tx.execute("INSERT INTO foods (source, name) VALUES ('custom', ?1)", [&draft.name])?;
            let id = tx.last_insert_rowid();
            write_values_and_units(tx, id, draft)?;
            Ok(id)
        })
    }

    /// Updates an own food's name, main nutrients and measures. Other nutrients
    /// (e.g. vitamins of a copied Fineli food) are kept.
    pub fn update_custom_food(&mut self, id: i64, draft: &FoodDraft) -> Result<()> {
        self.transaction(|tx| {
            let n = tx.execute("UPDATE foods SET name = ?2 WHERE id = ?1 AND source = 'custom'", params![id, draft.name])?;
            if n == 0 {
                bail!("only your own foods can be edited");
            }
            write_values_and_units(tx, id, draft)
        })
    }

    /// Copies any food (with all its nutrients and measures) as a new own food.
    pub fn copy_food(&mut self, from: i64, name: &str) -> Result<i64> {
        self.transaction(|tx| {
            tx.execute(
                "INSERT INTO foods (source, name, name_en, type) SELECT 'custom', ?2, name_en, type FROM foods WHERE id = ?1",
                params![from, name],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO food_values (food_id, nutrient, value) SELECT ?2, nutrient, value FROM food_values WHERE food_id = ?1",
                params![from, id],
            )?;
            tx.execute(
                "INSERT INTO food_units (food_id, unit, grams) SELECT ?2, unit, grams FROM food_units WHERE food_id = ?1",
                params![from, id],
            )?;
            Ok(id)
        })
    }

    /// Deletes an own food that no recipe uses.
    pub fn delete_custom_food(&mut self, id: i64) -> Result<()> {
        self.transaction(|tx| {
            let used: i64 =
                tx.query_row("SELECT count(DISTINCT recipe_id) FROM recipe_ingredients WHERE food_id = ?1", [id], |r| {
                    r.get(0)
                })?;
            if used > 0 {
                bail!("it is used in {used} recipe(s); remove it from them first");
            }
            let planned: i64 = tx.query_row("SELECT count(*) FROM diary_entries WHERE food_id = ?1", [id], |r| r.get(0))?;
            if planned > 0 {
                bail!("it is in {planned} food diary entr(y/ies); remove them first");
            }
            if tx.execute("DELETE FROM foods WHERE id = ?1 AND source = 'custom'", [id])? == 0 {
                bail!("only your own foods can be deleted");
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------- full records (CLI)

/// A nutrient Fineli (and so the app) knows: values are per 100 g in `unit`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct NutrientDef {
    pub code: String,
    pub unit: String,
    pub name_en: String,
    pub name_fi: String,
}

pub fn nutrient_defs(conn: &Connection) -> Result<Vec<NutrientDef>> {
    let mut stmt = conn.prepare("SELECT code, unit, name_en, name_fi FROM nutrients ORDER BY code")?;
    let defs = stmt
        .query_map([], |r| Ok(NutrientDef { code: r.get(0)?, unit: r.get(1)?, name_en: r.get(2)?, name_fi: r.get(3)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(defs)
}

/// A food with all its nutrient values.
#[derive(Clone, Debug, PartialEq)]
pub struct FoodRecord {
    pub id: i64,
    pub custom: bool,
    pub fineli_id: Option<i64>,
    pub name: String,
    pub name_en: String,
    pub note: String,
    pub used_in_recipes: usize,
    /// (code, value per 100 g in the nutrient's unit)
    pub values: Vec<(String, f64)>,
    /// (Fineli measure code, grams)
    pub units: Vec<(String, f64)>,
}

pub fn food_record(conn: &Connection, id: i64) -> Result<Option<FoodRecord>> {
    let Some(mut rec) = conn
        .query_row(
            "SELECT source, fineli_id, name, name_en, note,
                    (SELECT count(DISTINCT recipe_id) FROM recipe_ingredients WHERE food_id = foods.id)
             FROM foods WHERE id = ?1",
            [id],
            |r| {
                let custom = r.get::<_, String>(0)? == "custom";
                let (name, name_en): (String, String) = (r.get(2)?, r.get(3)?);
                Ok(FoodRecord {
                    id,
                    custom,
                    fineli_id: r.get(1)?,
                    name: if custom { name } else { display_name(&name) },
                    name_en: if custom { name_en } else { display_name(&name_en) },
                    note: r.get(4)?,
                    used_in_recipes: usize::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
                    values: Vec::new(),
                    units: Vec::new(),
                })
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut stmt = conn.prepare("SELECT nutrient, value FROM food_values WHERE food_id = ?1 ORDER BY nutrient")?;
    rec.values = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare("SELECT unit, grams FROM food_units WHERE food_id = ?1 ORDER BY unit")?;
    rec.units = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(Some(rec))
}

/// Changes to an own food. `None` fields are left as they are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoodWrite {
    pub name: Option<String>,
    pub name_en: Option<String>,
    pub note: Option<String>,
    /// Nutrient values to set (others are kept).
    pub values: Vec<(String, f64)>,
    /// Replaces all measures when given.
    pub units: Option<Vec<(String, f64)>>,
}

/// Creates an own food (copying all values and measures of `from`, if given) and applies `w`.
pub fn create_custom_food(conn: &Connection, from: Option<i64>, w: &FoodWrite) -> Result<i64> {
    let Some(name) = &w.name else { bail!("a new food needs a name") };
    match from {
        Some(src) => {
            let n = conn.execute(
                "INSERT INTO foods (source, name, name_en, type) SELECT 'custom', ?2, name_en, type FROM foods WHERE id = ?1",
                params![src, name],
            )?;
            if n == 0 {
                bail!("no food with id {src}");
            }
        }
        None => {
            conn.execute("INSERT INTO foods (source, name) VALUES ('custom', ?1)", [name])?;
        }
    }
    let id = conn.last_insert_rowid();
    if let Some(src) = from {
        conn.execute(
            "INSERT INTO food_values (food_id, nutrient, value) SELECT ?2, nutrient, value FROM food_values WHERE food_id = ?1",
            params![src, id],
        )?;
        conn.execute(
            "INSERT INTO food_units (food_id, unit, grams) SELECT ?2, unit, grams FROM food_units WHERE food_id = ?1",
            params![src, id],
        )?;
    }
    update_custom_food(conn, id, w)?;
    Ok(id)
}

/// Applies `w` to an own food.
pub fn update_custom_food(conn: &Connection, id: i64, w: &FoodWrite) -> Result<()> {
    let custom: Option<String> = conn.query_row("SELECT source FROM foods WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    match custom.as_deref() {
        None => bail!("no food with id {id}"),
        Some("custom") => {}
        Some(_) => bail!("food {id} is Fineli data, which is read-only; add a copy with `food add --from {id}`"),
    }
    for (col, value) in [("name", &w.name), ("name_en", &w.name_en), ("note", &w.note)] {
        if let Some(v) = value {
            conn.execute(&format!("UPDATE foods SET {col} = ?2 WHERE id = ?1"), params![id, v])?;
        }
    }
    let mut stmt = conn.prepare(
        "INSERT INTO food_values (food_id, nutrient, value) VALUES (?1, ?2, ?3)
         ON CONFLICT(food_id, nutrient) DO UPDATE SET value = excluded.value",
    )?;
    for (code, value) in &w.values {
        stmt.execute(params![id, code, value])?;
    }
    if let Some(units) = &w.units {
        conn.execute("DELETE FROM food_units WHERE food_id = ?1", [id])?;
        let mut stmt = conn.prepare("INSERT INTO food_units (food_id, unit, grams) VALUES (?1, ?2, ?3)")?;
        for (unit, grams) in units {
            stmt.execute(params![id, unit, grams])?;
        }
    }
    Ok(())
}

fn write_values_and_units(tx: &Transaction, id: i64, draft: &FoodDraft) -> Result<()> {
    let mut stmt = tx.prepare(
        "INSERT INTO food_values (food_id, nutrient, value) VALUES (?1, ?2, ?3)
         ON CONFLICT(food_id, nutrient) DO UPDATE SET value = excluded.value",
    )?;
    for (code, value) in draft.per_100g.to_fineli() {
        stmt.execute(params![id, code, value])?;
    }
    tx.execute("DELETE FROM food_units WHERE food_id = ?1", [id])?;
    let mut stmt = tx.prepare("INSERT INTO food_units (food_id, unit, grams) VALUES (?1, ?2, ?3)")?;
    for (unit, grams) in &draft.units {
        stmt.execute(params![id, unit, grams])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fineli::tests::{food_id, sample};
    use crate::fineli::import;
    use crate::foods::model::parse_measures;
    use crate::foods::search::FoodIndex;

    fn db() -> Db {
        let mut db = Db::open_in_memory();
        import(&mut db, &sample()).unwrap();
        db
    }

    fn oat_drink() -> FoodDraft {
        FoodDraft {
            name: "Kaurajuoma, Oatly iKaffe".into(),
            per_100g: Nutrients { kcal: 59.0, protein: 1.1, carbs: 6.6, fat: 3.0, fibre: 0.8, salt: 0.1 },
            units: parse_measures("dl 103").unwrap(),
        }
    }

    #[test]
    fn own_food_round_trip() {
        let mut db = db();
        let id = db.insert_custom_food(&oat_drink()).unwrap();
        let idx = FoodIndex::load(&db).unwrap();
        let f = idx.get(id).unwrap();
        assert!(f.custom);
        assert_eq!(f.name, "Kaurajuoma, Oatly iKaffe", "own names are kept as typed");
        assert!((f.per_100g.kcal - 59.0).abs() < 1e-9 && (f.per_100g.salt - 0.1).abs() < 1e-9);
        assert_eq!(f.units, [("DL".to_string(), 103.0)]);
        assert_eq!(idx.search("oatly", 5)[0].id, id);
        // Own foods come first even when a Fineli name matches better.
        db.insert_custom_food(&FoodDraft { name: "Proteiinirahka".into(), ..oat_drink() }).unwrap();
        db.insert_custom_food(&FoodDraft { name: "Maito".into(), ..oat_drink() }).unwrap();
        let idx = FoodIndex::load(&db).unwrap();
        let top: Vec<_> = idx.search("maito", 3).into_iter().map(|f| (f.name.as_str(), f.custom)).collect();
        assert_eq!(top, [("Maito", true), ("Maito, rasvaton, d-vitamiinia 1 ug", false), ("Lettu, maito", false)]);

        let mut changed = oat_drink();
        changed.name = "Oatly".into();
        changed.units.clear();
        db.update_custom_food(id, &changed).unwrap();
        let idx = FoodIndex::load(&db).unwrap();
        assert_eq!(idx.get(id).unwrap().name, "Oatly");
        assert!(idx.get(id).unwrap().units.is_empty());
    }

    #[test]
    fn fineli_foods_are_read_only() {
        let mut db = db();
        let milk = food_id(&db, 606);
        assert!(db.update_custom_food(milk, &oat_drink()).is_err());
        assert!(db.delete_custom_food(milk).is_err());
    }

    #[test]
    fn copy_keeps_all_values_and_measures() {
        let mut db = db();
        let milk = food_id(&db, 606);
        let copy = db.copy_food(milk, "Maito, oma").unwrap();
        let idx = FoodIndex::load(&db).unwrap();
        let (orig, own) = (idx.get(milk).unwrap(), idx.get(copy).unwrap());
        assert!(own.custom && !orig.custom);
        assert_eq!(own.per_100g, orig.per_100g);
        assert_eq!(own.units, orig.units);
    }

    #[test]
    fn used_foods_cannot_be_deleted() {
        let mut db = db();
        let id = db.insert_custom_food(&oat_drink()).unwrap();
        let recipe = db.insert_recipe("Kahvi", 1).unwrap();
        let amount = crate::foods::model::parse_amount("1 dl").unwrap();
        let ingredient = db.insert_ingredient(recipe, None, id, &amount, 103.0).unwrap();
        assert_eq!(FoodIndex::load(&db).unwrap().get(id).unwrap().used, 1);
        let err = db.delete_custom_food(id).unwrap_err().to_string();
        assert!(err.contains("used in 1 recipe"), "{err}");
        db.delete_ingredient(ingredient).unwrap();
        db.delete_custom_food(id).unwrap();
        assert!(FoodIndex::load(&db).unwrap().get(id).is_none());
    }
}
