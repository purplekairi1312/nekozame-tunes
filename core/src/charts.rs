//! New releases: ListenBrainz's Fresh Releases (MusicBrainz's releases of the last days, with
//! their genre tags and covers; no login, at most 90 days back). It has no listen counts, so
//! what's shown is chosen for you: releases tagged with your genres first, then by how widely
//! their artists are listened to (ListenBrainz), and the ones by artists you like on their
//! own. Kept for the day.

use crate::foryou;
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Release {
    pub artist: String,
    pub title: String,
    pub date: String,
    pub artist_mbids: Vec<String>,
    /// the release its cover is on (Cover Art Archive), when it has one
    pub cover_mbid: Option<String>,
    pub tags: Vec<String>,
}

impl Release {
    /// its cover, small
    pub fn cover(&self) -> Option<String> {
        self.cover_mbid.as_ref().map(|m| format!("https://coverartarchive.org/release/{m}/front-250"))
    }
}

fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

/// the releases of the last `days` (1 to 90), with covers, newest first
pub fn fresh(days: u32) -> Vec<Release> {
    let path = store::state_dir().join(format!("fresh-{days}.json"));
    let kept: (u64, Vec<Release>) = store::load(&path);
    if kept.0 == today() && !kept.1.is_empty() {
        return kept.1;
    }
    let url = format!("https://api.listenbrainz.org/1/explore/fresh-releases/?days={}&sort=release_date&past=true&future=false", days.clamp(1, 90));
    let Ok(v) = crate::lb::get(&url) else { return Vec::new() };
    let mut list: Vec<Release> = v["payload"]["releases"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|x| x["caa_id"].as_u64().is_some())
                .filter_map(|x| {
                    Some(Release {
                        artist: x["artist_credit_name"].as_str()?.to_string(),
                        title: x["release_name"].as_str()?.to_string(),
                        date: x["release_date"].as_str().unwrap_or("").to_string(),
                        artist_mbids: x["artist_mbids"].as_array().map(|m| m.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()).unwrap_or_default(),
                        cover_mbid: x["caa_release_mbid"].as_str().or(x["release_mbid"].as_str()).map(str::to_string),
                        tags: x["release_tags"].as_array().map(|t| t.iter().filter_map(|i| i.as_str().map(|s| s.to_lowercase())).collect()).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| b.date.cmp(&a.date));
    store::save(&path, &(today(), list.clone()));
    list
}

/// the new releases for you among these: tagged with your genres (more of them first), then
/// by their artists' listeners (asked about the first few dozen only)
pub fn for_you(list: &[Release], genres: &[String], skip: &HashSet<String>, how_many: usize) -> Vec<Release> {
    // nothing to choose by: none (all of them would be a random few)
    if genres.is_empty() {
        return Vec::new();
    }
    let mut cands: Vec<(usize, &Release)> = list.iter().filter(|r| !skip.contains(&r.artist.to_lowercase())).map(|r| (r.tags.iter().filter(|t| genres.contains(t)).count(), r)).filter(|(n, _)| *n > 0).collect();
    cands.sort_by_key(|c| std::cmp::Reverse(c.0));
    // their artists' listeners: a release by someone hardly anyone listens to is left out
    let mut scored: Vec<(usize, u64, &Release)> = cands
        .into_iter()
        .take(40)
        .map(|(n, r)| (n, r.artist_mbids.first().map(|m| foryou::popularity(m)).unwrap_or(0), r))
        .filter(|x| x.1 >= 300)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out: Vec<Release> = Vec::new();
    for (_, _, r) in scored {
        if !out.iter().any(|o| o.artist == r.artist) {
            out.push(r.clone());
        }
        if out.len() == how_many {
            break;
        }
    }
    out
}

/// the new releases tagged with this genre
pub fn in_genre(list: &[Release], genre: &str, skip: &HashSet<String>, how_many: usize) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::new();
    for r in list.iter().filter(|r| r.tags.iter().any(|t| t == genre) && !skip.contains(&r.artist.to_lowercase())) {
        if !out.iter().any(|o| o.artist == r.artist) {
            out.push(r.clone());
        }
        if out.len() == how_many {
            break;
        }
    }
    out
}

/// the new releases by these artists (MusicBrainz ids): the ones you like and like them
pub fn by_artists(list: &[Release], ids: &HashSet<String>, how_many: usize) -> Vec<Release> {
    list.iter().filter(|r| r.artist_mbids.iter().any(|m| ids.contains(m))).take(how_many).cloned().collect()
}
