//! `chores food …`: the food catalog from the command line, for scripts and AI assistants.
//! Output is JSON on stdout; errors go to stderr with a non-zero exit status.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use rusqlite::Transaction;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::db::Db;
use crate::diary::model::{parse_week_ref, week_start, week_title};
use crate::diary::shopping::{ShoppingItem, shopping_list};
use crate::foods::db::{
    FoodRecord, FoodWrite, NutrientDef, create_custom_food, food_record, nutrient_defs, update_custom_food,
};
use crate::foods::model::{UNITS, measure_code, measure_token};
use crate::foods::search::{Food, FoodIndex};

#[derive(Subcommand, Debug)]
pub enum FoodCommand {
    /// List nutrient codes with their units and names (values are per 100 g in these units)
    Nutrients,
    /// Search foods by Finnish or English name
    Search {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Show a food with all its nutrient values and measures
    Show { id: i64 },
    /// Add an own food from JSON (a file, or - for stdin)
    Add {
        #[arg(default_value = "-")]
        file: String,
        /// Start from a copy of this food (all its nutrients and measures), then apply the JSON
        #[arg(long)]
        from: Option<i64>,
        /// Check and show the result without saving
        #[arg(long)]
        dry_run: bool,
    },
    /// Change an own food: given fields and nutrients are set, others kept; "measures" replaces all measures
    Update {
        id: i64,
        #[arg(default_value = "-")]
        file: String,
        /// Check and show the result without saving
        #[arg(long)]
        dry_run: bool,
    },
}

/// `chores shopping [WEEK] [--json]`: the shopping list of a week's diary.
pub fn run_shopping(db: &Db, week: Option<String>, json: bool, today: chrono::NaiveDate) -> Result<()> {
    let this_week = week_start(today);
    let monday = match week {
        Some(w) => parse_week_ref(&w, this_week).map_err(anyhow::Error::msg)?,
        None => this_week,
    };
    let entries = db.load_diary(monday, 7)?;
    let list = shopping_list(&entries, &db.load_recipes()?);
    if json {
        let out = json!({
            "week": week_title(monday),
            "from": monday.to_string(),
            "to": (monday + chrono::Days::new(6)).to_string(),
            "entries": entries.len(),
            "items": list,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        print!("{}", shopping_text(&week_title(monday), entries.len(), &list));
    }
    Ok(())
}

/// `chores nutrients [WEEK] [--profile P] [--json]`: the week's nutrients against the recommendations.
pub fn run_nutrients(
    db: &Db,
    week: Option<String>,
    profile: Option<String>,
    json: bool,
    today: chrono::NaiveDate,
) -> Result<()> {
    use crate::nutrition::{Profile, report, suspicious};

    let profile = match profile {
        Some(p) => {
            let p = Profile::parse(&p).map_err(anyhow::Error::msg)?;
            crate::db::set_meta(&db.conn, "nutrition_profile", p.name())?; // remembered for next time
            p
        }
        None => match db.meta("nutrition_profile")? {
            Some(p) => Profile::parse(&p).map_err(anyhow::Error::msg)?,
            None => Profile::parse("male-25-50").expect("valid profile"),
        },
    };
    let monday = match week {
        Some(w) => parse_week_ref(&w, week_start(today)).map_err(anyhow::Error::msg)?,
        None => week_start(today),
    };
    let entries = db.load_diary(monday, 7)?;
    let days = entries.iter().map(|e| e.day).collect::<std::collections::HashSet<_>>().len();
    let list = shopping_list(&entries, &db.load_recipes()?);
    let values = db.all_food_values(&list.iter().map(|i| i.food_id).collect::<Vec<_>>())?;

    let mut totals: HashMap<String, f64> = HashMap::new();
    let mut warnings = Vec::new();
    for item in &list {
        for (code, v) in values.get(&item.food_id).into_iter().flatten() {
            *totals.entry(code.clone()).or_insert(0.0) += v * item.grams / 100.0;
            if suspicious(code, *v) {
                warnings.push(format!("{}: Fineli's {code} value ({v} per 100 g) looks wrong", item.name));
            }
        }
    }
    let names: HashMap<String, (String, String)> =
        nutrient_defs(&db.conn)?.into_iter().map(|d| (d.code, (d.name_en, d.unit))).collect();
    let r = report(&totals, days, profile, &names, warnings);

    if json {
        let out = json!({
            "week": week_title(monday),
            "from": monday.to_string(),
            "to": (monday + chrono::Days::new(6)).to_string(),
            "source": "Finnish nutrition recommendations 2024 (VRN & THL), based on NNR 2023",
            "food_data": "Finnish Institute for Health and Welfare, Fineli (CC BY 4.0)",
            "report": r,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        print!("{}", nutrients_text(&week_title(monday), &r));
    }
    Ok(())
}

/// A 20-character bar for a percentage (full at 100 %).
fn bar(percent: f64) -> String {
    let filled = ((percent / 5.0).round() as usize).min(20);
    format!("{}{}", "█".repeat(filled), "░".repeat(20 - filled))
}

/// The nutrient report as text.
pub fn nutrients_text(week: &str, r: &crate::nutrition::Report) -> String {
    use crate::nutrition::{Group, Kind};
    let mut s = format!("Nutrients · {week} · {}\n", r.profile_title);
    s.push_str(&format!("Daily average over {} day(s) with diary entries; compared with the Finnish recommendations 2024 (NNR 2023)\n", r.days));
    s.push_str("Food data: Finnish Institute for Health and Welfare, Fineli (CC BY 4.0)\n\n");
    s.push_str(&format!(
        "  {:<22} {:>8.0} kcal   reference {:.0} kcal (moderate activity)\n",
        "Energy", r.energy_kcal_per_day, r.reference_energy_kcal
    ));
    let fibre_pct = 100.0 * r.fibre_g_per_day / r.fibre_target_g;
    s.push_str(&format!(
        "  {:<22} {:>8.1} g      at least {:.0} g       {} {:>4.0} %\n",
        "Fibre", r.fibre_g_per_day, r.fibre_target_g, bar(fibre_pct), fibre_pct
    ));
    let salt_note = if r.salt_g_per_day > r.salt_max_g { "over the limit" } else { "ok" };
    s.push_str(&format!("  {:<22} {:>8.1} g      under {:.0} g          {salt_note}\n", "Salt", r.salt_g_per_day, r.salt_max_g));

    for (group, title) in [(Group::Vitamin, "Vitamins"), (Group::Mineral, "Minerals")] {
        s.push_str(&format!("\n{title}\n"));
        for n in r.nutrients.iter().filter(|n| n.group == group) {
            let kind = match n.kind {
                Kind::Ri => "RI",
                Kind::Ai => "AI",
            };
            let over = if n.over_upper { format!("  over the upper limit {}", n.upper.unwrap_or(0.0)) } else { String::new() };
            s.push_str(&format!(
                "  {:<16} {:>9.1} {:<8} {kind} {:>7.1}   {} {:>4.0} %{over}\n",
                n.name, n.per_day, n.unit, n.target, bar(n.percent), n.percent
            ));
        }
    }

    s.push_str("\nEnergy distribution (% of energy)\n");
    for e in &r.energy_distribution {
        let range = match (e.min, e.max) {
            (Some(a), Some(b)) => format!("{a:.0}–{b:.0}"),
            (None, Some(b)) => format!("under {b:.0}"),
            (Some(a), None) => format!("at least {a:.0}"),
            (None, None) => String::new(),
        };
        let ok = if e.in_range { "ok" } else { "outside" };
        s.push_str(&format!("  {:<22} {:>6.1} g {:>6.1} E%   recommended {range:<9} {ok}\n", e.name, e.grams_per_day, e.e_percent));
    }
    for w in &r.warnings {
        s.push_str(&format!("\nWarning: {w}"));
    }
    if !r.warnings.is_empty() {
        s.push('\n');
    }
    s
}

/// The shopping list as aligned text: name, amount, weight, what it's for.
pub fn shopping_text(week: &str, entries: usize, list: &[ShoppingItem]) -> String {
    use unicode_width::UnicodeWidthStr;
    let mut out = format!("Shopping list · {week} · {entries} diary entries\n\n");
    if list.is_empty() {
        out.push_str("Nothing planned for this week.\n");
        return out;
    }
    let amounts: Vec<String> = list.iter().map(ShoppingItem::amount_text).collect();
    let name_w = list.iter().map(|i| i.name.width()).max().unwrap_or(0);
    let amount_w = amounts.iter().map(|a| a.width()).max().unwrap_or(0);
    for (item, amount) in list.iter().zip(&amounts) {
        let name_pad = " ".repeat(name_w - item.name.width());
        let amount_pad = " ".repeat(amount_w - amount.width());
        out.push_str(&format!(
            "{}{name_pad}  {amount_pad}{amount}  {:>6.0} g   {}\n",
            item.name,
            item.grams,
            item.for_text()
        ));
    }
    out
}

/// The JSON accepted by `food add` / `food update`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoodInput {
    pub name: Option<String>,
    pub name_en: Option<String>,
    /// Where the values come from.
    pub note: Option<String>,
    /// Nutrient code → value per 100 g in the nutrient's unit (see `food nutrients`).
    #[serde(default)]
    pub nutrients: BTreeMap<String, f64>,
    /// Unit word (dl, kpl, …) → grams.
    pub measures: Option<BTreeMap<String, f64>>,
}

pub fn run(db: &mut Db, cmd: FoodCommand) -> Result<()> {
    let out = match cmd {
        FoodCommand::Nutrients => serde_json::to_value(nutrient_defs(&db.conn)?)?,
        FoodCommand::Search { query, limit } => {
            let idx = FoodIndex::load(db)?;
            Value::Array(idx.search(&query, limit).into_iter().map(summary).collect())
        }
        FoodCommand::Show { id } => {
            let rec = food_record(&db.conn, id)?.with_context(|| format!("no food with id {id}"))?;
            record_json(&rec, &nutrient_defs(&db.conn)?)
        }
        FoodCommand::Add { file, from, dry_run } => save(db, None, from, read_input(&file)?, dry_run)?,
        FoodCommand::Update { id, file, dry_run } => save(db, Some(id), None, read_input(&file)?, dry_run)?,
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

fn read_input(file: &str) -> Result<FoodInput> {
    let text = if file == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).context("could not read stdin")?;
        s
    } else {
        std::fs::read_to_string(file).with_context(|| format!("could not read {file}"))?
    };
    serde_json::from_str(&text).context("invalid food JSON (fields: name, name_en, note, nutrients, measures)")
}

/// Adds (`id` None) or updates a food, or only checks it with `dry_run`.
fn save(db: &mut Db, id: Option<i64>, from: Option<i64>, input: FoodInput, dry_run: bool) -> Result<Value> {
    let defs = nutrient_defs(&db.conn)?;
    let base = match id.or(from) {
        Some(b) => Some(food_record(&db.conn, b)?.with_context(|| format!("no food with id {b}"))?),
        None => None,
    };
    let (write, warnings) = validate(&input, &defs, base.as_ref(), id.is_none())?;
    let op = |tx: &Transaction| -> Result<FoodRecord> {
        let food_id = match id {
            Some(id) => {
                update_custom_food(tx, id, &write)?;
                id
            }
            None => create_custom_food(tx, from, &write)?,
        };
        food_record(tx, food_id)?.context("the food disappeared while saving")
    };
    let rec = if dry_run { db.dry_run(op)? } else { db.transaction(op)? };
    Ok(json!({
        "saved": !dry_run,
        "warnings": warnings,
        "food": record_json(&rec, &defs),
    }))
}

/// Checks the input against the nutrient list and for plausibility. Returns what to write
/// and warnings (things that are likely, but not certainly, mistakes).
pub fn validate(
    input: &FoodInput,
    defs: &[NutrientDef],
    base: Option<&FoodRecord>,
    creating: bool,
) -> Result<(FoodWrite, Vec<String>)> {
    let name = input.name.as_ref().map(|n| n.trim().to_string());
    if name.as_deref() == Some("") {
        bail!("name cannot be empty");
    }
    if creating && name.is_none() {
        bail!("\"name\" is required for a new food");
    }

    let units: HashMap<&str, &str> = defs.iter().map(|d| (d.code.as_str(), d.unit.as_str())).collect();
    let mut values = Vec::new();
    for (code, &v) in &input.nutrients {
        let code = code.trim().to_uppercase();
        let Some(&unit) = units.get(code.as_str()) else {
            bail!("unknown nutrient code {code:?}; list them with `chores food nutrients`");
        };
        if !v.is_finite() || v < 0.0 {
            bail!("{code}: {v} is not a number ≥ 0");
        }
        let max = match unit {
            "G" => 100.0,
            "KJ" => 3800.0,
            "MG" => 100_000.0,
            "UG" => 100_000_000.0,
            _ => f64::MAX,
        };
        if v > max {
            bail!("{code}: {v} {unit} per 100 g is impossible (max {max}); values are per 100 g in {unit}");
        }
        values.push((code, v));
    }

    // Check the food as it will be: existing values overridden by the new ones.
    let mut all: HashMap<String, f64> = base.map(|b| b.values.iter().cloned().collect()).unwrap_or_default();
    all.extend(values.iter().cloned());
    let required = ["ENERC", "PROT", "CHOAVL", "FAT"];
    let missing: Vec<&str> = required.into_iter().filter(|c| !all.contains_key(*c)).collect();
    if creating && !missing.is_empty() {
        bail!(
            "missing {}: energy (ENERC, kJ), protein (PROT), available carbohydrates (CHOAVL) and fat (FAT) \
             are needed for every food",
            missing.join(", ")
        );
    }
    let g = |c: &str| all.get(c).copied().unwrap_or(0.0);
    let macros = g("PROT") + g("CHOAVL") + g("FAT") + g("FIBC") + g("ALC");
    if macros > 100.5 {
        bail!("protein + carbohydrates + fat + fibre + alcohol = {macros:.1} g, over 100 g; values must be per 100 g");
    }

    let mut warnings = Vec::new();
    // EU energy factors (also used by Fineli), kJ per gram. Sugar alcohols are not part of CHOAVL.
    let expected = 17.0 * g("PROT") + 17.0 * g("CHOAVL") + 37.0 * g("FAT") + 8.0 * g("FIBC") + 29.0 * g("ALC")
        + 10.0 * g("SUGOH")
        + 13.0 * g("OA");
    let given = g("ENERC");
    if all.contains_key("ENERC") && expected > 0.0 && (given - expected).abs() > 50.0 {
        let ratio = given / expected;
        if !(0.85..=1.15).contains(&ratio) {
            let hint = if (given * 4.184 / expected - 1.0).abs() < 0.15 {
                " It looks like kcal: ENERC is in kJ (kcal × 4.184)."
            } else {
                " Check that all values are per 100 g."
            };
            warnings.push(format!("ENERC {given:.0} kJ doesn't match the macronutrients (≈ {expected:.0} kJ).{hint}"));
        }
    }
    if !all.contains_key("NACL") {
        let hint = if all.contains_key("NA") { " (salt = sodium × 2.5)" } else { "" };
        warnings.push(format!("salt (NACL, mg) missing{hint}"));
    }
    if (0.0..5.0).contains(&g("NACL")) && g("NACL") > 0.0 {
        warnings.push(format!("NACL is in mg; {} looks like grams (g × 1000)", g("NACL")));
    }
    if !all.contains_key("FIBC") {
        warnings.push("fibre (FIBC) missing; treated as 0".into());
    }
    if g("SUGAR") > g("CHOAVL") + 0.5 {
        warnings.push("SUGAR is more than CHOAVL, but sugars are part of available carbohydrates".into());
    }

    let units = match &input.measures {
        None => None,
        Some(m) => Some(
            m.iter()
                .map(|(token, &grams)| {
                    let code = measure_code(token).with_context(|| {
                        let names: Vec<&str> = UNITS.iter().map(|u| u.token).filter(|t| *t != "g" && *t != "kg").collect();
                        format!("unknown measure {token:?}; use {}", names.join(", "))
                    })?;
                    if !grams.is_finite() || grams <= 0.0 {
                        bail!("measure {token}: {grams} is not a weight in grams");
                    }
                    Ok((code.to_string(), grams))
                })
                .collect::<Result<Vec<_>>>()?,
        ),
    };

    Ok((FoodWrite { name, name_en: input.name_en.clone(), note: input.note.clone(), values, units }, warnings))
}

fn round(x: f64, decimals: i32) -> f64 {
    let f = 10f64.powi(decimals);
    (x * f).round() / f
}

fn summary(f: &Food) -> Value {
    let n = f.per_100g;
    json!({
        "id": f.id,
        "name": f.name,
        "name_en": f.name_en,
        "source": if f.custom { "own" } else { "fineli" },
        "dish": f.is_dish,
        "discontinued": f.archived,
        "per_100g": {
            "kcal": round(n.kcal, 0), "protein_g": round(n.protein, 1), "carbs_g": round(n.carbs, 1),
            "fat_g": round(n.fat, 1), "fibre_g": round(n.fibre, 1), "salt_g": round(n.salt, 2),
        },
    })
}

fn record_json(r: &FoodRecord, defs: &[NutrientDef]) -> Value {
    let by_code: HashMap<&str, &NutrientDef> = defs.iter().map(|d| (d.code.as_str(), d)).collect();
    let value = |c: &str| r.values.iter().find(|(code, _)| code == c).map(|(_, v)| *v);
    let measures: BTreeMap<&str, f64> =
        r.units.iter().filter_map(|(code, g)| measure_token(code).map(|t| (t, round(*g, 2)))).collect();
    json!({
        "id": r.id,
        "source": if r.custom { "own" } else { "fineli" },
        "fineli_id": r.fineli_id,
        "name": r.name,
        "name_en": r.name_en,
        "note": r.note,
        "used_in_recipes": r.used_in_recipes,
        "kcal_per_100g": value("ENERC").map(|kj| round(kj / 4.184, 0)),
        "nutrients": r.values.iter().map(|(code, v)| {
            let def = by_code.get(code.as_str());
            json!({
                "code": code,
                "name": def.map_or("", |d| d.name_en.as_str()),
                "unit": def.map_or("", |d| d.unit.as_str()),
                "value": round(*v, 3),
            })
        }).collect::<Vec<_>>(),
        "measures": measures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fineli::tests::{food_id, sample};
    use crate::fineli::import;

    fn db() -> Db {
        let mut db = Db::open_in_memory();
        import(&mut db, &sample()).unwrap();
        db
    }

    fn input(json: &str) -> FoodInput {
        serde_json::from_str(json).unwrap()
    }

    const LABEL: &str = r#"{
        "name": "Proteiinirahka, vanilja",
        "note": "package label",
        "nutrients": {"ENERC": 293, "PROT": 11, "CHOAVL": 5.5, "FAT": 0.2, "FIBC": 0, "NACL": 100},
        "measures": {"kpl": 175}
    }"#;

    #[test]
    fn add_dry_run_then_save() {
        let mut db = db();
        let out = save(&mut db, None, None, input(LABEL), true).unwrap();
        assert_eq!(out["saved"], false);
        assert_eq!(out["food"]["kcal_per_100g"], 70.0);
        assert!(out["warnings"].as_array().unwrap().is_empty(), "{}", out["warnings"]);
        assert!(FoodIndex::load(&db).unwrap().all().iter().all(|f| !f.custom), "dry run saved nothing");

        let out = save(&mut db, None, None, input(LABEL), false).unwrap();
        let id = out["food"]["id"].as_i64().unwrap();
        let f = FoodIndex::load(&db).unwrap().get(id).cloned().unwrap();
        assert!(f.custom && (f.per_100g.kcal - 70.0).abs() < 0.1 && (f.per_100g.salt - 0.1).abs() < 1e-9);
        assert_eq!(f.units, [("KPL_M".to_string(), 175.0)]);
        assert_eq!(out["food"]["note"], "package label");
    }

    #[test]
    fn rejects_bad_input() {
        let defs = nutrient_defs(&db().conn).unwrap();
        let err = |json: &str| validate(&input(json), &defs, None, true).unwrap_err().to_string();
        assert!(err(r#"{"nutrients": {"ENERC": 1}}"#).contains("name"));
        assert!(err(r#"{"name": "x", "nutrients": {"VITX": 1}}"#).contains("unknown nutrient"));
        assert!(err(r#"{"name": "x", "nutrients": {"ENERC": 100}}"#).contains("missing PROT, CHOAVL, FAT"));
        assert!(err(r#"{"name": "x", "nutrients": {"ENERC": 1000, "PROT": 60, "CHOAVL": 50, "FAT": 1}}"#)
            .contains("over 100 g"));
        assert!(err(r#"{"name": "x", "nutrients": {"PROT": 101}}"#).contains("impossible"));
        let e = err(r#"{"name": "x", "nutrients": {"ENERC": 1, "PROT": 1, "CHOAVL": 1, "FAT": 1}, "measures": {"cup": 5}}"#);
        assert!(e.contains("unknown measure"), "{e}");
        assert!(serde_json::from_str::<FoodInput>(r#"{"name": "x", "kcal": 5}"#).is_err(), "unknown fields rejected");
    }

    #[test]
    fn warns_when_energy_looks_like_kcal() {
        let defs = nutrient_defs(&db().conn).unwrap();
        // 70 kcal entered as if it were kJ.
        let i = input(r#"{"name": "x", "nutrients": {"ENERC": 70, "PROT": 11, "CHOAVL": 5.5, "FAT": 0.2}}"#);
        let (_, warnings) = validate(&i, &defs, None, true).unwrap();
        assert!(warnings[0].contains("looks like kcal"), "{warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("NACL")) && warnings.iter().any(|w| w.contains("FIBC")));

        let i = input(r#"{"name": "x", "nutrients": {"ENERC": 293, "PROT": 11, "CHOAVL": 5.5, "FAT": 0.2, "NACL": 0.1}}"#);
        let (_, warnings) = validate(&i, &defs, None, true).unwrap();
        assert!(warnings.iter().any(|w| w.contains("looks like grams")), "{warnings:?}");
    }

    #[test]
    fn shopping_list_text() {
        let mut db = db();
        let milk = food_id(&db, 606);
        let r = db.insert_recipe("Letut", 4).unwrap();
        let five_dl = crate::foods::model::parse_amount("5 dl").unwrap();
        db.insert_ingredient(r, None, milk, &five_dl, 515.0).unwrap();
        let day = crate::chores::model::parse_date("2026-12-16").unwrap();
        let letut = crate::diary::model::NewEntry {
            item: crate::diary::model::Item::Recipe { id: r, name: "Letut".into() },
            amount: crate::diary::model::servings(4.0),
            grams: 515.0,
        };
        db.insert_diary_entry(day, &letut).unwrap();
        let monday = week_start(day);
        let list = shopping_list(&db.load_diary(monday, 7).unwrap(), &db.load_recipes().unwrap());
        let text = shopping_text(&week_title(monday), 1, &list);
        assert!(text.starts_with("Shopping list · Week 51"), "{text}");
        assert!(text.contains("Maito, rasvaton, d-vitamiinia 1 ug  5 dl     515 g   Letut"), "{text}");
        assert!(shopping_text("W", 0, &[]).contains("Nothing planned"));
    }

    #[test]
    fn nutrients_report_text() {
        use crate::nutrition::{Profile, report};
        let totals: HashMap<String, f64> =
            [("VITD", 7.0), ("ENERC", 10_000.0), ("FAT", 81.0), ("NACL", 6000.0)].map(|(c, v)| (c.to_string(), v)).into();
        let r = report(&totals, 1, Profile::parse("male-25-50").unwrap(), &HashMap::new(), vec!["x looks wrong".into()]);
        let text = nutrients_text("Week 51", &r);
        assert!(text.contains("Men 25–50 years"), "{text}");
        assert!(text.contains("Vitamin D"), "{text}");
        assert!(text.contains("70 %"), "vitamin D 7 of 10 µg: {text}");
        assert!(text.contains("over the limit"), "salt 6 g: {text}");
        assert!(text.contains("Warning: x looks wrong"), "{text}");
    }

    #[test]
    fn copy_from_fineli_and_update() {
        let mut db = db();
        let milk = food_id(&db, 606);
        let out =
            save(&mut db, None, Some(milk), input(r#"{"name": "Maito, oma", "nutrients": {"PROT": 4}}"#), false).unwrap();
        let id = out["food"]["id"].as_i64().unwrap();
        let rec = food_record(&db.conn, id).unwrap().unwrap();
        assert!(rec.values.contains(&("PROT".into(), 4.0)) && rec.values.contains(&("NACL".into(), 100.0)));
        assert_eq!(out["food"]["measures"]["dl"], 103.0, "measures copied");

        save(&mut db, Some(id), None, input(r#"{"note": "label", "measures": {}}"#), false).unwrap();
        let rec = food_record(&db.conn, id).unwrap().unwrap();
        assert_eq!((rec.note.as_str(), rec.units.len()), ("label", 0));

        let err = save(&mut db, Some(milk), None, input(r#"{"note": "x"}"#), false).unwrap_err().to_string();
        assert!(err.contains("read-only"), "{err}");
    }
}
