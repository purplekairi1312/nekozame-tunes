//! Your own server, through the Subsonic API (OpenSubsonic): Navidrome, Gonic, Airsonic,
//! Ampache... Signed in with a token (md5 of your password and a fresh salt, the API's own
//! way); the password itself is kept by the app in your system's keyring, never in a file.

use crate::search::Found;
use crate::source::{agent, enc, Source};
use crate::track::Track;
use serde_json::Value;

pub struct Subsonic {
    pub url: String,
    pub user: String,
    pub password: String,
}

fn salt() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}", md5::compute(format!("{n}{}", std::process::id())))[..12].to_string()
}

impl Subsonic {
    /// an API address, signed
    fn api(&self, method: &str, args: &str) -> String {
        let s = salt();
        let t = format!("{:x}", md5::compute(format!("{}{s}", self.password)));
        format!("{}/rest/{method}?u={}&t={t}&s={s}&v=1.16.1&c=nekozame-tunes&f=json{args}", self.url.trim_end_matches('/'), enc(&self.user))
    }

    fn call(&self, method: &str, args: &str) -> Result<Value, String> {
        let v: Value = ureq::get(&self.api(method, args)).header("User-Agent", agent()).call().map_err(|e| e.to_string())?.body_mut().read_json().map_err(|e| e.to_string())?;
        let r = &v["subsonic-response"];
        if r["status"] != "ok" {
            return Err(crate::tr!("the server said: {why}", why = r["error"]["message"].as_str().unwrap_or("no")));
        }
        Ok(r.clone())
    }

    /// the login works
    pub fn ping(&self) -> Result<(), String> {
        self.call("ping.view", "").map(|_| ())
    }

    fn track(&self, s: &Value) -> Track {
        let str_ = |k: &str| s[k].as_str().unwrap_or("").to_string();
        Track {
            item: Some(format!("subsonic:{}", str_("id"))),
            title: str_("title"),
            artist: str_("artist"),
            album: str_("album"),
            duration: s["duration"].as_f64(),
            number: s["track"].as_u64().map(|n| n as u32),
            disc: s["discNumber"].as_u64().map(|n| n as u32),
            year: s["year"].as_u64().map(|y| y.to_string()),
            mb_recording: s["musicBrainzId"].as_str().filter(|x| !x.is_empty()).map(str::to_string),
            ..Default::default()
        }
    }

    /// a cover's address (signed: shown, never kept in a playlist)
    pub fn cover(&self, id: &str) -> String {
        self.api("getCoverArt.view", &format!("&id={}&size=300", enc(id)))
    }
}

impl Source for Subsonic {
    fn id(&self) -> &'static str {
        "subsonic"
    }
    fn label(&self) -> String {
        crate::tr!("Your server ({address})", address = self.url.trim_start_matches("https://").trim_start_matches("http://"))
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let r = self.call("search3.view", &format!("&query={}&songCount=50&albumCount=20&artistCount=0", enc(q)))?;
        let res = &r["searchResult3"];
        let mut out: Vec<Found> = res["album"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| Found::List {
                title: a["name"].as_str().unwrap_or("").to_string(),
                by: format!("{} · album", a["artist"].as_str().unwrap_or("")),
                url: format!("subsonic:album:{}", a["id"].as_str().unwrap_or("")),
            })
            .collect();
        out.extend(res["song"].as_array().into_iter().flatten().map(|s| Found::Song(self.track(s))));
        Ok(out)
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        // (one of your playlists there)
        if let Some(id) = list.strip_prefix("subsonic:playlist:") {
            let r = self.call("getPlaylist.view", &format!("&id={}", enc(id)))?;
            let p = &r["playlist"];
            let tracks = p["entry"].as_array().into_iter().flatten().map(|s| self.track(s)).collect();
            return Ok((p["name"].as_str().unwrap_or("").to_string(), tracks));
        }
        let id = list.strip_prefix("subsonic:album:").ok_or(crate::tr!("not an album"))?;
        let r = self.call("getAlbum.view", &format!("&id={}", enc(id)))?;
        let a = &r["album"];
        let tracks = a["song"].as_array().into_iter().flatten().map(|s| self.track(s)).collect();
        Ok((a["name"].as_str().unwrap_or("").to_string(), tracks))
    }
    fn stream(&self, t: &Track) -> Option<String> {
        let id = t.item.as_deref()?.strip_prefix("subsonic:")?;
        Some(self.api("stream.view", &format!("&id={}", enc(id))))
    }
    /// the songs you starred
    fn liked(&self) -> Result<Vec<Track>, String> {
        let r = self.call("getStarred2.view", "")?;
        Ok(r["starred2"]["song"].as_array().into_iter().flatten().map(|s| self.track(s)).collect())
    }
    fn set_liked(&self, t: &Track, on: bool) -> Result<(), String> {
        let id = t.item.as_deref().and_then(|i| i.strip_prefix("subsonic:")).ok_or("not one of the server's songs")?;
        self.call(if on { "star.view" } else { "unstar.view" }, &format!("&id={}", enc(id))).map(|_| ())
    }
    fn save_playlist(&self, name: &str, songs: &[Track]) -> Result<(), String> {
        let ids: String = songs.iter().filter_map(|t| t.item.as_deref()?.strip_prefix("subsonic:")).map(|id| format!("&songId={}", enc(id))).collect();
        // (one of that name: its songs replaced, the API's own way, by its id)
        let r = self.call("getPlaylists.view", "")?;
        let have = r["playlists"]["playlist"].as_array().into_iter().flatten().find(|p| p["name"] == name && p["owner"] == self.user.as_str()).and_then(|p| p["id"].as_str()).map(str::to_string);
        let which = match have {
            Some(id) => format!("&playlistId={}", enc(&id)),
            None => format!("&name={}", enc(name)),
        };
        self.call("createPlaylist.view", &format!("{which}{ids}")).map(|_| ())
    }
    fn playlists(&self) -> Result<Vec<Found>, String> {
        let r = self.call("getPlaylists.view", "")?;
        Ok(r["playlists"]["playlist"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| Found::List {
                title: p["name"].as_str().unwrap_or("").to_string(),
                by: p["owner"].as_str().unwrap_or("").to_string(),
                url: format!("subsonic:playlist:{}", p["id"].as_str().unwrap_or("")),
            })
            .collect())
    }
}
