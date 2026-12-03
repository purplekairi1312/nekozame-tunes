//! What it learns from you, here only (nothing leaves the device), and what it picks for you
//! with it. The same for everyone: nothing is tuned to one person, it learns from each.
//!
//! How it works, in plain words:
//!
//! - Every time something happens to a song (played to the end, skipped and how early, played
//!   again, liked, disliked, added to a playlist or the queue, found by a search and played),
//!   it's noted, with the time of day. That changes how much you like the song's artist and
//!   its genres and tags. Old feelings fade (half of it in two months), so tastes can change.
//! - To choose, each song it could play gets a few plain numbers: how much you like its artist,
//!   its genres, at this time of day; how like your artists it is (ListenBrainz); how popular
//!   (popular songs are damped a little); how new; how often and how lately you've played it.
//! - A small learned scorer (logistic regression, trained a little with every song) weighs
//!   those numbers. What it learned shows in `why`.
//! - About one pick in seven to ten is a discovery: an artist you haven't played, or barely
//!   (fewer than three times). Whether discoveries go well (you keep listening) is learned too,
//!   and moves that share between 10% and 20%.
//! - It never picks a song you played in the last hours, not the same artist twice in a row,
//!   and an artist at most twice in one list.
//!
//! The candidates come from the rest of nekozame-tunes (similar artists, your tastes and
//! shelves, your library): this chooses among them and orders them.

use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// how much feelings fade: half in this many seconds (about two months)
const HALF_LIFE: f64 = 60.0 * 24.0 * 3600.0;
/// not again within this many seconds (three hours)
const RECENT: u64 = 3 * 3600;
/// how many features the scorer weighs
const N: usize = 10;
/// how fast the scorer learns
const RATE: f64 = 0.08;

/// a song it may pick, or that something happened to
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Song {
    /// the song's key (its YouTube id, file or address: the same each time)
    pub key: String,
    pub artist: String,
    /// its artist's genres and tags (MusicBrainz), each with a weight (any scale)
    #[serde(default)]
    pub tags: Vec<(String, f64)>,
    /// how like the artists you play or picked it is, 0 to 1 (ListenBrainz), when known
    #[serde(default)]
    pub likeness: Option<f64>,
    /// how popular, 0 to 1, when known
    #[serde(default)]
    pub popularity: Option<f64>,
    /// the year it came out, when known
    #[serde(default)]
    pub year: Option<u32>,
}

/// what happened to a song
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// played to the end
    Finished,
    /// skipped: after this many seconds, of how long it is
    Skipped { at: f64, of: f64 },
    /// played again, soon after
    Replayed,
    Liked,
    Disliked,
    /// put in a playlist or the queue
    Added,
    /// found by a search, then played
    Searched,
}

/// when: the hour (0-23) and the weekday (0 Monday - 6 Sunday)
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub hour: u8,
    pub weekday: u8,
}

impl Context {
    /// the time of day as one of four: night, morning, afternoon, evening
    fn part(&self) -> usize {
        match self.hour {
            0..=5 => 0,
            6..=11 => 1,
            12..=17 => 2,
            _ => 3,
        }
    }
}

/// a liking that fades: its value, and when it was last changed
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Fading {
    v: f64,
    at: u64,
    /// how many times it was changed (how well it's known)
    #[serde(default)]
    n: u32,
}

