//! Fineli, the Finnish food composition database (https://fineli.fi).
//!
//! The open data package (`data/fineli.zip`, © Finnish Institute for Health and Welfare, Fineli;
//! CC BY 4.0, see `data/LICENSE-Fineli.md`) is compiled into the
//! binary and imported into the `foods` tables (source `fineli`) on first run, or whenever the
//! embedded release differs from the imported one.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::params;

use crate::db::{Db, set_meta};

static ZIP: &[u8] = include_bytes!("../../data/fineli.zip");

const RELEASE_KEY: &str = "fineli_release";

/// Files of the Fineli package the import uses.
const FILES: &[&str] = &[
    "descript.txt",
    "food.csv",
    "foodname_EN.csv",
    "component.csv",
    "eufdname_FI.csv",
    "eufdname_EN.csv",
    "component_value.csv",
    "foodaddunit.csv",
];

/// The Fineli package files, decoded to text.
pub type Files = HashMap<&'static str, String>;

/// Reads the embedded package.
pub fn embedded() -> Result<Files> {
    let mut zip = zip::ZipArchive::new(Cursor::new(ZIP)).context("embedded Fineli data is not a zip file")?;
    let mut files = Files::new();
    for &name in FILES {
        let mut bytes = Vec::new();
        zip.by_name(name)
            .with_context(|| format!("Fineli package has no {name}"))?
            .read_to_end(&mut bytes)?;
        files.insert(name, decode_cp1252(&bytes));
    }
    Ok(files)
}

/// The release number in `descript.txt` ("Versio. Version. Release. 20.0").
pub fn release(files: &Files) -> Result<String> {
    files["descript.txt"]
        .lines()
        .find_map(|l| l.split_once("Release.").map(|(_, r)| r.trim().to_string()))
        .filter(|r| !r.is_empty())
        .ok_or_else(|| anyhow!("Fineli package has no release number"))
}

/// Whether the database lacks the given release of the data.
pub fn needs_import(db: &Db, files: &Files) -> Result<bool> {
    Ok(db.meta(RELEASE_KEY)?.as_deref() != Some(release(files)?.as_str()))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub foods: usize,
    pub values: usize,
}

