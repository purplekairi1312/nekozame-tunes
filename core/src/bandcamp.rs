//! Bandcamp: albums and songs found through its own search; played and opened through yt-dlp
//! (by the app), as their pages. Buying on Bandcamp pays the artists best.

use crate::search::Found;
use crate::source::{agent, Source};
use crate::track::{web_url, Track};
use serde_json::{json, Value};

pub struct Bandcamp;

impl Source for Bandcamp {
    fn id(&self) -> &'static str {
        "bandcamp"
    }
    fn label(&self) -> String {
        "Bandcamp".into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let v: Value = ureq::post("https://bandcamp.com/api/bcsearch_public_api/1/autocomplete_elastic")
            .header("User-Agent", agent())
            .send_json(json!({"search_text": q, "search_filter": "", "full_page": true, "fan_id": null}))
            .map_err(|e| e.to_string())?
            .body_mut()
            .read_json()
            .map_err(|e| e.to_string())?;
        Ok(v["auto"]["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let url = r["item_url_path"].as_str().filter(|u| web_url(u))?.to_string();
                let name = r["name"].as_str()?.to_string();
                let band = r["band_name"].as_str().unwrap_or("").to_string();
                match r["type"].as_str()? {
                    "a" => Some(Found::List { title: name, by: format!("{band} · album"), url: format!("bandcamp:{url}") }),
                    "t" => Some(Found::Song(Track {
                        title: name,
                        artist: band,
                        album: r["album_name"].as_str().unwrap_or("").to_string(),
                        url: Some(url),
                        art: r["img"].as_str().map(str::to_string),
                        ..Default::default()
                    })),
                    _ => None,
                }
            })
            .collect())
    }
    /// opened by the app (yt-dlp reads Bandcamp's album pages)
    fn open(&self, _list: &str) -> Result<(String, Vec<Track>), String> {
        Err(crate::tr!("opened through yt-dlp").into())
    }
}
