//! The sources besides YouTube Music, radio, podcasts and your files: your Subsonic or
//! Jellyfin server, Bandcamp, SoundCloud. Their addresses and user names are in sources.json (the TUI's format);
//! their passwords and tokens sealed with Android's keystore, never in a file as they are.

use crate::java;
use nekozame_tunes_core::jellyfin::{self, Jellyfin};
use nekozame_tunes_core::source::Source;
use nekozame_tunes_core::subsonic::Subsonic;
use nekozame_tunes_core::track::web_url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use nekozame_tunes_core::bandcamp_fan::{Collection, Fan, Wishlist};
use nekozame_tunes_core::search::Found;
use nekozame_tunes_core::track::Track;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Server {
    pub url: String,
    pub user: String,
    /// Jellyfin's id for you
    #[serde(default)]
    pub user_id: String,
}

/// the keyring's name for it, the TUI's
fn secret_name(what: &str, s: &Server) -> String {
    format!("{what} {} {}", s.url, s.user)
}

fn address(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/').to_string();
    if !web_url(&url) { Err("the address starts with https:// (or http://)".into()) } else { Ok(url) }
}

/// a Subsonic server's login, checked, its password sealed
pub fn add_subsonic(url: &str, user: &str, password: &str) -> Result<Server, String> {
    let url = address(url)?;
    Subsonic { url: url.clone(), user: user.into(), password: password.into() }.ping()?;
    let s = Server { url, user: user.into(), user_id: String::new() };
    if !java::keep_secret(&secret_name("subsonic", &s), password) {
        return Err("couldn't keep the password".into());
    }
    Ok(s)
}

/// a Jellyfin server: an API key (no user), or a login exchanged for a token
pub fn add_jellyfin(url: &str, user: &str, password_or_key: &str) -> Result<Server, String> {
    let url = address(url)?;
    let (token, user_id) = if user.is_empty() {
        let mut j = Jellyfin { url: url.clone(), user_id: String::new(), token: password_or_key.into() };
        j.who()?;
        (password_or_key.to_string(), j.user_id)
    } else {
        jellyfin::sign_in(&url, user, password_or_key)?
    };
    let s = Server { url, user: user.into(), user_id };
    if !java::keep_secret(&secret_name("jellyfin", &s), &token) {
        return Err("couldn't keep the token".into());
    }
    Ok(s)
}

/// the sources ticked here, ready to ask (a server without its secret is left out, with why)
pub fn build(on: impl Fn(&str) -> bool, saved: &Map<String, Value>) -> (Vec<Arc<dyn Source>>, Vec<String>) {
    let mut out: Vec<Arc<dyn Source>> = Vec::new();
    let mut problems = Vec::new();
    let server = |k: &str| saved.get(k).and_then(|v| serde_json::from_value::<Server>(v.clone()).ok());
    if on("subsonic") {
        match server("subsonic").and_then(|s| java::secret(&secret_name("subsonic", &s)).map(|p| (s, p))) {
            Some((s, p)) => out.push(Arc::new(Subsonic { url: s.url, user: s.user, password: p })),
            None => problems.push(crate::i18n::t("Subsonic server: set it up again")),
        }
    }
    if on("jellyfin") {
        match server("jellyfin").and_then(|s| java::secret(&secret_name("jellyfin", &s)).map(|t| (s, t))) {
            Some((s, t)) => out.push(Arc::new(Jellyfin { url: s.url, user_id: s.user_id, token: t })),
            None => problems.push(crate::i18n::t("Jellyfin: set it up again")),
        }
    }
    if on("bcfan") {
        out.push(Arc::new(Bought));
        out.push(Arc::new(Wished));
    }
    if on("bandcamp") {
        out.push(Arc::new(crate::pages::Bandcamp));
    }
    if on("soundcloud") {
        out.push(Arc::new(crate::pages::SoundCloud));
    }
    (out, problems)
}

/// which of them a list or song is ("subsonic:album:ID", "jellyfin:ID")
pub fn owner<'a>(all: &'a [Arc<dyn Source>], name: &str) -> Option<&'a Arc<dyn Source>> {
    let id = name.split(':').next()?;
    all.iter().find(|s| s.id() == id)
}

// ---- Bandcamp with login: the login page's cookies (the WebView keeps them, never us)

static FAN: Mutex<Option<Arc<Fan>>> = Mutex::new(None);

/// you on Bandcamp (asked of Bandcamp once, then kept while the app runs)
pub fn fan() -> Result<Arc<Fan>, String> {
    if let Some(f) = FAN.lock().unwrap().as_ref() {
        return Ok(f.clone());
    }
    let header = java::cookies("https://bandcamp.com");
    let text: String = header.split(';').filter_map(|kv| kv.trim().split_once('=')).map(|(k, v)| format!(".bandcamp.com\tTRUE\t/\tTRUE\t0\t{k}\t{v}\n")).collect();
    let f = Arc::new(Fan::from_cookies(&text).map_err(|_| "not logged in to Bandcamp".to_string())?);
    *FAN.lock().unwrap() = Some(f.clone());
    Ok(f)
}

pub fn forget_fan() {
    *FAN.lock().unwrap() = None;
}

/// what you bought on Bandcamp
struct Bought;

impl Source for Bought {
    fn id(&self) -> &'static str {
        "bcfan"
    }
    fn label(&self) -> String {
        "Bought".into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        Collection(fan()?).search(q)
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        Collection(fan()?).open(list)
    }
    fn stream(&self, t: &Track) -> Option<String> {
        Collection(fan().ok()?).stream(t)
    }
}

/// your Bandcamp wishlist (its albums open as Bandcamp pages)
struct Wished;

impl Source for Wished {
    fn id(&self) -> &'static str {
        "bcwish"
    }
    fn label(&self) -> String {
        "Wishlist".into()
    }
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        Wishlist(fan()?).search(q)
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        crate::pages::bandcamp_open(list.strip_prefix("bandcamp:").unwrap_or(list))
    }
}