/// Imports (or updates to) the given Fineli package in one transaction.
/// Foods are never deleted, so recipes keep working across releases.
pub fn import(db: &mut Db, files: &Files) -> Result<Imported> {
    let release = release(files)?;
    db.transaction(|tx| {
        let en_names: HashMap<&str, &str> = rows(&files["foodname_EN.csv"], 3)?.map(|r| (r[0], r[1])).collect();
        let mut stmt = tx.prepare(
            "INSERT INTO foods (source, fineli_id, name, name_en, type) VALUES ('fineli', ?1, ?2, ?3, ?4)
             ON CONFLICT(fineli_id) DO UPDATE SET name = excluded.name, name_en = excluded.name_en, type = excluded.type
             RETURNING id",
        )?;
        // Fineli FOODID -> foods.id
        let mut ids: HashMap<i64, i64> = HashMap::new();
        for r in rows(&files["food.csv"], 9)? {
            let fineli_id: i64 = r[0].parse().with_context(|| format!("food.csv: bad FOODID {:?}", r[0]))?;
            let name_en = en_names.get(r[0]).copied().unwrap_or("");
            let id = stmt.query_row(params![fineli_id, r[1], name_en, r[2]], |row| row.get(0))?;
            ids.insert(fineli_id, id);
        }
        let food = |s: &str| -> Result<i64> {
            let fineli_id: i64 = s.parse().with_context(|| format!("bad FOODID {s:?}"))?;
            ids.get(&fineli_id).copied().ok_or_else(|| anyhow!("unknown FOODID {fineli_id}"))
        };

        let fi: HashMap<&str, &str> = rows(&files["eufdname_FI.csv"], 3)?.map(|r| (r[0], r[1])).collect();
        let en: HashMap<&str, &str> = rows(&files["eufdname_EN.csv"], 3)?.map(|r| (r[0], r[1])).collect();
        let mut stmt = tx.prepare(
            "INSERT INTO nutrients (code, unit, name_fi, name_en) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(code) DO UPDATE SET unit = excluded.unit, name_fi = excluded.name_fi, name_en = excluded.name_en",
        )?;
        for r in rows(&files["component.csv"], 4)? {
            let (name_fi, name_en) = (fi.get(r[0]).copied().unwrap_or(""), en.get(r[0]).copied().unwrap_or(""));
            stmt.execute(params![r[0], r[1], name_fi, name_en])?;
        }

        // Replace the values and measures of Fineli foods; the user's own foods are untouched.
        tx.execute("DELETE FROM food_values WHERE food_id IN (SELECT id FROM foods WHERE source = 'fineli')", [])?;
        let mut stmt = tx.prepare("INSERT INTO food_values (food_id, nutrient, value) VALUES (?1, ?2, ?3)")?;
        let mut values = 0;
        for r in rows(&files["component_value.csv"], 6)? {
            // A few values are missing (empty); leave them out.
            let Some(value) = number(r[2]) else { continue };
            stmt.execute(params![food(r[0])?, r[1], value])?;
            values += 1;
        }

        tx.execute("DELETE FROM food_units WHERE food_id IN (SELECT id FROM foods WHERE source = 'fineli')", [])?;
        let mut stmt = tx.prepare("INSERT INTO food_units (food_id, unit, grams) VALUES (?1, ?2, ?3)")?;
        for r in rows(&files["foodaddunit.csv"], 3)? {
            let Some(grams) = number(r[2]).filter(|g| *g > 0.0) else { continue };
            stmt.execute(params![food(r[0])?, r[1], grams])?;
        }

        set_meta(tx, RELEASE_KEY, &release)?;
        Ok(Imported { foods: ids.len(), values })
    })
}

/// Data rows (header skipped) of a `;`-separated file, each with exactly `width` fields.
fn rows(text: &str, width: usize) -> Result<impl Iterator<Item = Vec<&str>>> {
    let rows: Vec<Vec<&str>> = text.lines().skip(1).filter(|l| !l.is_empty()).map(|l| l.split(';').collect()).collect();
    if let Some(bad) = rows.iter().find(|r| r.len() != width) {
        bail!("expected {width} fields, got {}: {:?}", bad.len(), bad.join(";"));
    }
    Ok(rows.into_iter())
}

/// Parses a Fineli number, which uses a decimal comma ("1698,30").
fn number(s: &str) -> Option<f64> {
    s.replace(',', ".").parse().ok()
}

/// Windows-1252 to UTF-8. Bytes 0x80–0x9F differ from Latin-1; the rest map directly.
fn decode_cp1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

