//! Artists like the ones you play, from MetaBrainz's open data: ListenBrainz's similar
//! artists (worked out from what everyone listens to), keyed by the MusicBrainz artist ids
//! the songs played were matched to. No login. Each artist's answer is kept on disk for a
//! month, as MusicBrainz's are. Nothing is asked of YouTube here: finding the songs to play
//! (an artist's best known ones) is the player's own search.

use crate::mb;
use crate::store;
use crate::track::Track;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// ListenBrainz's similar-artists data set (the one its own site shows)
const ALGORITHM: &str = "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30";
const KEEP: u64 = 30 * 24 * 3600;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Artist {
    pub mbid: String,
    pub name: String,
    /// how alike, ListenBrainz's number (bigger: more)
    pub score: f64,
}

#[derive(Default, Serialize, Deserialize)]
struct Cache(HashMap<String, (u64, Vec<Artist>)>);

fn cache_path() -> std::path::PathBuf {
    store::state_dir().join("similar-artists.json")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// the artists like this one (its MusicBrainz id), most alike first
pub fn artists(mbid: &str) -> Result<Vec<Artist>, String> {
    let mut cache: Cache = store::load(&cache_path());
    if let Some((at, list)) = cache.0.get(mbid)
        && now().saturating_sub(*at) < KEEP
    {
        return Ok(list.clone());
    }
    if !mbid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err("not a MusicBrainz id".into());
    }
    let url = format!("https://labs.api.listenbrainz.org/similar-artists/json?artist_mbids={mbid}&algorithm={ALGORITHM}");
    let v: Value = crate::lb::get(&url)?;
    let list: Vec<Artist> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    Some(Artist {
                        mbid: x["artist_mbid"].as_str()?.to_string(),
                        name: x["name"].as_str()?.to_string(),
                        score: x["score"].as_f64().unwrap_or(0.0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    cache.0.insert(mbid.to_string(), (now(), list.clone()));
    store::save(&cache_path(), &cache);
    Ok(list)
}

/// the last few artists played (their MusicBrainz ids and names, newest first, each once),
/// from songs MusicBrainz knew
pub fn played(history: &[Track], known: &mb::Cache, how_many: usize) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for t in history {
        if t.kind.is_some() {
            continue;
        }
        let found = t.mb_artist.clone().map(|id| (id, t.artist.clone())).or_else(|| known.get(t).and_then(|f| f.as_ref()).filter(|f| !f.artist_id.is_empty()).map(|f| (f.artist_id.clone(), f.artist.clone())));
        if let Some((id, name)) = found
            && !out.iter().any(|(i, _)| *i == id)
        {
            out.push((id, name));
            if out.len() == how_many {
                break;
            }
        }
    }
    out
}

/// artists like these, put together: each one's likeness added up over them, the ones
/// played themselves left out, most alike first. An artist ListenBrainz doesn't know just
/// adds nothing
pub fn like(played: &[(String, String)], all_played: &[String], how_many: usize) -> Vec<Artist> {
    let mut sum: Vec<Artist> = Vec::new();
    for (id, _) in played {
        let Ok(list) = artists(id) else { continue };
        for a in list.into_iter().take(25) {
            if played.iter().any(|(p, _)| *p == a.mbid) || all_played.iter().any(|n| n.eq_ignore_ascii_case(&a.name)) {
                continue;
            }
            match sum.iter_mut().find(|s| s.mbid == a.mbid) {
                Some(s) => s.score += a.score,
                None => sum.push(a),
            }
        }
    }
    sum.sort_by(|a, b| b.score.total_cmp(&a.score));
    sum.truncate(how_many);
    sum
}
