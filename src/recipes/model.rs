//! Recipes, ingredients, amounts and nutrition.

use std::iter::Sum;
use std::ops::Add;

/// Fineli nutrient codes used for recipe nutrition.
pub const NUTRIENT_CODES: [&str; 6] = ["ENERC", "PROT", "CHOAVL", "FAT", "FIBC", "NACL"];

/// Nutrition of some amount of food. Salt is in grams (Fineli gives mg).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nutrients {
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
    pub fibre: f64,
    pub salt: f64,
}

impl Nutrients {
    /// Sets a value from a Fineli nutrient code and its per-100 g value.
    pub fn set_fineli(&mut self, code: &str, value: f64) {
        match code {
            "ENERC" => self.kcal = value / 4.184, // kJ -> kcal
            "PROT" => self.protein = value,
            "CHOAVL" => self.carbs = value,
            "FAT" => self.fat = value,
            "FIBC" => self.fibre = value,
            "NACL" => self.salt = value / 1000.0, // mg -> g
            _ => {}
        }
    }

    pub fn scaled(self, f: f64) -> Self {
        Nutrients {
            kcal: self.kcal * f,
            protein: self.protein * f,
            carbs: self.carbs * f,
            fat: self.fat * f,
            fibre: self.fibre * f,
            salt: self.salt * f,
        }
    }
}

impl Add for Nutrients {
    type Output = Nutrients;
    fn add(self, o: Nutrients) -> Nutrients {
        Nutrients {
            kcal: self.kcal + o.kcal,
            protein: self.protein + o.protein,
            carbs: self.carbs + o.carbs,
            fat: self.fat + o.fat,
            fibre: self.fibre + o.fibre,
            salt: self.salt + o.salt,
        }
    }
}

impl Sum for Nutrients {
    fn sum<I: Iterator<Item = Nutrients>>(iter: I) -> Self {
        iter.fold(Nutrients::default(), Add::add)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ingredient {
    pub id: i64,
    pub food_id: i64,
    /// Fineli name in sentence case.
    pub food_name: String,
    pub amount: Amount,
    pub grams: f64,
    /// Fineli nutrition per 100 g.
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

// ---------------------------------------------------------------- amounts

/// An amount as typed, e.g. `1.5 dl`.
#[derive(Clone, Debug, PartialEq)]
pub struct Amount {
    pub quantity: f64,
    /// One of the `UNITS` tokens.
    pub unit: String,
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", format_number(self.quantity), self.unit)
    }
}

/// A unit the user can type, and how it converts to grams.
pub struct UnitDef {
    pub token: &'static str,
    pub aliases: &'static [&'static str],
    /// Fineli household measures to try, in order, each with a multiplier
    /// (e.g. litres fall back to 10 × the decilitre weight).
    /// The pseudo-code "G" means plain grams (always available).
    pub measures: &'static [(&'static str, f64)],
}

pub const UNITS: &[UnitDef] = &[
    UnitDef { token: "g", aliases: &["gr", "gram", "grams", "gramma"], measures: &[("G", 1.0)] },
    UnitDef { token: "kg", aliases: &[], measures: &[("G", 1000.0)] },
    UnitDef { token: "dl", aliases: &[], measures: &[("DL", 1.0), ("L", 0.1)] },
    UnitDef { token: "l", aliases: &["litre", "liter", "litra"], measures: &[("L", 1.0), ("DL", 10.0)] },
    UnitDef { token: "rkl", aliases: &["tbsp"], measures: &[("RKL", 1.0)] },
    UnitDef { token: "tl", aliases: &["tsp"], measures: &[("TL", 1.0)] },
    UnitDef {
        token: "kpl",
        aliases: &["pcs", "pc", "piece"],
        measures: &[("KPL_M", 1.0), ("KPL_VALM", 1.0), ("KPL_S", 1.0), ("KPL_L", 1.0)],
    },
    UnitDef { token: "kpl-s", aliases: &["small"], measures: &[("KPL_S", 1.0)] },
    UnitDef { token: "kpl-l", aliases: &["large"], measures: &[("KPL_L", 1.0)] },
    UnitDef { token: "annos", aliases: &["portion"], measures: &[("PORTM", 1.0)] },
    UnitDef { token: "annos-s", aliases: &[], measures: &[("PORTS", 1.0)] },
    UnitDef { token: "annos-l", aliases: &[], measures: &[("PORTL", 1.0)] },
];

