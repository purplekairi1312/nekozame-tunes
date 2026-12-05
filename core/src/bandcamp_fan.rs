//! Your Bandcamp login (optional): what you bought (played in full, downloaded in the format
//! you pick), and your wishlist (read, added to, taken from). Through the calls Bandcamp's own
//! site makes, with your browser's cookies (its "identity" one); no password. Buying stays on
//! the site.

use crate::search::Found;
use crate::source::{agent, Source};
use crate::track::{web_url, Track};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

/// something you bought or wished for: an album ("a") or a track ("t")
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// "a1051441492": its kind and id, as Bandcamp names it
    pub key: String,
    pub title: String,
    pub artist: String,
    /// its page
    pub url: String,
    pub art: Option<String>,
    /// the purchase's download page (bought things only)
    pub download: Option<String>,
}

/// how long a reading of the collection or the wishlist is kept
const KEPT: std::time::Duration = std::time::Duration::from_secs(600);

pub struct Fan {
    cookie: String,
    pub id: u64,
    pub name: String,
    /// the bought songs' streams, from the last reading of the collection
    streams: Mutex<HashMap<String, Track>>,
    /// the bought albums' songs, by item
    lists: Mutex<HashMap<String, Vec<Track>>>,
    items: Mutex<Vec<Item>>,
    /// when the collection and the wishlist were last read (kept ten minutes: reading them
    /// is every page of them, slow on a big collection)
    read: Mutex<Option<std::time::Instant>>,
    wished: Mutex<Option<(std::time::Instant, Vec<Item>)>>,
}

/// the bandcamp.com cookies in cookies.txt text, as a Cookie header
pub fn cookie_header(text: &str) -> String {
    text.lines()
        .map(|l| l.strip_prefix("#HttpOnly_").unwrap_or(l))
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() >= 7 && f[0].trim_start_matches('.').ends_with("bandcamp.com")).then(|| format!("{}={}", f[5], f[6].trim_end()))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// a picture of Bandcamp's by its number
pub fn art_url(id: u64) -> String {
    format!("https://f4.bcbits.com/img/a{id:010}_10.jpg")
}

fn item(v: &Value, downloads: &Value) -> Option<Item> {
    let kind = v["tralbum_type"].as_str()?;
    let id = v["tralbum_id"].as_u64()?;
    let sale = format!("{}{}", v["sale_item_type"].as_str().unwrap_or(""), v["sale_item_id"].as_u64().unwrap_or(0));
    Some(Item {
        key: format!("{kind}{id}"),
        title: v["item_title"].as_str().unwrap_or("").to_string(),
        artist: v["band_name"].as_str().unwrap_or("").to_string(),
        url: v["item_url"].as_str().filter(|u| web_url(u)).unwrap_or("").to_string(),
        art: v["item_art_id"].as_u64().map(art_url),
        download: downloads[&sale].as_str().filter(|u| web_url(u)).map(str::to_string),
    })
}

/// a bought item's songs, from the collection's tracklists
pub fn songs(key: &str, list: &Value, it: &Item) -> Vec<Track> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            // only songs with a stream (some can't be played)
            t["file"].as_object()?.values().find_map(|u| u.as_str()).filter(|u| web_url(u))?;
            let n = t["track_number"].as_u64().map(|n| n as u32);
            Some(Track {
                item: Some(format!("bcfan:{key}:{}", n.unwrap_or(1))),
                title: t["title"].as_str().unwrap_or("").to_string(),
                artist: t["artist"].as_str().filter(|a| !a.is_empty()).unwrap_or(&it.artist).to_string(),
                album: if key.starts_with('a') { it.title.clone() } else { String::new() },
                duration: t["duration"].as_f64(),
                number: n,
                art: it.art.clone(),
                ..Default::default()
            })
        })
        .collect()
}

impl Fan {
    /// from cookies.txt text: who's logged in (Bandcamp's own answer)
    pub fn from_cookies(text: &str) -> Result<Self, String> {
        let cookie = cookie_header(text);
        if !cookie.contains("identity=") {
            return Err(crate::tr!("not logged in to Bandcamp in that browser").into());
        }
        let mut fan = Fan { cookie, id: 0, name: String::new(), streams: Mutex::default(), lists: Mutex::default(), items: Mutex::default(), read: Mutex::default(), wished: Mutex::default() };
        let v = fan.get("https://bandcamp.com/api/fan/2/collection_summary")?;
        fan.id = v["fan_id"].as_u64().ok_or(crate::tr!("Bandcamp didn't say who you are: log in at bandcamp.com again"))?;
        fan.name = v["collection_summary"]["username"].as_str().unwrap_or("").to_string();
        Ok(fan)
    }

