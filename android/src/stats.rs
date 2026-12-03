//! What you listened to, counted: from the log of plays kept on the phone (plays.jsonl in the
//! app's own folder, a line a play, written by app.rs when a song ends or is left after half a
//! minute). Nothing of it leaves the phone.

use nekozame_tunes_core::store;
use std::collections::HashMap;

/// a line of a list: a name, what's under it, a number at its right
pub struct Line {
    pub name: String,
    pub sub: String,
    pub value: String,
}

#[derive(Default)]
pub struct Stats {
    pub minutes: u64,
    pub plays: usize,
    pub songs: usize,
    pub artists_all: usize,
    pub artists: Vec<Line>,
    pub top_songs: Vec<Line>,
    pub albums: Vec<Line>,
}

/// this year (as the calendar has it, UTC) and when it began, in unix seconds
pub fn year(now: u64) -> (i64, u64) {
    // (days since 1970 to a year: the usual way through 400-year eras)
    let z = (now / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let y = yoe + era * 400 + if mp >= 10 { 1 } else { 0 };
    // the days from 1970 to that year's first of January
    let before = |y: i64| {
        let y = y - 1;
        365 * (y - 1969) + (y / 4 - 1969 / 4) - (y / 100 - 1969 / 100) + (y / 400 - 1969 / 400)
    };
    (y, (before(y) * 86400) as u64)
}

#[cfg(test)]
mod tests {
    #[test]
    fn years_begin_where_they_do() {
        // 2026-12-03 00:00:00 UTC, and 2026-01-01
        assert_eq!(super::year(1796256000), (2026, 1767225600));
        // the last second of 2024 (a leap year), and its first
        assert_eq!(super::year(1735689599), (2024, 1704067200));
        assert_eq!(super::year(1704067200), (2024, 1704067200));
        assert_eq!(super::year(0), (1970, 0));
    }
}

fn minutes(secs: u64) -> String {
    let m = secs / 60;
    if m >= 120 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") }
}

/// the plays since then (unix seconds; 0: all there are), counted
pub fn make(since: u64) -> Stats {
    let text = std::fs::read_to_string(store::state_dir().join("plays.jsonl")).unwrap_or_default();
    let mut secs = 0u64;
    let mut plays = 0usize;
    // (plays, seconds) by artist, by song (its key; its title and artist kept), by album
    let mut artists: HashMap<String, (usize, u64, String)> = HashMap::new();
    let mut songs: HashMap<String, (usize, String, String)> = HashMap::new();
    let mut albums: HashMap<String, (usize, String, String)> = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v["at"].as_u64().unwrap_or(0) < since {
            continue;
        }
        let s = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let (title, artist, album, key) = (s("title"), s("artist"), s("album"), s("key"));
        let heard = v["secs"].as_u64().unwrap_or(0);
        plays += 1;
        secs += heard;
        if !artist.is_empty() {
            let a = artists.entry(artist.to_lowercase()).or_insert((0, 0, artist.clone()));
            a.0 += 1;
            a.1 += heard;
        }
        songs.entry(if key.is_empty() { format!("{artist} {title}") } else { key }).or_insert((0, title, artist.clone())).0 += 1;
        if !album.is_empty() {
            albums.entry(format!("{} {}", artist.to_lowercase(), album.to_lowercase())).or_insert((0, album, artist)).0 += 1;
        }
    }
    let times = |n: usize| crate::i18n::tf(if n == 1 { "{} play" } else { "{} plays" }, &[&n.to_string()]);
    let mut a: Vec<_> = artists.into_values().collect();
    a.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)));
    let mut s: Vec<_> = songs.into_values().collect();
    s.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    let mut al: Vec<_> = albums.into_values().collect();
    al.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    Stats {
        minutes: secs / 60,
        plays,
        songs: s.len(),
        artists_all: a.len(),
        artists: a.into_iter().take(10).map(|(n, t, name)| Line { name, sub: minutes(t), value: times(n) }).collect(),
        top_songs: s.into_iter().take(10).map(|(n, title, artist)| Line { name: title, sub: artist, value: times(n) }).collect(),
        albums: al.into_iter().take(5).map(|(n, album, artist)| Line { name: album, sub: artist, value: times(n) }).collect(),
    }
}
