//! Import of the JSON data file used by earlier versions (`~/.chores.json`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::NaiveDateTime;
use serde::Deserialize;

use super::db::{insert_chore, insert_completion};
use super::model::{Chore, DEFAULT_PRIORITY, STAMP_FORMAT, parse_date, parse_priority};
use crate::db::Db;

pub fn legacy_json_path() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".chores.json"))
}

#[derive(Deserialize)]
struct JsonFile {
    #[serde(default)]
    chores: Vec<JsonChore>,
    #[serde(default)]
    completed: Vec<JsonDone>,
}

#[derive(Deserialize)]
struct JsonChore {
    id: u64,
    name: String,
    #[serde(default)]
    description: String,
    due: Option<String>,
    #[serde(default = "default_priority")]
    priority: u8,
    repeat: Option<String>,
}

#[derive(Deserialize)]
struct JsonDone {
    chore: JsonChore,
    completed_at: String,
}

fn default_priority() -> u8 {
    DEFAULT_PRIORITY
}

impl JsonChore {
    fn to_chore(&self) -> Result<Chore> {
        let due = match &self.due {
            Some(s) => Some(parse_date(s).with_context(|| format!("{:?}: invalid due date {s:?}", self.name))?),
            None => None,
        };
        let repeat = match &self.repeat {
            Some(s) => Some(s.parse().with_context(|| format!("{:?}: invalid repeat {s:?}", self.name))?),
            None => None,
        };
        let Some(priority) = parse_priority(&self.priority.to_string()) else {
            bail!("{:?}: invalid priority {}", self.name, self.priority);
        };
        Ok(Chore { id: 0, name: self.name.clone(), instructions: self.description.clone(), due, priority, repeat })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub chores: usize,
    pub completions: usize,
}

impl std::fmt::Display for Imported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = |n: usize| if n == 1 { "" } else { "s" };
        write!(f, "{} chore{} and {} completion{}", self.chores, s(self.chores), self.completions, s(self.completions))
    }
}

/// Adds the chores and completion history from a JSON data file to the database.
/// Everything is imported in one transaction: on error nothing is changed.
pub fn import_json(db: &mut Db, path: &Path) -> Result<Imported> {
    let data = fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let file: JsonFile = serde_json::from_str(&data).context("file is not valid chores JSON")?;

    db.transaction(|tx| {
        // Old id -> new id.
        let mut ids: HashMap<u64, i64> = HashMap::new();
        for c in &file.chores {
            ids.insert(c.id, insert_chore(tx, &c.to_chore()?, "active")?);
        }
        for d in &file.completed {
            let chore = d.chore.to_chore()?;
            // A completed one-off chore only exists in its completion records.
            let chore_id = match ids.get(&d.chore.id) {
                Some(&id) => id,
                None => {
                    let id = insert_chore(tx, &chore, "done")?;
                    ids.insert(d.chore.id, id);
                    id
                }
            };
            let at = NaiveDateTime::parse_from_str(&d.completed_at, STAMP_FORMAT)
                .with_context(|| format!("invalid completion time {:?}", d.completed_at))?;
            insert_completion(tx, chore_id, at, chore.due)?;
        }
        Ok(Imported { chores: file.chores.len(), completions: file.completed.len() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_active_chores_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chores.json");
        fs::write(
            &path,
            r#"{
              "version": 1, "next_id": 4,
              "chores": [{"id": 1, "name": "Vacuum", "description": "Hall", "due": "2026-12-21",
                          "priority": 80, "repeat": "1w"}],
              "completed": [
                {"chore": {"id": 1, "name": "Vacuum", "description": "Hall", "due": "2026-12-10",
                           "priority": 80, "repeat": "1w"}, "completed_at": "2026-12-14 00:57"},
                {"chore": {"id": 2, "name": "Oven", "description": "", "due": null,
                           "priority": 50, "repeat": null}, "completed_at": "2026-12-14 00:56"}
              ]
            }"#,
        )
        .unwrap();
        let mut db = Db::open_in_memory();
        assert_eq!(import_json(&mut db, &path).unwrap(), Imported { chores: 1, completions: 2 });

        let s = db.load_chores().unwrap();
        assert_eq!(s.chores.len(), 1);
        assert_eq!(s.chores[0].instructions, "Hall", "old descriptions become instructions");
        let mut done: Vec<_> = s.done.iter().map(|d| (d.chore.name.as_str(), d.chore.due)).collect();
        done.sort();
        assert_eq!(done, [("Oven", None), ("Vacuum", parse_date("2026-12-10"))]);
    }

    #[test]
    fn bad_file_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chores.json");
        fs::write(
            &path,
            r#"{"chores": [{"id": 1, "name": "ok"}, {"id": 2, "name": "bad", "due": "2026-02-30"}]}"#,
        )
        .unwrap();
        let mut db = Db::open_in_memory();
        assert!(import_json(&mut db, &path).is_err());
        assert!(db.load_chores().unwrap().chores.is_empty());
    }
}
