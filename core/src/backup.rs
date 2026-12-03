//! Everything of yours in one file, to keep or to take elsewhere (another machine, the phone
//! app): likes and dislikes, playlists, history, recent searches, podcasts, your sources.
//! Never passwords, cookies or logins. Paths in your home folder are written "~/...", so the
//! file means the same on another machine. Importing adds; it never takes anything away.

use crate::likes::Likes;
use crate::podcast::{self, Show};
use crate::store::{self, Played, Playlist};
use crate::track::Track;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FORMAT: &str = "nekozame-tunes";
pub const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Backup {
    /// "nekozame-tunes": what this file is
    pub format: String,
    /// 1: what's below (a newer one may add to it)
    pub version: u32,
    /// when it was made (unix seconds)
    pub exported: u64,
    #[serde(default)]
    pub liked: Vec<String>,
    #[serde(default)]
    pub disliked: Vec<String>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub history: Vec<Played>,
    #[serde(default)]
    pub searches: Vec<String>,
    /// the artists you hid
    #[serde(default)]
    pub hidden_artists: Vec<String>,
    /// the albums you saved and the artists you follow
    #[serde(default)]
    pub saved: crate::saved::Saved,
    #[serde(default)]
    pub podcasts: Vec<Show>,
    /// which sources you use, your music folders, your servers' addresses and user names
    #[serde(default)]
    pub sources: Value,
    /// what you like (picked genres and artists, found genres you took away)
    #[serde(default)]
    pub tastes: crate::tastes::Tastes,
    /// what it learned from your listening (taken on import only where nothing's learned yet)
    #[serde(default)]
    pub learned: Option<crate::learn::Learner>,
}

/// a path in your home folder as "~/..."
pub fn portable(path: &str) -> String {
    let home = store::home().display().to_string();
    match path.strip_prefix(&home) {
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// "~/..." in your home folder here
pub fn local(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => store::home().join(rest).display().to_string(),
        None => path.to_string(),
    }
}

fn each_path(t: &mut Track, f: fn(&str) -> String) {
    if let Some(p) = &t.path {
        t.path = Some(f(p));
    }
}

fn sources_paths(v: &mut Value, f: fn(&str) -> String) {
    if let Some(folders) = v["folders"].as_array_mut() {
        for x in folders {
            if let Some(p) = x.as_str() {
                *x = Value::String(f(p));
            }
        }
    }
}

fn sources_file() -> std::path::PathBuf {
    store::data_dir().join("sources.json")
}

/// all of it, as it is here now
pub fn export(now: u64) -> Backup {
    let likes = Likes::load();
    let mut playlists = store::playlists();
    for p in &mut playlists {
        p.tracks.iter_mut().for_each(|t| each_path(t, portable));
    }
    let mut history = store::history();
    history.iter_mut().for_each(|h| each_path(&mut h.track, portable));
    let mut sources: Value = store::load(&sources_file());
    sources_paths(&mut sources, portable);
    Backup {
        format: FORMAT.into(),
        version: VERSION,
        exported: now,
        // a file's like is its path: "~/..." too
        liked: likes.liked.iter().map(|k| portable(k)).collect(),
        disliked: likes.disliked.iter().map(|k| portable(k)).collect(),
        playlists,
        history,
        searches: store::searches(),
        hidden_artists: store::hidden_artists(),
        saved: crate::saved::Saved::load(),
        podcasts: podcast::subscriptions(),
        sources,
        tastes: crate::tastes::Tastes::load(),
        learned: Some(crate::learn::Learner::load()),
    }
}

/// what an import added, in a line
#[derive(Debug, Default, PartialEq)]
pub struct Added {
    pub likes: usize,
    pub playlists: usize,
    pub songs: usize,
    pub history: usize,
    pub podcasts: usize,
}

impl std::fmt::Display for Added {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", crate::tr!("added {likes} likes, {playlists} playlists, {songs} songs to playlists, {played} played songs, {podcasts} podcasts", likes = self.likes, playlists = self.playlists, songs = self.songs, played = self.history, podcasts = self.podcasts))
    }
}

