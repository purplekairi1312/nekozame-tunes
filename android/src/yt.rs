//! YouTube without yt-dlp: where a song's audio plays from (YouTube's own player API), and
//! what's in a playlist (RustyPipe). Searching and albums are the core's (YouTube Music's own
//! web API).

use nekozame_tunes_core::search;
use nekozame_tunes_core::track::{valid_id, Track};
use rustypipe::client::RustyPipe;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

struct Yt {
    rt: tokio::runtime::Runtime,
    rp: RustyPipe,
}

static YT: OnceLock<Result<Yt, String>> = OnceLock::new();

pub fn init(dir: &Path) {
    YT.get_or_init(|| {
        let _ = std::fs::create_dir_all(dir);
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
        let rp = RustyPipe::builder().storage_dir(dir).build().map_err(|e| e.to_string())?;
        Ok(Yt { rt, rp })
    });
}

fn yt() -> Result<&'static Yt, String> {
    YT.get().ok_or("not ready")?.as_ref().map_err(|e| e.clone())
}

// YouTube's player for Apple's headset: its audio comes as plain addresses, no PO token and
// no JavaScript to solve (yt-dlp's default for the same reason). RustyPipe 0.11.4's own
// clients no longer get further than the first megabyte, or fail to read YouTube's player.
const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
static VISITOR: Mutex<Option<String>> = Mutex::new(None);

