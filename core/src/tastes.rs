//! What you like: genres and artists you picked (from MusicBrainz's own lists), and genres
//! found from what you play (the MusicBrainz genres of the artists you play most, weighed by
//! how much you play them; one-offs left out). Kept here, in your files, and in the export.
//! What it's for: songs to suggest (`for_you`: artists of those genres, by MusicBrainz's
//! tags, and artists like the ones you picked, by ListenBrainz), found and played by the
//! player's own search. No login anywhere, nothing from YouTube's feed.

use crate::mb::{self, enc, quote, AGENT};
use crate::similar;
use crate::store;
use crate::track::Track;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Taste {
    /// "genre" or "artist"
    pub kind: String,
    pub name: String,
    /// an artist's MusicBrainz id
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbid: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tastes {
    #[serde(default)]
    pub picked: Vec<Taste>,
    /// found genres you took away
    #[serde(default)]
    pub hidden: Vec<String>,
    /// the question was asked once (first start)
    #[serde(default)]
    pub asked: bool,
    /// artists you took away yourself: not picked again from what you follow or play
    #[serde(default)]
    pub dropped: Vec<String>,
}

fn file() -> std::path::PathBuf {
    store::state_dir().join("tastes.json")
}

impl Tastes {
    pub fn load() -> Self {
        store::load(&file())
    }
    pub fn save(&self) {
        store::save(&file(), self);
    }
    /// a taste added (once)
    pub fn add(&mut self, t: Taste) {
        self.hidden.retain(|h| !h.eq_ignore_ascii_case(&t.name));
        if t.kind == "artist" {
            self.dropped.retain(|d| !d.eq_ignore_ascii_case(&t.name));
        }
        if !self.picked.iter().any(|p| p.kind == t.kind && p.name.eq_ignore_ascii_case(&t.name)) {
            self.picked.push(t);
        }
    }
    /// artists you follow or play most (here or on an account), picked: not the ones you took
    /// away yourself. Whether any was new
    pub fn take_in(&mut self, artists: &[(String, Option<String>)]) -> bool {
        let mut any = false;
        for (name, mbid) in artists {
            let name = name.trim();
            if name.is_empty() || self.dropped.iter().any(|d| d.eq_ignore_ascii_case(name)) {
                continue;
            }
            match self.picked.iter_mut().find(|p| p.kind == "artist" && p.name.eq_ignore_ascii_case(name)) {
                Some(p) => {
                    if p.mbid.is_none() && mbid.is_some() {
                        p.mbid = mbid.clone();
                        any = true;
                    }
                }
                None => {
                    self.picked.push(Taste { kind: "artist".into(), name: name.to_string(), mbid: mbid.clone() });
                    any = true;
                }
            }
        }
        any
    }
    /// an artist taken away (not picked again by itself)
    pub fn drop_artist(&mut self, name: &str) {
        self.picked.retain(|p| !(p.kind == "artist" && p.name.eq_ignore_ascii_case(name)));
        if !self.dropped.iter().any(|d| d.eq_ignore_ascii_case(name)) {
            self.dropped.push(name.trim().to_string());
        }
    }
    /// an artist no longer followed: no longer picked (they may be picked again)
    pub fn unpick_artist(&mut self, name: &str) {
        self.picked.retain(|p| !(p.kind == "artist" && p.name.eq_ignore_ascii_case(name)));
    }
    /// another file's added to these: nothing taken away
    pub fn absorb(&mut self, other: &Tastes) {
        for t in &other.picked {
            self.add(t.clone());
        }
        for h in &other.hidden {
            if !self.hidden.iter().any(|x| x.eq_ignore_ascii_case(h)) {
                self.hidden.push(h.clone());
            }
        }
        for d in &other.dropped {
            if !self.dropped.iter().any(|x| x.eq_ignore_ascii_case(d)) {
                self.dropped.push(d.clone());
            }
        }
        self.asked |= other.asked;
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// all of MusicBrainz's genres (about 2200 names), fetched once and kept
pub fn genres() -> Vec<String> {
    let path = store::state_dir().join("genres.txt");
    if let Ok(text) = std::fs::read_to_string(&path)
        && text.lines().count() > 100
    {
        return text.lines().map(str::to_string).collect();
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let Ok(text) = agent.get("https://musicbrainz.org/ws/2/genre/all?fmt=txt").header("User-Agent", AGENT).call().and_then(|mut r| r.body_mut().read_to_string()) else {
        return Vec::new();
    };
    let _ = std::fs::create_dir_all(store::state_dir());
    let _ = std::fs::write(&path, &text);
    text.lines().map(str::to_string).collect()
}

/// the genres with these letters in them: the ones starting with them first
pub fn genres_matching(all: &[String], query: &str, how_many: usize) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut starts: Vec<&String> = all.iter().filter(|g| g.starts_with(&q)).collect();
    let mut inside: Vec<&String> = all.iter().filter(|g| !g.starts_with(&q) && g.contains(&q)).collect();
    starts.sort_by_key(|g| g.len());
    inside.sort_by_key(|g| g.len());
    starts.into_iter().chain(inside).take(how_many).cloned().collect()
}

/// artists by that name on MusicBrainz: each a taste, and a word on who it is
pub fn artists_matching(query: &str, how_many: usize) -> Result<Vec<(Taste, String)>, String> {
    if query.trim().len() < 2 {
        return Ok(Vec::new());
    }
    let url = format!("https://musicbrainz.org/ws/2/artist?query={}&limit={how_many}&fmt=json", enc(&format!("artist:{}", quote(query))));
    let v = mb::get(&url)?;
    Ok(v["artists"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|x| x["score"].as_u64().unwrap_or(0) >= 60)
                .filter_map(|x| {
                    let name = x["name"].as_str()?.to_string();
                    let about = [x["disambiguation"].as_str().unwrap_or(""), x["country"].as_str().unwrap_or("")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                    Some((Taste { kind: "artist".into(), name, mbid: x["id"].as_str().map(str::to_string) }, about))
                })
                .collect()
        })
        .unwrap_or_default())
}

/// a name made plain for comparing: lowercase, letters and digits only, no leading "the"
fn plain(name: &str) -> String {
    let l = name.to_lowercase();
    let l = l.strip_prefix("the ").unwrap_or(&l);
    l.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// an artist's MusicBrainz id from their name: the same name first (as a phrase, then as
/// plain words, for names like "Emerson, Lake & Palmer"), else a sure match
pub fn resolve(name: &str) -> Option<String> {
    // (kept: a found one for good, a not-found one for a day)
    let path = store::state_dir().join("artist-ids.json");
    let mut kept: HashMap<String, (Option<String>, u64)> = store::load(&path);
    let want = plain(name);
    if let Some((id, at)) = kept.get(&want)
        && (id.is_some() || now().saturating_sub(*at) < 24 * 3600)
    {
        return id.clone();
    }
    let pick = |v: &serde_json::Value| -> Option<String> {
        let a = v["artists"].as_array()?;
        a.iter()
            .find(|x| x["name"].as_str().is_some_and(|n| plain(n) == want) || x["aliases"].as_array().is_some_and(|al| al.iter().any(|y| y["name"].as_str().is_some_and(|n| plain(n) == want))))
            .or_else(|| a.iter().find(|x| x["score"].as_u64().unwrap_or(0) >= 95))
            .and_then(|x| x["id"].as_str().map(str::to_string))
    };
    let phrase = format!("https://musicbrainz.org/ws/2/artist?query={}&limit=5&fmt=json", enc(&format!("artist:{}", quote(name))));
    let first = mb::get(&phrase).ok()?;
    let id = match pick(&first) {
        Some(id) => Some(id),
        None => {
            let words: String = name.chars().map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' }).collect();
            let loose = format!("https://musicbrainz.org/ws/2/artist?query={}&limit=5&fmt=json", enc(words.trim()));
            pick(&mb::get(&loose).ok()?)
        }
    };
    // (read again: another thread may have kept more meanwhile)
    kept = store::load(&path);
    kept.insert(want, (id.clone(), now()));
    store::save(&path, &kept);
    id
}

/// the picked artists without a MusicBrainz id given one (one question a second); true
/// when any was found
pub fn fill_ids(t: &mut Tastes) -> bool {
    let mut any = false;
    for p in t.picked.iter_mut().filter(|p| p.kind == "artist" && p.mbid.is_none()) {
        if let Some(id) = resolve(&p.name) {
            p.mbid = Some(id);
            any = true;
        }
    }
    any
}

#[derive(Default, Serialize, Deserialize)]
struct Genres(HashMap<String, (u64, Vec<(String, u64)>)>);

/// an artist's genres on MusicBrainz, with how many people tagged each; kept a month
pub fn artist_genres(mbid: &str) -> Vec<(String, u64)> {
    let path = store::state_dir().join("artist-genres.json");
    let mut cache: Genres = store::load(&path);
    if let Some((at, g)) = cache.0.get(mbid)
        && now().saturating_sub(*at) < 30 * 24 * 3600
    {
        return g.clone();
    }
    let Ok(v) = mb::get(&format!("https://musicbrainz.org/ws/2/artist/{mbid}?inc=genres&fmt=json")) else { return Vec::new() };
    let g: Vec<(String, u64)> = v["genres"].as_array().map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["count"].as_u64().unwrap_or(1)))).collect()).unwrap_or_default();
    cache.0.insert(mbid.to_string(), (now(), g.clone()));
    store::save(&path, &cache);
    g
}

