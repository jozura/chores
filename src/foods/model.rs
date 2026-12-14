//! Foods: nutrition, household measures and amounts.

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

    /// The values as stored (Fineli codes and units: kJ, g, mg salt), per 100 g.
    pub fn to_fineli(self) -> [(&'static str, f64); 6] {
        [
            ("ENERC", self.kcal * 4.184),
            ("PROT", self.protein),
            ("CHOAVL", self.carbs),
            ("FAT", self.fat),
            ("FIBC", self.fibre),
            ("NACL", self.salt * 1000.0),
        ]
    }

    pub fn get(&self, n: Nutrient) -> f64 {
        match n {
            Nutrient::Kcal => self.kcal,
            Nutrient::Protein => self.protein,
            Nutrient::Carbs => self.carbs,
            Nutrient::Fat => self.fat,
            Nutrient::Fibre => self.fibre,
            Nutrient::Salt => self.salt,
        }
    }

    pub fn set(&mut self, n: Nutrient, value: f64) {
        match n {
            Nutrient::Kcal => self.kcal = value,
            Nutrient::Protein => self.protein = value,
            Nutrient::Carbs => self.carbs = value,
            Nutrient::Fat => self.fat = value,
            Nutrient::Fibre => self.fibre = value,
            Nutrient::Salt => self.salt = value,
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

/// The Fineli measure code a unit is stored as (`dl` → `DL`, `kpl` → `KPL_M`); not for g/kg.
pub fn measure_code(token: &str) -> Option<&'static str> {
    unit_def(token).map(|d| d.measures[0].0).filter(|c| *c != "G")
}

/// The unit word for a Fineli measure code (`KPL_M` → `kpl`), if it has one.
pub fn measure_token(code: &str) -> Option<&'static str> {
    UNITS.iter().find(|u| u.measures[0].0 == code && code != "G").map(|u| u.token)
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

// ---------------------------------------------------------------- own foods

/// The nutrients shown in tables and entered for own foods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nutrient {
    Kcal,
    Protein,
    Carbs,
    Fat,
    Fibre,
    Salt,
}

impl Nutrient {
    pub const ALL: [Nutrient; 6] =
        [Nutrient::Kcal, Nutrient::Protein, Nutrient::Carbs, Nutrient::Fat, Nutrient::Fibre, Nutrient::Salt];

    /// Prompt label when entering a value per 100 g.
    pub fn prompt(self) -> &'static str {
        match self {
            Nutrient::Kcal => "Energy, kcal per 100 g: ",
            Nutrient::Protein => "Protein, g per 100 g: ",
            Nutrient::Carbs => "Carbohydrates, g per 100 g: ",
            Nutrient::Fat => "Fat, g per 100 g: ",
            Nutrient::Fibre => "Fibre, g per 100 g: ",
            Nutrient::Salt => "Salt, g per 100 g: ",
        }
    }

    /// Format for tables: whole kcal, one decimal for the rest.
    pub fn format(self, value: f64) -> String {
        match self {
            Nutrient::Kcal => format!("{value:.0}"),
            _ => format!("{value:.1}"),
        }
    }
}

/// Parses a nutrient value (a number ≥ 0; decimal comma allowed). Empty means 0.
pub fn parse_value(s: &str) -> Result<f64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(0.0);
    }
    s.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| format!("\"{s}\" is not a number ≥ 0"))
}

