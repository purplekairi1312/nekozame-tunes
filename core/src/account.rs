//! The optional YouTube account: only your YouTube Music library (your playlists and liked
//! songs, making and editing playlists, saving albums, likes), never playing, searching or
//! downloading. It talks to YouTube Music's own web API the way its site does: your browser's
//! cookies (read when needed, never stored by us) and the SAPISIDHASH header made from them.
//! No password, ever. Nothing is asked for unless you do something with it.

use crate::search::find_items;
use crate::track::{valid_id, Track};
use serde_json::{json, Value};

const ORIGIN: &str = "https://music.youtube.com";

/// shown once, when the account is switched on
pub const WARNING: &str = "YouTube may lock accounts used outside its own apps. This only uses yours for playlists, saving and likes, never for playing; if that worries you, use a second Google account.";

pub struct Account {
    cookie: String,
    sapisid: String,
}

/// one of your playlists
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub title: String,
    /// the playlist's id (without YouTube's "VL" in front)
    pub id: String,
}

/// a playlist's song, with the id YouTube needs to take it out again
#[derive(Clone, Debug)]
pub struct Entry {
    pub track: Track,
    pub set_id: Option<String>,
}

impl Account {
    /// from cookies.txt text (Netscape's format: what yt-dlp and browser add-ons write)
    pub fn from_cookies(text: &str) -> Result<Self, String> {
        let mut pairs = Vec::new();
        let mut sapisid = None;
        for line in text.lines() {
            let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
            if line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 7 || !f[0].ends_with("youtube.com") {
                continue;
            }
            let (name, value) = (f[5], f[6].trim_end());
            if name == "SAPISID" || (name == "__Secure-3PAPISID" && sapisid.is_none()) {
                sapisid = Some(value.to_string());
            }
            pairs.push(format!("{name}={value}"));
        }
        let sapisid = sapisid.ok_or(crate::tr!("those cookies aren't logged in to YouTube (no SAPISID): log in to music.youtube.com in that browser"))?;
        Ok(Account { cookie: pairs.join("; "), sapisid })
    }

    /// the header YouTube's own site sends: sha1 of "time SAPISID origin"
    pub fn auth(&self, now: u64) -> String {
        let hash = sha1_smol::Sha1::from(format!("{now} {} {ORIGIN}", self.sapisid)).digest().to_string();
        format!("SAPISIDHASH {now}_{hash}")
    }

    fn call(&self, endpoint: &str, mut body: Value) -> Result<Value, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        body["context"] = json!({"client": {"clientName": "WEB_REMIX", "clientVersion": "1.20241106.01.00", "hl": "en"}});
        let mut r = ureq::post(&format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header("Authorization", &self.auth(now))
            .header("Cookie", &self.cookie)
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
            .send_json(&body)
            .map_err(|e| crate::tr!("YouTube Music said no ({e}): log in again in your browser", e = e))?;
        r.body_mut().read_json().map_err(|e| e.to_string())
    }

    /// this song told to YouTube Music as played: it goes into the account's history (and so
    /// into its recommendations and its Recap). YouTube's own way: the player's answer for
    /// the song names an address to tell, with a fresh name for this one play
    pub fn played(&self, video: &str) -> Result<(), String> {
        let v = self.call("player", json!({ "videoId": video }))?;
        let url = v.pointer("/playbackTracking/videostatsPlaybackUrl/baseUrl").and_then(Value::as_str).ok_or("YouTube Music named no address to tell the play to")?;
        // (the login only ever goes to YouTube)
        let host = url.strip_prefix("https://").and_then(|r| r.split(['/', '?']).next()).unwrap_or("");
        if !(host == "youtube.com" || host.ends_with(".youtube.com")) {
            return Err("YouTube Music named an address that isn't its own".into());
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut seed = now.as_nanos() as u64 ^ 0x9E37_79B9_7F4A_7C15;
        let cpn: String = (0..16)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                LETTERS[(seed % 64) as usize] as char
            })
            .collect();
        let sep = if url.contains('?') { '&' } else { '?' };
        ureq::get(&format!("{url}{sep}ver=2&c=WEB_REMIX&cpn={cpn}"))
            .header("Authorization", &self.auth(now.as_secs()))
            .header("Cookie", &self.cookie)
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
            .call()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// whose account it is: the name YouTube shows (and so whether the login works)
    pub fn name(&self) -> Result<String, String> {
        let v = self.call("account/account_menu", json!({}))?;
        let mut heads = Vec::new();
        crate::search::find_key(&v, "activeAccountHeaderRenderer", &mut heads);
        heads.first().map(|h| text(&h["accountName"])).filter(|n| !n.is_empty()).ok_or_else(|| crate::tr!("those cookies aren't logged in any more: log in to music.youtube.com in that browser").into())
    }

