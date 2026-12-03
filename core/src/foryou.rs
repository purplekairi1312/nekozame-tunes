//! For you, made from what you picked: your artists grouped by their MusicBrainz genres (a
//! shelf for each genre at least three of them have among their top three), "because you
//! like" one of them, and a mood or two when their tags say so. Each shelf is your artists and
//! the ones ListenBrainz finds like them whose own top genres include the shelf's, never a
//! genre's generic best-known names. What's here is the plan (artists per shelf); the player finds
//! their songs. Answers are kept like MusicBrainz's.

use crate::mb;
use crate::similar;
use crate::store;
use crate::tastes::Taste;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// a genre's name (MusicBrainz's)
    Genre,
    /// a mood: "dark", "melancholic", "atmospheric", "energetic", "calm"
    Mood,
    /// because you like this artist
    Because,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shelf {
    pub kind: Kind,
    /// the genre, the mood or the artist
    pub title: String,
    /// its artists, in the order to play from: yours and like yours, taken in turn
    pub artists: Vec<String>,
    /// which of them you picked
    pub yours: Vec<String>,
}

/// the moods and the MusicBrainz tags that say them
const MOODS: &[(&str, &[&str])] = &[
    ("dark", &["dark", "gloomy", "darkwave", "dark ambient"]),
    ("melancholic", &["melancholic", "melancholy", "sad", "depressive"]),
    ("atmospheric", &["atmospheric", "ethereal", "dreamy", "hypnotic"]),
    ("energetic", &["energetic", "aggressive", "heavy", "noisy", "fast"]),
    ("calm", &["calm", "chill", "mellow", "relaxing", "peaceful", "soft"]),
];

/// genres too wide to be a shelf of their own
const WIDE: &[&str] = &["rock", "pop", "electronic", "alternative", "metal", "pop rock", "indie", "dance", "experimental"];

/// how widely an artist is listened to: ListenBrainz's count of its listeners (all time),
/// kept a month; 0 when unknown
pub fn popularity(mbid: &str) -> u64 {
    #[derive(Default, Serialize, Deserialize)]
    struct Pop(HashMap<String, (u64, u64)>);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let path = store::state_dir().join("artist-listeners.json");
    let mut cache: Pop = store::load(&path);
    if let Some((at, n)) = cache.0.get(mbid)
        && now.saturating_sub(*at) < 30 * 86_400
    {
        return *n;
    }
    let url = format!("https://api.listenbrainz.org/1/stats/artist/{mbid}/listeners?range=all_time");
    let Ok(v) = crate::lb::get(&url) else { return 0 };
    let n = v["payload"]["total_user_count"].as_u64().unwrap_or(0);
    cache.0.insert(mbid.to_string(), (now, n));
    store::save(&path, &cache);
    n
}

/// very widely listened to (a shelf takes at most two of them)
const FAMOUS: u64 = 15_000;

/// ListenBrainz's likeness made fairer to the lesser known: divided by the square root of how
/// many listen to them
fn damped(score: f64, listeners: u64) -> f64 {
    score / ((listeners as f64) + 200.0).sqrt()
}

/// the best of these (name, id, likeness), damped by popularity, at most two famous ones
fn pick_like(cands: Vec<(String, String, f64)>, how_many: usize, ok: impl Fn(&str) -> bool) -> Vec<String> {
    let mut scored: Vec<(String, f64, bool)> = cands
        .into_iter()
        .take(25)
        .map(|(name, id, score)| {
            let p = popularity(&id);
            (name, damped(score, p), p > FAMOUS)
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = Vec::new();
    let mut famous = 0;
    for (name, _, big) in scored {
        if out.len() == how_many {
            break;
        }
        if big && famous >= 2 {
            continue;
        }
        if !ok(&name) {
            continue;
        }
        famous += big as usize;
        out.push(name);
    }
    out
}

/// a name made plain to compare: lowercase letters and digits, no leading "the"
pub fn same_name(name: &str) -> String {
    let l = name.to_lowercase();
    let l = l.strip_prefix("the ").unwrap_or(&l);
    l.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn day() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

/// the same order all day, a new one tomorrow
fn shuffle<T>(v: &mut [T], seed: u64) {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

/// names with how many people gave each
type Counted = Vec<(String, u64)>;

/// an artist's (when asked, genres, tags)
#[derive(Default, Serialize, Deserialize)]
struct Tags(HashMap<String, (u64, Counted, Counted)>);

fn tags_file() -> std::path::PathBuf {
    store::state_dir().join("artist-tags.json")
}

/// an artist's genres and tags on MusicBrainz (with how many people gave each), kept a month
pub fn artist_tags(mbid: &str) -> (Counted, Counted) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut cache: Tags = store::load(&tags_file());
    if let Some((at, g, t)) = cache.0.get(mbid)
        && now.saturating_sub(*at) < 30 * 86_400
    {
        return (g.clone(), t.clone());
    }
    let Ok(v) = mb::get(&format!("https://musicbrainz.org/ws/2/artist/{mbid}?inc=genres+tags&fmt=json")) else { return (Vec::new(), Vec::new()) };
    let list = |k: &str| -> Vec<(String, u64)> { v[k].as_array().map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_lowercase(), x["count"].as_u64().unwrap_or(1)))).collect()).unwrap_or_default() };
    let (g, t) = (list("genres"), list("tags"));
    cache.0.insert(mbid.to_string(), (now, g.clone(), t.clone()));
    store::save(&tags_file(), &cache);
    (g, t)
}

