//! YouTube without yt-dlp: where a song's audio plays from (YouTube's own player API), and
//! what's in a playlist (RustyPipe). Searching and albums are the core's (YouTube Music's own
//! web API).

use nekozame_tunes_core::search;
use nekozame_tunes_core::track::{valid_id, Track};
use rustypipe::client::RustyPipe;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

struct Yt {
    rt: tokio::runtime::Runtime,
    rp: RustyPipe,
}

static YT: OnceLock<Result<Yt, String>> = OnceLock::new();

pub fn init(dir: &Path) {
    YT.get_or_init(|| {
        let _ = std::fs::create_dir_all(dir);
        keep_ways_new(dir.join("youtube.json"));
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
        let rp = RustyPipe::builder().storage_dir(dir).build().map_err(|e| e.to_string())?;
        Ok(Yt { rt, rp })
    });
}

fn yt() -> Result<&'static Yt, String> {
    YT.get().ok_or("not ready")?.as_ref().map_err(|e| e.clone())
}

// The ways YouTube is asked for a song: its own apps whose audio comes as plain addresses, no
// JavaScript to solve. Any of them stops working one day (refused from the second megabyte on,
// or asked to log in), so there are several, the next one tried when one fails, and the list
// (youtube.json) is fetched from the app's repository: a fix doesn't wait for a new version.
const WAYS: &str = include_str!("../../youtube.json");
const WAYS_URL: &str = "https://raw.githubusercontent.com/purplekairi1312/nekozame-tunes/youtube/youtube.json";
const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
static VISITOR: Mutex<Option<String>> = Mutex::new(None);
static NEWER: Mutex<Option<Ways>> = Mutex::new(None);

#[derive(Clone)]
struct Way {
    number: u64,
    user_agent: String,
    client: Value,
}

#[derive(Clone)]
struct Ways {
    version: u64,
    list: Vec<Way>,
}

/// a youtube.json read; none when it isn't whole (the one there is stays)
fn read_ways(text: &str) -> Option<Ways> {
    let v: Value = serde_json::from_str(text).ok()?;
    let list = v["clients"]
        .as_array()?
        .iter()
        .map(|c| {
            c["client"]["clientName"].as_str()?;
            c["client"]["clientVersion"].as_str()?;
            Some(Way { number: c["number"].as_u64()?, user_agent: c["user_agent"].as_str()?.to_string(), client: c["client"].clone() })
        })
        .collect::<Option<Vec<_>>>()?;
    (!list.is_empty()).then_some(Ways { version: v["version"].as_u64()?, list })
}

/// the newest list: the one fetched, or the one the app came with
fn ways() -> Vec<Way> {
    let own = read_ways(WAYS).expect("youtube.json");
    match NEWER.lock().unwrap().as_ref() {
        Some(n) if n.version > own.version => n.list.clone(),
        _ => own.list,
    }
}

/// the list kept from last time, then a newer one looked for now and twice a day
fn keep_ways_new(file: PathBuf) {
    *NEWER.lock().unwrap() = std::fs::read_to_string(&file).ok().and_then(|t| read_ways(&t));
    std::thread::spawn(move || {
        loop {
            let got = ureq::get(WAYS_URL).call().and_then(|mut r| r.body_mut().with_config().limit(1 << 16).read_to_string());
            let wait = match got {
                Ok(text) => {
                    if let Some(new) = read_ways(&text) {
                        let _ = std::fs::write(&file, &text);
                        *NEWER.lock().unwrap() = Some(new);
                    }
                    12 * 3600
                }
                // (no network yet, most likely)
                Err(_) => 15 * 60,
            };
            std::thread::sleep(std::time::Duration::from_secs(wait));
        }
    });
}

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

fn ask(way: &Way, id: &str, fresh: bool) -> Result<Value, String> {
    let vd = visitor(fresh)?;
    let mut client = way.client.clone();
    client["hl"] = json!("en");
    client["gl"] = json!("US");
    client["visitorData"] = json!(vd);
    let body = json!({"context": {"client": client}, "videoId": id, "contentCheckOk": true, "racyCheckOk": true});
    ureq::post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", &way.user_agent)
        .header("X-YouTube-Client-Name", way.number.to_string())
        .header("X-YouTube-Client-Version", way.client["clientVersion"].as_str().unwrap_or_default())
        .header("X-Goog-Visitor-Id", &vd)
        .header("Origin", "https://www.youtube.com")
        .send_json(&body)
        .map_err(|e| format!("YouTube didn't answer: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())
}

/// a song's audio files as one of the ways gives them (those with a plain address)
fn files(way: &Way, id: &str) -> Result<Vec<Value>, String> {
    let mut v = ask(way, id, false)?;
    if v["playabilityStatus"]["status"] == "LOGIN_REQUIRED" {
        // a visitor id grown old: a new one, once
        v = ask(way, id, true)?;
    }
    let status = &v["playabilityStatus"];
    if status["status"] != "OK" {
        return Err(status["reason"].as_str().unwrap_or("YouTube won't play it").to_string());
    }
    let audio: Vec<Value> = v["streamingData"]["adaptiveFormats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/")) && f["url"].is_string())
        .cloned()
        .collect();
    if audio.is_empty() { Err("no audio".into()) } else { Ok(audio) }
}