/// Grams per Fineli household measure of one food, e.g. `[("DL", 85.0)]`.
pub type FoodUnits = [(String, f64)];

fn unit_def(token: &str) -> Option<&'static UnitDef> {
    let t = token.to_lowercase();
    UNITS.iter().find(|u| u.token == t || u.aliases.contains(&t.as_str()))
}

fn grams_per_unit(def: &UnitDef, units: &FoodUnits) -> Option<f64> {
    def.measures.iter().find_map(|&(code, mult)| {
        if code == "G" {
            return Some(mult);
        }
        units.iter().find(|(c, _)| c == code).map(|(_, g)| g * mult)
    })
}

/// Units that can be used for a food with these household measures.
pub fn available_units(units: &FoodUnits) -> Vec<&'static str> {
    UNITS.iter().filter(|u| grams_per_unit(u, units).is_some()).map(|u| u.token).collect()
}

/// Parses `200 g`, `1,5 dl`, `2kpl` or a bare number (grams).
pub fn parse_amount(s: &str) -> Result<Amount, String> {
    let s = s.trim();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let quantity: f64 = num
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|q: &f64| q.is_finite() && *q > 0.0)
        .ok_or_else(|| "Amount must start with a number greater than 0, e.g. 200 g or 1,5 dl".to_string())?;
    let unit = unit.trim();
    let unit = if unit.is_empty() { "g" } else { unit };
    let def = unit_def(unit).ok_or_else(|| {
        format!("Unknown unit \"{unit}\". Units: {}", UNITS.iter().map(|u| u.token).collect::<Vec<_>>().join(", "))
    })?;
    Ok(Amount { quantity, unit: def.token.to_string() })
}

/// Converts an amount of a food to grams using the food's household measures.
pub fn to_grams(amount: &Amount, units: &FoodUnits) -> Result<f64, String> {
    let def = unit_def(&amount.unit).ok_or_else(|| format!("Unknown unit \"{}\"", amount.unit))?;
    let per = grams_per_unit(def, units).ok_or_else(|| {
        format!("Fineli has no \"{}\" measure for this food. Use: {}", def.token, available_units(units).join(", "))
    })?;
    Ok(amount.quantity * per)
}

/// `2` / `1.5` / `0.25`: no trailing zeros.
pub fn format_number(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units() -> Vec<(String, f64)> {
        vec![("DL".into(), 85.0), ("KPL_S".into(), 2.0)]
    }

    #[test]
    fn parses_amounts() {
        let a = parse_amount("1,5 dl").unwrap();
        assert_eq!((a.quantity, a.unit.as_str()), (1.5, "dl"));
        assert_eq!(parse_amount("200").unwrap().unit, "g");
        assert_eq!(parse_amount("2KPL").unwrap().unit, "kpl");
        assert_eq!(parse_amount("1 tbsp").unwrap().unit, "rkl");
        assert_eq!(parse_amount("1.5 dl").unwrap().to_string(), "1.5 dl");
        assert!(parse_amount("dl").is_err());
        assert!(parse_amount("0 g").is_err());
        assert!(parse_amount("2 cups").unwrap_err().contains("Units:"));
    }

    #[test]
    fn converts_to_grams_with_fallbacks() {
        let u = units();
        let g = |s: &str| to_grams(&parse_amount(s).unwrap(), &u);
        assert_eq!(g("2 dl"), Ok(170.0));
        assert_eq!(g("1 l"), Ok(850.0), "litre falls back to 10 dl");
        assert_eq!(g("0.5 kg"), Ok(500.0));
        assert_eq!(g("3 kpl"), Ok(6.0), "kpl falls back to the small size");
        assert!(g("1 rkl").unwrap_err().contains("g, kg, dl, l, kpl, kpl-s"));
        assert_eq!(available_units(&[]), ["g", "kg"]);
    }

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
        let r = Recipe { id: 1, name: "R".into(), servings: 2, ingredients: vec![i.clone(), i] };
        let n = r.nutrients();
        assert!((n.kcal - 500.0).abs() < 1e-9);
        assert!((n.salt - 2.5).abs() < 1e-9);
        assert_eq!(r.grams(), 500.0);
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(format_number(2.0), "2");
        assert_eq!(format_number(1.5), "1.5");
        assert_eq!(format_number(0.25), "0.25");
    }
}
