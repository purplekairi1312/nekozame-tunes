//! What's kept: the settings (~/.config/nekozame-tunes/config.toml), your playlists (one file
//! each in ~/.local/share/nekozame-tunes/playlists, easy to back up or sync), and history,
//! recent searches and what MusicBrainz said (~/.local/state/nekozame-tunes).

use crate::track::Track;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
}
fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| home().join(fallback))
}
pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("nekozame-tunes")
}
pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("nekozame-tunes")
}
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("nekozame-tunes")
}
pub fn playlists_dir() -> PathBuf {
    data_dir().join("playlists")
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    /// the YouTube account (optional, off unless set): only for your YouTube Music library
    /// (playlists, saving, likes), never for playing. Its login: this browser's cookies (read
    /// when needed: firefox, chromium, or "firefox:PROFILE" for Zen) or a cookies.txt
    pub account_browser: Option<String>,
    pub account_cookies: Option<String>,
    /// downloads go here (yt-dlp's best audio, tagged from MusicBrainz)
    pub music_dir: Option<PathBuf>,
    /// and then to beets, when set (its command: "beet")
    pub beets: Option<String>,
    /// your own files, shown in the library
    pub local_dirs: Vec<PathBuf>,
    pub listenbrainz_token: Option<String>,
    /// Discord's "listening to" (optional): a Discord application's id, made at
    /// discord.com/developers (Discord shows its name and picture)
    pub discord_app_id: Option<String>,
    /// even loudness from song to song (mpv's loudnorm)
    pub normalize: bool,
    /// which of YouTube's players yt-dlp asks for playing: the ones whose audio mpv can
    /// open change now and then; this is the list that works today
    pub youtube_clients: String,
    /// what Bandcamp purchases download as: flac, mp3-320, mp3-v0, alac, aac-hi, vorbis, wav,
    /// aiff-lossless
    pub bandcamp_format: String,
    /// "en", "es" or "ca": the language, when it isn't the system's
    pub language: Option<String>,
    /// your own MilkDrop presets (a folder); else the Cream of the Crop pack, fetched once
    pub milkdrop_presets: Option<PathBuf>,
    /// a related song when the queue ends (YouTube Music's radio)
    pub radio: bool,
    pub colors: Vec<(String, String)>,
    /// your own keys: an action's name and its key
    pub keys: Vec<(String, String)>,
    /// the mouse (clicks and the wheel); off leaves the terminal's own text selection
    pub mouse: bool,
}

pub fn config() -> Config {
    let text = std::fs::read_to_string(config_dir().join("config.toml")).unwrap_or_default();
    let t: toml::Table = text.parse().unwrap_or_default();
    let s = |k: &str| t.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_string);
    let b = |k: &str, d: bool| t.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
    let expand = |p: String| PathBuf::from(p.replacen('~', &home().display().to_string(), 1));
    Config {
        account_browser: s("account_browser"),
        account_cookies: s("account_cookies").map(|p| expand(p).display().to_string()),
        music_dir: s("music_dir").map(expand),
        beets: s("beets"),
        local_dirs: t
            .get("local_dirs")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(|p| expand(p.to_string())).collect())
            .unwrap_or_default(),
        listenbrainz_token: s("listenbrainz_token"),
        discord_app_id: s("discord_app_id"),
        normalize: b("normalize", true),
        language: s("language"),
        milkdrop_presets: s("milkdrop_presets").map(expand),
        bandcamp_format: s("bandcamp_format").unwrap_or_else(|| "flac".into()),
        youtube_clients: s("youtube_clients").unwrap_or_else(|| "web_music,tv_simply".into()),
        radio: b("radio", true),
        keys: t
            .get("keys")
            .and_then(|v| v.as_table())
            .map(|c| c.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
            .unwrap_or_default(),
        mouse: b("mouse", true),
        colors: t
            .get("colors")
            .and_then(|v| v.as_table())
            .map(|c| c.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
            .unwrap_or_default(),
    }
}

pub fn load<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// written to a temporary file first, then moved: a crash never leaves half a file
pub fn save<T: Serialize>(path: &Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if let Ok(text) = serde_json::to_string_pretty(value)
        && std::fs::write(&tmp, text).is_ok()
    {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<Track>,
    /// imported from YouTube: where from (to read it again); "ytm:ID": its copy on your
    /// YouTube Music, kept the same as this one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// made while logged in to YouTube Music: it goes there too
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync: bool,
    /// changed since YouTube Music's copy was last made the same
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    /// a copy on your Subsonic or Jellyfin server too, with the songs it has (off unless you
    /// switch it on, in the playlist's menu)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub server: bool,
}

impl Playlist {
    /// its YouTube Music playlist, when it has one (your liked songs aren't one to edit)
    pub fn ytm(&self) -> Option<&str> {
        self.source.as_deref().and_then(|s| s.strip_prefix("ytm:")).filter(|id| *id != "LM")
    }
}

/// a file name for a playlist's name
fn file_of(name: &str) -> PathBuf {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).collect();
    playlists_dir().join(format!("{}.json", safe.trim()))
}