/// the genres you play: each artist's genres (MusicBrainz) weighed by how many of their
/// songs you played and how sure the tags are; a genre needs at least two songs behind it.
/// The best few, without the ones you took away
pub fn found(history: &[Track], known: &mb::Cache, hidden: &[String], how_many: usize) -> Vec<String> {
    let mut plays: Vec<(String, usize)> = Vec::new();
    for t in history.iter().filter(|t| t.kind.is_none()) {
        let id = t.mb_artist.clone().or_else(|| known.get(t).and_then(|f| f.as_ref()).map(|f| f.artist_id.clone()).filter(|i| !i.is_empty()));
        if let Some(id) = id {
            match plays.iter_mut().find(|(i, _)| *i == id) {
                Some(p) => p.1 += 1,
                None => plays.push((id, 1)),
            }
        }
    }
    plays.sort_by_key(|p| std::cmp::Reverse(p.1));
    let mut score: HashMap<String, (f64, usize)> = HashMap::new();
    for (id, n) in plays.iter().take(8) {
        let g = artist_genres(id);
        let top = g.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f64;
        for (name, count) in g {
            let e = score.entry(name).or_default();
            e.0 += *n as f64 * count as f64 / top;
            e.1 += n;
        }
    }
    let mut list: Vec<(String, f64)> = score.into_iter().filter(|(name, (_, songs))| *songs >= 2 && !hidden.iter().any(|h| h.eq_ignore_ascii_case(name))).map(|(n, (s, _))| (n, s)).collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    list.into_iter().take(how_many).map(|(n, _)| n).collect()
}

