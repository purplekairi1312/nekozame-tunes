//! An artist's page: their photo (YouTube Music's, it has them; MusicBrainz has none), who they
//! are, a few lines from Wikipedia, their albums and singles (MusicBrainz, the Cover Art
//! Archive's covers), their best known songs (the usual search), and similar artists
//! (ListenBrainz). Each part is sent as it's ready, so the page fills in.

use crate::app::Msg;
use crate::faces::{self, Face};
use nekozame_tunes_core::search::{self, Found, Kind};
use nekozame_tunes_core::track::Track;
use std::sync::mpsc::Sender;

/// an album or single: its title, year and cover
#[derive(Clone, Debug, Default)]
pub struct Release {
    pub title: String,
    pub year: String,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub name: String,
    pub about: String,
    pub wiki: String,
    pub photo: Option<String>,
    pub songs: Vec<Track>,
    pub albums: Vec<Release>,
    pub singles: Vec<Release>,
    pub similar: Vec<Face>,
    /// parts still to come
    pub waiting: u8,
}

pub enum Part {
    Photo(Option<String>),
    Info { about: String, wiki: String, albums: Vec<Release>, singles: Vec<Release> },
    Songs(Vec<Track>),
    Similar(Vec<Face>),
}

impl Page {
    pub fn new(name: &str) -> Page {
        Page { name: name.to_string(), waiting: 4, ..Default::default() }
    }

    pub fn take(&mut self, p: Part) {
        self.waiting = self.waiting.saturating_sub(1);
        match p {
            Part::Photo(u) => self.photo = u,
            Part::Info { about, wiki, albums, singles } => {
                self.about = about;
                self.wiki = wiki;
                self.albums = albums;
                self.singles = singles;
            }
            Part::Songs(s) => self.songs = s,
            Part::Similar(f) => self.similar = f,
        }
    }
}

/// the artists of "A, B & C feat. D", each with what's written after it (", ", " & ", ""):
/// for tapping each by itself. "A & B" alone stays whole: it's as often one band's name
pub fn each_artist(artist: &str) -> Vec<(String, String)> {
    const SEPS: [&str; 7] = [" feat. ", " ft. ", " featuring ", ", ", " & ", " x ", " and "];
    let low = artist.to_lowercase();
    if !(low.contains(", ") || low.contains(" feat. ") || low.contains(" ft. ") || low.contains(" featuring ")) || low.len() != artist.len() {
        return vec![(artist.to_string(), String::new())];
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at < artist.len() {
        match SEPS.iter().find(|sep| low[at..].starts_with(**sep)) {
            Some(sep) if at > from => {
                out.push((artist[from..at].to_string(), artist[at..at + sep.len()].to_string()));
                at += sep.len();
                from = at;
            }
            _ => at += low[at..].chars().next().map(char::len_utf8).unwrap_or(1),
        }
    }
    if from < artist.len() {
        out.push((artist[from..].to_string(), String::new()));
    }
    out
}

/// the first artist of "A, B & C feat. D"
pub fn main_artist(artist: &str) -> String {
    let mut a = artist.to_string();
    for sep in [" feat. ", " ft. ", " featuring ", ", ", " & ", " x ", " and "] {
        if let Some(i) = a.to_lowercase().find(sep) {
            a.truncate(i);
        }
    }
    a.trim().to_string()
}

fn cover(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| format!("https://coverartarchive.org/release-group/{id}/front-250"))
}

/// the page's parts, each sent as it comes (showing: the page's number, to drop late ones)
pub fn load(name: String, tx: Sender<Msg>, showing: u64) {
    let send = move |tx: &Sender<Msg>, p: Part| {
        let _ = tx.send(Msg::ArtistPart(showing, p));
    };
    {
        let (tx, name) = (tx.clone(), name.clone());
        std::thread::spawn(move || send(&tx, Part::Photo(faces::one(&name).and_then(|f| f.picture))));
    }
    {
        let (tx, name) = (tx.clone(), name.clone());
        std::thread::spawn(move || {
            let low = name.to_lowercase();
            let mut songs: Vec<Track> = Vec::new();
            for f in search::search(&name, Kind::Songs).unwrap_or_default() {
                if let Found::Song(t) = f
                    && t.artist.to_lowercase().contains(&low)
                    && !songs.iter().any(|s| s.title.eq_ignore_ascii_case(&t.title))
                {
                    songs.push(t);
                }
            }
            songs.truncate(10);
            send(&tx, Part::Songs(songs));
        });
    }
    std::thread::spawn(move || {
        use nekozame_tunes_core::artist;
        let mbid = artist::find(&name).ok().flatten();
        let info = mbid.as_deref().and_then(|id| artist::fetch(id, crate::i18n::code()).ok());
        let releases = |l: &[(String, String, String)]| -> Vec<Release> { l.iter().rev().map(|(y, t, id)| Release { title: t.clone(), year: y.clone(), cover: cover(id) }).collect() };
        match info {
            Some(a) => send(&tx, Part::Info { about: a.about.clone(), wiki: a.wiki.clone(), albums: releases(&a.albums), singles: releases(&a.singles).into_iter().take(20).collect() }),
            None => send(&tx, Part::Info { about: String::new(), wiki: String::new(), albums: Vec::new(), singles: Vec::new() }),
        }
        let names: Vec<String> = mbid
            .as_deref()
            .and_then(|id| nekozame_tunes_core::similar::artists(id).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.name)
            .filter(|n| !n.eq_ignore_ascii_case(&name))
            .take(10)
            .collect();
        send(&tx, Part::Similar(faces::many(&names)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artists_apart() {
        let names = |s: &str| each_artist(s).into_iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(names("Bullet For My Valentine, Will Ramos & Lorna Shore"), ["Bullet For My Valentine", "Will Ramos", "Lorna Shore"]);
        assert_eq!(names("Simon & Garfunkel"), ["Simon & Garfunkel"]);
        assert_eq!(names("A feat. B"), ["A", "B"]);
        assert_eq!(names("Björk"), ["Björk"]);
        let whole: String = each_artist("A, B & C feat. D").into_iter().map(|(n, s)| n + &s).collect();
        assert_eq!(whole, "A, B & C feat. D");
    }
}
