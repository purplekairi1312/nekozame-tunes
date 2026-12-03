//! Likes and dislikes: kept here, the same with or without a login. Each change is stamped
//! with its time, and a YouTube song's change waits to be sent to YouTube Music until there's
//! a login (then one at a time). Songs that aren't YouTube's stay here only.
//!
//! When YouTube Music's likes are read, what you did here wins: a song you liked, disliked or
//! took a like from here keeps that (it's sent there next). For every other YouTube song,
//! YouTube Music says whether it's liked.

use crate::store;
use crate::track::valid_id;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    Like,
    Dislike,
    /// neither (a like or dislike taken away)
    None,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Likes {
    pub liked: BTreeSet<String>,
    pub disliked: BTreeSet<String>,
    /// YouTube songs changed here and not on YouTube Music yet
    #[serde(default)]
    pub pending: BTreeMap<String, Mark>,
    /// when each song was last changed here (unix seconds)
    #[serde(default)]
    pub changed: BTreeMap<String, u64>,
}

fn file() -> std::path::PathBuf {
    store::state_dir().join("likes.json")
}

impl Likes {
    /// the kept ones (and the two lists older versions kept, once)
    pub fn load() -> Self {
        if file().exists() {
            return store::load(&file());
        }
        let liked: BTreeSet<String> = store::load(&store::state_dir().join("liked.json"));
        let disliked: BTreeSet<String> = store::load(&store::state_dir().join("disliked.json"));
        Likes { liked, disliked, ..Default::default() }
    }

    pub fn save(&self) {
        store::save(&file(), self);
    }

    pub fn mark(&self, key: &str) -> Mark {
        if self.liked.contains(key) {
            Mark::Like
        } else if self.disliked.contains(key) {
            Mark::Dislike
        } else {
            Mark::None
        }
    }

    /// a change made here, at this time; a YouTube song's waits to be sent
    pub fn set(&mut self, key: &str, mark: Mark, now: u64) {
        self.liked.remove(key);
        self.disliked.remove(key);
        match mark {
            Mark::Like => {
                self.liked.insert(key.to_string());
            }
            Mark::Dislike => {
                self.disliked.insert(key.to_string());
            }
            Mark::None => {}
        }
        self.changed.insert(key.to_string(), now);
        if valid_id(key) {
            self.pending.insert(key.to_string(), mark);
        }
    }

    /// YouTube Music's liked songs, read: your changes still to send win; the rest is as there
    pub fn merge_remote(&mut self, remote: &HashSet<String>) {
        let mine = |k: &String| self.pending.contains_key(k);
        let keep: Vec<String> = self.liked.iter().filter(|k| !valid_id(k) || mine(k)).cloned().collect();
        self.liked = keep.into_iter().collect();
        for id in remote {
            if !self.pending.contains_key(id) && !self.disliked.contains(id) {
                self.liked.insert(id.clone());
            }
        }
    }

    /// sent to YouTube Music: no longer waiting (unless it was changed again meanwhile)
    pub fn sent(&mut self, key: &str, mark: Mark) {
        if self.pending.get(key) == Some(&mark) {
            self.pending.remove(key);
        }
    }

    /// another file's likes, added: what's set here stays as it is
    pub fn absorb(&mut self, other: &Likes) {
        for k in &other.liked {
            if self.mark(k) == Mark::None && !self.changed.contains_key(k) {
                self.liked.insert(k.clone());
            }
        }
        for k in &other.disliked {
            if self.mark(k) == Mark::None && !self.changed.contains_key(k) {
                self.disliked.insert(k.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging() {
        let mut l = Likes::default();
        // liked offline, a like taken away offline, a file's like
        l.set("sWcLccMuCA8", Mark::Like, 10);
        l.set("SM4tQcUt_mQ", Mark::None, 11);
        l.set("/music/a.flac", Mark::Like, 12);
        assert_eq!(l.pending.len(), 2);
        // YouTube Music still likes Roygbiv (from before), and likes the zoo
        let remote: HashSet<String> = ["SM4tQcUt_mQ".to_string(), "jNQXAC9IVRw".to_string()].into();
        l.merge_remote(&remote);
        assert_eq!(l.mark("SM4tQcUt_mQ"), Mark::None, "the removal here wins");
        assert_eq!(l.mark("jNQXAC9IVRw"), Mark::Like);
        assert_eq!(l.mark("sWcLccMuCA8"), Mark::Like, "still to send");
        assert_eq!(l.mark("/music/a.flac"), Mark::Like, "files stay here");
        l.sent("sWcLccMuCA8", Mark::Like);
        assert!(!l.pending.contains_key("sWcLccMuCA8"));
        // once sent, YouTube Music says (it was unliked there since)
        l.merge_remote(&HashSet::new());
        assert_eq!(l.mark("sWcLccMuCA8"), Mark::None);
    }
}
