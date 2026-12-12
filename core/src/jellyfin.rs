//! Your Jellyfin server's music: with an API key, or your login (exchanged once for a token,
//! which the app keeps in your system's keyring; the password itself is never kept).

use crate::search::Found;
use crate::source::{agent, enc, Source};
use crate::track::Track;
use serde_json::{json, Value};

pub struct Jellyfin {
    pub url: String,
    pub user_id: String,
    pub token: String,
}

const CLIENT: &str = r#"MediaBrowser Client="nekozame-tunes", Device="terminal", DeviceId="nekozame-tunes", Version="1.0""#;

/// your login, once: the token and your user id
pub fn sign_in(url: &str, user: &str, password: &str) -> Result<(String, String), String> {
    let v: Value = ureq::post(&format!("{}/Users/AuthenticateByName", url.trim_end_matches('/')))
        .header("Authorization", CLIENT)
        .header("User-Agent", agent())
        .send_json(json!({"Username": user, "Pw": password}))
        .map_err(|e| crate::tr!("Jellyfin said no: {e}", e = e))?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    let token = v["AccessToken"].as_str().ok_or(crate::tr!("no token from Jellyfin"))?.to_string();
    let id = v["User"]["Id"].as_str().unwrap_or("").to_string();
    Ok((token, id))
}

impl Jellyfin {
    fn get(&self, path: &str) -> Result<Value, String> {
        ureq::get(&format!("{}{path}", self.url.trim_end_matches('/')))
            .header("Authorization", &format!("{CLIENT}, Token=\"{}\"", self.token))
            .header("User-Agent", agent())
            .call()
            .map_err(|e| e.to_string())?
            .body_mut()
            .read_json()
            .map_err(|e| e.to_string())
    }

    fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = format!("{}{path}", self.url.trim_end_matches('/'));
        let auth = format!("{CLIENT}, Token=\"{}\"", self.token);
        let mut r = match (method, body) {
            ("POST", Some(b)) => ureq::post(&url).header("Authorization", &auth).header("User-Agent", agent()).send_json(b),
            ("POST", None) => ureq::post(&url).header("Authorization", &auth).header("User-Agent", agent()).send_empty(),
            _ => ureq::delete(&url).header("Authorization", &auth).header("User-Agent", agent()).call(),
        }
        .map_err(|e| e.to_string())?;
        Ok(r.body_mut().read_json().unwrap_or(Value::Null))
    }

    /// a favorite added (POST) or taken away (DELETE)
    fn favorite(&self, id: &str, on: bool) -> Result<(), String> {
        let url = format!("{}/Users/{}/FavoriteItems/{}", self.url.trim_end_matches('/'), self.user_id, enc(id));
        let auth = format!("{CLIENT}, Token=\"{}\"", self.token);
        let r = if on { ureq::post(&url).header("Authorization", &auth).header("User-Agent", agent()).send_empty() } else { ureq::delete(&url).header("Authorization", &auth).header("User-Agent", agent()).call() };
        r.map(|_| ()).map_err(|e| e.to_string())
    }

    /// with an API key there's no user: the first one's library is shown
    pub fn who(&mut self) -> Result<(), String> {
        if self.user_id.is_empty() {
            let users = self.get("/Users")?;
            self.user_id = users[0]["Id"].as_str().ok_or(crate::tr!("no users on that server"))?.to_string();
        }
        Ok(())
    }

    fn track(&self, s: &Value) -> Track {
        let str_ = |k: &str| s[k].as_str().unwrap_or("").to_string();
        Track {
            item: Some(format!("jellyfin:{}", str_("Id"))),
            title: str_("Name"),
            artist: s["Artists"][0].as_str().map(str::to_string).unwrap_or_else(|| str_("AlbumArtist")),
            album: str_("Album"),
            // its ticks are a ten-millionth of a second
            duration: s["RunTimeTicks"].as_f64().map(|t| t / 1e7),
            number: s["IndexNumber"].as_u64().map(|n| n as u32),
            disc: s["ParentIndexNumber"].as_u64().map(|n| n as u32),
            year: s["ProductionYear"].as_u64().map(|y| y.to_string()),
            mb_recording: s["ProviderIds"]["MusicBrainzTrack"].as_str().map(str::to_string),
            mb_release: s["ProviderIds"]["MusicBrainzAlbum"].as_str().map(str::to_string),
            mb_artist: s["ProviderIds"]["MusicBrainzArtist"].as_str().map(str::to_string),
            ..Default::default()
        }
    }
}