/// who YouTube thinks we are (a visitor id, as its site hands one out): it won't answer without
fn visitor(fresh: bool) -> Result<String, String> {
    let mut v = VISITOR.lock().unwrap();
    if !fresh && let Some(id) = v.as_ref() {
        return Ok(id.clone());
    }
    let text = ureq::get("https://www.youtube.com/sw.js_data")
        .header("User-Agent", UA)
        .call()
        .map_err(|e| format!("YouTube didn't answer: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let data: Value = serde_json::from_str(text.get(text.find('[').unwrap_or(0)..).unwrap_or("")).map_err(|e| e.to_string())?;
    let id = data[0][2][0][0][13].as_str().ok_or("YouTube changed its visitor ids")?.to_string();
    *v = Some(id.clone());
    Ok(id)
}

fn player(id: &str, fresh: bool) -> Result<Value, String> {
    let vd = visitor(fresh)?;
    let body = json!({
        "context": {"client": {
            "clientName": "VISIONOS", "clientVersion": "1.02", "deviceMake": "Apple", "deviceModel": "RealityDevice17,1",
            "osName": "visionOS", "osVersion": "26.5.23O471", "hl": "en", "gl": "US", "visitorData": vd,
        }},
        "videoId": id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    ureq::post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", UA)
        .header("X-YouTube-Client-Name", "101")
        .header("X-YouTube-Client-Version", "1.02")
        .header("X-Goog-Visitor-Id", &vd)
        .header("Origin", "https://www.youtube.com")
        .send_json(&body)
        .map_err(|e| format!("YouTube didn't answer: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())
}

/// YouTube's best AAC (m4a, it plays everywhere and keeps tags), else its best audio: its
/// address, size and type
pub fn best_audio(id: &str) -> Result<(String, u64, String), String> {
    if !valid_id(id) {
        return Err("not a YouTube song".into());
    }
    let mut v = player(id, false)?;
    if v["playabilityStatus"]["status"] != "OK" {
        // a visitor id grown old: a new one, once
        v = player(id, true)?;
    }
    let status = &v["playabilityStatus"];
    if status["status"] != "OK" {
        return Err(status["reason"].as_str().unwrap_or("YouTube won't play it").to_string());
    }
    let audio: Vec<&Value> = v["streamingData"]["adaptiveFormats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/")) && f["url"].is_string())
        .collect();
    let rate = |f: &&&Value| f["bitrate"].as_u64().unwrap_or(0);
    let best = audio
        .iter()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/mp4")))
        .max_by_key(rate)
        .or_else(|| audio.iter().max_by_key(rate))
        .ok_or("no audio")?;
    let url = best["url"].as_str().unwrap_or_default().to_string();
    let mime = best["mimeType"].as_str().unwrap_or("audio/mp4").split(';').next().unwrap_or("audio/mp4").to_string();
    let size = best["contentLength"].as_str().and_then(|n| n.parse().ok()).unwrap_or(0);
    Ok((url, size, mime))
}

/// the best audio to keep: the highest bitrate (YouTube's opus, usually), any container
pub fn best_audio_for_keeping(id: &str) -> Result<(String, u64, String), String> {
    let mut v = player(id, false)?;
    if v["playabilityStatus"]["status"] != "OK" {
        v = player(id, true)?;
    }
    if v["playabilityStatus"]["status"] != "OK" {
        return best_audio(id);
    }
    let best = v["streamingData"]["adaptiveFormats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/")) && f["url"].is_string() && f["contentLength"].is_string())
        .max_by_key(|f| f["bitrate"].as_u64().unwrap_or(0));
    match best {
        Some(b) => Ok((
            b["url"].as_str().unwrap_or_default().to_string(),
            b["contentLength"].as_str().and_then(|n| n.parse().ok()).unwrap_or(0),
            b["mimeType"].as_str().unwrap_or("").split(';').next().unwrap_or("").to_string(),
        )),
        None => best_audio(id),
    }
}

/// the audio's address for the player (through the proxy, which YouTube needs)
pub fn stream(id: &str) -> Result<(String, Option<std::sync::Arc<crate::proxy::Audio>>), String> {
    let (url, size, mime) = best_audio(id)?;
    if size == 0 {
        return Ok((url, None));
    }
    crate::proxy::serve(&url, size, &mime).map(|(u, a)| (u, Some(a))).ok_or_else(|| "no proxy".into())
}

/// an album or playlist found by the search (its address): its title and songs
/// one song by its video id, as YouTube Music has it (for a link opened with the app)
pub fn song(id: &str) -> Result<Track, String> {
    if !valid_id(id) {
        return Err("not a song".into());
    }
    let y = yt()?;
    y.rt.block_on(async {
        let d = y.rp.query().music_details(id).await.map_err(|e| e.to_string())?;
        let t = d.track;
        Ok(Track {
            yt: Some(t.id.clone()),
            title: t.name.clone(),
            artist: t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
            album: t.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            duration: t.duration.map(f64::from),
            art: t.cover.iter().max_by_key(|c| c.width).map(|c| c.url.clone()),
            ..Default::default()
        })
    })
}

/// an artist's name from their YouTube Music channel ("UC…")
pub fn artist_name(channel: &str) -> Result<String, String> {
    if !channel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("not an artist".into());
    }
    let y = yt()?;
    y.rt.block_on(async { y.rp.query().music_artist(channel, false).await.map(|a| a.name).map_err(|e| e.to_string()) })
}

pub fn open(url: &str) -> Result<(String, Vec<Track>), String> {
    if let Some(browse) = url.strip_prefix("https://music.youtube.com/browse/") {
        return search::album(browse);
    }
    let list = url.split("list=").nth(1).map(|l| l.split('&').next().unwrap_or(l)).ok_or("not a playlist")?;
    if !list.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("not a playlist".into());
    }
    let y = yt()?;
    y.rt.block_on(async {
        let mut pl = y.rp.query().music_playlist(list).await.map_err(|e| e.to_string())?;
        let _ = pl.tracks.extend_limit(y.rp.query(), 500).await;
        let tracks = pl
            .tracks
            .items
            .iter()
            .filter(|t| valid_id(&t.id))
            .map(|t| Track {
                yt: Some(t.id.clone()),
                title: t.name.clone(),
                artist: t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
                album: t.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
                duration: t.duration.map(f64::from),
                art: t.cover.iter().max_by_key(|c| c.width).map(|c| c.url.clone()),
                ..Default::default()
            })
            .collect();
        Ok((pl.name, tracks))
    })
}