    /// a page's list and the pages after it (YouTube gives a hundred or so at a time): only
    /// the list itself, not the suggestions YouTube shows beside it
    fn pages(&self, browse: &str) -> Result<Vec<Value>, String> {
        let mut out = vec![main_part(&self.call("browse", json!({"browseId": browse}))?)];
        for _ in 0..200 {
            let Some(token) = continuation(out.last().unwrap()) else { break };
            out.push(main_part(&self.call("browse", json!({"continuation": token}))?));
        }
        Ok(out)
    }

    /// YouTube Music's own home for this account: its shelves ("Listen again", "Quick picks",
    /// the mixes made for you), each with its songs, albums and playlists
    pub fn home(&self) -> Result<Vec<(String, Vec<crate::search::Found>)>, String> {
        // the first page has only a few shelves: the next ones too (the picks made for you come there)
        let mut page = self.call("browse", json!({"browseId": "FEmusic_home"}))?;
        let mut out = parse_home(&page);
        for _ in 0..3 {
            let Some(token) = continuation(&page) else { break };
            let Ok(next) = self.call("browse", json!({"continuation": token})) else { break };
            let more = parse_home(&next);
            if more.is_empty() {
                break;
            }
            let fresh: Vec<_> = more.into_iter().filter(|m| !out.iter().any(|o| o.0 == m.0)).collect();
            out.extend(fresh);
            page = next;
        }
        Ok(out)
    }

    /// your playlists (the library's; your liked songs are "LM", always there)
    pub fn playlists(&self) -> Result<Vec<List>, String> {
        let mut lists: Vec<List> = self.pages("FEmusic_liked_playlists")?.iter().flat_map(parse_lists).collect();
        lists.retain(|l| l.id != "LM");
        Ok(lists)
    }

    /// your saved albums
    pub fn albums(&self) -> Result<Vec<List>, String> {
        Ok(self.pages("FEmusic_liked_albums")?.iter().flat_map(parse_lists).collect())
    }

