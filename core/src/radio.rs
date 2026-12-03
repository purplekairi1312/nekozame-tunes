//! Internet radio: every SomaFM station (its list fetched from somafm.com and kept, so it's
//! there offline and stays current), KEXP, and any station on radio-browser.info, searched.
//! SomaFM and KEXP are listener-supported: somafm.com/support, kexp.org/donate.

use crate::search::Found;
use crate::source::{agent, enc, get_json, Source};
use crate::store;
use crate::track::{web_url, Track};
use serde_json::Value;

pub struct Radio;

fn station(name: &str, by: &str, url: &str, art: Option<String>) -> Track {
    Track { title: name.to_string(), artist: by.to_string(), url: Some(url.to_string()), kind: Some("radio".into()), art, ..Default::default() }
}

/// KEXP, Seattle: its own streams (AAC 160k; MP3 128k where AAC won't play)
pub fn kexp() -> Track {
    Track { sound: "AAC 160k".into(), ..station("KEXP 90.3 FM Seattle", "KEXP", "https://kexp.streamguys1.com/kexp160.aac", Some("https://www.kexp.org/static/assets/img/KEXP_ios_safari_152px.png".into())) }
}

/// SomaFM's stations, from its list (fetched at most once a day; the kept copy otherwise)
pub fn somafm() -> Vec<Track> {
    let kept = store::state_dir().join("somafm.json");
    let fresh = std::fs::metadata(&kept).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() < 86400);
    let v: Value = if fresh {
        store::load(&kept)
    } else {
        match get_json("https://somafm.com/channels.json") {
            Ok(v) => {
                store::save(&kept, &v);
                v
            }
            Err(_) => store::load(&kept),
        }
    };
    let mut out: Vec<Track> = v["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            // the best mp3 stream, else the first
            let lists = c["playlists"].as_array()?;
            let best = lists.iter().find(|p| p["format"] == "mp3" && p["quality"] == "highest").or(lists.first())?;
            let url = best["url"].as_str().filter(|u| web_url(u))?;
            let genre = c["genre"].as_str().unwrap_or("").replace('|', ", ");
            // its sound: the kind of stream, and the bits a second its address ends with
            // ("groovesalad256.pls"; 130 is SomaFM's name for its 128k AAC)
            let kind = match best["format"].as_str().unwrap_or("") {
                "mp3" => "MP3",
                "aac" | "aacp" => "AAC",
                _ => "",
            };
            let digits: String = url.rsplit('/').next().unwrap_or("").split('.').next().unwrap_or("").chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
            let kbps = digits.parse::<u32>().ok().map(|n| if n == 130 { 128 } else { n }).filter(|n| (16..=512).contains(n));
            let mut t = station(c["title"].as_str()?, &format!("SomaFM · {genre}"), url, c["largeimage"].as_str().or(c["image"].as_str()).map(str::to_string));
            t.sound = crate::track::sound_words(kind, None, 0, kbps, 2);
            Some(t)
        })
        .collect();
    out.sort_by_key(|t| t.title.to_lowercase());
    out
}

/// stations on radio-browser.info by name, the most listened first
pub fn search(q: &str) -> Result<Vec<Track>, String> {
    let url = format!("https://all.api.radio-browser.info/json/stations/search?name={}&limit=50&hidebroken=true&order=clickcount&reverse=true", enc(q));
    let v = ureq::get(&url).header("User-Agent", agent()).call().map_err(|e| e.to_string())?.body_mut().read_json::<Value>().map_err(|e| e.to_string())?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let url = s["url_resolved"].as_str().filter(|u| web_url(u))?;
            let by = [s["countrycode"].as_str().unwrap_or(""), s["tags"].as_str().unwrap_or("").split(',').next().unwrap_or("")]
                .iter()
                .filter(|x| !x.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            // its sound, as the station's entry says (the kind of stream, the bits a second)
            let kind = match s["codec"].as_str().unwrap_or("").to_uppercase().as_str() {
                "AAC+" | "AAC" => "AAC",
                "OGG" => "Vorbis",
                c @ ("MP3" | "OPUS" | "FLAC") => if c == "OPUS" { "Opus" } else if c == "FLAC" { "FLAC" } else { "MP3" },
                _ => "",
            };
            let mut t = station(s["name"].as_str()?.trim(), &by, url, s["favicon"].as_str().filter(|f| web_url(f)).map(str::to_string));
            t.sound = crate::track::sound_words(kind, None, 0, s["bitrate"].as_u64().map(|b| b as u32).filter(|b| *b > 0), 2);
            Some(t)
        })
        .collect())
}

impl Source for Radio {
    fn id(&self) -> &'static str {
        "radio"
    }
    fn label(&self) -> String {
        crate::tr!("Internet radio").into()
    }
    /// nothing asked: KEXP and all of SomaFM; else radio-browser's stations
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let tracks = if q.trim().is_empty() {
            let mut t = vec![kexp()];
            t.extend(somafm());
            t
        } else {
            let ql = q.to_lowercase();
            let mut t: Vec<Track> = std::iter::once(kexp()).chain(somafm()).filter(|s| s.title.to_lowercase().contains(&ql) || s.artist.to_lowercase().contains(&ql)).collect();
            t.extend(search(q)?);
            t
        };
        Ok(tracks.into_iter().map(Found::Song).collect())
    }
    fn open(&self, _list: &str) -> Result<(String, Vec<Track>), String> {
        Err(crate::tr!("stations are played, not opened").into())
    }
}
