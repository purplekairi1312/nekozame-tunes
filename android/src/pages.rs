//! Bandcamp and SoundCloud without yt-dlp. Bandcamp: an album's or song's page has its songs
//! in it (the page's own data-tralbum), each with a 128k MP3 anyone may play. SoundCloud: its
//! own web API, with the client id its site uses (read from its scripts, as yt-dlp does).

use nekozame_tunes_core::search::Found;
use nekozame_tunes_core::source::Source;
use nekozame_tunes_core::track::{web_url, Track};
use serde_json::Value;
use std::sync::Mutex;

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";

fn get(url: &str) -> Result<String, String> {
    ureq::get(url)
        .header("User-Agent", UA)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(20 << 20)
        .read_to_string()
        .map_err(|e| e.to_string())
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// a Bandcamp page's own data: its album (or song) and its songs
fn tralbum(page: &str) -> Result<Value, String> {
    let at = page.find("data-tralbum=\"").ok_or("not a Bandcamp album or song")? + "data-tralbum=\"".len();
    let end = page[at..].find('"').ok_or("not a Bandcamp album or song")?;
    serde_json::from_str(&unescape(&page[at..at + end])).map_err(|e| e.to_string())
}

fn base(url: &str) -> String {
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    let host = rest.split('/').next().unwrap_or("");
    format!("https://{host}")
}

/// an album's (or a song's) page: its title and songs, each its own page to play from
pub fn bandcamp_open(url: &str) -> Result<(String, Vec<Track>), String> {
    let page = get(url)?;
    let v = tralbum(&page)?;
    let artist = v["artist"].as_str().unwrap_or("").to_string();
    let album = v["current"]["title"].as_str().unwrap_or("").to_string();
    let art = v["art_id"].as_u64().map(|id| format!("https://f4.bcbits.com/img/a{id}_10.jpg"));
    let year = v["current"]["release_date"].as_str().and_then(|d| d.split_whitespace().nth(2)).map(str::to_string);
    let site = base(url);
    let tracks = v["trackinfo"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| !t["file"].is_null())
        .map(|t| Track {
            title: t["title"].as_str().unwrap_or("").to_string(),
            artist: t["artist"].as_str().filter(|a| !a.is_empty()).unwrap_or(&artist).to_string(),
            album: album.clone(),
            url: t["title_link"].as_str().map(|l| format!("{site}{l}")).or_else(|| Some(url.to_string())),
            duration: t["duration"].as_f64().filter(|d| *d > 0.0),
            number: t["track_num"].as_u64().map(|n| n as u32),
            year: year.clone(),
            art: art.clone(),
            ..Default::default()
        })
        .collect();
    Ok((album, tracks))
}

/// a Bandcamp song's page: where its MP3 plays from now (the address changes, so it's asked
/// each time it plays)
pub fn bandcamp_stream(url: &str) -> Result<String, String> {
    let v = tralbum(&get(url)?)?;
    let t = v["trackinfo"].as_array().and_then(|a| a.first()).ok_or("no songs on that page")?;
    t["file"]["mp3-128"].as_str().filter(|u| web_url(u)).map(str::to_string).ok_or_else(|| "Bandcamp only plays that one to buyers".into())
}

pub fn is_bandcamp_song(url: &str) -> bool {
    url.contains(".bandcamp.com/track/")
}

/// Bandcamp's search is the core's; its albums are opened here
pub struct Bandcamp;

impl Source for Bandcamp {
    fn id(&self) -> &'static str {
        "bandcamp"
    }
    fn label(&self) -> String {
        "Bandcamp".into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        nekozame_tunes_core::bandcamp::Bandcamp.search(q)
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        bandcamp_open(list.strip_prefix("bandcamp:").unwrap_or(list))
    }
}

// ---- SoundCloud

static CLIENT: Mutex<Option<String>> = Mutex::new(None);

