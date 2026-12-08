//! A track: a YouTube video (by its id) or a file of yours, with what MusicBrainz knows of it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Track {
    /// a YouTube video id (11 characters), or none for a local file
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yt: Option<String>,
    /// a local file
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// a stream or a page anyone can open: a radio station, a podcast's episode, a Bandcamp
    /// or SoundCloud song (http or https only)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// a song on your own server ("subsonic:ID", "jellyfin:ID"): its address, with the login
    /// in it, is made when it's played, so no password is ever in a playlist
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// a part of a longer video (an album's chapter): where it starts and ends, in seconds
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// a file's sound in a few characters, as `sound_words` makes them ("FLAC 24/192",
    /// "MP3 320k"; "": not known)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sound: String,
    /// found on plain YouTube (a video, or a chapter of one), not on YouTube Music
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    /// "radio" or "podcast": not looked up on MusicBrainz, no lyrics
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    /// seconds
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// from MusicBrainz: the recording, its release, the year, the track's number
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_recording: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_release: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    /// the disc it's on, for albums on more than one (from the file's tags or your server)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<u32>,
    /// a picture for it: the Cover Art Archive's, or YouTube's thumbnail
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
}

/// an address mpv may open: http or https, nothing that could read as an option
pub fn web_url(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// a YouTube video id: 11 characters of A-Z a-z 0-9 - _ (nothing else ever reaches mpv)
pub fn valid_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Track {
    /// where it goes in its album: by disc, then by number (songs without either last)
    pub fn place_in_album(&self) -> (u32, u32) {
        (self.disc.unwrap_or(1), self.number.unwrap_or(u32::MAX))
    }
    /// what mpv plays
    pub fn source(&self) -> Option<String> {
        match (&self.yt, &self.path) {
            (Some(id), _) if valid_id(id) => Some(format!("https://music.youtube.com/watch?v={id}")),
            (_, Some(p)) => Some(p.clone()),
            _ => self.url.clone().filter(|u| web_url(u)),
        }
    }
    /// where the song comes from, in a word or two
    pub fn origin(&self) -> &'static str {
        if self.kind.as_deref() == Some("radio") {
            return "Radio";
        }
        if self.kind.as_deref() == Some("podcast") {
            return "Podcast";
        }
        if self.yt.is_some() {
            return if self.video || self.start.is_some() { "YouTube" } else { "YouTube Music" };
        }
        if self.path.is_some() {
            return "File";
        }
        // (an item says whose it is before its ":"; a Bandcamp purchase's song is Bandcamp's)
        if let Some(item) = &self.item {
            match item.split(':').next().unwrap_or("") {
                "jellyfin" => return "Jellyfin",
                "subsonic" => return "Subsonic",
                "bcfan" => return "Bandcamp",
                "soundcloud" => return "SoundCloud",
                _ => {}
            }
        }
        match self.url.as_deref() {
            Some(u) if u.contains("bandcamp.com") || u.contains("bcbits.com") => "Bandcamp",
            Some(u) if u.contains("soundcloud.com") || u.contains("sndcdn.com") => "SoundCloud",
            _ => "",
        }
    }
    /// the same song, however it was found
    pub fn key(&self) -> String {
        let key = self.yt.clone().or_else(|| self.path.clone()).or_else(|| self.item.clone()).or_else(|| self.url.clone()).unwrap_or_else(|| self.title.clone());
        // a chapter is its own song
        match self.start {
            Some(s) => format!("{key}@{s}"),
            None => key,
        }
    }
    pub fn label(&self) -> String {
        if self.artist.is_empty() { self.title.clone() } else { format!("{} — {}", self.artist, self.title) }
    }
}