/// Household measures shown as `dl 85, kpl 60`: the units whose own Fineli measure the food has.
pub fn format_measures(units: &FoodUnits) -> String {
    UNITS
        .iter()
        .filter(|u| u.measures[0].0 != "G")
        .filter_map(|u| {
            let code = u.measures[0].0;
            units.iter().find(|(c, _)| c == code).map(|(_, g)| format!("{} {}", u.token, format_number(*g)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parses measures like `dl 85, kpl 60` (also `dl=85`, `rkl 12,5`) into Fineli codes and grams.
pub fn parse_measures(s: &str) -> Result<Vec<(String, f64)>, String> {
    // A comma between two digits is a decimal comma, any other comma separates measures.
    let chars: Vec<char> = s.chars().collect();
    let s: String = chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let digit_at = |j: Option<usize>| j.and_then(|j| chars.get(j)).is_some_and(char::is_ascii_digit);
            if c == ',' && digit_at(i.checked_sub(1)) && digit_at(Some(i + 1)) { '.' } else { c }
        })
        .collect();
    let mut out: Vec<(String, f64)> = Vec::new();
    for part in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let part = part.replace(['=', ':'], " ");
        let mut words = part.split_whitespace();
        let (Some(unit), Some(grams), None) = (words.next(), words.next(), words.next()) else {
            return Err(format!("Write measures as \"unit grams\", e.g. dl 85, kpl 60 (got \"{}\")", part.trim()));
        };
        let def = unit_def(unit)
            .filter(|d| d.measures[0].0 != "G")
            .ok_or_else(|| format!("Unknown measure \"{unit}\". Use: dl, l, rkl, tl, kpl, kpl-s, kpl-l, annos"))?;
        let grams = parse_value(grams).ok().filter(|g| *g > 0.0).ok_or_else(|| format!("\"{grams}\" is not a weight in grams"))?;
        let code = def.measures[0].0.to_string();
        out.retain(|(c, _)| *c != code);
        out.push((code, grams));
    }
    Ok(out)
}

/// Measures as a text file for the editor: one `unit grams` per line, after a `#` comment header.
pub fn measures_file(food: &str, units: &FoodUnits, read_only: bool) -> String {
    let names: Vec<&str> = UNITS.iter().filter(|u| u.measures[0].0 != "G").map(|u| u.token).collect();
    let mut s = format!("# Measures of {food}: grams per unit, one per line, e.g. \"dl 85\".\n");
    s.push_str(&format!("# Units: {}. Lines starting with # are ignored.\n", names.join(", ")));
    if read_only {
        s.push_str("# This is Fineli data and can't be changed; press c in the app to make an editable copy.\n");
    }
    for m in format_measures(units).split(", ").filter(|m| !m.is_empty()) {
        s.push_str(m);
        s.push('\n');
    }
    s
}

/// Parses a file written by `measures_file` (after editing).
pub fn parse_measures_file(text: &str) -> Result<Vec<(String, f64)>, String> {
    let lines: Vec<&str> =
        text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    parse_measures(&lines.join(", "))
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
    fn measures_round_trip() {
        let m = parse_measures("dl 85, kpl=60; rkl: 12,5").unwrap();
        assert_eq!(m, [("DL".into(), 85.0), ("KPL_M".into(), 60.0), ("RKL".into(), 12.5)]);
        assert_eq!(format_measures(&m), "dl 85, rkl 12.5, kpl 60");
        assert_eq!(parse_measures("").unwrap(), []);
        assert!(parse_measures("g 5").is_err(), "grams need no measure");
        assert!(parse_measures("dl").is_err());
        assert!(parse_measures("dl 0").is_err());
        assert_eq!(parse_measures("dl 80, dl 85").unwrap(), [("DL".into(), 85.0)], "last one wins");
        assert_eq!(parse_measures("dl 85,kpl 60").unwrap().len(), 2, "a comma after a number still separates");
    }

    #[test]
    fn measures_file_round_trip() {
        let units = parse_measures("dl 85, kpl 60, rkl 12,5").unwrap();
        let file = measures_file("Sokeri", &units, false);
        assert!(file.starts_with("# Measures of Sokeri"));
        assert!(file.ends_with("\ndl 85\nrkl 12.5\nkpl 60\n"), "{file}");
        let mut back = parse_measures_file(&file).unwrap();
        let mut orig = units.clone();
        back.sort_by(|a, b| a.0.cmp(&b.0));
        orig.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(back, orig);
        assert_eq!(parse_measures_file("# only comments\n\n").unwrap(), []);
        assert!(parse_measures_file("dl\n").is_err());
        assert!(measures_file("X", &[], true).contains("can't be changed"));
    }

    #[test]
    fn fineli_units_round_trip() {
        let mut n = Nutrients::default();
        for (code, v) in [("ENERC", 418.4), ("NACL", 1500.0), ("PROT", 3.0)] {
            n.set_fineli(code, v);
        }
        assert!((n.kcal - 100.0).abs() < 1e-9 && (n.salt - 1.5).abs() < 1e-9 && n.protein == 3.0);
        let mut back = Nutrients::default();
        for (code, v) in n.to_fineli() {
            back.set_fineli(code, v);
        }
        assert!((back.kcal - n.kcal).abs() < 1e-9 && (back.salt - n.salt).abs() < 1e-12);
        assert_eq!(parse_value(""), Ok(0.0));
        assert_eq!(parse_value("1,5"), Ok(1.5));
        assert!(parse_value("-1").is_err());
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(format_number(2.0), "2");
        assert_eq!(format_number(1.5), "1.5");
        assert_eq!(format_number(0.25), "0.25");
    }
}
