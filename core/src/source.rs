//! Where music comes from. Each source answers the same questions (find this; what's in this
//! album, playlist or podcast; where does this song play from), so the player treats them all
//! alike: YouTube Music, your files, beets, your Subsonic or Jellyfin server, Bandcamp,
//! SoundCloud, internet radio, podcasts.

use crate::search::Found;
use crate::track::Track;

pub trait Source: Send + Sync {
    /// "radio", "subsonic"...: the start of its lists' and songs' names ("subsonic:album:ID")
    fn id(&self) -> &'static str;
    /// what you see: "Internet radio", "Navidrome (music.example.org)"
    fn label(&self) -> String;
    /// what it finds; an empty search: what it has to show anyway (stations, subscriptions)
    fn search(&self, query: &str) -> Result<Vec<Found>, String>;
    /// an album, playlist or podcast (from a Found::List's url): its title and songs
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String>;
    /// where a song of its plays from, when it isn't in the song already (a server's songs)
    fn stream(&self, _t: &Track) -> Option<String> {
        None
    }
    /// the songs you liked there (a server's stars or favorites): none where there's no such thing
    fn liked(&self) -> Result<Vec<Track>, String> {
        Ok(Vec::new())
    }
    /// a song of its liked there, or not any more
    fn set_liked(&self, _t: &Track, _on: bool) -> Result<(), String> {
        Err("no likes there".into())
    }
    /// a playlist of yours there, made or (one of that name there already) its songs replaced
    fn save_playlist(&self, _name: &str, _songs: &[Track]) -> Result<(), String> {
        Err("no playlists there".into())
    }
    /// your playlists there, as lists to open
    fn playlists(&self) -> Result<Vec<Found>, String> {
        Ok(Vec::new())
    }
}

/// a source's lists are named "ID:..."; this finds which one
pub fn owner<'a>(sources: &'a [Box<dyn Source>], list: &str) -> Option<&'a dyn Source> {
    let id = list.split(':').next()?;
    sources.iter().find(|s| s.id() == id).map(|s| s.as_ref())
}

pub(crate) fn agent() -> &'static str {
    "nekozame-tunes/1.0 (https://github.com/purplekairi1312/nekozame-tunes)"
}

pub(crate) fn get_json(url: &str) -> Result<serde_json::Value, String> {
    let mut r = ureq::get(url).header("User-Agent", agent()).call().map_err(|e| e.to_string())?;
    r.body_mut().with_config().limit(50 << 20).read_json().map_err(|e| e.to_string())
}

pub(crate) fn get_text(url: &str) -> Result<String, String> {
    let mut r = ureq::get(url).header("User-Agent", agent()).call().map_err(|e| e.to_string())?;
    r.body_mut().with_config().limit(50 << 20).read_to_string().map_err(|e| e.to_string())
}

pub(crate) use crate::mb::enc;