/// albums MusicBrainz tags with this genre, or first out in this year, or both (fifty at
/// most): each its title and whose it is. For looking around by genre and by year
pub fn albums(genre: Option<&str>, year: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let mut parts = vec!["primarytype:album".to_string()];
    if let Some(g) = genre.filter(|g| !g.trim().is_empty()) {
        parts.push(format!("tag:{}", crate::mb::quote(g.trim())));
    }
    if let Some(y) = year.filter(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit())) {
        parts.push(format!("firstreleasedate:{y}"));
    }
    if parts.len() == 1 {
        return Ok(Vec::new());
    }
    let url = format!("https://musicbrainz.org/ws/2/release-group?query={}&limit=50&fmt=json", crate::mb::enc(&parts.join(" AND ")));
    let v = mb::get(&url)?;
    Ok(v["release-groups"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let title = x["title"].as_str()?.to_string();
                    let artist = x["artist-credit"].as_array()?.first()?["name"].as_str()?.to_string();
                    (artist != "Various Artists").then_some((title, artist))
                })
                .collect()
        })
        .unwrap_or_default())
}

/// artists MusicBrainz has under a genre (its tag), the best matches first
pub fn genre_artists(genre: &str, how_many: usize) -> Vec<String> {
    let url = format!("https://musicbrainz.org/ws/2/artist?query={}&limit={how_many}&fmt=json", enc(&format!("tag:{}", quote(genre))));
    let Ok(v) = mb::get(&url) else { return Vec::new() };
    v["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// artists for these tastes: for each genre, artists MusicBrainz tags with it (a few,
/// different ones each day); for each artist picked, ListenBrainz's artists like them.
/// Names you've played are left out
pub fn for_you(genres: &[String], artists: &[Taste], played: &[String], how_many: usize) -> Vec<String> {
    let day = (now() / 86_400) as usize;
    let mut out: Vec<String> = Vec::new();
    let fresh = |n: &str, out: &Vec<String>| !played.iter().any(|p| p.eq_ignore_ascii_case(n)) && !out.iter().any(|o| o.eq_ignore_ascii_case(n));
    for g in genres.iter().take(4) {
        let url = format!("https://musicbrainz.org/ws/2/artist?query={}&limit=25&fmt=json", enc(&format!("tag:{}", quote(g))));
        let Ok(v) = mb::get(&url) else { continue };
        let names: Vec<String> = v["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default();
        if names.is_empty() {
            continue;
        }
        for k in 0..3 {
            let n = &names[(day * 3 + k) % names.len()];
            if fresh(n, &out) {
                out.push(n.clone());
            }
        }
    }
    for a in artists.iter().filter_map(|a| a.mbid.as_ref()).take(4) {
        for s in similar::artists(a).unwrap_or_default().into_iter().take(3) {
            if fresh(&s.name, &out) {
                out.push(s.name);
            }
        }
    }
    out.truncate(how_many);
    out
}

#[cfg(test)]
mod picked_tests {
    use super::*;

    #[test]
    fn followed_artists_are_picked_unless_taken_away() {
        let mut t = Tastes::default();
        assert!(t.take_in(&[("Tim Hecker".into(), None), ("Grouper".into(), Some("id".into()))]));
        assert_eq!(t.picked.len(), 2);
        assert!(!t.take_in(&[("tim hecker".into(), None)]));
        t.drop_artist("Grouper");
        assert!(!t.take_in(&[("Grouper".into(), None)]));
        assert_eq!(t.picked.len(), 1);
        t.add(Taste { kind: "artist".into(), name: "Grouper".into(), mbid: None });
        assert!(t.dropped.is_empty());
    }
}
