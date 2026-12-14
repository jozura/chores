//! Nutrient intake compared with the Finnish nutrition recommendations 2024
//! ("Kestävää terveyttä ruoasta – kansalliset ravitsemussuositukset 2024", VRN & THL),
//! which are based on the Nordic Nutrition Recommendations 2023 (NNR2023).
//!
//! Sources in that report: Appendix 10 a–d (recommended / adequate intakes), Appendix 12
//! (upper safe intakes, from EFSA), Appendix 5 (reference energy intake) and Table 1
//! (energy-yielding nutrients as % of energy).

use std::collections::HashMap;

use serde::Serialize;

/// Age bands of the recommendation tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum AgeBand {
    A18to24,
    A25to50,
    A51to70,
    Over70,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Profile {
    pub male: bool,
    pub age: AgeBand,
}

pub const PROFILE_NAMES: [&str; 8] = [
    "female-18-24",
    "female-25-50",
    "female-51-70",
    "female-71+",
    "male-18-24",
    "male-25-50",
    "male-51-70",
    "male-71+",
];

impl Profile {
    pub fn parse(s: &str) -> Result<Profile, String> {
        let i = PROFILE_NAMES
            .iter()
            .position(|p| *p == s.trim().to_lowercase())
            .ok_or_else(|| format!("unknown profile {s:?}; use one of: {}", PROFILE_NAMES.join(", ")))?;
        let age = [AgeBand::A18to24, AgeBand::A25to50, AgeBand::A51to70, AgeBand::Over70][i % 4];
        Ok(Profile { male: i >= 4, age })
    }

