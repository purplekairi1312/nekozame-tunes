// SPDX-License-Identifier: GPL-3.0-or-later
//! A music file's details set right by hand: the title, artist, album and year typed in or
//! picked from MusicBrainz, with the album's cover. Two ways to keep them: in the app only (the
//! file stays as it is; the app remembers, by the file's path), or written into the file's own
//! tags, cover included, for every player.

use nekozame_tunes_core::store;
use nekozame_tunes_core::track::Track;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Edit {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: String,
    /// from MusicBrainz, when picked there: the recording, its release (the cover's)
    #[serde(default)]
    pub recording: String,
    #[serde(default)]
    pub release: String,
}

fn file() -> std::path::PathBuf {
    store::state_dir().join("file-edits.json")
}

/// the details kept in the app only, by the file's path
pub fn kept() -> HashMap<String, Edit> {
    store::load(&file())
}

pub fn keep(path: &str, e: &Edit) {
    let mut all = kept();
    all.insert(path.to_string(), e.clone());
    store::save(&file(), &all);
}

/// (written into the file: the app's own copy isn't needed any more)
pub fn forget(path: &str) {
    let mut all = kept();
    if all.remove(path).is_some() {
        store::save(&file(), &all);
    }
}

pub fn onto(t: &mut Track, e: &Edit) {
    t.title = e.title.clone();
    t.artist = e.artist.clone();
    t.album = e.album.clone();
    t.year = Some(e.year.clone()).filter(|y| !y.is_empty());
    t.mb_recording = Some(e.recording.clone()).filter(|s| !s.is_empty()).or(t.mb_recording.take());
    t.mb_release = Some(e.release.clone()).filter(|s| !s.is_empty()).or(t.mb_release.take());
}

/// the files read from the phone, with what the app keeps for them
pub fn apply(tracks: &mut [Track]) {
    let all = kept();
    if all.is_empty() {
        return;
    }
    for t in tracks.iter_mut() {
        if let Some(e) = t.path.as_ref().and_then(|p| all.get(p)) {
            onto(t, e);
        }
    }
}

/// into the file's own tags; the cover (a JPEG or PNG) too when there is one. "denied" when
/// Android doesn't let the app write there (yet)
pub fn write(path: &Path, e: &Edit, cover: Option<&[u8]>) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::prelude::*;
    use lofty::tag::Tag;
    // (asked first: reading works where writing doesn't)
    if let Err(err) = std::fs::OpenOptions::new().read(true).write(true).open(path) {
        return Err(if err.kind() == std::io::ErrorKind::PermissionDenied { "denied".into() } else { err.to_string() });
    }
    let mut f = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    if f.primary_tag().is_none() {
        let kind = f.primary_tag_type();
        f.insert_tag(Tag::new(kind));
    }
    let tag = f.primary_tag_mut().ok_or("this kind of file takes no tags")?;
    tag.set_title(e.title.clone());
    tag.set_artist(e.artist.clone());
    tag.set_album(e.album.clone());
    if let Ok(when) = e.year.parse::<lofty::tag::items::Timestamp>() {
        tag.set_date(when);
    }
    if let Some(bytes) = cover {
        let png = bytes.starts_with(&[0x89, b'P', b'N', b'G']);
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(Picture::unchecked(bytes.to_vec()).pic_type(PictureType::CoverFront).mime_type(if png { MimeType::Png } else { MimeType::Jpeg }).build());
    }
    f.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())
}