/// a file's things added to what's here: nothing here is changed or taken away
pub fn import(mut b: Backup) -> Result<Added, String> {
    if b.format != FORMAT {
        return Err(crate::tr!("that isn't a nekozame-tunes file").into());
    }
    if b.version > VERSION {
        return Err(crate::tr!("that file is from a newer nekozame-tunes (version {version}): update this one first", version = b.version));
    }
    let mut added = Added::default();

    // the albums saved and the artists followed there, here too
    if !b.saved.albums.is_empty() || !b.saved.artists.is_empty() {
        let mut saved = crate::saved::Saved::load();
        saved.absorb(&b.saved);
        saved.save();
    }

    // the artists hidden there, hidden here too
    if !b.hidden_artists.is_empty() {
        let mut hidden = store::hidden_artists();
        for h in b.hidden_artists.drain(..) {
            if !hidden.iter().any(|x| x.eq_ignore_ascii_case(&h)) {
                hidden.push(h);
            }
        }
        store::save_hidden_artists(&hidden);
    }

    let mut likes = Likes::load();
    let before = likes.liked.len() + likes.disliked.len();
    likes.absorb(&Likes { liked: b.liked.iter().map(|k| local(k)).collect(), disliked: b.disliked.iter().map(|k| local(k)).collect(), ..Default::default() });
    added.likes = likes.liked.len() + likes.disliked.len() - before;
    likes.save();

    // a playlist with the same name: the songs it lacks, added at its end
    let mut here = store::playlists();
    for mut p in b.playlists.drain(..) {
        p.tracks.iter_mut().for_each(|t| each_path(t, local));
        match here.iter_mut().find(|h| h.name == p.name) {
            Some(h) => {
                let keys: std::collections::HashSet<String> = h.tracks.iter().map(|t| t.key()).collect();
                let new: Vec<Track> = p.tracks.into_iter().filter(|t| !keys.contains(&t.key())).collect();
                if !new.is_empty() {
                    added.songs += new.len();
                    h.tracks.extend(new);
                    h.dirty = h.ytm().is_some();
                    store::save_playlist(h);
                }
            }
            None => {
                // its YouTube Music link stays (yours, on another machine); nothing to send yet
                p.dirty = false;
                added.playlists += 1;
                store::save_playlist(&p);
                here.push(p);
            }
        }
    }

    // history: the songs not in it, by when they were played
    let mut history = store::history();
    let keys: std::collections::HashSet<String> = history.iter().map(|h| h.track.key()).collect();
    for mut h in b.history.drain(..) {
        each_path(&mut h.track, local);
        if !keys.contains(&h.track.key()) {
            added.history += 1;
            history.push(h);
        }
    }
    history.sort_by_key(|h| std::cmp::Reverse(h.at));
    store::save(&store::state_dir().join("history.json"), &history);

    let mut searches = store::searches();
    for s in b.searches {
        if !searches.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
            searches.push(s);
        }
    }
    store::save(&store::state_dir().join("searches.json"), &searches);

    for s in b.podcasts {
        if !podcast::subscriptions().iter().any(|x| x.feed == s.feed) {
            added.podcasts += 1;
            podcast::subscribe(&s);
        }
    }

    let mut tastes = crate::tastes::Tastes::load();
    tastes.absorb(&b.tastes);
    tastes.save();

    if let Some(learned) = &b.learned {
        let mut mine = crate::learn::Learner::load();
        mine.absorb(learned);
        mine.save();
    }

    // sources: the ones you use, and folders and servers this machine doesn't have yet
    if b.sources.is_object() {
        sources_paths(&mut b.sources, local);
        let mut mine: Value = store::load(&sources_file());
        if !mine.is_object() {
            mine = serde_json::json!({"enabled": [], "folders": []});
        }
        for key in ["enabled", "folders"] {
            let list = mine[key].as_array().cloned().unwrap_or_default();
            let mut list = list;
            for x in b.sources[key].as_array().into_iter().flatten() {
                if !list.contains(x) {
                    list.push(x.clone());
                }
            }
            mine[key] = Value::Array(list);
        }
        for key in ["subsonic", "jellyfin"] {
            if mine[key].is_null() && !b.sources[key].is_null() {
                mine[key] = b.sources[key].clone();
            }
        }
        store::save(&sources_file(), &mine);
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let home = store::home().display().to_string();
        assert_eq!(portable(&format!("{home}/Music/a.flac")), "~/Music/a.flac");
        assert_eq!(portable("/mnt/music/a.flac"), "/mnt/music/a.flac");
        assert_eq!(local("~/Music/a.flac"), format!("{home}/Music/a.flac"));
        let mut v = serde_json::json!({"folders": [format!("{home}/Music")]});
        sources_paths(&mut v, portable);
        assert_eq!(v["folders"][0], "~/Music");
    }

    #[test]
    fn format() {
        let b: Backup = serde_json::from_str(r#"{"format":"nekozame-tunes","version":1,"exported":0,"liked":["sWcLccMuCA8"]}"#).unwrap();
        assert_eq!(b.liked, vec!["sWcLccMuCA8".to_string()]);
        assert!(b.playlists.is_empty());
    }
}
