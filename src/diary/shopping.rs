//! Shopping list: the ingredients needed for the diary entries of some days.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::model::{Entry, Item};
use crate::foods::model::format_number;
use crate::recipes::model::Recipe;

/// One food to buy: its amounts summed per unit, and its total weight.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ShoppingItem {
    pub food_id: i64,
    pub name: String,
    /// Unit → summed quantity, e.g. {"dl": 7}.
    pub amounts: BTreeMap<String, f64>,
    pub grams: f64,
    /// Recipes it's for.
    pub used_in: Vec<String>,
    /// Also in the diary on its own (not only as a recipe ingredient).
    pub as_is: bool,
}

impl ShoppingItem {
    /// "7 dl", "2 kpl + 150 g"
    pub fn amount_text(&self) -> String {
        self.amounts.iter().map(|(unit, q)| format!("{} {unit}", format_number(*q))).collect::<Vec<_>>().join(" + ")
    }

    /// "Letut, Smoothie, as is"
    pub fn for_text(&self) -> String {
        let mut parts: Vec<&str> = self.used_in.iter().map(String::as_str).collect();
        if self.as_is {
            parts.push("as is");
        }
        parts.join(", ")
    }
}

/// Expands recipes into their ingredients (scaled by the servings planned) and sums every food.
/// Sorted by name.
pub fn shopping_list(entries: &[Entry], recipes: &[Recipe]) -> Vec<ShoppingItem> {
    let recipes: HashMap<i64, &Recipe> = recipes.iter().map(|r| (r.id, r)).collect();
    let mut items: HashMap<i64, ShoppingItem> = HashMap::new();
    // `recipe` is None for a food in the diary on its own.
    let mut add = |food_id: i64, name: &str, unit: &str, quantity: f64, grams: f64, recipe: Option<&str>| {
        let item = items.entry(food_id).or_insert_with(|| ShoppingItem {
            food_id,
            name: name.to_string(),
            amounts: BTreeMap::new(),
            grams: 0.0,
            used_in: Vec::new(),
            as_is: false,
        });
        *item.amounts.entry(unit.to_string()).or_insert(0.0) += quantity;
        item.grams += grams;
        match recipe {
            None => item.as_is = true,
            Some(r) if !item.used_in.iter().any(|u| u == r) => item.used_in.push(r.to_string()),
            Some(_) => {}
        }
    };
    for e in entries {
        match &e.item {
            Item::Food { id, name } => add(*id, name, &e.amount.unit, e.amount.quantity, e.grams, None),
            Item::Recipe { id, name } => {
                let Some(r) = recipes.get(id) else { continue };
                let factor = e.amount.quantity / f64::from(r.servings);
                for i in &r.ingredients {
                    let (q, g) = (i.amount.quantity * factor, i.grams * factor);
                    add(i.food_id, &i.food_name, &i.amount.unit, q, g, Some(name));
                }
            }
        }
    }
    let mut list: Vec<ShoppingItem> = items.into_values().collect();
    list.sort_by_cached_key(|i| (i.name.to_lowercase(), i.food_id));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diary::model::servings;
    use crate::foods::model::{Nutrients, parse_amount};
    use crate::recipes::model::Ingredient;
    use chrono::NaiveDate;

    fn ingredient(food_id: i64, name: &str, amount: &str, grams: f64) -> Ingredient {
        Ingredient {
            id: 0,
            food_id,
            food_name: name.into(),
            amount: parse_amount(amount).unwrap(),
            grams,
            per_100g: Nutrients::default(),
        }
    }

    fn entry(item: Item, amount: crate::foods::model::Amount, grams: f64) -> Entry {
        Entry { id: 0, day: NaiveDate::default(), item, amount, grams, nutrients: Nutrients::default() }
    }

    #[test]
    fn expands_recipes_and_sums_foods() {
        let letut = Recipe {
            id: 1,
            name: "Letut".into(),
            servings: 4,
            instructions: String::new(),
            ingredients: vec![ingredient(10, "Maito", "5 dl", 515.0), ingredient(11, "Kananmuna", "2 kpl", 120.0)],
        };
        let entries = vec![
            // Half the recipe, twice in the week.
            entry(Item::Recipe { id: 1, name: "Letut".into() }, servings(2.0), 0.0),
            entry(Item::Recipe { id: 1, name: "Letut".into() }, servings(2.0), 0.0),
            entry(Item::Food { id: 10, name: "Maito".into() }, parse_amount("2 dl").unwrap(), 206.0),
            entry(Item::Food { id: 12, name: "Banaani".into() }, parse_amount("150 g").unwrap(), 150.0),
            entry(Item::Recipe { id: 99, name: "Deleted".into() }, servings(1.0), 0.0),
        ];
        let list = shopping_list(&entries, &[letut]);
        let names: Vec<&str> = list.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Banaani", "Kananmuna", "Maito"]);
        let milk = &list[2];
        assert_eq!(milk.amount_text(), "7 dl", "5 dl for the whole recipe + 2 dl on its own");
        assert_eq!(milk.grams, 721.0);
        assert_eq!(milk.for_text(), "Letut, as is");
        assert_eq!(list[0].for_text(), "as is");
        assert_eq!(list[1].amount_text(), "2 kpl");
        assert_eq!(list[0].amount_text(), "150 g");
    }
}