/// Fineli names are upper case ("MAITO, RASVATON"); show them in sentence case.
pub fn display_name(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A tiny Fineli package for tests: sugar, skimmed milk and an egg.
    pub fn sample() -> Files {
        let mut f = Files::new();
        f.insert("descript.txt", "Versio. Version. Release. 99.1\r\n".into());
        f.insert(
            "food.csv",
            "FOODID;FOODNAME;FOODTYPE;PROCESS;EDPORT;IGCLASS;IGCLASSP;FUCLASS;FUCLASSP\r\n\
             1;SOKERI;FOOD;IND;100;A;B;C;D\r\n\
             606;MAITO, RASVATON, D-VITAMIINIA 1 UG;FOOD;IND;100;A;B;C;D\r\n\
             11049;KANANMUNA, KUORIMATON;FOOD;IND;100;A;B;C;D\r\n\
             28000;LETTU, MAITO;DISH;IND;100;A;B;C;D\r\n"
                .into(),
        );
        f.insert(
            "foodname_EN.csv",
            "FOODID;FOODNAME;LANG\r\n1;SUGAR;EN\r\n606;MILK, SKIMMED;EN\r\n11049;EGG, WHOLE;EN\r\n28000;PANCAKE;EN\r\n".into(),
        );
        f.insert(
            "component.csv",
            "EUFDNAME;COMPUNIT;CMPCLASS;CMPCLASSP\r\nENERC;KJ;E;M\r\nPROT;G;P;M\r\nCHOAVL;G;C;M\r\nFAT;G;F;M\r\nFIBC;G;F;M\r\nNACL;MG;S;M\r\n"
                .into(),
        );
        f.insert("eufdname_FI.csv", "THSCODE;DESCRIPT;LANG\r\nENERC;energia;FI\r\n".into());
        f.insert("eufdname_EN.csv", "THSCODE;DESCRIPT;LANG\r\nENERC;energy;EN\r\n".into());
        f.insert(
            "component_value.csv",
            "FOODID;EUFDNAME;BESTLOC;ACQTYPE;METHTYPE;METHIND\r\n\
             1;ENERC;1698,30;S;S;M\r\n1;CHOAVL;99,9;S;S;M\r\n1;FAT;;S;S;M\r\n\
             606;ENERC;140,0;S;S;M\r\n606;PROT;3,5;S;S;M\r\n606;CHOAVL;4,8;S;S;M\r\n606;FAT;0,1;S;S;M\r\n606;NACL;100;S;S;M\r\n\
             11049;ENERC;560,0;S;S;M\r\n11049;PROT;12,5;S;S;M\r\n11049;FAT;9,0;S;S;M\r\n"
                .into(),
        );
        f.insert(
            "foodaddunit.csv",
            "FOODID;FOODUNIT;MASS\r\n1;DL;85,00\r\n1;RKL;12,00\r\n1;TL;4,00\r\n606;DL;103,00\r\n11049;KPL_M;60,00\r\n".into(),
        );
        f
    }

    /// The `foods.id` of a Fineli food.
    pub fn food_id(db: &Db, fineli_id: i64) -> i64 {
        db.conn.query_row("SELECT id FROM foods WHERE fineli_id = ?1", [fineli_id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn decodes_cp1252() {
        assert_eq!(decode_cp1252(b"HEDELM\xC4SOKERI \x80"), "HEDELMÄSOKERI €");
    }

    #[test]
    fn sentence_case_names() {
        assert_eq!(display_name("MAITO, RASVATON, D-VITAMIINIA"), "Maito, rasvaton, d-vitamiinia");
        assert_eq!(display_name("ÄYRÄMÖ"), "Äyrämö");
    }

    #[test]
    fn imports_sample_and_reimport_is_idempotent() {
        let mut db = Db::open_in_memory();
        let files = sample();
        assert!(needs_import(&db, &files).unwrap());
        let n = import(&mut db, &files).unwrap();
        assert_eq!(n, Imported { foods: 4, values: 10 }, "the empty value is skipped");
        assert!(!needs_import(&db, &files).unwrap());
        import(&mut db, &files).unwrap();
        let count = |sql: &str| -> i64 { db.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(count("SELECT count(*) FROM foods WHERE source = 'fineli'"), 4);
        assert_eq!(count("SELECT count(*) FROM food_values"), 10);
        assert_eq!(count("SELECT count(*) FROM food_units"), 5);
        let en: String =
            db.conn.query_row("SELECT name_en FROM foods WHERE fineli_id = 606", [], |r| r.get(0)).unwrap();
        assert_eq!(en, "MILK, SKIMMED");
    }

    /// The real embedded package parses and has the expected shape.
    #[test]
    fn embedded_package_is_valid() {
        let files = embedded().unwrap();
        assert_eq!(release(&files).unwrap(), "20.0");
        assert!(files["food.csv"].contains("1;SOKERI;FOOD"));
        assert!(rows(&files["food.csv"], 9).unwrap().count() > 4000);
        assert!(rows(&files["component_value.csv"], 6).unwrap().count() > 300_000);
        assert!(rows(&files["foodaddunit.csv"], 3).is_ok());
        assert!(rows(&files["foodname_EN.csv"], 3).is_ok());
    }
}
