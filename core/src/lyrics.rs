//! Lyrics from lrclib.net (no key): synced ones scroll with the song, plain ones otherwise.

use crate::track::Track;
use serde_json::Value;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Lyrics {
    /// (seconds, line): synced; empty when only plain lines are known
    pub synced: Vec<(f64, String)>,
    pub plain: Vec<String>,
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn parse_lrc(text: &str) -> Vec<(f64, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line;
        let mut times = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some(end) = r.find(']') else { break };
            let stamp = &r[..end];
            if let Some((m, s)) = stamp.split_once(':')
                && let (Ok(m), Ok(s)) = (m.parse::<f64>(), s.parse::<f64>())
            {
                times.push(m * 60.0 + s);
            }
            rest = &r[end + 1..];
        }
        for t in times {
            out.push((t, rest.trim().to_string()));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

pub fn fetch(t: &Track) -> Option<Lyrics> {
    let title = crate::mb::plain_title(&t.title);
    if title.is_empty() || t.artist.is_empty() {
        return None;
    }
    let mut url = format!("https://lrclib.net/api/get?artist_name={}&track_name={}", enc(&t.artist), enc(&title));
    if !t.album.is_empty() {
        url += &format!("&album_name={}", enc(&t.album));
    }
    if let Some(d) = t.duration {
        url += &format!("&duration={}", d.round() as i64);
    }
    let agent = "nekozame-tunes/1.0 (https://github.com/purplekairi1312/nekozame-tunes)";
    let v: Value = match ureq::get(&url).header("User-Agent", agent).call() {
        Ok(mut r) => r.body_mut().read_json().ok()?,
        Err(_) => {
            // not that exact song: lrclib's search, the first hit
            let q = format!("https://lrclib.net/api/search?artist_name={}&track_name={}", enc(&t.artist), enc(&title));
            let list: Value = ureq::get(&q).header("User-Agent", agent).call().ok()?.body_mut().read_json().ok()?;
            list.as_array()?.first()?.clone()
        }
    };
    let synced = v["syncedLyrics"].as_str().map(parse_lrc).unwrap_or_default();
    let plain: Vec<String> = v["plainLyrics"].as_str().map(|p| p.lines().map(str::to_string).collect()).unwrap_or_default();
    (!synced.is_empty() || !plain.is_empty()).then_some(Lyrics { synced, plain })
}

/// what you set right for a song by hand: its lyrics a little later (or, less than nothing,
/// sooner) than they say, and other lyrics than the best match
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub later: f64,
    #[serde(default)]
    pub lyrics: Option<Lyrics>,
}

fn kept_path() -> std::path::PathBuf {
    crate::store::state_dir().join("lyrics-kept.json")
}

pub fn kept(key: &str) -> Option<Kept> {
    let all: std::collections::HashMap<String, Kept> = crate::store::load(&kept_path());
    all.get(key).cloned()
}

pub fn keep(key: &str, k: &Kept) {
    let mut all: std::collections::HashMap<String, Kept> = crate::store::load(&kept_path());
    if k.later == 0.0 && k.lyrics.is_none() {
        all.remove(key);
    } else {
        all.insert(key.to_string(), k.clone());
    }
    crate::store::save(&kept_path(), &all);
}

/// every lyrics lrclib has that could be this song's (its search, a dozen at most), each with
/// a line to tell them apart: whose, which song, the album, how long, ♪ when timed
pub fn others(t: &Track) -> Vec<(String, Lyrics)> {
    let title = crate::mb::plain_title(&t.title);
    if title.is_empty() {
        return Vec::new();
    }
    let agent = "nekozame-tunes/1.0 (https://github.com/purplekairi1312/nekozame-tunes)";
    let q = format!("https://lrclib.net/api/search?artist_name={}&track_name={}", enc(&t.artist), enc(&title));
    let Some(list) = ureq::get(&q).header("User-Agent", agent).call().ok().and_then(|mut r| r.body_mut().read_json::<Value>().ok()) else { return Vec::new() };
    list.as_array()
        .map(|a| {
            a.iter()
                .take(12)
                .filter_map(|v| {
                    let synced = v["syncedLyrics"].as_str().map(parse_lrc).unwrap_or_default();
                    let plain: Vec<String> = v["plainLyrics"].as_str().map(|p| p.lines().map(str::to_string).collect()).unwrap_or_default();
                    if synced.is_empty() && plain.is_empty() {
                        return None;
                    }
                    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
                    let secs = v["duration"].as_f64().unwrap_or(0.0) as u64;
                    // (♪ first: timed to the song)
                    let mut label = format!("{}{} - {}", if synced.is_empty() { "" } else { "♪ " }, s("artistName"), s("trackName"));
                    if !s("albumName").is_empty() && s("albumName") != "null" {
                        label += &format!(" · {}", s("albumName"));
                    }
                    if secs > 0 {
                        label += &format!(" · {}:{:02}", secs / 60, secs % 60);
                    }
                    Some((label, Lyrics { synced, plain }))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lrc() {
        let l = parse_lrc("[00:12.50]one\n[01:02.00][01:30.00]two\nnot a line");
        assert_eq!(l, vec![(12.5, "one".into()), (62.0, "two".into()), (90.0, "two".into())]);
    }
}