/// the same from the first way that works, and which one it was
fn any_files(id: &str) -> Result<(Vec<Value>, usize), String> {
    if !valid_id(id) {
        return Err("not a YouTube song".into());
    }
    let mut first = None;
    for (i, way) in ways().iter().enumerate() {
        match files(way, id) {
            Ok(f) => return Ok((f, i)),
            Err(e) => {
                log::warn!("{id} as {}: {e}", way.client["clientName"]);
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| "no audio".into()))
}

/// a song's audio on YouTube: its address, size and type, and which of the ways gave it
pub struct Found {
    pub url: String,
    pub size: u64,
    pub mime: String,
    way: usize,
}

fn found(f: &Value, way: usize) -> Found {
    Found {
        url: f["url"].as_str().unwrap_or_default().to_string(),
        size: size_of(f).unwrap_or(0),
        mime: f["mimeType"].as_str().unwrap_or("audio/mp4").split(';').next().unwrap_or("audio/mp4").to_string(),
        way,
    }
}

fn size_of(f: &Value) -> Option<u64> {
    f["contentLength"].as_str().and_then(|n| n.parse().ok())
}

fn rate(f: &&Value) -> u64 {
    f["bitrate"].as_u64().unwrap_or(0)
}

/// YouTube's best AAC (m4a, it plays everywhere and keeps tags), else its best audio
pub fn best_audio(id: &str) -> Result<Found, String> {
    let (audio, way) = any_files(id)?;
    let aac = audio.iter().filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/mp4"))).max_by_key(rate);
    aac.or_else(|| audio.iter().max_by_key(rate)).map(|f| found(f, way)).ok_or_else(|| "no audio".into())
}

/// the best audio to keep: the highest bitrate (YouTube's opus, usually), any container
pub fn best_audio_for_keeping(id: &str) -> Result<Found, String> {
    let (audio, way) = any_files(id)?;
    match audio.iter().filter(|f| size_of(f).is_some()).max_by_key(rate) {
        Some(f) => Ok(found(f, way)),
        None => best_audio(id),
    }
}

/// it served by the proxy, going on with another address when YouTube refuses this one
pub fn serve(id: &str, f: &Found) -> Option<(String, std::sync::Arc<crate::proxy::Audio>)> {
    crate::proxy::serve_renewed(&f.url, f.size, &f.mime, Some(renewing(id, f)))
}

/// a new address for the same audio, each time from the next of the ways: only the very same
/// file (its size and type) can go on where the old address stopped
fn renewing(id: &str, f: &Found) -> Box<dyn Fn() -> Option<String> + Send + Sync> {
    let (id, size, mime, next) = (id.to_string(), f.size, f.mime.clone(), AtomicUsize::new(f.way + 1));
    Box::new(move || {
        let ways = ways();
        let way = &ways[next.fetch_add(1, Ordering::Relaxed) % ways.len()];
        let all = files(way, &id).map_err(|e| log::warn!("{id} again, as {}: {e}", way.client["clientName"])).ok()?;
        let same = all.iter().find(|f| size_of(f) == Some(size) && f["mimeType"].as_str().is_some_and(|m| m.starts_with(&mime)))?;
        same["url"].as_str().map(String::from)
    })
}

/// the audio's address for the player (through the proxy, which YouTube needs)
pub fn stream(id: &str) -> Result<(String, Option<std::sync::Arc<crate::proxy::Audio>>), String> {
    let f = best_audio(id)?;
    if f.size == 0 {
        let url = f.url;
        return Ok((url, None));
    }
    serve(id, &f).map(|(u, a)| (u, Some(a))).ok_or_else(|| "no proxy".into())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_the_app_comes_with_is_whole() {
        assert!(read_ways(WAYS).unwrap().list.len() >= 2);
    }

    #[test]
    fn a_broken_list_is_not_used() {
        for bad in ["", "404: Not Found", "{}", r#"{"version": 9, "clients": []}"#, r#"{"version": 9, "clients": [{"number": 1}]}"#] {
            assert!(read_ways(bad).is_none(), "{bad}");
        }
    }
}