impl Fading {
    fn now(&self, t: u64) -> f64 {
        let dt = t.saturating_sub(self.at) as f64;
        self.v * 0.5f64.powf(dt / HALF_LIFE)
    }
    fn add(&mut self, x: f64, t: u64) {
        self.v = (self.now(t) + x).clamp(-10.0, 10.0);
        self.at = t;
        self.n = self.n.saturating_add(1);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Played {
    times: u32,
    last: u64,
}

/// what it learned
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Learner {
    artists: HashMap<String, Fading>,
    tags: HashMap<String, Fading>,
    /// the genres and tags liked at each time of day (night, morning, afternoon, evening)
    parts: [HashMap<String, Fading>; 4],
    played: HashMap<String, Played>,
    /// the scorer's weights, one per feature
    weights: Vec<f64>,
    /// discoveries that went well, and that didn't (counted from 1 each)
    found: (f64, f64),
    /// songs picked as discoveries (and when), so how they go is counted
    trying: HashMap<String, u64>,
    /// how many things it has learned from
    pub seen: u64,
}

impl Default for Learner {
    fn default() -> Self {
        Learner {
            artists: HashMap::new(),
            tags: HashMap::new(),
            parts: Default::default(),
            played: HashMap::new(),
            // a start that makes sense before anything's learned: likings count, repeats don't
            weights: vec![0.0, 1.0, 1.0, 0.5, 0.5, -0.2, 0.0, -0.5, -1.0, 0.0],
            found: (1.0, 1.0),
            trying: HashMap::new(),
            seen: 0,
        }
    }
}

fn file() -> std::path::PathBuf {
    store::state_dir().join("learned.json")
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// a small random number (xorshift): the same seed, the same choices
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl Event {
    /// how good (1) or bad (0) it says the song was, and how sure that is
    fn label(&self) -> (f64, f64) {
        match *self {
            Event::Finished => (1.0, 1.0),
            Event::Replayed => (1.0, 1.5),
            Event::Liked => (1.0, 2.0),
            Event::Added => (1.0, 1.2),
            Event::Searched => (1.0, 0.8),
            Event::Disliked => (0.0, 3.0),
            // skipped early: sure it's not wanted; late: nearly as good as finished
            Event::Skipped { at, of } => {
                let share = if of > 0.0 { at / of } else { 0.0 };
                if at < 30.0 {
                    (0.0, 2.0)
                } else if share < 0.5 {
                    (0.2, 1.0)
                } else if share < 0.8 {
                    (0.5, 0.5)
                } else {
                    (0.8, 0.5)
                }
            }
        }
    }

    /// how much it moves the liking of the song's artist and genres
    fn push(&self) -> f64 {
        let (y, w) = self.label();
        (y - 0.5) * 2.0 * w
    }
}

impl Learner {
    pub fn load() -> Self {
        store::load(&file())
    }

    pub fn save(&self) {
        store::save(&file(), self);
    }

    /// everything it learned, forgotten
    pub fn reset() {
        Learner::default().save();
    }

    /// the tags, as a share each (they add up to 1)
    fn shares(tags: &[(String, f64)]) -> Vec<(String, f64)> {
        let sum: f64 = tags.iter().map(|(_, w)| w.max(0.0)).sum();
        if sum <= 0.0 {
            return Vec::new();
        }
        tags.iter().map(|(t, w)| (t.to_lowercase(), w.max(0.0) / sum)).collect()
    }

    fn features(&self, s: &Song, ctx: Context, now: u64) -> [f64; N] {
        let artist = self.artists.get(&s.artist.to_lowercase()).map(|f| f.now(now)).unwrap_or(0.0);
        let shares = Self::shares(&s.tags);
        let tag: f64 = shares.iter().map(|(t, w)| w * self.tags.get(t).map(|f| f.now(now)).unwrap_or(0.0)).sum();
        let part: f64 = shares.iter().map(|(t, w)| w * self.parts[ctx.part()].get(t).map(|f| f.now(now)).unwrap_or(0.0)).sum();
        let played = self.played.get(&s.key);
        let times = played.map(|p| p.times).unwrap_or(0) as f64;
        // played lately: 1 just now, half after a day
        let lately = played.map(|p| 0.5f64.powf(now.saturating_sub(p.last) as f64 / 86400.0)).unwrap_or(0.0);
        let year = s.year.map(|y| (2026.0 - y as f64).clamp(0.0, 60.0) / 60.0).unwrap_or(0.5);
        let new_artist = if self.artists.contains_key(&s.artist.to_lowercase()) { 0.0 } else { 1.0 };
        [
            1.0,
            (artist / 3.0).tanh(),
            (tag / 3.0).tanh(),
            (part / 3.0).tanh(),
            s.likeness.unwrap_or(0.3),
            s.popularity.unwrap_or(0.5),
            year,
            (times.ln_1p() / 20f64.ln()).min(1.0),
            lately,
            new_artist,
        ]
    }

    /// how likely you are to want it now, 0 to 1
    pub fn score(&self, s: &Song, ctx: Context, now: u64) -> f64 {
        let x = self.features(s, ctx, now);
        sigmoid(x.iter().zip(&self.weights).map(|(a, b)| a * b).sum())
    }

    /// something happened to a song: learned from
    pub fn observe(&mut self, s: &Song, e: Event, ctx: Context, now: u64) {
        // the scorer: a step towards what happened (before the likings change, so it learns
        // from what it would have thought)
        let (y, w) = e.label();
        let x = self.features(s, ctx, now);
        let p = sigmoid(x.iter().zip(&self.weights).map(|(a, b)| a * b).sum());
        for (wi, xi) in self.weights.iter_mut().zip(x) {
            *wi += RATE * w * (y - p) * xi;
            *wi = wi.clamp(-5.0, 5.0);
        }
        // the likings
        let push = e.push();
        self.artists.entry(s.artist.to_lowercase()).or_default().add(push, now);
        for (t, share) in Self::shares(&s.tags) {
            self.tags.entry(t.clone()).or_default().add(push * share, now);
            self.parts[ctx.part()].entry(t).or_default().add(push * share * 0.5, now);
        }
        // played: counted once per playing (it ended, or was skipped)
        if matches!(e, Event::Finished | Event::Skipped { .. }) {
            let pl = self.played.entry(s.key.clone()).or_default();
            pl.times += 1;
            pl.last = now;
        }
        // a discovery: how it went
        if self.trying.remove(&s.key).is_some() {
            if y >= 0.5 {
                self.found.0 += 1.0;
            } else {
                self.found.1 += 1.0;
            }
        }
        self.seen += 1;
        self.trim();
    }

    /// what's kept stays small: the least liked and longest ago go first
    fn trim(&mut self) {
        const MAX: usize = 5000;
        if self.played.len() > MAX {
            let mut v: Vec<(String, u64)> = self.played.iter().map(|(k, p)| (k.clone(), p.last)).collect();
            v.sort_by_key(|x| x.1);
            for (k, _) in v.into_iter().take(self.played.len() - MAX) {
                self.played.remove(&k);
            }
        }
        for map in [&mut self.artists, &mut self.tags] {
            if map.len() > MAX {
                let mut v: Vec<(String, f64)> = map.iter().map(|(k, f)| (k.clone(), f.v.abs())).collect();
                v.sort_by(|a, b| a.1.total_cmp(&b.1));
                for (k, _) in v.into_iter().take(map.len() - MAX) {
                    map.remove(&k);
                }
            }
        }
    }

    /// the share of picks that are discoveries: 10% to 20%, more when they've gone well
    pub fn explore_share(&self) -> f64 {
        let (good, bad) = self.found;
        0.10 + 0.10 * good / (good + bad)
    }

    /// the songs to play, in order (their places in `candidates`): the best liked, a share of
    /// discoveries, nothing played in the last hours, never the same artist twice in a row.
    /// The same seed and input give the same choice
    pub fn pick(&mut self, candidates: &[Song], how_many: usize, ctx: Context, now: u64, seed: u64) -> Vec<usize> {
        let mut rng = Rng(seed ^ 0x9e37_79b9_7f4a_7c15);
        let fresh = |s: &Song| self.played.get(&s.key).is_none_or(|p| now.saturating_sub(p.last) >= RECENT);
        // a discovery: an artist not heard, or barely
        let barely = |a: &str| self.artists.get(&a.to_lowercase()).is_none_or(|f| f.n < 3);
        let mut scored: Vec<(usize, f64, bool)> = candidates
            .iter()
            .enumerate()
            .filter(|(_, s)| fresh(s))
            .map(|(i, s)| (i, self.score(s, ctx, now), barely(&s.artist)))
            .collect();
        // each song once, even when it came from two places
        let mut keys = std::collections::HashSet::new();
        scored.retain(|(i, _, _)| keys.insert(candidates[*i].key.clone()));
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let share = self.explore_share();
        let mut out: Vec<usize> = Vec::new();
        let mut last_artist = String::new();
        let mut per_artist: HashMap<String, usize> = HashMap::new();
        while out.len() < how_many && !scored.is_empty() {
            // an artist twice in a list at most
            scored.retain(|c| per_artist.get(&candidates[c.0].artist.to_lowercase()).copied().unwrap_or(0) < 2);
            if scored.is_empty() {
                break;
            }
            let explore = rng.next() < share;
            let fits = |(i, _, new): &(usize, f64, bool), want_new: bool| *new == want_new && candidates[*i].artist.to_lowercase() != last_artist;
            // a discovery: one of the new artists, the better scored more likely (a sample of
            // its score, as Thompson sampling does)
            let at = if explore {
                let best = scored.iter().enumerate().filter(|(_, c)| fits(c, true)).map(|(j, c)| (j, c.1 * rng.next())).max_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
                best.or_else(|| scored.iter().position(|c| candidates[c.0].artist.to_lowercase() != last_artist))
            } else {
                scored.iter().position(|c| fits(c, false)).or_else(|| scored.iter().position(|c| candidates[c.0].artist.to_lowercase() != last_artist))
            };
            let Some(at) = at else { break };
            let (i, _, new) = scored.remove(at);
            if new {
                self.trying.insert(candidates[i].key.clone(), now);
            }
            last_artist = candidates[i].artist.to_lowercase();
            *per_artist.entry(last_artist.clone()).or_default() += 1;
            out.push(i);
        }
        out
    }

    /// why it would pick this, in plain words (its strongest reason), in the language set
    pub fn why(&self, s: &Song, ctx: Context, now: u64) -> &'static str {
        let x = self.features(s, ctx, now);
        let parts = [(1, crate::tr!("its artist")), (2, crate::tr!("its genres")), (3, crate::tr!("its genres, at this time of day")), (4, crate::tr!("like your artists")), (9, crate::tr!("something new"))];
        parts
            .iter()
            .map(|(i, why)| (x[*i] * self.weights[*i], *why))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
            .unwrap_or(crate::tr!("like your artists"))
    }

    /// another file's learning, taken only where this has learned nothing yet
    pub fn absorb(&mut self, other: &Learner) {
        if self.seen == 0 {
            *self = other.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86400;

    fn song(key: &str, artist: &str, genre: &str) -> Song {
        Song { key: key.into(), artist: artist.into(), tags: vec![(genre.into(), 10.0)], ..Default::default() }
    }

    /// songs by artists of three genres, some new to the user
    fn catalog() -> Vec<Song> {
        let mut out = Vec::new();
        for (g, artists) in [("jazz", ["Ella", "Miles", "Nina", "Chet"]), ("metal", ["Slayer", "Tool", "Mastodon", "Opeth"]), ("ambient", ["Eno", "Basinski", "Stars", "Grouper"])] {
            for a in artists {
                for n in 0..5 {
                    out.push(song(&format!("{a}-{n}"), a, g));
                }
            }
        }
        out
    }

    const CTX: Context = Context { hour: 20, weekday: 4 };

    /// a user listens through what it picks: this decides what they do with each song
    fn listen(l: &mut Learner, cat: &[Song], days: u64, does: impl Fn(&Song) -> Event, seed: u64) -> Vec<Song> {
        listen_from(l, cat, 0, days, does, seed)
    }

    /// the same, from day `from`; the candidates come in a different order each day (as they
    /// would from the searches), so nothing wins by being first
    fn listen_from(l: &mut Learner, cat: &[Song], from: u64, days: u64, does: impl Fn(&Song) -> Event, seed: u64) -> Vec<Song> {
        let mut heard = Vec::new();
        for d in from..from + days {
            let now = 1_800_000_000 + d * DAY;
            let mut today = cat.to_vec();
            today.rotate_left((d as usize * 7) % cat.len());
            for i in l.pick(&today, 10, CTX, now, seed + d) {
                let s = &today[i];
                l.observe(s, does(s), CTX, now + 60);
                heard.push(s.clone());
            }
        }
        heard
    }

    fn genre(s: &Song) -> &str {
        &s.tags[0].0
    }

    #[test]
    fn a_skipped_genre_fades() {
        let cat = catalog();
        let mut l = Learner::default();
        // first keeps everything: metal gets its share
        let before = listen_from(&mut l, &cat, 0, 15, |_| Event::Finished, 7);
        let first = before[before.len() - 50..].iter().filter(|s| genre(s) == "metal").count();
        // then skips metal early, keeps the rest
        let after = listen_from(&mut l, &cat, 15, 30, |s| if genre(s) == "metal" { Event::Skipped { at: 8.0, of: 240.0 } } else { Event::Finished }, 8);
        let last = after[after.len() - 50..].iter().filter(|s| genre(s) == "metal").count();
        eprintln!("skipped genre: metal {first} of 50 picks while kept, {last} of 50 after a month of skipping it");
        assert!(first >= 10, "metal only {first} of 50 while kept");
        assert!(last < first / 2, "metal: {first} kept, {last} skipped");
        assert!(l.score(&song("x", "Slayer", "metal"), CTX, 1_800_000_000 + 30 * DAY) < l.score(&song("y", "Ella", "jazz"), CTX, 1_800_000_000 + 30 * DAY));
    }

    #[test]
    fn a_liked_artist_rises() {
        let cat = catalog();
        let mut l = Learner::default();
        let now = 1_800_000_000;
        let before = l.score(&cat[0], CTX, now);
        for k in 0..3 {
            l.observe(&song(&format!("Ella-{k}"), "Ella", "jazz"), Event::Liked, CTX, now);
        }
        assert!(l.score(&song("Ella-9", "Ella", "jazz"), CTX, now) > before);
        // and they're picked first, among artists equally unknown otherwise
        let picks = l.pick(&cat, 10, CTX, now + RECENT, 3);
        let ellas = picks.iter().filter(|i| cat[**i].artist == "Ella").count();
        eprintln!("liked artist: Ella {ellas} of 10 picks (at most 2 per artist), first: {}", cat[picks[0]].artist);
        assert_eq!(ellas, 2, "Ella {ellas} of 10");
        assert_eq!(cat[picks[0]].artist, "Ella");
        assert!(l.why(&song("Ella-9", "Ella", "jazz"), CTX, now).contains("artist") || l.why(&song("Ella-9", "Ella", "jazz"), CTX, now).contains("genres"));
    }

    #[test]
    fn discoveries_stay_a_share() {
        let cat = catalog();
        let mut l = Learner::default();
        // a user who keeps everything: the known artists are liked, yet new ones still come
        let heard = listen(&mut l, &cat, 40, |_| Event::Finished, 11);
        let share = l.explore_share();
        assert!((0.10..=0.20).contains(&share), "share {share}");
        // across many picks, a new artist sometimes, not mostly
        let mut l2 = l.clone();
        let mut new = 0;
        let mut all = 0;
        for d in 0..50 {
            let now = 1_900_000_000 + d * DAY;
            let known: Vec<String> = l2.artists.keys().cloned().collect();
            let extra: Vec<Song> = (0..10).map(|n| song(&format!("new{d}-{n}"), &format!("New{d}-{n}"), "jazz")).collect();
            let cands: Vec<Song> = cat.iter().cloned().chain(extra).collect();
            for i in l2.pick(&cands, 10, CTX, now, 100 + d) {
                all += 1;
                if !known.contains(&cands[i].artist.to_lowercase()) {
                    new += 1;
                }
            }
        }
        let got = new as f64 / all as f64;
        eprintln!("discoveries: share {share:.3}, {new} of {all} picks were new artists ({:.1}%)", got * 100.0);
        assert!((0.04..=0.35).contains(&got), "discoveries {got}");
        assert!(!heard.is_empty());
    }

    #[test]
    fn no_repeats() {
        let cat = catalog();
        let mut l = Learner::default();
        let now = 1_800_000_000;
        let first = l.pick(&cat, 10, CTX, now, 5);
        for i in &first {
            l.observe(&cat[*i], Event::Finished, CTX, now);
        }
        // an hour later: none of those again
        let again = l.pick(&cat, 10, CTX, now + 3600, 6);
        assert!(again.iter().all(|i| !first.contains(i)));
        // never the same artist twice in a row
        for w in again.windows(2) {
            assert_ne!(cat[w[0]].artist, cat[w[1]].artist);
        }
    }

    #[test]
    fn the_same_seed_the_same_picks() {
        let cat = catalog();
        let mut a = Learner::default();
        let mut b = Learner::default();
        assert_eq!(a.pick(&cat, 10, CTX, 1_800_000_000, 42), b.pick(&cat, 10, CTX, 1_800_000_000, 42));
        let _ = listen(&mut a, &cat, 5, |_| Event::Finished, 9);
        let _ = listen(&mut b, &cat, 5, |_| Event::Finished, 9);
        assert_eq!(a, b);
    }

    #[test]
    fn feelings_fade() {
        let mut f = Fading::default();
        f.add(4.0, 0);
        assert!((f.now(HALF_LIFE as u64) - 2.0).abs() < 1e-9);
    }
}