impl Source for Jellyfin {
    fn id(&self) -> &'static str {
        "jellyfin"
    }
    fn label(&self) -> String {
        format!("Jellyfin ({})", self.url.trim_start_matches("https://").trim_start_matches("http://"))
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let base = format!("/Users/{}/Items?Recursive=true&Limit=50&Fields=ProviderIds&searchTerm={}", self.user_id, enc(q));
        let albums = self.get(&format!("{base}&IncludeItemTypes=MusicAlbum"))?;
        let songs = self.get(&format!("{base}&IncludeItemTypes=Audio"))?;
        let mut out: Vec<Found> = albums["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| Found::List {
                title: a["Name"].as_str().unwrap_or("").to_string(),
                by: format!("{} · album", a["AlbumArtist"].as_str().unwrap_or("")),
                url: format!("jellyfin:album:{}", a["Id"].as_str().unwrap_or("")),
            })
            .collect();
        out.extend(songs["Items"].as_array().into_iter().flatten().map(|s| Found::Song(self.track(s))));
        Ok(out)
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        // (one of your playlists there: in its own order)
        if let Some(id) = list.strip_prefix("jellyfin:playlist:") {
            let v = self.get(&format!("/Playlists/{}/Items?UserId={}&Fields=ProviderIds", enc(id), self.user_id))?;
            let tracks: Vec<Track> = v["Items"].as_array().into_iter().flatten().filter(|s| s["Type"] == "Audio").map(|s| self.track(s)).collect();
            let name = self.get(&format!("/Users/{}/Items/{}", self.user_id, enc(id))).ok().and_then(|p| p["Name"].as_str().map(str::to_string)).unwrap_or_default();
            return Ok((name, tracks));
        }
        let id = list.strip_prefix("jellyfin:album:").ok_or(crate::tr!("not an album"))?;
        let v = self.get(&format!("/Users/{}/Items?ParentId={}&Fields=ProviderIds&SortBy=ParentIndexNumber,IndexNumber", self.user_id, enc(id)))?;
        let tracks: Vec<Track> = v["Items"].as_array().into_iter().flatten().map(|s| self.track(s)).collect();
        Ok((tracks.first().map(|t| t.album.clone()).unwrap_or_default(), tracks))
    }
    /// your favorite songs
    fn liked(&self) -> Result<Vec<Track>, String> {
        let v = self.get(&format!("/Users/{}/Items?Recursive=true&IncludeItemTypes=Audio&Filters=IsFavorite&Fields=ProviderIds", self.user_id))?;
        Ok(v["Items"].as_array().into_iter().flatten().map(|s| self.track(s)).collect())
    }
    fn set_liked(&self, t: &Track, on: bool) -> Result<(), String> {
        let id = t.item.as_deref().and_then(|i| i.strip_prefix("jellyfin:")).ok_or("not one of the server's songs")?;
        self.favorite(id, on)
    }
    fn save_playlist(&self, name: &str, songs: &[Track]) -> Result<(), String> {
        let ids: Vec<&str> = songs.iter().filter_map(|t| t.item.as_deref()?.strip_prefix("jellyfin:")).collect();
        let v = self.get(&format!("/Users/{}/Items?Recursive=true&IncludeItemTypes=Playlist", self.user_id))?;
        let have = v["Items"].as_array().into_iter().flatten().find(|p| p["Name"] == name).and_then(|p| p["Id"].as_str()).map(str::to_string);
        match have {
            // (one of that name: emptied, then its songs put in again in their order)
            Some(id) => {
                let now = self.get(&format!("/Playlists/{}/Items?UserId={}", enc(&id), self.user_id))?;
                let entries: Vec<&str> = now["Items"].as_array().into_iter().flatten().filter_map(|i| i["PlaylistItemId"].as_str()).collect();
                if !entries.is_empty() {
                    self.send("DELETE", &format!("/Playlists/{}/Items?EntryIds={}", enc(&id), entries.join(",")), None)?;
                }
                if !ids.is_empty() {
                    self.send("POST", &format!("/Playlists/{}/Items?Ids={}&UserId={}", enc(&id), ids.join(","), self.user_id), None)?;
                }
                Ok(())
            }
            None => self.send("POST", "/Playlists", Some(json!({"Name": name, "Ids": ids, "UserId": self.user_id, "MediaType": "Audio"}))).map(|_| ()),
        }
    }
    fn playlists(&self) -> Result<Vec<Found>, String> {
        let v = self.get(&format!("/Users/{}/Items?Recursive=true&IncludeItemTypes=Playlist", self.user_id))?;
        Ok(v["Items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["MediaType"].as_str().is_none_or(|m| m == "Audio"))
            .map(|p| Found::List { title: p["Name"].as_str().unwrap_or("").to_string(), by: String::new(), url: format!("jellyfin:playlist:{}", p["Id"].as_str().unwrap_or("")) })
            .collect())
    }
    fn stream(&self, t: &Track) -> Option<String> {
        let id = t.item.as_deref()?.strip_prefix("jellyfin:")?;
        Some(format!("{}/Audio/{}/stream?static=true&api_key={}", self.url.trim_end_matches('/'), enc(id), self.token))
    }
}
