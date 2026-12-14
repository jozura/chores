//! Recipes and their ingredients.

use crate::foods::model::{Amount, Nutrients};

#[derive(Clone, Debug, PartialEq)]
pub struct Ingredient {
    pub id: i64,
    pub food_id: i64,
    /// Display name of the food.
    pub food_name: String,
    pub amount: Amount,
    pub grams: f64,
    /// Nutrition per 100 g.
    pub per_100g: Nutrients,
}

impl Ingredient {
    pub fn nutrients(&self) -> Nutrients {
        self.per_100g.scaled(self.grams / 100.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub id: i64,
    pub name: String,
    pub servings: u32,
    /// Free-form cooking instructions (Markdown by convention); empty if none.
    pub instructions: String,
    pub ingredients: Vec<Ingredient>,
}

impl Recipe {
    pub fn grams(&self) -> f64 {
        // fold from +0.0: an empty f64 sum is -0.0, which would show as "-0".
        self.ingredients.iter().fold(0.0, |sum, i| sum + i.grams)
    }

    pub fn nutrients(&self) -> Nutrients {
        self.ingredients.iter().map(Ingredient::nutrients).sum()
    }
}

pub fn parse_servings(s: &str) -> Result<u32, &'static str> {
    match s.trim().parse::<u32>() {
        Ok(n @ 1..=999) => Ok(n),
        _ => Err("Servings must be a whole number from 1 to 999"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foods::model::parse_amount;

    #[test]
    fn nutrition_scales_with_grams() {
        let mut per_100g = Nutrients::default();
        per_100g.set_fineli("ENERC", 418.4);
        per_100g.set_fineli("NACL", 500.0);
        let i = Ingredient {
            id: 1,
            food_id: 1,
            food_name: "X".into(),
            amount: parse_amount("250 g").unwrap(),
            grams: 250.0,
            per_100g,
        };
        let r = Recipe { id: 1, name: "R".into(), servings: 2, instructions: String::new(), ingredients: vec![i.clone(), i] };
        let n = r.nutrients();
        assert!((n.kcal - 500.0).abs() < 1e-9);
        assert!((n.salt - 2.5).abs() < 1e-9);
        assert_eq!(r.grams(), 500.0);
    }
}