pub fn playlists() -> Vec<Playlist> {
    let mut all: Vec<Playlist> = std::fs::read_dir(playlists_dir())
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .map(|e| load::<Playlist>(&e.path()))
                .filter(|p| !p.name.is_empty())
                .collect()
        })
        .unwrap_or_default();
    all.sort_by_key(|p| p.name.to_lowercase());
    all
}

pub fn save_playlist(p: &Playlist) {
    save(&file_of(&p.name), p);
}

pub fn delete_playlist(name: &str) {
    let _ = std::fs::remove_file(file_of(name));
}

/// m3u with each song's address, and its title for players that show it
pub fn export_m3u(p: &Playlist, to: &Path) -> std::io::Result<()> {
    let mut out = String::from("#EXTM3U\n");
    for t in &p.tracks {
        if let Some(src) = t.source() {
            out += &format!("#EXTINF:{},{}\n{src}\n", t.duration.unwrap_or(-1.0) as i64, t.label());
        }
    }
    std::fs::write(to, out)
}

/// an m3u's songs: YouTube addresses and files
pub fn import_m3u(from: &Path) -> std::io::Result<Vec<Track>> {
    let text = std::fs::read_to_string(from)?;
    let mut tracks = Vec::new();
    let mut title = String::new();
    for line in text.lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            title = info.split_once(',').map(|x| x.1.to_string()).unwrap_or_default();
        } else if !line.is_empty() && !line.starts_with('#') {
            let mut t = Track { title: if title.is_empty() { line.to_string() } else { title.clone() }, ..Default::default() };
            if let Some(id) = crate::search::id_in(line) {
                t.yt = Some(id);
            } else {
                t.path = Some(line.to_string());
            }
            if let Some((a, s)) = t.title.clone().split_once(" — ") {
                t.artist = a.to_string();
                t.title = s.to_string();
            }
            tracks.push(t);
            title.clear();
        }
    }
    Ok(tracks)
}

/// what you played: newest first, each song once (its last time)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Played {
    pub track: Track,
    /// unix seconds
    pub at: u64,
}

pub fn history() -> Vec<Played> {
    load(&state_dir().join("history.json"))
}

pub fn add_history(t: &Track, at: u64) -> Vec<Played> {
    let mut h = history();
    h.retain(|p| p.track.key() != t.key());
    h.insert(0, Played { track: t.clone(), at });
    h.truncate(1000);
    save(&state_dir().join("history.json"), &h);
    h
}

/// the artists never to be shown (search, suggestions, radios): by name, as you hid them
pub fn hidden_artists() -> Vec<String> {
    load(&state_dir().join("hidden-artists.json"))
}

pub fn save_hidden_artists(names: &[String]) {
    save(&state_dir().join("hidden-artists.json"), &names.to_vec());
}

/// whether this artist line (one name, or several: "A, B & C", "A feat. B") has a hidden one
pub fn is_hidden(hidden: &[String], artist: &str) -> bool {
    if hidden.is_empty() || artist.is_empty() {
        return false;
    }
    let a = artist.to_lowercase();
    let parts: Vec<&str> = a.split([',', '&']).flat_map(|p| p.split(" feat")).map(|p| p.trim_matches(|c: char| c == '.' || c.is_whitespace())).collect();
    hidden.iter().any(|h| {
        let h = h.to_lowercase();
        a == h || parts.iter().any(|p| *p == h)
    })
}

pub fn searches() -> Vec<String> {
    load(&state_dir().join("searches.json"))
}

pub fn add_search(q: &str) -> Vec<String> {
    let mut s = searches();
    s.retain(|x| !x.eq_ignore_ascii_case(q));
    s.insert(0, q.to_string());
    s.truncate(100);
    save(&state_dir().join("searches.json"), &s);
    s
}

#[cfg(test)]
mod hidden_tests {
    use super::is_hidden;

    #[test]
    fn hidden_artists_match_names_not_parts_of_names() {
        let hidden = vec!["Some Band".to_string(), "X".to_string()];
        assert!(is_hidden(&hidden, "some band"));
        assert!(is_hidden(&hidden, "Other, Some Band & Third"));
        assert!(is_hidden(&hidden, "Some Band feat. Singer"));
        assert!(is_hidden(&hidden, "Singer feat. Some Band"));
        // a longer name that only holds a hidden one isn't it
        assert!(!is_hidden(&hidden, "Some Bandits"));
        assert!(!is_hidden(&hidden, "Xiu Xiu"));
        assert!(!is_hidden(&hidden, ""));
        assert!(!is_hidden(&[], "Some Band"));
    }
}