    pub fn name(self) -> &'static str {
        PROFILE_NAMES[self.index()]
    }

    /// "Men 25–50 years"
    pub fn title(self) -> String {
        let age = match self.age {
            AgeBand::A18to24 => "18–24",
            AgeBand::A25to50 => "25–50",
            AgeBand::A51to70 => "51–70",
            AgeBand::Over70 => "over 70",
        };
        format!("{} {age} years", if self.male { "Men" } else { "Women" })
    }

    /// Index into the 8-column value tables: women's four age bands, then men's.
    fn index(self) -> usize {
        let a = match self.age {
            AgeBand::A18to24 => 0,
            AgeBand::A25to50 => 1,
            AgeBand::A51to70 => 2,
            AgeBand::Over70 => 3,
        };
        a + if self.male { 4 } else { 0 }
    }

    /// Reference energy intake (MJ/day) at moderate physical activity (PAL 1.6), Appendix 5.
    pub fn reference_energy_mj(self) -> f64 {
        [9.4, 9.0, 8.3, 8.2, 11.8, 11.3, 10.3, 10.1][self.index()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Recommended intake: covers the needs of nearly everyone.
    Ri,
    /// Adequate intake: used where the data don't allow an RI.
    Ai,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Vitamin,
    Mineral,
}

/// A target per day, for the 8 profiles, or per MJ of the reference energy.
#[derive(Clone, Copy, Debug)]
enum Target {
    Fixed([f64; 8]),
    PerMj(f64),
}

/// Reference values of one nutrient. `code` is a Fineli code (or `VITA_RE`, computed);
/// values are in `unit`, and a Fineli value is multiplied by `factor` to get there.
struct Ref {
    code: &'static str,
    name: &'static str,
    group: Group,
    unit: &'static str,
    factor: f64,
    kind: Kind,
    target: Target,
    upper: Option<f64>,
}

const fn all(v: f64) -> Target {
    Target::Fixed([v; 8])
}

#[rustfmt::skip]
const REFS: &[Ref] = &[
    // Vitamins: Appendix 10 a and b; upper limits Appendix 12.
    Ref { code: "VITA_RE", name: "Vitamin A", group: Group::Vitamin, unit: "µg RE", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([700.0, 700.0, 700.0, 650.0, 800.0, 800.0, 800.0, 750.0]), upper: Some(3000.0) },
    Ref { code: "VITD", name: "Vitamin D", group: Group::Vitamin, unit: "µg", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([10.0, 10.0, 10.0, 20.0, 10.0, 10.0, 10.0, 20.0]), upper: Some(100.0) },
    Ref { code: "VITE", name: "Vitamin E", group: Group::Vitamin, unit: "mg α-TE", factor: 1.0, kind: Kind::Ai,
          target: Target::Fixed([10.0, 10.0, 9.0, 9.0, 11.0, 11.0, 11.0, 11.0]), upper: Some(300.0) },
    Ref { code: "VITK", name: "Vitamin K", group: Group::Vitamin, unit: "µg", factor: 1.0, kind: Kind::Ai,
          target: Target::Fixed([65.0, 65.0, 60.0, 60.0, 75.0, 75.0, 70.0, 70.0]), upper: None },
    Ref { code: "VITC", name: "Vitamin C", group: Group::Vitamin, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([95.0, 95.0, 95.0, 95.0, 110.0, 110.0, 110.0, 110.0]), upper: None },
    Ref { code: "THIA", name: "Thiamin (B1)", group: Group::Vitamin, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: Target::PerMj(0.1), upper: None },
    Ref { code: "RIBF", name: "Riboflavin (B2)", group: Group::Vitamin, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: all(1.6), upper: None },
    Ref { code: "NIAEQ", name: "Niacin (B3)", group: Group::Vitamin, unit: "mg NE", factor: 1.0, kind: Kind::Ri,
          target: Target::PerMj(1.6), upper: None },
    Ref { code: "VITPYRID", name: "Vitamin B6", group: Group::Vitamin, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([1.6, 1.6, 1.6, 1.6, 1.8, 1.8, 1.8, 1.7]), upper: Some(12.0) },
    Ref { code: "FOL", name: "Folate", group: Group::Vitamin, unit: "µg", factor: 1.0, kind: Kind::Ri,
          target: all(330.0), upper: None },
    Ref { code: "VITB12", name: "Vitamin B12", group: Group::Vitamin, unit: "µg", factor: 1.0, kind: Kind::Ai,
          target: all(4.0), upper: None },
    // Minerals: Appendix 10 c (RI) and d (AI); upper limits Appendix 12.
    Ref { code: "CA", name: "Calcium", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([1000.0, 950.0, 950.0, 950.0, 1000.0, 950.0, 950.0, 950.0]), upper: Some(2500.0) },
    Ref { code: "FE", name: "Iron", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([15.0, 15.0, 8.0, 7.0, 9.0, 9.0, 9.0, 9.0]), upper: Some(60.0) },
    Ref { code: "ZN", name: "Zinc", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ri,
          target: Target::Fixed([9.7, 9.7, 9.5, 9.3, 12.7, 12.7, 12.4, 12.1]), upper: Some(25.0) },
    Ref { code: "CU", name: "Copper", group: Group::Mineral, unit: "µg", factor: 1000.0, kind: Kind::Ri,
          target: all(900.0), upper: Some(5000.0) },
    Ref { code: "P", name: "Phosphorus", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ai,
          target: Target::Fixed([550.0, 520.0, 520.0, 520.0, 550.0, 520.0, 520.0, 520.0]), upper: Some(3000.0) },
    Ref { code: "K", name: "Potassium", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ai,
          target: all(3500.0), upper: None },
    Ref { code: "MG", name: "Magnesium", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ai,
          target: Target::Fixed([300.0, 300.0, 300.0, 300.0, 350.0, 350.0, 350.0, 350.0]), upper: None },
    Ref { code: "ID", name: "Iodine", group: Group::Mineral, unit: "µg", factor: 1.0, kind: Kind::Ai,
          target: all(150.0), upper: Some(600.0) },
    Ref { code: "SE", name: "Selenium", group: Group::Mineral, unit: "µg", factor: 1.0, kind: Kind::Ai,
          target: Target::Fixed([75.0, 75.0, 75.0, 75.0, 90.0, 90.0, 90.0, 85.0]), upper: Some(255.0) },
    Ref { code: "FD", name: "Fluoride", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ai,
          target: Target::Fixed([3.2, 3.2, 3.1, 3.0, 3.8, 3.7, 3.7, 3.5]), upper: Some(7.0) },
    Ref { code: "MN", name: "Manganese", group: Group::Mineral, unit: "mg", factor: 1.0, kind: Kind::Ai,
          target: all(3.0), upper: Some(8.0) },
    Ref { code: "MO", name: "Molybdenum", group: Group::Mineral, unit: "µg", factor: 1000.0, kind: Kind::Ai,
          target: all(65.0), upper: Some(600.0) },
];

/// Energy-yielding nutrients as % of energy (E%), Table 1. `None` = no bound.
struct EnergyRef {
    name: &'static str,
    /// Fineli code and energy factor (kJ per g).
    code: &'static str,
    kj_per_g: f64,
    min: Option<f64>,
    max: Option<f64>,
}

#[rustfmt::skip]
const ENERGY_REFS: &[EnergyRef] = &[
    EnergyRef { name: "Fat", code: "FAT", kj_per_g: 37.0, min: Some(25.0), max: Some(40.0) },
    EnergyRef { name: "Saturated fat", code: "FASAT", kj_per_g: 37.0, min: None, max: Some(10.0) },
    EnergyRef { name: "Monounsaturated fat", code: "FAMCIS", kj_per_g: 37.0, min: Some(10.0), max: Some(20.0) },
    EnergyRef { name: "Polyunsaturated fat", code: "FAPU", kj_per_g: 37.0, min: Some(5.0), max: Some(10.0) },
    EnergyRef { name: "Carbohydrates", code: "CHOAVL", kj_per_g: 17.0, min: Some(45.0), max: Some(60.0) },
    EnergyRef { name: "Protein", code: "PROT", kj_per_g: 17.0, min: Some(10.0), max: Some(20.0) },
];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NutrientRow {
    pub code: String,
    pub name: String,
    pub group: Group,
    pub unit: String,
    pub kind: Kind,
    /// Average per day.
    pub per_day: f64,
    pub target: f64,
    pub percent: f64,
    pub upper: Option<f64>,
    pub over_upper: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EnergyRow {
    pub name: String,
    pub grams_per_day: f64,
    pub e_percent: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub in_range: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OtherRow {
    pub code: String,
    pub name: String,
    pub unit: String,
    pub per_day: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub profile: String,
    pub profile_title: String,
    /// Days with diary entries; totals are averaged over these.
    pub days: usize,
    pub energy_kcal_per_day: f64,
    pub reference_energy_kcal: f64,
    pub fibre_g_per_day: f64,
    /// ≥ 3 g/MJ of the reference energy.
    pub fibre_target_g: f64,
    pub salt_g_per_day: f64,
    /// Below 5 g/day.
    pub salt_max_g: f64,
    pub nutrients: Vec<NutrientRow>,
    pub energy_distribution: Vec<EnergyRow>,
    /// Fineli nutrients without a recommendation (per day, in Fineli's unit).
    pub other: Vec<OtherRow>,
    pub warnings: Vec<String>,
}

/// Builds the report from the week's total nutrients (Fineli codes and units) over `days` days.
/// `names` and `units` describe Fineli codes, for the `other` list.
pub fn report(
    totals: &HashMap<String, f64>,
    days: usize,
    profile: Profile,
    names: &HashMap<String, (String, String)>,
    mut warnings: Vec<String>,
) -> Report {
    let d = days.max(1) as f64;
    let get = |code: &str| totals.get(code).copied().unwrap_or(0.0) / d;
    let ref_mj = profile.reference_energy_mj();

    // Vitamin A as retinol equivalents (Appendix 10 a, footnote 2):
    // 1 RE = 1 µg retinol = 6 µg β-carotene from food = 12 µg other provitamin A carotenoids.
    let vita_re = get("RETOL") + get("CARTB") / 6.0 + (get("CAROTENS") - get("CARTB")).max(0.0) / 12.0;

    let nutrients = REFS
        .iter()
        .map(|r| {
            let per_day = if r.code == "VITA_RE" { vita_re } else { get(r.code) * r.factor };
            let target = match r.target {
                Target::Fixed(v) => v[profile.index()],
                Target::PerMj(per_mj) => per_mj * ref_mj,
            };
            NutrientRow {
                code: r.code.to_string(),
                name: r.name.to_string(),
                group: r.group,
                unit: r.unit.to_string(),
                kind: r.kind,
                per_day,
                target,
                percent: 100.0 * per_day / target,
                upper: r.upper,
                over_upper: r.upper.is_some_and(|u| per_day > u),
            }
        })
        .collect();

    // Energy without alcohol (Table 1, footnote 1), kJ.
    let energy_kj = (get("ENERC") - 29.0 * get("ALC")).max(0.0);
    let energy_distribution = ENERGY_REFS
        .iter()
        .map(|e| {
            let grams = get(e.code);
            let e_percent = if energy_kj > 0.0 { 100.0 * grams * e.kj_per_g / energy_kj } else { 0.0 };
            EnergyRow {
                name: e.name.to_string(),
                grams_per_day: grams,
                e_percent,
                min: e.min,
                max: e.max,
                in_range: e.min.is_none_or(|m| e_percent >= m) && e.max.is_none_or(|m| e_percent <= m),
            }
        })
        .collect();

    let used: Vec<&str> = REFS.iter().map(|r| r.code).chain(["ENERC", "NACL", "FIBC"]).collect();
    let mut other: Vec<OtherRow> = names
        .iter()
        .filter(|(code, _)| !used.contains(&code.as_str()))
        .map(|(code, (name, unit))| OtherRow {
            code: code.clone(),
            name: name.clone(),
            unit: unit.to_lowercase(),
            per_day: get(code),
        })
        .collect();
    other.sort_by(|a, b| a.code.cmp(&b.code));

    if days == 0 {
        warnings.push("no diary entries in this week".into());
    }

    Report {
        profile: profile.name().to_string(),
        profile_title: profile.title(),
        days,
        energy_kcal_per_day: get("ENERC") / 4.184,
        reference_energy_kcal: ref_mj * 1000.0 / 4.184,
        fibre_g_per_day: get("FIBC"),
        fibre_target_g: 3.0 * ref_mj,
        salt_g_per_day: get("NACL") / 1000.0,
        salt_max_g: 5.0,
        nutrients,
        energy_distribution,
        other,
        warnings,
    }
}

/// Whether a Fineli value is certainly wrong: copper above 15 mg/100 g appears in some sweets
/// and biscuits, apparently µg entered as mg.
pub fn suspicious(code: &str, per_100g: f64) -> bool {
    code == "CU" && per_100g > 15.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totals(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(c, v)| (c.to_string(), *v)).collect()
    }

    #[test]
    fn profiles() {
        let p = Profile::parse("male-25-50").unwrap();
        assert_eq!((p.male, p.age), (true, AgeBand::A25to50));
        assert_eq!(p.title(), "Men 25–50 years");
        assert_eq!(p.reference_energy_mj(), 11.3);
        assert_eq!(Profile::parse("Female-71+").unwrap().name(), "female-71+");
        assert!(Profile::parse("male-30").is_err());
    }

    #[test]
    fn report_against_the_profile() {
        let p = Profile::parse("male-25-50").unwrap();
        // Two days' totals: 20 µg vitamin D, 300 mg vitamin C (over two days), retinol and β-carotene.
        let t = totals(&[
            ("VITD", 10.0),
            ("VITC", 220.0),
            ("RETOL", 600.0),
            ("CARTB", 3000.0),
            ("CAROTENS", 4200.0),
            ("CU", 1.8),
            ("ENERC", 2.0 * 10_000.0),
            ("FAT", 2.0 * 81.0),
            ("PROT", 2.0 * 88.0),
            ("CHOAVL", 2.0 * 294.0),
            ("FIBC", 60.0),
            ("NACL", 14_000.0),
            ("ALC", 0.0),
        ]);
        let names = [("VITD", "vitamin D", "UG"), ("TRP", "tryptophan", "MG")]
            .iter()
            .map(|(c, n, u)| (c.to_string(), (n.to_string(), u.to_string())))
            .collect();
        let r = report(&t, 2, p, &names, Vec::new());
        let row = |code: &str| r.nutrients.iter().find(|n| n.code == code).unwrap().clone();
        assert_eq!((row("VITD").per_day, row("VITD").percent), (5.0, 50.0));
        assert_eq!(row("VITC").percent, 100.0);
        // RE = 300 retinol + 1500/6 β-carotene + (2100-1500)/12 other carotenoids.
        assert!((row("VITA_RE").per_day - 600.0).abs() < 1e-9);
        assert!((row("CU").per_day - 900.0).abs() < 1e-9, "Fineli mg → µg");
        assert!((row("THIA").target - 1.13).abs() < 1e-9, "0.1 mg/MJ × 11.3 MJ");
        assert_eq!(r.salt_g_per_day, 7.0);
        assert!((r.fibre_target_g - 33.9).abs() < 1e-9);
        let fat = &r.energy_distribution[0];
        assert!((fat.e_percent - 29.97).abs() < 1e-9 && fat.in_range);
        assert_eq!(r.other.len(), 1, "only nutrients without a recommendation");
        assert_eq!(r.other[0].code, "TRP");
    }
}