/// an artist's own top three MusicBrainz genres
pub fn top_genres(mbid: &str) -> Vec<String> {
    main_genres(&artist_tags(mbid).0)
}

/// an artist's main genres: their top three, by how many people gave them (a genre merely
/// present doesn't make it theirs)
fn main_genres(g: &[(String, u64)]) -> Vec<String> {
    let mut g = g.to_vec();
    g.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top = g.first().map(|x| x.1).unwrap_or(0);
    g.into_iter().filter(|x| x.1 * 3 >= top).take(3).map(|x| x.0).collect()
}

/// "Because you like X" shelves for a few of your artists (others each day): ListenBrainz's
/// artists like them that you didn't pick. Quick (no MusicBrainz questions)
pub fn because(picked: &[Taste], how_many: usize) -> Vec<Shelf> {
    let mut with_id: Vec<&Taste> = picked.iter().filter(|t| t.kind == "artist" && t.mbid.is_some()).collect();
    shuffle(&mut with_id, day());
    // the less famous of yours first: the shelves rotate through all of them, not only the
    // biggest names
    with_id.sort_by_key(|t| popularity(t.mbid.as_deref().unwrap_or("")) > FAMOUS);
    let mine: HashSet<String> = picked.iter().map(|t| same_name(&t.name)).collect();
    let mut out = Vec::new();
    for t in with_id {
        // this artist's own similar ones, no pooled list
        let cands: Vec<(String, String, f64)> = similar::artists(t.mbid.as_deref().unwrap_or("")).unwrap_or_default().into_iter().filter(|a| !mine.contains(&same_name(&a.name))).map(|a| (a.name, a.mbid, a.score)).collect();
        let like = pick_like(cands, 10, |_| true);
        if like.len() >= 5 {
            out.push(Shelf { kind: Kind::Because, title: t.name.clone(), artists: like, yours: Vec::new() });
        }
        if out.len() == how_many {
            break;
        }
    }
    out
}

/// the genre shelves and the mood ones: your artists grouped by genre (MusicBrainz asked
/// about each once a month, one a second: slow the first time), each shelf with the artists
/// ListenBrainz finds like them that share its genre
pub fn shelves(picked: &[Taste], max_genres: usize) -> Vec<Shelf> {
    let mut all = Vec::new();
    shelves_each(picked, max_genres, |s| all.push(s));
    all
}

