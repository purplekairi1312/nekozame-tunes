//! Albums you saved and artists you follow: kept here, the same with or without a login.
//! With one, a change here is sent to the account the thing belongs to (a YouTube Music album
//! to its library, a Bandcamp album to your wishlist, an artist to your YouTube Music
//! subscriptions), and what those accounts hold is added here when they're read.
//!
//! What you took away here is remembered, so reading an account doesn't bring it back before
//! the account has heard of it.

use crate::store;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Album {
    pub title: String,
    #[serde(default)]
    pub by: String,
    /// its address: what it is, wherever it was found
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    /// when it was saved (unix seconds)
    #[serde(default)]
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Artist {
    pub name: String,
    #[serde(default)]
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Saved {
    #[serde(default)]
    pub albums: Vec<Album>,
    #[serde(default)]
    pub artists: Vec<Artist>,
    /// albums (their addresses) and artists (their names, plain) taken away here
    #[serde(default)]
    pub gone: Vec<String>,
}

fn file() -> std::path::PathBuf {
    store::state_dir().join("saved.json")
}

/// a name for comparing: lowercase, no spaces round it
fn plain(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Saved {
    pub fn load() -> Self {
        store::load(&file())
    }

    pub fn save(&self) {
        store::save(&file(), self);
    }

    pub fn has_album(&self, url: &str) -> bool {
        self.albums.iter().any(|a| a.url == url)
    }

    pub fn has_artist(&self, name: &str) -> bool {
        let n = plain(name);
        self.artists.iter().any(|a| plain(&a.name) == n)
    }

    /// an album saved (the newest first) or taken away
    pub fn set_album(&mut self, album: Album, yes: bool) {
        self.albums.retain(|a| a.url != album.url);
        self.gone.retain(|g| g != &album.url);
        if yes {
            self.albums.insert(0, album);
        } else {
            self.gone.push(album.url);
        }
    }

    /// an artist followed or not any more
    pub fn set_artist(&mut self, name: &str, yes: bool, now: u64) {
        let n = plain(name);
        self.artists.retain(|a| plain(&a.name) != n);
        self.gone.retain(|g| g != &n);
        if yes {
            self.artists.insert(0, Artist { name: name.trim().to_string(), at: now });
        } else {
            self.gone.push(n);
        }
    }

    /// what an account holds, added (not what was taken away here, not what's here already):
    /// whether anything came
    pub fn add_albums(&mut self, theirs: Vec<Album>) -> bool {
        let before = self.albums.len();
        for a in theirs {
            if !self.has_album(&a.url) && !self.gone.contains(&a.url) {
                self.albums.push(a);
            }
        }
        self.albums.len() != before
    }

    pub fn add_artists(&mut self, theirs: Vec<String>, now: u64) -> bool {
        let before = self.artists.len();
        for name in theirs {
            if !name.trim().is_empty() && !self.has_artist(&name) && !self.gone.contains(&plain(&name)) {
                self.artists.push(Artist { name: name.trim().to_string(), at: now });
            }
        }
        self.artists.len() != before
    }

    /// another phone's or the terminal's (a backup read): theirs added to ours
    pub fn absorb(&mut self, other: &Saved) {
        self.add_albums(other.albums.clone());
        for a in &other.artists {
            if !self.has_artist(&a.name) && !self.gone.contains(&plain(&a.name)) {
                self.artists.push(a.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(url: &str) -> Album {
        Album { title: "T".into(), url: url.into(), ..Default::default() }
    }

    #[test]
    fn saved_and_taken_away() {
        let mut s = Saved::default();
        s.set_album(album("a"), true);
        s.set_artist("The Cure", true, 1);
        assert!(s.has_album("a") && s.has_artist(" the cure "));
        // an account still holding what was taken away here doesn't bring it back
        s.set_album(album("a"), false);
        s.set_artist("The Cure", false, 2);
        assert!(!s.add_albums(vec![album("a")]) && !s.add_artists(vec!["The Cure".into()], 3));
        assert!(s.add_albums(vec![album("b")]) && s.add_artists(vec!["Bauhaus".into()], 3));
        // saved again: it may come and stay
        s.set_album(album("a"), true);
        assert!(s.has_album("a") && !s.gone.contains(&"a".to_string()));
    }
}