/// the client id SoundCloud's own site uses (found in its scripts), kept while it works
fn client_id(fresh: bool) -> Result<String, String> {
    let mut c = CLIENT.lock().unwrap();
    if !fresh && let Some(id) = c.as_ref() {
        return Ok(id.clone());
    }
    let home = get("https://soundcloud.com/")?;
    let scripts: Vec<&str> = home.split("<script crossorigin src=\"").skip(1).filter_map(|s| s.split('"').next()).filter(|s| s.starts_with("https://")).collect();
    for src in scripts.iter().rev() {
        let Ok(js) = get(src) else { continue };
        if let Some(i) = js.find("client_id:\"").map(|i| i + 11).or_else(|| js.find("client_id=\"").map(|i| i + 11)) {
            let id: String = js[i..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            if id.len() >= 20 {
                *c = Some(id.clone());
                return Ok(id);
            }
        }
    }
    Err("SoundCloud changed its site".into())
}

fn api(path: &str) -> Result<Value, String> {
    for fresh in [false, true] {
        let id = client_id(fresh)?;
        let sep = if path.contains('?') { '&' } else { '?' };
        match ureq::get(&format!("https://api-v2.soundcloud.com{path}{sep}client_id={id}")).header("User-Agent", UA).call() {
            Ok(mut r) => return r.body_mut().read_json().map_err(|e| e.to_string()),
            // an old client id: a new one, once
            Err(ureq::Error::StatusCode(401 | 403)) if !fresh => continue,
            Err(e) => return Err(format!("SoundCloud didn't answer: {e}")),
        }
    }
    Err("SoundCloud said no".into())
}

fn sc_track(t: &Value) -> Option<Track> {
    let id = t["id"].as_u64()?;
    Some(Track {
        title: t["title"].as_str()?.to_string(),
        artist: t["user"]["username"].as_str().unwrap_or("").to_string(),
        duration: t["duration"].as_f64().map(|ms| ms / 1000.0),
        url: t["permalink_url"].as_str().map(str::to_string),
        item: Some(format!("soundcloud:{id}")),
        art: t["artwork_url"].as_str().map(|a| a.replace("-large.", "-t500x500.")),
        ..Default::default()
    })
}

/// a SoundCloud song's page (soundcloud.com/someone/a-song): the song
pub fn soundcloud_link(url: &str) -> Result<Track, String> {
    let v = api(&format!("/resolve?url={}", enc(url)))?;
    if v["kind"] != "track" {
        return Err("only SoundCloud's songs open here".into());
    }
    sc_track(&v).ok_or_else(|| "not a song".into())
}

pub struct SoundCloud;

impl Source for SoundCloud {
    fn id(&self) -> &'static str {
        "soundcloud"
    }
    fn label(&self) -> String {
        "SoundCloud".into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let v = api(&format!("/search/tracks?q={}&limit=40", enc(q)))?;
        Ok(v["collection"].as_array().into_iter().flatten().filter_map(sc_track).map(Found::Song).collect())
    }
    fn open(&self, _list: &str) -> Result<(String, Vec<Track>), String> {
        Err("songs only".into())
    }
    /// its audio: an MP3 when SoundCloud gives one; else its HLS stream (most songs now: AAC),
    /// fetched whole and put together into one file Android's player can read (proxy.rs)
    fn stream(&self, t: &Track) -> Option<String> {
        let id = t.item.as_deref()?.strip_prefix("soundcloud:")?;
        let v = api(&format!("/tracks/{id}")).ok()?;
        let codings = v["media"]["transcodings"].as_array()?;
        let is = |c: &&Value, proto: &str, mime: &str| c["format"]["protocol"] == proto && c["format"]["mime_type"].as_str().is_some_and(|m| m.contains(mime));
        let plain = codings.iter().find(|c| is(c, "progressive", "mpeg")).or_else(|| codings.iter().find(|c| c["format"]["protocol"] == "progressive"));
        let pick = plain.or_else(|| codings.iter().find(|c| is(c, "hls", "mp4"))).or_else(|| codings.iter().find(|c| c["format"]["protocol"] == "hls"))?;
        let path = pick["url"].as_str()?.strip_prefix("https://api-v2.soundcloud.com")?;
        let url = api(path).ok()?["url"].as_str()?.to_string();
        if pick["format"]["protocol"] == "progressive" {
            return Some(url);
        }
        match hls_whole(&url) {
            Ok((data, mime)) => crate::proxy::serve_bytes(data, mime).map(|(u, _)| u),
            Err(e) => {
                log::warn!("SoundCloud: {e}");
                None
            }
        }
    }
}

/// an address in a playlist, as it's written there (whole, or next to the playlist's own)
fn joined(base: &str, line: &str) -> String {
    if line.starts_with("http") {
        return line.to_string();
    }
    if line.starts_with('/') {
        return format!("{}{line}", base_of(base));
    }
    let dir = base.split('?').next().unwrap_or(base);
    format!("{}/{line}", &dir[..dir.rfind('/').unwrap_or(dir.len())])
}

fn base_of(url: &str) -> String {
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    format!("https://{}", rest.split('/').next().unwrap_or(""))
}

fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    ureq::get(url).header("User-Agent", UA).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(50 << 20).read_to_vec().map_err(|e| e.to_string())
}

/// ID3 tags in front of each piece of HLS's packed audio: taken out, the audio joined
fn without_id3(mut b: &[u8]) -> &[u8] {
    while b.len() > 10 && &b[..3] == b"ID3" {
        let size = ((b[6] as usize & 0x7f) << 21) | ((b[7] as usize & 0x7f) << 14) | ((b[8] as usize & 0x7f) << 7) | (b[9] as usize & 0x7f);
        b = &b[(10 + size).min(b.len())..];
    }
    b
}

/// an HLS stream, every piece of it fetched and put together: fragmented MP4 (its init
/// piece first), or packed AAC (ADTS), or MPEG-TS
pub fn hls_whole(url: &str) -> Result<(Vec<u8>, &'static str), String> {
    let mut list = String::from_utf8_lossy(&get_bytes(url)?).into_owned();
    let mut at = url.to_string();
    // a master playlist: its first stream
    if list.contains("#EXT-X-STREAM-INF") {
        let first = list.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).ok_or("an empty playlist")?;
        at = joined(url, first);
        list = String::from_utf8_lossy(&get_bytes(&at)?).into_owned();
    }
    let mut out = Vec::new();
    let mut mime = "audio/aac";
    for l in list.lines().map(str::trim) {
        if let Some(rest) = l.strip_prefix("#EXT-X-MAP:") {
            let uri = rest.split("URI=\"").nth(1).and_then(|x| x.split('"').next()).ok_or("no init piece")?;
            out.extend(get_bytes(&joined(&at, uri))?);
            mime = "audio/mp4";
        }
    }
    let pieces: Vec<String> = list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| joined(&at, l)).collect();
    if pieces.is_empty() {
        return Err("no pieces in the playlist".into());
    }
    if mime != "audio/mp4" && pieces[0].split('?').next().unwrap_or("").ends_with(".ts") {
        mime = "video/mp2t";
    }
    for p in pieces {
        let b = get_bytes(&p)?;
        out.extend_from_slice(if mime == "audio/aac" { without_id3(&b) } else { &b });
    }
    Ok((out, mime))
}