/// the same, each shelf handed over as soon as it's made (the first come quickly)
pub fn shelves_each(picked: &[Taste], max_genres: usize, mut each: impl FnMut(Shelf)) {
    let artists: Vec<&Taste> = picked.iter().filter(|t| t.kind == "artist" && t.mbid.is_some()).collect();
    let mut genres_of: HashMap<String, Vec<String>> = HashMap::new();
    let mut moods_of: HashMap<String, Vec<&str>> = HashMap::new();
    for a in &artists {
        let (g, t) = artist_tags(a.mbid.as_deref().unwrap_or(""));
        genres_of.insert(a.name.clone(), main_genres(&g));
        let mut moods = Vec::new();
        for (mood, words) in MOODS {
            if t.iter().chain(g.iter()).any(|(n, _)| words.contains(&n.as_str())) {
                moods.push(*mood);
            }
        }
        moods_of.insert(a.name.clone(), moods);
    }
    // each genre, the artists of yours in it
    let mut by_genre: HashMap<String, Vec<String>> = HashMap::new();
    for (name, gs) in &genres_of {
        for g in gs {
            by_genre.entry(g.clone()).or_default().push(name.clone());
        }
    }
    let total = artists.len().max(1);
    let mut candidates: Vec<(String, Vec<String>)> = by_genre.into_iter().filter(|(g, v)| v.len() >= 3 && !WIDE.contains(&g.as_str()) && v.len() * 10 <= total * 6).collect();
    candidates.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    // the genres that say something new: not mostly the same artists as one already taken
    let mut chosen: Vec<(String, Vec<String>)> = Vec::new();
    for (g, v) in candidates {
        let set: HashSet<&String> = v.iter().collect();
        let overlaps = chosen.iter().any(|(_, w)| {
            let common = w.iter().filter(|x| set.contains(x)).count();
            common * 4 >= v.len().min(w.len()) * 3
        });
        if !overlaps {
            chosen.push((g, v));
        }
        if chosen.len() == max_genres {
            break;
        }
    }
    let mine: HashSet<String> = picked.iter().map(|t| same_name(&t.name)).collect();
    let ids: HashMap<String, String> = artists.iter().map(|a| (a.name.clone(), a.mbid.clone().unwrap_or_default())).collect();
    let today = day();
    for (k, (genre, mut yours)) in chosen.into_iter().enumerate() {
        shuffle(&mut yours, today + k as u64);
        // like yours: their likeness added up over your artists in the genre, damped by how
        // famous they are, and only those whose own top genres include the shelf's
        let mut votes: HashMap<String, (f64, String)> = HashMap::new();
        for y in yours.iter().take(6) {
            for s in similar::artists(ids.get(y).map(String::as_str).unwrap_or("")).unwrap_or_default().into_iter().take(15) {
                if mine.contains(&same_name(&s.name)) {
                    continue;
                }
                let e = votes.entry(s.name.clone()).or_insert((0.0, s.mbid.clone()));
                e.0 += s.score;
            }
        }
        let mut cands: Vec<(String, String, f64)> = votes.into_iter().map(|(n, (sc, id))| (n, id, sc)).collect();
        cands.sort_by(|a, b| b.2.total_cmp(&a.2));
        let ids_of: HashMap<String, String> = cands.iter().map(|c| (c.0.clone(), c.1.clone())).collect();
        let mut kept = pick_like(cands, 8, |name| ids_of.get(name).is_some_and(|id| main_genres(&artist_tags(id).0).contains(&genre)));
        shuffle(&mut kept, today + 100 + k as u64);
        // yours and like yours, taken in turn
        let mut list = Vec::new();
        for i in 0..yours.len().max(kept.len()) {
            list.extend(yours.get(i).cloned());
            list.extend(kept.get(i).cloned());
        }
        list.truncate(14);
        each(Shelf { kind: Kind::Genre, title: genre, artists: list, yours: yours.clone() });
    }
    // moods: when at least four of yours have it; the two most said
    let mut moods: Vec<(&str, Vec<String>)> = MOODS.iter().map(|(m, _)| (*m, moods_of.iter().filter(|(_, v)| v.contains(m)).map(|(n, _)| n.clone()).collect::<Vec<_>>())).filter(|(_, v)| v.len() >= 4).collect();
    moods.sort_by_key(|m| std::cmp::Reverse(m.1.len()));
    for (k, (mood, mut yours)) in moods.into_iter().take(2).enumerate() {
        shuffle(&mut yours, today + 200 + k as u64);
        yours.truncate(12);
        each(Shelf { kind: Kind::Mood, title: mood.to_string(), artists: yours.clone(), yours });
    }
}

/// your main genres: the top three genres of your artists, the most shared first
pub fn your_genres(picked: &[Taste], how_many: usize) -> Vec<String> {
    let mut count: HashMap<String, usize> = HashMap::new();
    for t in picked.iter().filter(|t| t.kind == "artist") {
        if let Some(id) = &t.mbid {
            for g in top_genres(id) {
                *count.entry(g).or_default() += 1;
            }
        }
    }
    let mut v: Vec<(String, usize)> = count.into_iter().filter(|(g, _)| !WIDE.contains(&g.as_str())).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().take(how_many).map(|x| x.0).collect()
}
