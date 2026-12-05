//! ListenBrainz, asked politely: one question at a time, at most one a second, and when it
//! says to slow down (429, or its rate-limit headers running out) waiting as long as it says.

use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static NEXT: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn get(url: &str) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into();
    for _ in 0..3 {
        {
            let mut next = NEXT.lock().unwrap();
            if let Some(t) = *next {
                std::thread::sleep(t.saturating_duration_since(Instant::now()));
            }
            *next = Some(Instant::now() + Duration::from_millis(1000));
        }
        let mut r = agent.get(url).header("User-Agent", crate::mb::AGENT).call().map_err(|e| format!("ListenBrainz: {e}"))?;
        let header = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        let (left, reset) = (header("x-ratelimit-remaining"), header("x-ratelimit-reset-in"));
        if left == Some(0) || r.status() == 429 {
            *NEXT.lock().unwrap() = Some(Instant::now() + Duration::from_secs(reset.unwrap_or(10).max(1)));
        }
        if r.status() == 429 {
            continue;
        }
        if !r.status().is_success() {
            return Err(format!("ListenBrainz: {}", r.status()));
        }
        // (Fresh Releases for 90 days is about 15 MB)
        return r.body_mut().with_config().limit(64 << 20).read_json().map_err(|e| e.to_string());
    }
    Err("ListenBrainz: too busy".into())
}

/// a user's most played artists on ListenBrainz (their name and MusicBrainz id), the last year
pub fn top_artists(user: &str, how_many: usize) -> Result<Vec<(String, Option<String>)>, String> {
    let v = get(&format!("https://api.listenbrainz.org/1/stats/user/{}/artists?range=year&count={how_many}", crate::mb::enc(user)))?;
    Ok(v["payload"]["artists"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| Some((x["artist_name"].as_str()?.to_string(), x["artist_mbid"].as_str().map(str::to_string)))).collect())
        .unwrap_or_default())
}
