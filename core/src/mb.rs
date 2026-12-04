//! MusicBrainz: what each song really is (the artist, the album it's from, the year, its
//! number), its ids for tags, beets and ListenBrainz, and its cover from the Cover Art Archive.
//! No key; one question a second, as MusicBrainz asks; every answer kept, so each song is
//! looked up once.

use crate::store;
use crate::track::Track;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub(crate) const AGENT: &str = "nekozame-tunes/1.0 ( https://github.com/purplekairi1312/nekozame-tunes )";
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// MusicBrainz said it's too busy even after waiting: not asked again till then
static BUSY_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
/// how many questions are being asked for what's on screen now: the others wait for them
static FIRST: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static ASKING_FIRST: Cell<bool> = const { Cell::new(false) };
}

/// what `f` asks MusicBrainz goes before the questions in the background (for the song playing)
pub fn first<R>(f: impl FnOnce() -> R) -> R {
    FIRST.fetch_add(1, Ordering::SeqCst);
    ASKING_FIRST.with(|a| a.set(true));
    let r = f();
    ASKING_FIRST.with(|a| a.set(false));
    FIRST.fetch_sub(1, Ordering::SeqCst);
    r
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Found {
    pub recording: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub release: String,
    pub album: String,
    pub year: String,
    pub number: Option<u32>,
}

/// the answers so far: a song's key, and what MusicBrainz said (None: it doesn't know it)
#[derive(Default, Serialize, Deserialize)]
pub struct Cache(HashMap<String, Option<Found>>);

pub fn cache_path() -> std::path::PathBuf {
    store::state_dir().join("musicbrainz.json")
}

impl Cache {
    pub fn load() -> Self {
        store::load(&cache_path())
    }
    pub fn save(&self) {
        store::save(&cache_path(), self);
    }
    pub fn get(&self, t: &Track) -> Option<&Option<Found>> {
        // (one kept from before that's another version of the song: looked up again)
        self.0.get(&t.key()).filter(|f| !f.as_ref().is_some_and(|f| other_version(&plain_title(&t.title), &f.title)))
    }
    pub fn put(&mut self, t: &Track, f: Option<Found>) {
        self.0.insert(t.key(), f);
    }
}

/// whether MusicBrainz has an artist of this name: asked once and kept (a yes for good, a no
/// for a week: someone may add them). None when it couldn't be asked now.
///
/// What it's for: mass-made "artists" mostly aren't there, real ones nearly always are, so
/// a search can push the unknown down. A small real band nobody has added yet is unknown too:
/// it's a reason to lower a result, never proof of anything.
pub fn artist_known(name: &str) -> Option<bool> {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let key = plain(name);
    if key.is_empty() {
        return None;
    }
    let path = store::state_dir().join("known-artists.json");
    let mut kept: HashMap<String, (bool, u64)> = store::load(&path);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Some((known, at)) = kept.get(&key)
        && (*known || now.saturating_sub(*at) < 7 * 86400)
    {
        return Some(*known);
    }
    let query: String = format!("artist:\"{}\"", name.replace(['"', '\\'], " ")).bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let v = get(&format!("https://musicbrainz.org/ws/2/artist?query={query}&limit=5&fmt=json")).ok()?;
    let known = v["artists"].as_array().is_some_and(|a| {
        a.iter().any(|x| {
            x["score"].as_u64().unwrap_or(0) >= 85
                && (plain(x["name"].as_str().unwrap_or("")) == key || x["aliases"].as_array().is_some_and(|al| al.iter().any(|y| plain(y["name"].as_str().unwrap_or("")) == key)))
        })
    });
    // (read again: another search may have kept more meanwhile)
    let mut kept2: HashMap<String, (bool, u64)> = store::load(&path);
    kept2.insert(key, (known, now));
    kept = kept2;
    store::save(&path, &kept);
    Some(known)
}

/// MusicBrainz was too busy lately (what was made meanwhile is missing some of it)
pub fn busy() -> bool {
    BUSY_UNTIL.lock().unwrap().is_some()
}

pub(crate) fn get(url: &str) -> Result<Value, String> {
    let urgent = ASKING_FIRST.with(Cell::get);
    // (one asked first tries even when MusicBrainz was busy a moment ago)
    if !urgent && BUSY_UNTIL.lock().unwrap().is_some_and(|t| Instant::now() < t) {
        return Err("MusicBrainz is busy".into());
    }
    if !urgent {
        let since = Instant::now();
        while FIRST.load(Ordering::SeqCst) > 0 && since.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    {
        // one question a second
        let mut last = LAST.lock().unwrap();
        if let Some(t) = *last {
            let wait = Duration::from_millis(1100).saturating_sub(t.elapsed());
            std::thread::sleep(wait);
        }
        *last = Some(Instant::now());
    }
    let ask = || ureq::get(url).header("User-Agent", AGENT).header("Accept", "application/json").call();
    // 503: MusicBrainz is busy (or we asked too fast): again, a little later each time
    let mut r = ask();
    for wait in [3, 6, 12] {
        match r {
            Err(ureq::Error::StatusCode(503)) => {
                std::thread::sleep(Duration::from_secs(wait));
                r = ask();
            }
            _ => break,
        }
    }
    // still too busy after waiting: let it be for two minutes (what needs it does without)
    if matches!(r, Err(ureq::Error::StatusCode(503))) {
        *BUSY_UNTIL.lock().unwrap() = Some(Instant::now() + Duration::from_secs(120));
    }
    let mut r = r.map_err(|e| format!("MusicBrainz: {e}"))?;
    r.body_mut().read_json().map_err(|e| e.to_string())
}

pub(crate) fn quote(s: &str) -> String {
    // lucene's special characters out of the way
    let clean: String = s.chars().map(|c| if "+-&|!(){}[]^\"~*?:\\/".contains(c) { ' ' } else { c }).collect();
    format!("\"{}\"", clean.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub(crate) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// the title without what YouTube adds ("(Official Video)", "[HD]", "- Remastered 2011")
pub fn plain_title(t: &str) -> String {
    let mut s = t.to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let (Some(a), Some(b)) = (s.find(open), s.find(close)) {
            if b <= a {
                break;
            }
            let inside = s[a + 1..b].to_lowercase();
            if ["official", "video", "audio", "lyric", "hd", "4k", "visualizer", "mv", "remaster"].iter().any(|w| inside.contains(w)) {
                s.replace_range(a..=b, "");
            } else {
                break;
            }
        }
    }
    if let Some(i) = s.to_lowercase().find(" - remaster") {
        s.truncate(i);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// a recording that's another version of the song asked for: its title says "instrumental",
/// "remix", "live" and the like where the song's own doesn't (or the other way round)
pub fn other_version(asked: &str, found: &str) -> bool {
    const MARKS: [&str; 16] = ["instrumental", "remix", "live", "acoustic", "demo", "karaoke", "a cappella", "acapella", "mix", "edit", "version", "rework", "dub", "remaster", "session", "cover"];
    let words = |t: &str| -> Vec<String> { t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect() };
    let (a, f) = (words(asked), words(found));
    let marks = |w: &[String]| -> Vec<&'static str> {
        let joined = format!(" {} ", w.join(" "));
        MARKS.iter().copied().filter(|m| joined.contains(&format!(" {m} "))).collect()
    };
    a != f && marks(&a) != marks(&f)
}

/// a recording for the song: same title and artist, the length within a few seconds when
/// known; its release: the one named like the song's album, or an official album
pub fn lookup(t: &Track) -> Result<Option<Found>, String> {
    let title = plain_title(&t.title);
    if title.is_empty() || t.artist.is_empty() {
        return Ok(None);
    }
    let mut q = format!("recording:{} AND artist:{}", quote(&title), quote(&t.artist));
    if !t.album.is_empty() {
        q = format!("{q} AND release:{}", quote(&t.album));
    }
    let mut v = get(&format!("https://musicbrainz.org/ws/2/recording?fmt=json&limit=25&query={}", enc(&q)))?;
    if v["recordings"].as_array().is_none_or(|r| r.is_empty()) && !t.album.is_empty() {
        // not on that album name (YouTube's can differ): the song alone
        let q = format!("recording:{} AND artist:{}", quote(&title), quote(&t.artist));
        v = get(&format!("https://musicbrainz.org/ws/2/recording?fmt=json&limit=25&query={}", enc(&q)))?;
    }
    let want_ms = t.duration.map(|d| d * 1000.0);
    let album_l = t.album.to_lowercase();
    let title_l = title.to_lowercase();
    // every release of every fitting recording, best first: named like YouTube's album; the
    // song's own title; an official album that isn't a compilation, mix or live one; the earliest
    type Rank = (bool, bool, bool, bool, bool, String);
    let mut best: Option<(Rank, &Value, Option<&Value>)> = None;
    for r in v["recordings"].as_array().into_iter().flatten() {
        let fits = r["score"].as_u64().unwrap_or(0) >= 85
            && match (want_ms, r["length"].as_f64()) {
                (Some(w), Some(l)) => (w - l).abs() < 7000.0,
                _ => true,
            };
        if !fits || r["title"].as_str().is_some_and(|x| other_version(&title, x)) {
            continue;
        }
        let same_title = r["title"].as_str().is_some_and(|x| x.to_lowercase() == title_l);
        let releases: Vec<Option<&Value>> = match r["releases"].as_array() {
            Some(rs) if !rs.is_empty() => rs.iter().map(Some).collect(),
            _ => vec![None],
        };
        for x in releases {
            let g = x.map(|x| &x["release-group"]);
            let rank = (
                !(x.and_then(|x| x["title"].as_str()).is_some_and(|n| !album_l.is_empty() && n.to_lowercase() == album_l)),
                !same_title,
                g.and_then(|g| g["secondary-types"].as_array()).is_some_and(|s| !s.is_empty()),
                g.and_then(|g| g["primary-type"].as_str()) != Some("Album"),
                x.and_then(|x| x["status"].as_str()) != Some("Official"),
                x.and_then(|x| x["date"].as_str()).filter(|d| !d.is_empty()).unwrap_or("9999").to_string(),
            );
            if best.as_ref().is_none_or(|b| rank < b.0) {
                best = Some((rank, r, x));
            }
        }
    }
    let Some((_, r, release)) = best else { return Ok(None) };
    // the album's own first year: its release group, asked once (search answers leave it out)
    let group_year: Option<String> = release
        .and_then(|x| x["release-group"]["id"].as_str())
        .filter(|id| id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
        .and_then(|id| get(&format!("https://musicbrainz.org/ws/2/release-group/{id}?fmt=json")).ok())
        .and_then(|g| g["first-release-date"].as_str().filter(|d| d.len() >= 4).map(|d| d.chars().take(4).collect()));
    let credit = &r["artist-credit"];
    let artist = credit
        .as_array()
        .map(|c| c.iter().map(|a| format!("{}{}", a["name"].as_str().unwrap_or(""), a["joinphrase"].as_str().unwrap_or(""))).collect::<String>())
        .unwrap_or_default();
    Ok(Some(Found {
        recording: r["id"].as_str().unwrap_or("").to_string(),
        title: r["title"].as_str().unwrap_or(&title).to_string(),
        artist: if artist.is_empty() { t.artist.clone() } else { artist },
        artist_id: credit[0]["artist"]["id"].as_str().unwrap_or("").to_string(),
        release: release.and_then(|x| x["id"].as_str()).unwrap_or("").to_string(),
        album: release.and_then(|x| x["title"].as_str()).unwrap_or("").to_string(),
        // the album's first release (its release group's: a 2011 remaster of a 1975 album is
        // still 1975), else the song's first release, else the release's own date
        year: group_year.or_else(|| r["first-release-date"].as_str().filter(|d| d.len() >= 4).or(release.and_then(|x| x["date"].as_str())).map(|d| d.chars().take(4).collect())).unwrap_or_default(),
        // its number ("A1" on a record: its place on the side instead)
        number: release.and_then(|x| {
            x["media"][0]["track"][0]["number"].as_str().and_then(|n| n.parse().ok())
                .or_else(|| x["media"][0]["track-offset"].as_u64().map(|o| o as u32 + 1))
        }),
    }))
}

/// the recordings named like this by this artist, each on its best release (an official
/// album first), for choosing one by hand: a dozen at most
pub fn candidates(title: &str, artist: &str) -> Result<Vec<Found>, String> {
    let title = plain_title(title);
    if title.is_empty() {
        return Ok(Vec::new());
    }
    let q = if artist.trim().is_empty() { format!("recording:{}", quote(&title)) } else { format!("recording:{} AND artist:{}", quote(&title), quote(artist)) };
    let v = get(&format!("https://musicbrainz.org/ws/2/recording?fmt=json&limit=25&query={}", enc(&q)))?;
    let mut out: Vec<(bool, Found)> = Vec::new();
    for r in v["recordings"].as_array().into_iter().flatten() {
        let releases: Vec<&Value> = r["releases"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        let release = releases.iter().min_by_key(|x| {
            let g = &x["release-group"];
            (
                g["secondary-types"].as_array().is_some_and(|s| !s.is_empty()),
                g["primary-type"].as_str() != Some("Album"),
                x["status"].as_str() != Some("Official"),
                x["date"].as_str().filter(|d| !d.is_empty()).unwrap_or("9999").to_string(),
            )
        });
        let credit = &r["artist-credit"];
        let by = credit.as_array().map(|c| c.iter().map(|a| format!("{}{}", a["name"].as_str().unwrap_or(""), a["joinphrase"].as_str().unwrap_or(""))).collect::<String>()).unwrap_or_default();
        let found = Found {
            recording: r["id"].as_str().unwrap_or("").to_string(),
            title: r["title"].as_str().unwrap_or(&title).to_string(),
            artist: by,
            artist_id: credit[0]["artist"]["id"].as_str().unwrap_or("").to_string(),
            release: release.and_then(|x| x["id"].as_str()).unwrap_or("").to_string(),
            album: release.and_then(|x| x["title"].as_str()).unwrap_or("").to_string(),
            year: r["first-release-date"].as_str().or(release.and_then(|x| x["date"].as_str())).filter(|d| d.len() >= 4).map(|d| d.chars().take(4).collect()).unwrap_or_default(),
            number: release.and_then(|x| x["media"][0]["track"][0]["number"].as_str().and_then(|n| n.parse().ok())),
        };
        // (a compilation, a mix or a live album after the song's own releases)
        let aside = release.is_none_or(|x| x["release-group"]["secondary-types"].as_array().is_some_and(|s| !s.is_empty()));
        if !out.iter().any(|(_, o)| o.title == found.title && o.artist == found.artist && o.album == found.album) {
            out.push((aside, found));
        }
    }
    out.sort_by_key(|(aside, _)| *aside);
    Ok(out.into_iter().map(|(_, f)| f).take(12).collect())
}

/// what MusicBrainz found, into the track: the year, its place on the album and who it is
/// there; its words for the song only when the source had none of its own
pub fn apply(t: &mut Track, f: &Found) {
    // a song that came with its album (YouTube Music's, Bandcamp's, a server's, a file's
    // tags): its source's own words stay; a bare video's title and artist are MusicBrainz's
    if t.album.is_empty() {
        t.title = f.title.clone();
        t.artist = f.artist.clone();
        t.album = f.album.clone();
    }
    t.mb_recording = Some(f.recording.clone()).filter(|s| !s.is_empty());
    t.mb_release = Some(f.release.clone()).filter(|s| !s.is_empty());
    t.mb_artist = Some(f.artist_id.clone()).filter(|s| !s.is_empty());
    t.year = Some(f.year.clone()).filter(|s| !s.is_empty());
    t.number = f.number.or(t.number);
}

/// the release's front cover, small: the Cover Art Archive's (MusicBrainz's)
pub fn cover_url(release: &str) -> String {
    format!("https://coverartarchive.org/release/{release}/front-250")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles() {
        assert_eq!(plain_title("Xtal (Official Audio)"), "Xtal");
        assert!(other_version("Language", "Language (instrumental)"));
        assert!(other_version("Language", "Language (Kayzo remix)"));
        assert!(other_version("Song (Live at Wembley)", "Song"));
        assert!(!other_version("Language", "Language"));
        assert!(!other_version("Live Forever", "Live Forever"));
        assert!(!other_version("Song (Live at Wembley)", "Song (live at Wembley)"));
        assert!(!other_version("Mirror", "Mirror (feat. Someone)"));
        assert_eq!(plain_title("Come Together - Remastered 2009"), "Come Together");
        assert_eq!(plain_title("Song (Live at Wembley)"), "Song (Live at Wembley)");
    }
}
