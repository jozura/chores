//! Recipe queries.

use std::collections::HashMap;

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, params};

use super::model::{Ingredient, Recipe};
use crate::foods::model::{Amount, NUTRIENT_CODES, Nutrients};
use crate::db::Db;
use crate::fineli::display_name;

impl Db {
    /// All recipes with their ingredients (in order) and nutrition, sorted by name.
    pub fn load_recipes(&self) -> Result<Vec<Recipe>> {
        let mut stmt = self.conn.prepare("SELECT id, name, servings, instructions FROM recipes")?;
        let mut recipes: Vec<Recipe> = stmt
            .query_map([], |r| {
                Ok(Recipe {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    servings: r.get(2)?,
                    instructions: r.get(3)?,
                    ingredients: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        recipes.sort_by_cached_key(|r| (r.name.to_lowercase(), r.id));

        let codes = NUTRIENT_CODES.map(|c| format!("'{c}'")).join(", ");
        let mut per_100g: HashMap<i64, Nutrients> = HashMap::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT food_id, nutrient, value FROM food_values
             WHERE nutrient IN ({codes}) AND food_id IN (SELECT food_id FROM recipe_ingredients)"
        ))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let code: String = r.get(1)?;
            per_100g.entry(r.get(0)?).or_default().set_fineli(&code, r.get(2)?);
        }

        let index: HashMap<i64, usize> = recipes.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let mut stmt = self.conn.prepare(
            "SELECT i.recipe_id, i.id, i.food_id, f.name, i.quantity, i.unit, i.grams, f.source
             FROM recipe_ingredients i JOIN foods f ON f.id = i.food_id
             ORDER BY i.recipe_id, i.position, i.id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let food_id: i64 = r.get(2)?;
            let ingredient = Ingredient {
                id: r.get(1)?,
                food_id,
                food_name: match r.get::<_, String>(7)?.as_str() {
                    "fineli" => display_name(&r.get::<_, String>(3)?),
                    _ => r.get(3)?,
                },
                amount: Amount { quantity: r.get(4)?, unit: r.get(5)? },
                grams: r.get(6)?,
                per_100g: per_100g.get(&food_id).copied().unwrap_or_default(),
            };
            if let Some(&i) = index.get(&r.get(0)?) {
                recipes[i].ingredients.push(ingredient);
            }
        }
        Ok(recipes)
    }

    pub fn insert_recipe(&mut self, name: &str, servings: u32) -> Result<i64> {
        self.conn.execute("INSERT INTO recipes (name, servings) VALUES (?1, ?2)", params![name, servings])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_recipe(&mut self, id: i64, name: &str, servings: u32) -> Result<()> {
        self.conn.execute("UPDATE recipes SET name = ?2, servings = ?3 WHERE id = ?1", params![id, name, servings])?;
        Ok(())
    }

    pub fn set_recipe_instructions(&mut self, id: i64, instructions: &str) -> Result<()> {
        if self.conn.execute("UPDATE recipes SET instructions = ?2 WHERE id = ?1", params![id, instructions])? == 0 {
            bail!("recipe {id} no longer exists");
        }
        Ok(())
    }

    /// Deletes a recipe and its ingredients.
    pub fn delete_recipe(&mut self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM recipes WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Adds an ingredient right after the ingredient `after`, or last. Returns its id.
    pub fn insert_ingredient(
        &mut self,
        recipe_id: i64,
        after: Option<i64>,
        food_id: i64,
        amount: &Amount,
        grams: f64,
    ) -> Result<i64> {
        self.transaction(|tx| {
            let after_pos: Option<i64> = match after {
                Some(id) => tx
                    .query_row("SELECT position FROM recipe_ingredients WHERE id = ?1", [id], |r| r.get(0))
                    .optional()?,
                None => None,
            };
            let position = match after_pos {
                Some(p) => {
                    tx.execute(
                        "UPDATE recipe_ingredients SET position = position + 1 WHERE recipe_id = ?1 AND position > ?2",
                        params![recipe_id, p],
                    )?;
                    p + 1
                }
                None => tx.query_row(
                    "SELECT coalesce(max(position), 0) + 1 FROM recipe_ingredients WHERE recipe_id = ?1",
                    [recipe_id],
                    |r| r.get(0),
                )?,
            };
            tx.execute(
                "INSERT INTO recipe_ingredients (recipe_id, position, food_id, quantity, unit, grams)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![recipe_id, position, food_id, amount.quantity, amount.unit, grams],
            )?;
            Ok(tx.last_insert_rowid())
        })
    }

    pub fn update_ingredient(&mut self, id: i64, food_id: i64, amount: &Amount, grams: f64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE recipe_ingredients SET food_id = ?2, quantity = ?3, unit = ?4, grams = ?5 WHERE id = ?1",
            params![id, food_id, amount.quantity, amount.unit, grams],
        )?;
        if n == 0 {
            bail!("ingredient {id} no longer exists");
        }
        Ok(())
    }

    pub fn delete_ingredient(&mut self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM recipe_ingredients WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Swaps an ingredient with its neighbour above (`up`) or below. Returns false at the edge.
    pub fn move_ingredient(&mut self, id: i64, up: bool) -> Result<bool> {
        self.transaction(|tx| {
            let (recipe_id, pos): (i64, i64) = tx.query_row(
                "SELECT recipe_id, position FROM recipe_ingredients WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let sql = if up {
                "SELECT id, position FROM recipe_ingredients WHERE recipe_id = ?1 AND position < ?2
                 ORDER BY position DESC LIMIT 1"
            } else {
                "SELECT id, position FROM recipe_ingredients WHERE recipe_id = ?1 AND position > ?2
                 ORDER BY position LIMIT 1"
            };
            let Some((other, other_pos)): Option<(i64, i64)> =
                tx.query_row(sql, params![recipe_id, pos], |r| Ok((r.get(0)?, r.get(1)?))).optional()?
            else {
                return Ok(false);
            };
            tx.execute("UPDATE recipe_ingredients SET position = ?2 WHERE id = ?1", params![id, other_pos])?;
            tx.execute("UPDATE recipe_ingredients SET position = ?2 WHERE id = ?1", params![other, pos])?;
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fineli::import;
    use crate::fineli::tests::{food_id, sample};
    use crate::foods::model::{parse_amount, to_grams};

    fn db() -> Db {
        let mut db = Db::open_in_memory();
        import(&mut db, &sample()).unwrap();
        db
    }

    /// Adds the Fineli food `fineli_id` to a recipe.
    fn add(db: &mut Db, recipe: i64, after: Option<i64>, fineli_id: i64, amount: &str) -> i64 {
        let food = food_id(db, fineli_id);
        let a = parse_amount(amount).unwrap();
        let grams = to_grams(&a, &db.food_units(food).unwrap()).unwrap();
        db.insert_ingredient(recipe, after, food, &a, grams).unwrap()
    }

    fn foods(db: &Db) -> Vec<String> {
        db.load_recipes().unwrap()[0].ingredients.iter().map(|i| i.food_name.clone()).collect()
    }

    #[test]
    fn recipe_with_ingredients_and_nutrition() {
        let mut db = db();
        let id = db.insert_recipe("Letut", 4).unwrap();
        add(&mut db, id, None, 606, "5 dl"); // 515 g skimmed milk
        add(&mut db, id, None, 11049, "2 kpl"); // 120 g egg
        let r = &db.load_recipes().unwrap()[0];
        assert_eq!(r.name, "Letut");
        assert_eq!(r.ingredients.len(), 2);
        assert_eq!(r.ingredients[0].food_name, "Maito, rasvaton, d-vitamiinia 1 ug");
        assert_eq!(r.ingredients[0].amount.to_string(), "5 dl");
        assert_eq!(r.grams(), 635.0);
        let n = r.nutrients();
        let kcal = (140.0 * 5.15 + 560.0 * 1.2) / 4.184;
        assert!((n.kcal - kcal).abs() < 1e-6, "{} vs {kcal}", n.kcal);
        assert!((n.protein - (3.5 * 5.15 + 12.5 * 1.2)).abs() < 1e-9);
        assert!((n.salt - 0.515).abs() < 1e-9);
    }

    #[test]
    fn insert_after_and_move() {
        let mut db = db();
        let id = db.insert_recipe("R", 1).unwrap();
        let milk = add(&mut db, id, None, 606, "1 dl");
        add(&mut db, id, None, 1, "1 rkl");
        add(&mut db, id, Some(milk), 11049, "1 kpl");
        assert_eq!(foods(&db), ["Maito, rasvaton, d-vitamiinia 1 ug", "Kananmuna, kuorimaton", "Sokeri"]);
        assert!(db.move_ingredient(milk, false).unwrap());
        assert_eq!(foods(&db)[1], "Maito, rasvaton, d-vitamiinia 1 ug");
        assert!(db.move_ingredient(milk, true).unwrap());
        assert!(!db.move_ingredient(milk, true).unwrap(), "already first");
    }

    #[test]
    fn deleting_recipe_deletes_ingredients() {
        let mut db = db();
        let id = db.insert_recipe("R", 1).unwrap();
        add(&mut db, id, None, 606, "1 dl");
        db.delete_recipe(id).unwrap();
        let n: i64 = db.conn.query_row("SELECT count(*) FROM recipe_ingredients", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn instructions_round_trip() {
        let mut db = db();
        let id = db.insert_recipe("R", 1).unwrap();
        assert_eq!(db.load_recipes().unwrap()[0].instructions, "");
        db.set_recipe_instructions(id, "1. Sekoita.\n2. Paista.").unwrap();
        assert_eq!(db.load_recipes().unwrap()[0].instructions, "1. Sekoita.\n2. Paista.");
        assert!(db.set_recipe_instructions(999, "x").is_err());
    }

    #[test]
    fn recipes_sorted_by_name() {
        let mut db = db();
        db.insert_recipe("pizza", 2).unwrap();
        db.insert_recipe("Äyriäiskeitto", 2).unwrap();
        db.insert_recipe("Kaalilaatikko", 6).unwrap();
        let names: Vec<_> = db.load_recipes().unwrap().into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["Kaalilaatikko", "pizza", "Äyriäiskeitto"]);
    }
}
