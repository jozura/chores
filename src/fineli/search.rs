//! In-memory search over Fineli food names, for autocomplete.

use anyhow::Result;

use super::display_name;
use crate::db::Db;

#[derive(Clone, Debug, PartialEq)]
pub struct Food {
    pub id: i64,
    /// Finnish name in sentence case.
    pub name: String,
    /// English name in sentence case.
    pub name_en: String,
    /// A prepared dish rather than a basic ingredient.
    pub is_dish: bool,
    fi_lc: String,
    en_lc: String,
}

#[derive(Debug, Default)]
pub struct FoodIndex {
    foods: Vec<Food>,
}

impl FoodIndex {
    pub fn load(db: &Db) -> Result<Self> {
        let mut stmt = db.conn.prepare("SELECT id, name_fi, name_en, type FROM fineli_foods ORDER BY id")?;
        let foods = stmt
            .query_map([], |r| {
                let (fi, en): (String, String) = (r.get(1)?, r.get(2)?);
                Ok(Food {
                    id: r.get(0)?,
                    name: display_name(&fi),
                    name_en: display_name(&en),
                    is_dish: r.get::<_, String>(3)? == "DISH",
                    fi_lc: fi.to_lowercase(),
                    en_lc: en.to_lowercase(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(FoodIndex { foods })
    }

    pub fn is_empty(&self) -> bool {
        self.foods.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.foods.len()
    }

    /// Foods whose Finnish or English name contains every word of `query`, best first.
    /// See `score` for the order; then basic ingredients before dishes, shorter names first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&Food> {
        let q = query.trim().to_lowercase();
        let terms: Vec<&str> = q.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(Score, &Food)> = self
            .foods
            .iter()
            .filter_map(|f| {
                // Finnish matches rank before equally good English ones.
                let fi = score(&f.fi_lc, &q, &terms).map(|s| (s, 0));
                let en = score(&f.en_lc, &q, &terms).map(|s| (s, 1));
                let best = match (fi, en) {
                    (Some(a), Some(b)) => a.min(b),
                    (a, b) => a.or(b)?,
                };
                Some((best, f))
            })
            .collect();
        hits.sort_by(|(sa, a), (sb, b)| {
            sa.cmp(sb).then(a.is_dish.cmp(&b.is_dish)).then(a.name.len().cmp(&b.name.len())).then(a.name.cmp(&b.name))
        });
        hits.into_iter().take(limit).map(|(_, f)| f).collect()
    }
}

/// Lower is better: (tier, number of terms that are not a whole word), plus language.
type Score = ((u8, usize), u8);

/// How well `text` matches. Tiers: 0 the name starts with the query as whole words
/// ("maito" → "maito, rasvaton"); 1 it starts with the query ("maito" → "maitojauhe");
/// 2 every term starts a word; 3 every term occurs somewhere. `None` if some term is missing.
fn score(text: &str, q: &str, terms: &[&str]) -> Option<(u8, usize)> {
    if !terms.iter().all(|t| text.contains(t)) {
        return None;
    }
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let tier = if text.starts_with(q) && !text[q.len()..].starts_with(char::is_alphanumeric) {
        0
    } else if text.starts_with(q) {
        1
    } else if terms.iter().all(|t| words.iter().any(|w| w.starts_with(t))) {
        2
    } else {
        3
    };
    let partial = terms.iter().filter(|t| !words.contains(t)).count();
    Some((tier, partial))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fineli::{import, tests::sample};

    fn index() -> FoodIndex {
        let mut db = Db::open_in_memory();
        import(&mut db, &sample()).unwrap();
        FoodIndex::load(&db).unwrap()
    }

    fn names(idx: &FoodIndex, q: &str) -> Vec<String> {
        idx.search(q, 10).into_iter().map(|f| f.name.clone()).collect()
    }

    #[test]
    fn searches_finnish_and_english() {
        let idx = index();
        assert_eq!(idx.len(), 4);
        assert_eq!(names(&idx, "maito"), ["Maito, rasvaton, d-vitamiinia 1 ug", "Lettu, maito"]);
        assert_eq!(names(&idx, "skimmed"), ["Maito, rasvaton, d-vitamiinia 1 ug"]);
        assert_eq!(names(&idx, "SUG"), ["Sokeri"]);
        assert_eq!(names(&idx, "rasvaton maito"), ["Maito, rasvaton, d-vitamiinia 1 ug"]);
        assert!(names(&idx, "").is_empty());
        assert!(names(&idx, "xyz").is_empty());
    }

    #[test]
    fn whole_words_rank_first() {
        let foods = |names: &[&str]| FoodIndex {
            foods: names
                .iter()
                .enumerate()
                .map(|(i, n)| Food {
                    id: i as i64,
                    name: n.to_string(),
                    name_en: String::new(),
                    is_dish: false,
                    fi_lc: n.to_lowercase(),
                    en_lc: String::new(),
                })
                .collect(),
        };
        let idx = foods(&["Maitohorsma, verso", "Maitojauhe, rasvaton", "Maito, rasvaton, d-vitamiinia 1 ug"]);
        assert_eq!(names(&idx, "maito")[0], "Maito, rasvaton, d-vitamiinia 1 ug");
        assert_eq!(names(&idx, "rasvaton maito")[0], "Maito, rasvaton, d-vitamiinia 1 ug");
        assert_eq!(names(&idx, "maitoj"), ["Maitojauhe, rasvaton"]);
    }

    #[test]
    fn ingredients_rank_before_dishes() {
        let idx = index();
        // Both contain a word starting with "ma"; the basic food comes first.
        assert_eq!(names(&idx, "ma")[0], "Maito, rasvaton, d-vitamiinia 1 ug");
        let f = &idx.search("lettu", 1)[0];
        assert!(f.is_dish);
        assert_eq!(f.name_en, "Pancake");
    }
}