/// a song's sound said in a few characters, by what it really is: a lossless one by its bits
/// and its sample rate in kHz ("FLAC 24/192"), a compressed one by its bits a second ("AAC
/// 128k"), with the speakers when there are more than two (" 5.1")
pub fn sound_words(codec: &str, bits: Option<u32>, rate: u32, kbps: Option<u32>, channels: u32) -> String {
    let mut out = codec.to_string();
    match (bits, kbps) {
        (Some(bits), _) => {
            let khz = rate as f64 / 1000.0;
            let khz = if (khz - khz.round()).abs() < 0.05 { format!("{khz:.0}") } else { format!("{khz:.1}") };
            out.push_str(&format!(" {bits}/{khz}"));
        }
        (None, Some(k)) if k > 0 => out.push_str(&format!(" {k}k")),
        _ => {}
    }
    match channels {
        0..=2 => {}
        6 => out.push_str(" 5.1"),
        8 => out.push_str(" 7.1"),
        n => out.push_str(&format!(" {n}ch")),
    }
    out.trim().to_string()
}

pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discs_before_numbers() {
        let t = |disc, number| Track { disc, number, ..Default::default() };
        let mut album = vec![t(Some(2), Some(1)), t(Some(1), Some(2)), t(None, None), t(Some(1), Some(1)), t(None, Some(3))];
        album.sort_by_key(|x| x.place_in_album());
        let order: Vec<_> = album.iter().map(|x| (x.disc, x.number)).collect();
        assert_eq!(order, [(Some(1), Some(1)), (Some(1), Some(2)), (None, Some(3)), (None, None), (Some(2), Some(1))]);
    }
    #[test]
    fn ids() {
        assert!(valid_id("sWcLccMuCA8"));
        assert!(!valid_id("sWcLccMuCA8; rm"));
        assert!(!valid_id("--script=x"));
        assert!(!valid_id("short"));
        assert!(web_url("https://ice1.somafm.com/groovesalad-128-mp3"));
        assert!(!web_url("--script=x"));
        assert!(!web_url("file:///etc/passwd"));
    }
    #[test]
    fn clocks() {
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
    }
}

/// "1.2M plays", "34K views": what YouTube Music puts where a song's album would be when the
/// song has none. Not an album's name
pub fn is_play_count(s: &str) -> bool {
    let l = s.trim().to_lowercase();
    let Some((n, word)) = l.rsplit_once(' ') else { return false };
    matches!(word, "plays" | "play" | "views" | "view")
        && n.starts_with(|c: char| c.is_ascii_digit())
        && n.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | 'k' | 'm' | 'b' | ' '))
}

#[cfg(test)]
mod play_count_tests {
    #[test]
    fn sounds() {
        use super::sound_words;
        assert_eq!(sound_words("FLAC", Some(24), 192000, None, 2), "FLAC 24/192");
        assert_eq!(sound_words("FLAC", Some(16), 44100, Some(900), 2), "FLAC 16/44.1");
        assert_eq!(sound_words("AAC", None, 44100, Some(128), 2), "AAC 128k");
        assert_eq!(sound_words("MP3", None, 44100, None, 2), "MP3");
        assert_eq!(sound_words("FLAC", Some(24), 48000, None, 6), "FLAC 24/48 5.1");
    }

    #[test]
    fn play_counts() {
        for s in ["1.2M plays", "34K views", "1 view", "12,345 plays", "2.1B plays"] {
            assert!(super::is_play_count(s), "{s}");
        }
        for s in ["Views", "100 Plays of Summer", "Mob Rules", "1999", "10,000 Days"] {
            assert!(!super::is_play_count(s), "{s}");
        }
    }
}

#[cfg(test)]
mod origin_tests {
    use super::Track;

    #[test]
    fn origins_by_item() {
        let t = |item: &str| Track { item: Some(item.into()), ..Default::default() };
        assert_eq!(t("soundcloud:123").origin(), "SoundCloud");
        assert_eq!(t("subsonic:9").origin(), "Subsonic");
        assert_eq!(t("jellyfin:ab").origin(), "Jellyfin");
        assert_eq!(t("bcfan:a1:2").origin(), "Bandcamp");
    }
}
