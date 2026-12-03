//! Headphone correction from AutoEq (Jaakko Pasanen's project, MIT): its published profiles,
//! each a preamp and up to ten filters worked out from someone's measurement of that headphone
//! (oratory1990, crinacle, Rtings and others) to bring it to the Harman target. Its index of
//! them is read once and kept; a profile is fetched when picked. Nothing here is our own
//! tuning: the numbers are theirs, applied as they give them.

use serde::{Deserialize, Serialize};

const BASE: &str = "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub kind: Kind,
    pub hz: f32,
    pub db: f32,
    pub q: f32,
}

/// one headphone's profile, as picked
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub name: String,
    /// who measured it
    pub by: String,
    /// "over-ear", "in-ear" or "earbud"
    #[serde(default)]
    pub form: String,
    pub preamp_db: f32,
    pub filters: Vec<Filter>,
}

/// a line of AutoEq's index
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub by: String,
    path: String,
}

impl Entry {
    /// "over-ear", "in-ear" or "earbud": the folder AutoEq keeps it in says
    pub fn form(&self) -> &'static str {
        let folder = self.path.split('/').nth(1).unwrap_or("");
        if folder.ends_with("over-ear") {
            "over-ear"
        } else if folder.ends_with("in-ear") {
            "in-ear"
        } else if folder.ends_with("earbud") {
            "earbud"
        } else {
            ""
        }
    }
}

/// AutoEq's `results/INDEX.md`: `- [name](./path) by who [on which rig]`
pub fn parse_index(md: &str) -> Vec<Entry> {
    md.lines()
        .filter_map(|l| {
            let l = l.strip_prefix("- [")?;
            let (name, rest) = l.split_once("](./")?;
            let cut = rest.rfind(") by ")?;
            Some(Entry { name: name.to_string(), by: rest[cut + 5..].trim().to_string(), path: rest[..cut].to_string() })
        })
        .collect()
}

/// its `ParametricEQ.txt` (Equalizer APO's words): `Preamp: -5.6 dB`, then
/// `Filter 1: ON LSC Fc 105 Hz Gain -2.7 dB Q 0.70` (PK a bell, LSC and HSC shelves)
pub fn parse(text: &str) -> Option<(f32, Vec<Filter>)> {
    let mut preamp = 0.0;
    let mut filters = Vec::new();
    for line in text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.first() == Some(&"Preamp:") {
            preamp = w.get(1)?.parse().ok()?;
        } else if w.first() == Some(&"Filter") && w.get(2) == Some(&"ON") {
            let kind = match *w.get(3)? {
                "PK" => Kind::Peak,
                "LSC" | "LS" => Kind::LowShelf,
                "HSC" | "HS" => Kind::HighShelf,
                _ => return None,
            };
            let after = |word: &str| w.iter().position(|x| *x == word).and_then(|i| w.get(i + 1)).and_then(|v| v.parse::<f32>().ok());
            filters.push(Filter { kind, hz: after("Fc")?, db: after("Gain")?, q: after("Q").unwrap_or(0.7) });
        }
    }
    (!filters.is_empty()).then_some((preamp, filters))
}

/// the index: the copy kept (a month at most), or fetched and kept
pub fn index() -> Result<Vec<Entry>, String> {
    let file = crate::store::state_dir().join("headphones-index.md");
    let fresh = std::fs::metadata(&file).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() < 30 * 86400);
    if !fresh {
        match ureq::get(&format!("{BASE}/INDEX.md")).call().map_err(|e| e.to_string()).and_then(|mut r| r.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|e| e.to_string())) {
            Ok(text) if !parse_index(&text).is_empty() => {
                let _ = std::fs::write(&file, text);
            }
            Ok(_) => {}
            Err(e) if !file.exists() => return Err(e),
            Err(_) => {}
        }
    }
    let list = parse_index(&std::fs::read_to_string(&file).map_err(|e| e.to_string())?);
    if list.is_empty() { Err("the list is empty".into()) } else { Ok(list) }
}

/// those with every word asked for in their name, oratory1990's
/// first as AutoEq's own page puts them
pub fn find<'a>(list: &'a [Entry], words: &str, most: usize) -> Vec<&'a Entry> {
    let words: Vec<String> = words.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<&Entry> = list
        .iter()
        .filter(|e| {
            let hay = e.name.to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    found.sort_by_key(|e| (e.name.len(), e.name.clone(), e.by != "oratory1990"));
    found.truncate(most);
    found
}

/// that headphone's profile, fetched
pub fn fetch(e: &Entry) -> Result<Correction, String> {
    let last = e.path.rsplit('/').next().unwrap_or("");
    let url = format!("{BASE}/{}/{last}%20ParametricEQ.txt", e.path);
    let text = ureq::get(&url).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let (preamp_db, filters) = parse(&text).ok_or("not a profile")?;
    Ok(Correction { name: e.name.clone(), by: e.by.clone(), form: e.form().to_string(), preamp_db, filters })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_lines() {
        let md = "# Index\n\n- [AKG K371](./oratory1990/over-ear/AKG%20K371) by oratory1990\n- [AKG K371 (Brainwavz oval earpads)](./oratory1990/over-ear/AKG%20K371%20(Brainwavz%20oval%20earpads)) by oratory1990\n- [Sennheiser Momentum 4 Wireless](./Rtings/Bruel%20&%20Kjaer%205128%20over-ear/Sennheiser%20Momentum%204%20Wireless) by Rtings on Bruel & Kjaer 5128\n";
        let list = parse_index(md);
        assert_eq!(list.len(), 3);
        assert_eq!(list[1].name, "AKG K371 (Brainwavz oval earpads)");
        assert_eq!(list[1].path, "oratory1990/over-ear/AKG%20K371%20(Brainwavz%20oval%20earpads)");
        assert_eq!(list[2].by, "Rtings on Bruel & Kjaer 5128");
        assert_eq!(list[2].form(), "over-ear");
        let found = find(&list, "k371 akg", 10);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "AKG K371");
        assert!(find(&list, "", 10).is_empty());
    }

    #[test]
    fn a_profile() {
        // AutoEq's own file for the AKG K371 (oratory1990's measurement)
        let text = "Preamp: -5.6 dB\nFilter 1: ON LSC Fc 105 Hz Gain -2.7 dB Q 0.70\nFilter 2: ON PK Fc 182 Hz Gain -2.3 dB Q 1.23\nFilter 3: ON PK Fc 4038 Hz Gain 5.0 dB Q 3.60\nFilter 6: ON HSC Fc 10000 Hz Gain 2.4 dB Q 0.70\n";
        let (preamp, filters) = parse(text).unwrap();
        assert_eq!(preamp, -5.6);
        assert_eq!(filters.len(), 4);
        assert_eq!(filters[0], Filter { kind: Kind::LowShelf, hz: 105.0, db: -2.7, q: 0.7 });
        assert_eq!(filters[2], Filter { kind: Kind::Peak, hz: 4038.0, db: 5.0, q: 3.6 });
        assert_eq!(filters[3].kind, Kind::HighShelf);
        assert!(parse("nothing").is_none());
    }
}