    fn get(&self, url: &str) -> Result<Value, String> {
        ureq::get(url).header("Cookie", &self.cookie).header("User-Agent", agent()).call().map_err(|e| format!("Bandcamp: {e}"))?.body_mut().with_config().limit(50 << 20).read_json().map_err(|e| e.to_string())
    }

    fn post(&self, url: &str, body: Value) -> Result<Value, String> {
        ureq::post(url).header("Cookie", &self.cookie).header("User-Agent", agent()).send_json(body).map_err(|e| format!("Bandcamp: {e}"))?.body_mut().with_config().limit(50 << 20).read_json().map_err(|e| e.to_string())
    }

    fn page(&self, url: &str) -> Result<String, String> {
        ureq::get(url).header("Cookie", &self.cookie).header("User-Agent", agent()).call().map_err(|e| format!("Bandcamp: {e}"))?.body_mut().with_config().limit(20 << 20).read_to_string().map_err(|e| e.to_string())
    }

    /// every page of a list of yours ("collection_items" or "wishlist_items")
    fn pages(&self, what: &str) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let mut token = "9999999999::a::".to_string();
        for _ in 0..200 {
            let v = self.post(&format!("https://bandcamp.com/api/fancollection/1/{what}"), json!({"fan_id": self.id, "older_than_token": token, "count": 100}))?;
            let more = v["more_available"].as_bool().unwrap_or(false);
            token = v["last_token"].as_str().unwrap_or("").to_string();
            out.push(v);
            if !more || token.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    /// what you bought, newest first (and their songs, kept for playing)
    pub fn collection(&self) -> Result<Vec<Item>, String> {
        if self.read.lock().unwrap().is_some_and(|at| at.elapsed() < KEPT) {
            return Ok(self.items.lock().unwrap().clone());
        }
        self.read_collection()
    }

    /// every song of what you bought, newest purchase first
    pub fn bought_songs(&self) -> Result<Vec<Track>, String> {
        let items = self.collection()?;
        let lists = self.lists.lock().unwrap();
        Ok(items.iter().flat_map(|it| lists.get(&it.key).cloned().unwrap_or_default()).collect())
    }

    /// the collection read from Bandcamp now, whatever is kept
    pub fn read_collection(&self) -> Result<Vec<Item>, String> {
        let mut items = Vec::new();
        let mut lists = HashMap::new();
        let mut streams = HashMap::new();
        for page in self.pages("collection_items")? {
            for v in page["items"].as_array().into_iter().flatten() {
                let Some(it) = item(v, &page["redownload_urls"]) else { continue };
                let raw = &page["tracklists"][&it.key];
                let tracks = songs(&it.key, raw, &it);
                for (t, r) in tracks.iter().zip(raw.as_array().into_iter().flatten().filter(|r| r["file"].as_object().is_some_and(|f| !f.is_empty()))) {
                    let mut s = t.clone();
                    s.url = r["file"].as_object().and_then(|f| f.values().find_map(|u| u.as_str())).map(str::to_string);
                    streams.insert(t.item.clone().unwrap_or_default(), s);
                }
                lists.insert(it.key.clone(), tracks);
                items.push(it);
            }
        }
        *self.streams.lock().unwrap() = streams;
        *self.lists.lock().unwrap() = lists;
        *self.items.lock().unwrap() = items.clone();
        *self.read.lock().unwrap() = Some(std::time::Instant::now());
        Ok(items)
    }

    pub fn wishlist(&self) -> Result<Vec<Item>, String> {
        if let Some((at, items)) = self.wished.lock().unwrap().as_ref()
            && at.elapsed() < KEPT
        {
            return Ok(items.clone());
        }
        let mut items = Vec::new();
        for page in self.pages("wishlist_items")? {
            items.extend(page["items"].as_array().into_iter().flatten().filter_map(|v| item(v, &Value::Null)));
        }
        *self.wished.lock().unwrap() = Some((std::time::Instant::now(), items.clone()));
        Ok(items)
    }

    /// an album's or track's page, read logged in: its id, kind ("album" or "track"), band,
    /// and the page's crumbs (the site's tokens for its calls)
    fn ids(&self, url: &str) -> Result<(u64, String, u64, Value), String> {
        if !web_url(url) {
            return Err(crate::tr!("not a Bandcamp page").into());
        }
        let html = self.page(url)?;
        let blob = |attr: &str| -> Option<Value> {
            let start = html.find(&format!("{attr}=\""))? + attr.len() + 2;
            let end = start + html[start..].find('"')?;
            serde_json::from_str(&unescape(&html[start..end])).ok()
        };
        let tralbum = blob("data-tralbum").ok_or(crate::tr!("that page isn't an album or a track"))?;
        let id = tralbum["id"].as_u64().ok_or(crate::tr!("no id on that page"))?;
        let kind = if tralbum["item_type"].as_str() == Some("track") { "track" } else { "album" };
        let band = tralbum["current"]["band_id"].as_u64().or_else(|| blob("data-band").and_then(|b| b["id"].as_u64())).ok_or(crate::tr!("no band on that page"))?;
        Ok((id, kind.to_string(), band, blob("data-crumbs").unwrap_or(Value::Null)))
    }

    /// onto your wishlist, or off it: the call the page's own heart button makes
    pub fn wish(&self, url: &str, yes: bool) -> Result<(), String> {
        let (id, kind, band, crumbs) = self.ids(url)?;
        let call = if yes { "collect_item_cb" } else { "uncollect_item_cb" };
        let crumb = crumbs[call].as_str().ok_or(crate::tr!("Bandcamp's page has no wishlist button for you (logged out?)"))?;
        // to the page's own site, as the page does
        let origin = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        let form = format!("fan_id={}&item_id={id}&item_type={kind}&band_id={band}&crumb={}", self.id, crate::mb::enc(crumb));
        let v: Value = ureq::post(&format!("{origin}/{call}"))
            .header("Cookie", &self.cookie)
            .header("User-Agent", agent())
            .header("Content-Type", "application/x-www-form-urlencoded")
            // as from the page itself (Bandcamp checks)
            .header("Referer", url)
            .header("Origin", &origin)
            .config()
            .http_status_as_error(false)
            .build()
            .send(form)
            .map_err(|e| format!("Bandcamp: {e}"))?
            .body_mut()
            .read_json()
            .map_err(|_| crate::tr!("Bandcamp didn't take it").to_string())?;
        if v["ok"].as_bool() == Some(true) {
            Ok(())
        } else {
            Err(crate::tr!("Bandcamp said no: {why}", why = v["error"].as_str().unwrap_or("?")))
        }
    }

    /// where a purchase downloads from, in a format ("flac", "mp3-320", "mp3-v0", "alac",
    /// "aac-hi", "vorbis", "wav", "aiff-lossless"): the file's address, once Bandcamp has it ready
    pub fn download_link(&self, it: &Item, format: &str) -> Result<String, String> {
        let page = it.download.as_deref().ok_or(crate::tr!("that one wasn't bought (or can't be downloaded)"))?;
        let html = self.page(page)?;
        let start = html.find("data-blob=\"").ok_or(crate::tr!("no download on that page"))? + 11;
        let end = start + html[start..].find('"').ok_or("no download on that page")?;
        let blob: Value = serde_json::from_str(&unescape(&html[start..end])).map_err(|e| e.to_string())?;
        let downloads = &blob["digital_items"][0]["downloads"];
        let url = downloads[format]["url"].as_str().ok_or_else(|| {
            let have: Vec<&String> = downloads.as_object().map(|d| d.keys().collect()).unwrap_or_default();
            crate::tr!("not in {format} (there's: {have})", format = format, have = have.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))
        })?;
        // Bandcamp prepares the file first: its status, asked until it's ready
        let stat = url.replacen("/download/", "/statdownload/", 1) + "&.vrs=1";
        for _ in 0..60 {
            // "if ( window.Downloads ) { Downloads.statResult ( {...} ) };": the {...}
            let text = self.page(&stat)?;
            let json = text.find("statResult").and_then(|i| text[i..].find('{').map(|j| i + j));
            if let Some(a) = json
                && let Some(Ok(v)) = serde_json::Deserializer::from_str(&text[a..]).into_iter::<Value>().next()
                && v["result"] == "ok"
                && let Some(u) = v["download_url"].as_str().filter(|u| web_url(u))
            {
                return Ok(u.to_string());
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        Err(crate::tr!("Bandcamp didn't get the download ready in two minutes").into())
    }

    /// a bought song's stream: Bandcamp's address (it needs your cookie) to the audio's own,
    /// which mpv can open as it is
    pub fn resolve(&self, url: &str) -> Option<String> {
        let r = ureq::get(url)
            .header("Cookie", &self.cookie)
            .header("User-Agent", agent())
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .build()
            .call()
            .ok()?;
        r.headers().get("location").and_then(|l| l.to_str().ok()).filter(|l| web_url(l)).map(str::to_string)
    }

    pub fn cookie(&self) -> &str {
        &self.cookie
    }

    pub fn item(&self, key: &str) -> Option<Item> {
        self.items.lock().unwrap().iter().find(|i| i.key == key).cloned()
    }
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// what you bought, as a source: albums and tracks, played in full
pub struct Collection(pub std::sync::Arc<Fan>);

impl Source for Collection {
    fn id(&self) -> &'static str {
        "bcfan"
    }
    fn label(&self) -> String {
        crate::tr!("Bandcamp collection").into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let ql = q.trim().to_lowercase();
        Ok(self
            .0
            .collection()?
            .into_iter()
            .filter(|i| ql.is_empty() || i.title.to_lowercase().contains(&ql) || i.artist.to_lowercase().contains(&ql))
            .map(|i| Found::List { title: i.title, by: i.artist, url: format!("bcfan:{}", i.key) })
            .collect())
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        let key = list.strip_prefix("bcfan:").ok_or(crate::tr!("not yours"))?;
        if self.0.lists.lock().unwrap().is_empty() {
            self.0.collection()?;
        }
        let title = self.0.item(key).map(|i| i.title).unwrap_or_default();
        Ok((title, self.0.lists.lock().unwrap().get(key).cloned().unwrap_or_default()))
    }
    /// a bought song's stream (Bandcamp's, signed for a while: read again when it's old)
    fn stream(&self, t: &Track) -> Option<String> {
        let key = t.item.clone()?;
        if !self.0.streams.lock().unwrap().contains_key(&key) {
            self.0.collection().ok()?;
        }
        let url = self.0.streams.lock().unwrap().get(&key).and_then(|s| s.url.clone())?;
        // (a kept address grown old: the collection read again, once)
        self.0.resolve(&url).or_else(|| {
            self.0.read_collection().ok()?;
            let url = self.0.streams.lock().unwrap().get(&key).and_then(|s| s.url.clone())?;
            self.0.resolve(&url)
        })
    }
}

/// your wishlist, as a source (its albums open as Bandcamp pages)
pub struct Wishlist(pub std::sync::Arc<Fan>);

impl Source for Wishlist {
    fn id(&self) -> &'static str {
        "bcwish"
    }
    fn label(&self) -> String {
        crate::tr!("Bandcamp wishlist").into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let ql = q.trim().to_lowercase();
        Ok(self
            .0
            .wishlist()?
            .into_iter()
            .filter(|i| ql.is_empty() || i.title.to_lowercase().contains(&ql) || i.artist.to_lowercase().contains(&ql))
            .map(|i| Found::List { title: i.title, by: i.artist, url: format!("bandcamp:{}", i.url) })
            .collect())
    }
    fn open(&self, _list: &str) -> Result<(String, Vec<Track>), String> {
        Err(crate::tr!("opened as a Bandcamp page").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cookies() {
        let t = "# Netscape\n.bandcamp.com\tTRUE\t/\tTRUE\t0\tidentity\tabc\n#HttpOnly_bandcamp.com\tFALSE\t/\tTRUE\t0\tjs_logged_in\t1\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tno\n";
        assert_eq!(cookie_header(t), "identity=abc; js_logged_in=1");
    }
    #[test]
    fn collection_page() {
        // a recorded collection_items answer, shortened
        let page: Value = serde_json::from_str(r#"{"items":[{"tralbum_type":"a","tralbum_id":1051441492,"item_title":"Gloam","band_name":"Poloma",
            "item_url":"https://poloma.bandcamp.com/album/gloam","sale_item_id":410174789,"sale_item_type":"p","item_art_id":3489262862}],
            "redownload_urls":{"p410174789":"https://bandcamp.com/download?from=collection&payment_id=1&sig=x&sitem_id=410174789"},
            "tracklists":{"a1051441492":[{"title":"Gloam","artist":"","track_number":1,"duration":301.5,"file":{"mp3-v0":"https://t4.bcbits.com/stream/x"}}]}}"#).unwrap();
        let it = item(&page["items"][0], &page["redownload_urls"]).unwrap();
        assert_eq!(it.key, "a1051441492");
        assert!(it.download.is_some());
        assert_eq!(it.art.as_deref(), Some("https://f4.bcbits.com/img/a3489262862_10.jpg"));
        let s = songs(&it.key, &page["tracklists"][&it.key], &it);
        assert_eq!(s[0].artist, "Poloma");
        assert_eq!(s[0].item.as_deref(), Some("bcfan:a1051441492:1"));
    }
}