    /// the artists you're subscribed to: their names
    pub fn artists(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        for page in self.pages("FEmusic_library_corpus_artists")? {
            let mut items = Vec::new();
            find_items(&page, &mut items);
            for it in items {
                let name = text(&it["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
                if !name.is_empty() {
                    names.push(name);
                }
            }
        }
        Ok(names)
    }

    /// an artist (their channel, "UC...") subscribed to, or not any more
    pub fn subscribe(&self, channel: &str, yes: bool) -> Result<(), String> {
        if !channel.starts_with("UC") || !channel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err("not an artist".into());
        }
        self.call(if yes { "subscription/subscribe" } else { "subscription/unsubscribe" }, json!({"channelIds": [channel]})).map(|_| ())
    }

    /// a playlist's songs ("LM": your liked songs)
    pub fn songs(&self, id: &str) -> Result<Vec<Entry>, String> {
        Ok(self.pages(&format!("VL{id}"))?.iter().flat_map(parse_songs).collect())
    }

    pub fn like(&self, video: &str, yes: bool) -> Result<(), String> {
        if !valid_id(video) {
            return Err("not a song".into());
        }
        self.call(if yes { "like/like" } else { "like/removelike" }, json!({"target": {"videoId": video}})).map(|_| ())
    }

    /// YouTube Music's dislike, or none (the same call that takes a like away)
    pub fn dislike(&self, video: &str, yes: bool) -> Result<(), String> {
        if !valid_id(video) {
            return Err("not a song".into());
        }
        self.call(if yes { "like/dislike" } else { "like/removelike" }, json!({"target": {"videoId": video}})).map(|_| ())
    }

    /// an album or playlist into (or out of) your library
    pub fn save(&self, playlist: &str, yes: bool) -> Result<(), String> {
        self.call(if yes { "like/like" } else { "like/removelike" }, json!({"target": {"playlistId": playlist}})).map(|_| ())
    }

    /// a new playlist with these songs (private); its id
    pub fn create(&self, title: &str, videos: &[String]) -> Result<String, String> {
        let ids: Vec<&String> = videos.iter().filter(|v| valid_id(v)).collect();
        let v = self.call("playlist/create", json!({"title": title, "description": "", "privacyStatus": "PRIVATE", "videoIds": ids}))?;
        v["playlistId"].as_str().map(str::to_string).ok_or_else(|| crate::tr!("YouTube Music didn't make it").into())
    }

    pub fn add(&self, playlist: &str, videos: &[String]) -> Result<(), String> {
        let actions: Vec<Value> = videos.iter().filter(|v| valid_id(v)).map(|v| json!({"action": "ACTION_ADD_VIDEO", "addedVideoId": v, "dedupeOption": "DEDUPE_OPTION_SKIP"})).collect();
        self.call("browse/edit_playlist", json!({"playlistId": playlist, "actions": actions})).map(|_| ())
    }

    pub fn remove(&self, playlist: &str, entries: &[Entry]) -> Result<(), String> {
        let actions: Vec<Value> = entries
            .iter()
            .filter_map(|e| Some(json!({"action": "ACTION_REMOVE_VIDEO", "setVideoId": e.set_id.as_ref()?, "removedVideoId": e.track.yt.as_ref()?})))
            .collect();
        self.call("browse/edit_playlist", json!({"playlistId": playlist, "actions": actions})).map(|_| ())
    }

    /// a song moved to just before another (None: to the end)
    pub fn moved(&self, playlist: &str, entry: &Entry, before: Option<&Entry>) -> Result<(), String> {
        let mut a = json!({"action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": entry.set_id});
        if let Some(b) = before.and_then(|b| b.set_id.as_ref()) {
            a["movedSetVideoIdSuccessor"] = json!(b);
        }
        self.call("browse/edit_playlist", json!({"playlistId": playlist, "actions": [a]})).map(|_| ())
    }

    pub fn delete(&self, playlist: &str) -> Result<(), String> {
        self.call("playlist/delete", json!({"playlistId": playlist})).map(|_| ())
    }

    pub fn rename(&self, playlist: &str, title: &str) -> Result<(), String> {
        self.call("browse/edit_playlist", json!({"playlistId": playlist, "actions": [{"action": "ACTION_SET_PLAYLIST_NAME", "playlistName": title}]})).map(|_| ())
    }

    /// a YouTube Music playlist made the same as these songs, in this order, with this name (a
    /// new one when there's none); its id. Only what differs is sent
    pub fn sync(&self, id: Option<&str>, title: &str, videos: &[String]) -> Result<String, String> {
        let videos: Vec<String> = videos.iter().filter(|v| valid_id(v)).cloned().collect();
        let Some(id) = id else { return self.create(title, &videos) };
        self.rename(id, title)?;
        // what's there and shouldn't be (each song as many times as it's here)
        let mut want: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for v in &videos {
            *want.entry(v.as_str()).or_default() += 1;
        }
        let mut extra = Vec::new();
        for e in self.songs(id)? {
            let v = e.track.yt.clone().unwrap_or_default();
            match want.get_mut(v.as_str()) {
                Some(n) if *n > 0 => *n -= 1,
                _ => extra.push(e),
            }
        }
        if std::env::var_os("NEKOZAME_TUNES_DEBUG").is_some() {
            eprintln!("sync {id}: want {videos:?}, taking out {:?}", extra.iter().map(|e| (e.track.yt.clone(), e.set_id.clone())).collect::<Vec<_>>());
        }
        if !extra.is_empty() {
            self.remove(id, &extra)?;
        }
        // what's missing
        let missing: Vec<String> = want.iter().flat_map(|(v, n)| std::iter::repeat_n(v.to_string(), *n)).collect();
        if !missing.is_empty() {
            let ordered: Vec<String> = videos.iter().filter(|v| missing.contains(v)).cloned().collect();
            let actions: Vec<Value> = ordered.iter().map(|v| json!({"action": "ACTION_ADD_VIDEO", "addedVideoId": v})).collect();
            self.call("browse/edit_playlist", json!({"playlistId": id, "actions": actions}))?;
        }
        // the order: each song moved to its place, when it isn't there
        let mut there = self.songs(id)?;
        for (i, v) in videos.iter().enumerate() {
            if there.get(i).and_then(|e| e.track.yt.as_deref()) == Some(v.as_str()) {
                continue;
            }
            let Some(j) = (i + 1..there.len()).find(|j| there[*j].track.yt.as_deref() == Some(v.as_str())) else { continue };
            self.moved(id, &there[j], there.get(i))?;
            let e = there.remove(j);
            there.insert(i, e);
        }
        Ok(id.to_string())
    }

    /// a local playlist's songs onto a YouTube Music playlist: what it lacks is added (nothing
    /// is taken away); a new playlist when there's none
    pub fn push(&self, title: &str, to: Option<&str>, tracks: &[Track]) -> Result<String, String> {
        let videos: Vec<String> = tracks.iter().filter_map(|t| t.yt.clone()).collect();
        match to {
            None => self.create(title, &videos),
            Some(id) => {
                let have: Vec<String> = self.songs(id)?.into_iter().filter_map(|e| e.track.yt).collect();
                let missing: Vec<String> = videos.into_iter().filter(|v| !have.contains(v)).collect();
                if !missing.is_empty() {
                    self.add(id, &missing)?;
                }
                Ok(id.to_string())
            }
        }
    }
}

fn text(v: &Value) -> String {
    v["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect()).unwrap_or_default()
}

/// the part of a page that is the list: a playlist's shelf, the library's grid, or the
/// continuation's items
pub fn main_part(v: &Value) -> Value {
    for key in ["musicPlaylistShelfRenderer", "gridRenderer", "appendContinuationItemsAction", "musicPlaylistShelfContinuation", "gridContinuation"] {
        let mut found = Vec::new();
        crate::search::find_key(v, key, &mut found);
        if let Some(f) = found.into_iter().next() {
            return f;
        }
    }
    v.clone()
}

/// the token for the next page, if there's one
pub fn continuation(v: &Value) -> Option<String> {
    let mut found = Vec::new();
    crate::search::find_key(v, "continuationCommand", &mut found);
    if let Some(t) = found.first().and_then(|c| c["token"].as_str()) {
        return Some(t.to_string());
    }
    let mut next = Vec::new();
    crate::search::find_key(v, "nextContinuationData", &mut next);
    next.first().and_then(|c| c["continuation"].as_str()).map(str::to_string)
}

fn find_two_rows(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Object(m) => {
            if let Some(it) = m.get("musicTwoRowItemRenderer") {
                out.push(it.clone());
            }
            m.values().for_each(|x| find_two_rows(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| find_two_rows(x, out)),
        _ => {}
    }
}

/// the shelves of YouTube Music's home, as its answer has them: a carousel each, its title and
/// what's on it (a song by its video; an album or a playlist by its page; artists left out)
pub fn parse_home(v: &Value) -> Vec<(String, Vec<crate::search::Found>)> {
    use crate::search::Found;
    let mut shelves = Vec::new();
    crate::search::find_key(v, "musicCarouselShelfRenderer", &mut shelves);
    let thumb = |it: &Value| {
        let mut all = Vec::new();
        crate::search::find_key(it, "thumbnails", &mut all);
        all.first().and_then(|t| t.as_array()).and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string)
    };
    let mut out = Vec::new();
    for shelf in shelves {
        let title = text(&shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
        let mut items = Vec::new();
        for c in shelf["contents"].as_array().into_iter().flatten() {
            if let Some(it) = c.get("musicResponsiveListItemRenderer") {
                // a song in a list: its title, then who (and more) after it
                let cols: Vec<&Value> = it["flexColumns"].as_array().into_iter().flatten().map(|c| &c["musicResponsiveListItemFlexColumnRenderer"]["text"]).collect();
                let id = it["playlistItemData"]["videoId"].as_str().or_else(|| cols.first().and_then(|c| c["runs"][0]["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str()));
                if let (Some(id), Some(name)) = (id.filter(|i| valid_id(i)), cols.first()) {
                    let who = cols.get(1).and_then(|c| c["runs"][0]["text"].as_str()).unwrap_or("").to_string();
                    // (an album named there too: a run that opens an album's page)
                    let album = cols.iter().skip(1).flat_map(|c| c["runs"].as_array().into_iter().flatten()).find(|r| r["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().is_some_and(|b| b.starts_with("MPRE"))).and_then(|r| r["text"].as_str()).unwrap_or("").to_string();
                    items.push(Found::Song(Track { yt: Some(id.to_string()), title: text(name), artist: who, album, art: thumb(it), ..Default::default() }));
                }
            } else if let Some(it) = c.get("musicTwoRowItemRenderer") {
                let name = text(&it["title"]);
                let by = it["subtitle"]["runs"].as_array().and_then(|r| r.iter().rev().find_map(|x| x["text"].as_str().filter(|t| t.trim().chars().any(char::is_alphanumeric)))).unwrap_or("").to_string();
                let nav = &it["navigationEndpoint"];
                if let Some(id) = nav["watchEndpoint"]["videoId"].as_str().filter(|i| valid_id(i)) {
                    items.push(Found::Song(Track { yt: Some(id.to_string()), title: name, artist: by, art: thumb(it), ..Default::default() }));
                } else if let Some(browse) = nav["browseEndpoint"]["browseId"].as_str() {
                    let url = if browse.starts_with("MPRE") {
                        format!("https://music.youtube.com/browse/{browse}")
                    } else if let Some(list) = browse.strip_prefix("VL") {
                        format!("https://music.youtube.com/playlist?list={list}")
                    } else {
                        continue;
                    };
                    // (its picture kept by its address, as a search keeps the ones it finds)
                    crate::search::keep_list_art(&url, thumb(it).as_ref());
                    items.push(Found::List { title: name, by, url });
                }
            }
        }
        if !title.is_empty() && !items.is_empty() {
            out.push((title, items));
        }
    }
    out
}

pub fn parse_lists(v: &Value) -> Vec<List> {
    let mut items = Vec::new();
    find_two_rows(v, &mut items);
    items
        .iter()
        .filter_map(|it| {
            let browse = it["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
            Some(List { title: text(&it["title"]), id: browse.strip_prefix("VL").unwrap_or(browse).to_string() })
        })
        .collect()
}

/// whether a list's item is a plain YouTube upload: YouTube Music calls it a "UGC" video
fn plain_upload(it: &Value) -> bool {
    let mut found = Vec::new();
    crate::search::find_key(it, "musicVideoType", &mut found);
    found.iter().any(|t| t.as_str() == Some("MUSIC_VIDEO_TYPE_UGC"))
}

pub fn parse_songs(v: &Value) -> Vec<Entry> {
    let mut items = Vec::new();
    find_items(v, &mut items);
    items
        .iter()
        .filter_map(|it| {
            let id = it["playlistItemData"]["videoId"].as_str().filter(|i| valid_id(i))?;
            let cols: Vec<String> = it["flexColumns"]
                .as_array()?
                .iter()
                .map(|c| text(&c["musicResponsiveListItemFlexColumnRenderer"]["text"]))
                .collect();
            Some(Entry {
                track: Track {
                    yt: Some(id.to_string()),
                    title: cols.first().cloned().unwrap_or_default(),
                    artist: cols.get(1).cloned().unwrap_or_default(),
                    album: cols.get(2).cloned().filter(|a| !crate::track::is_play_count(a)).unwrap_or_default(),
                    // a plain YouTube upload (not in YouTube Music's catalogue): YouTube's
                    video: plain_upload(it),
                    ..Default::default()
                },
                set_id: it["playlistItemData"]["playlistSetVideoId"].as_str().map(str::to_string),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const COOKIES: &str = "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tabc123\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tSID\txyz\n.google.com\tTRUE\t/\tTRUE\t0\tNID\tno\n";

    #[test]
    fn cookies() {
        let a = Account::from_cookies(COOKIES).unwrap();
        assert_eq!(a.cookie, "SAPISID=abc123; SID=xyz");
        assert!(Account::from_cookies(".google.com\tTRUE\t/\tTRUE\t0\tNID\tno").is_err());
    }

    #[test]
    fn hash() {
        // shasum of "1700000000 abc123 https://music.youtube.com"
        let a = Account::from_cookies(COOKIES).unwrap();
        assert_eq!(a.auth(1700000000), "SAPISIDHASH 1700000000_597a8411c1c01f9c14cea84b6ec377b76d93be6e");
    }

    #[test]
    fn home_shelves() {
        let v = json!({"contents": [{"musicCarouselShelfRenderer": {
            "header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Listen again"}]}}},
            "contents": [
                {"musicTwoRowItemRenderer": {"title": {"runs": [{"text": "Xtal"}]}, "subtitle": {"runs": [{"text": "Song"}, {"text": " • "}, {"text": "Aphex Twin"}]},
                    "navigationEndpoint": {"watchEndpoint": {"videoId": "sWcLccMuCA8"}}, "thumbnailRenderer": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": "https://x/s"}, {"url": "https://x/l"}]}}}}},
                {"musicTwoRowItemRenderer": {"title": {"runs": [{"text": "Drukqs"}]}, "subtitle": {"runs": [{"text": "Album"}, {"text": " • "}, {"text": "Aphex Twin"}]},
                    "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREb_abc"}}}},
                {"musicTwoRowItemRenderer": {"title": {"runs": [{"text": "My Mix 1"}]}, "subtitle": {"runs": [{"text": "Playlist"}]},
                    "navigationEndpoint": {"browseEndpoint": {"browseId": "VLRDTMAK5uy_x"}}}},
                {"musicTwoRowItemRenderer": {"title": {"runs": [{"text": "An artist"}]}, "navigationEndpoint": {"browseEndpoint": {"browseId": "UCabc"}}}}
            ]}}]});
        let home = parse_home(&v);
        assert_eq!(home.len(), 1);
        assert_eq!(home[0].0, "Listen again");
        assert_eq!(home[0].1.len(), 3);
        match &home[0].1[0] {
            crate::search::Found::Song(t) => {
                assert_eq!((t.title.as_str(), t.artist.as_str(), t.art.as_deref()), ("Xtal", "Aphex Twin", Some("https://x/l")));
            }
            _ => panic!("a song first"),
        }
        assert!(matches!(&home[0].1[1], crate::search::Found::List { url, .. } if url == "https://music.youtube.com/browse/MPREb_abc"));
        assert!(matches!(&home[0].1[2], crate::search::Found::List { url, .. } if url == "https://music.youtube.com/playlist?list=RDTMAK5uy_x"));
    }

    #[test]
    fn library() {
        let v: Value = serde_json::from_str(r#"{"contents":{"grid":{"items":[
            {"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"New playlist"}]},"navigationEndpoint":{"createPlaylistEndpoint":{}}}},
            {"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Night drives"}]},"navigationEndpoint":{"browseEndpoint":{"browseId":"VLPLabc"}}}}]}}}"#).unwrap();
        assert_eq!(parse_lists(&v), vec![List { title: "Night drives".into(), id: "PLabc".into() }]);
        let v: Value = serde_json::from_str(r#"{"x":[{"musicResponsiveListItemRenderer":{
            "playlistItemData":{"videoId":"sWcLccMuCA8","playlistSetVideoId":"56B44F6D10557CC6"},
            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Xtal"}]}}},
                           {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Aphex Twin"}]}}},
                           {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Selected Ambient Works 85-92"}]}}}]}}]}"#).unwrap();
        let s = parse_songs(&v);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].track.artist, "Aphex Twin");
        assert_eq!(s[0].set_id.as_deref(), Some("56B44F6D10557CC6"));
        let more: Value = serde_json::from_str(r#"{"a":{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"4qmFsgK"}}}}}"#).unwrap();
        assert_eq!(continuation(&more).as_deref(), Some("4qmFsgK"));
        assert_eq!(continuation(&v), None);
        // a playlist's page: its shelf, not the suggestions beside it
        let page: Value = serde_json::from_str(r#"{"twoColumn":{"secondary":{"musicPlaylistShelfRenderer":{"contents":[{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"sWcLccMuCA8"},"flexColumns":[]}}]}},
            "more":{"musicShelfRenderer":{"contents":[{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"4uPMG7S2f3g"},"flexColumns":[]}}]}}}}"#).unwrap();
        let ids: Vec<_> = parse_songs(&main_part(&page)).into_iter().filter_map(|e| e.track.yt).collect();
        assert_eq!(ids, vec!["sWcLccMuCA8".to_string()]);
    }
}
