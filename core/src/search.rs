//! YouTube Music search, without a login: its own web API (the one its site uses, no key: it
//! gives artist, album and length). Opening albums, playlists and radios, playing and
//! downloading are the app's (yt-dlp).

use crate::track::{valid_id, Track};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Songs,
    Albums,
    Playlists,
}

/// what a search finds: a song, or an album or playlist to open (songs are most of it, so
/// they aren't boxed)
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum Found {
    Song(Track),
    List { title: String, by: String, url: String },
}

static LIST_ART: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

/// an album's or playlist's picture, from the search that found it (its address)
pub fn list_art(url: &str) -> Option<String> {
    if let Some(feed) = url.strip_prefix("podcast:") {
        return crate::podcast::art(feed);
    }
    LIST_ART.lock().ok()?.as_ref()?.get(url).cloned()
}

pub(crate) fn keep_list_art(url: &str, art: Option<&String>) {
    if let (Some(a), Ok(mut m)) = (art, LIST_ART.lock()) {
        m.get_or_insert_with(Default::default).insert(url.to_string(), a.clone());
    }
}

// youtube music's own filters for its search
fn params(kind: Kind) -> &'static str {
    match kind {
        Kind::Songs => "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
        Kind::Albums => "EgWKAQIYAWoKEAkQAxAEEAkQBQ%3D%3D",
        Kind::Playlists => "EgeKAQQoAEABagoQAxAEEAoQCRAF",
    }
}

/// a YouTube id in an address (watch?v=, youtu.be/, shorts/), or the id itself
pub fn id_in(s: &str) -> Option<String> {
    let s = s.trim();
    if valid_id(s) {
        return Some(s.to_string());
    }
    for marker in ["v=", "youtu.be/", "shorts/"] {
        if let Some(rest) = s.split(marker).nth(1) {
            let id: String = rest.chars().take(11).collect();
            if valid_id(&id) {
                return Some(id);
            }
        }
    }
    None
}

fn runs(v: &Value) -> Vec<String> {
    v["text"]["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

pub fn find_items(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Object(m) => {
            if let Some(it) = m.get("musicResponsiveListItemRenderer") {
                out.push(it.clone());
            }
            m.values().for_each(|x| find_items(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| find_items(x, out)),
        _ => {}
    }
}

fn seconds(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    Some(parts.iter().fold(0.0, |acc, p| acc * 60.0 + p.parse::<f64>().unwrap_or(0.0)))
}

/// youtube music's web api, as its site asks it (no login)
fn api(endpoint: &str, mut body: Value) -> Result<Value, String> {
    body["context"] = json!({"client": {"clientName": "WEB_REMIX", "clientVersion": "1.20241106.01.00", "hl": "en"}});
    let mut resp = ureq::post(&format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false"))
        .header("Origin", "https://music.youtube.com")
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
        .send_json(&body)
        .map_err(|e| crate::tr!("YouTube Music didn't answer: {e}", e = e))?;
    resp.body_mut().read_json().map_err(|e| e.to_string())
}

pub fn search(query: &str, kind: Kind) -> Result<Vec<Found>, String> {
    let v = api("search", json!({"query": query, "params": urlencoding_decode(params(kind))}))?;
    let mut items = Vec::new();
    find_items(&v, &mut items);
    let mut found = Vec::new();
    for it in items {
        let cols: Vec<Vec<String>> = it["flexColumns"]
            .as_array()
            .map(|c| c.iter().map(|x| runs(&x["musicResponsiveListItemFlexColumnRenderer"])).collect())
            .unwrap_or_default();
        let title = cols.first().map(|r| r.concat()).unwrap_or_default();
        let detail: Vec<String> = cols.get(1).cloned().unwrap_or_default();
        // "Artist • Album • 4:54": parts between the dots
        let joined = detail.concat();
        let parts: Vec<String> = joined.split(" • ").map(|p| p.trim().to_string()).collect();
        let thumb = it["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]
            .as_array()
            .and_then(|t| t.last())
            .and_then(|t| t["url"].as_str())
            .map(str::to_string);
        match kind {
            Kind::Songs => {
                let Some(id) = it["playlistItemData"]["videoId"].as_str().filter(|i| valid_id(i)) else { continue };
                let duration = parts.iter().rev().find_map(|p| seconds(p));
                let rest: Vec<&String> = parts.iter().filter(|p| seconds(p).is_none() && !crate::track::is_play_count(p)).collect();
                found.push(Found::Song(Track {
                    yt: Some(id.to_string()),
                    title,
                    artist: rest.first().map(|s| s.to_string()).unwrap_or_default(),
                    album: rest.get(1).map(|s| s.to_string()).unwrap_or_default(),
                    duration,
                    art: thumb,
                    ..Default::default()
                }));
            }
            Kind::Albums | Kind::Playlists => {
                let browse = it["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().unwrap_or("");
                if browse.is_empty() {
                    continue;
                }
                let url = match browse.strip_prefix("VL") {
                    Some(list) => format!("https://music.youtube.com/playlist?list={list}"),
                    None => format!("https://music.youtube.com/browse/{browse}"),
                };
                keep_list_art(&url, thumb.as_ref());
                found.push(Found::List { title, by: parts.iter().skip(1).cloned().collect::<Vec<_>>().join(" · "), url });
            }
        }
    }
    Ok(found)
}

/// an album's playlist (OLAK5uy_...), which is what YouTube Music's library saves: from its
/// browse id (MPREb_...)
pub fn album_playlist(browse: &str) -> Option<String> {
    if !browse.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    let v = api("browse", json!({"browseId": browse})).ok()?;
    fn find(v: &Value) -> Option<String> {
        match v {
            Value::Object(m) => m.get("playlistId").and_then(|p| p.as_str()).filter(|p| p.starts_with("OLAK5uy")).map(str::to_string).or_else(|| m.values().find_map(find)),
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    find(&v)
}

/// an artist's channel on YouTube Music ("UC..."), by name: the first artist the search finds
pub fn artist_channel(name: &str) -> Option<String> {
    let v = api("search", json!({"query": name})).ok()?;
    fn find(v: &Value) -> Option<String> {
        match v {
            Value::Object(m) => {
                if let Some(b) = m.get("browseEndpoint")
                    && b["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"].as_str() == Some("MUSIC_PAGE_TYPE_ARTIST")
                    && let Some(id) = b["browseId"].as_str().filter(|i| i.starts_with("UC"))
                {
                    return Some(id.to_string());
                }
                m.values().find_map(find)
            }
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    find(&v)
}

/// the album a song is really on (its browse id, MPREb_...), as YouTube Music's own player
/// says under the song's name. A search by the album's name can't tell it from a single or
/// another artist's album called the same
pub fn album_of_song(id: &str) -> Option<String> {
    if !valid_id(id) {
        return None;
    }
    let v = api("next", json!({"videoId": id})).ok()?;
    album_in_next(&v, id)
}

fn album_in_next(v: &Value, id: &str) -> Option<String> {
    let mut rows = Vec::new();
    find_key(v, "playlistPanelVideoRenderer", &mut rows);
    let row = rows.iter().find(|r| r["videoId"].as_str() == Some(id))?;
    row["longBylineText"]["runs"].as_array()?.iter().find_map(|r| {
        let b = &r["navigationEndpoint"]["browseEndpoint"];
        let album = b["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"].as_str() == Some("MUSIC_PAGE_TYPE_ALBUM");
        b["browseId"].as_str().filter(|i| album && i.starts_with("MPREb")).map(str::to_string)
    })
}

/// an album (its browse id, MPREb_...): title, and its songs with artist, year, cover, numbers
pub fn album(browse: &str) -> Result<(String, Vec<Track>), String> {
    if !browse.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(crate::tr!("not an album").into());
    }
    let v = api("browse", json!({"browseId": browse}))?;
    let mut heads = Vec::new();
    find_key(&v, "musicResponsiveHeaderRenderer", &mut heads);
    let head = heads.first().cloned().unwrap_or(Value::Null);
    let join = |x: &Value| x["runs"].as_array().map(|r| r.iter().filter_map(|t| t["text"].as_str()).collect::<String>()).unwrap_or_default();
    let title = join(&head["title"]);
    let artist = join(&head["straplineTextOne"]);
    let year = join(&head["subtitle"]).rsplit(" • ").next().filter(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit())).map(str::to_string);
    let art = head["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array()
        .and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string);
    let mut items = Vec::new();
    find_items(&v, &mut items);
    let tracks = items.iter().filter_map(|it| {
        let id = it["playlistItemData"]["videoId"].as_str().filter(|i| valid_id(i))?;
        let cols: Vec<String> = it["flexColumns"].as_array()?.iter().map(|c| runs(&c["musicResponsiveListItemFlexColumnRenderer"]).concat()).collect();
        let fixed: Vec<String> = it["fixedColumns"].as_array().map(|f| f.iter().map(|c| runs(&c["musicResponsiveListItemFixedColumnRenderer"]).concat()).collect()).unwrap_or_default();
        let by = cols.get(1).filter(|a| !a.is_empty()).cloned().unwrap_or_else(|| artist.clone());
        Some(Track {
            yt: Some(id.to_string()),
            title: cols.first().cloned().unwrap_or_default(),
            artist: by,
            album: title.clone(),
            duration: fixed.first().and_then(|d| seconds(d)),
            number: it["index"]["runs"][0]["text"].as_str().and_then(|n| n.parse().ok()),
            year: year.clone(),
            art: art.clone(),
            ..Default::default()
        })
    }).collect();
    Ok((title, tracks))
}

pub fn find_key(v: &Value, key: &str, out: &mut Vec<Value>) {
    match v {
        Value::Object(m) => {
            if let Some(it) = m.get(key) {
                out.push(it.clone());
            }
            m.values().for_each(|x| find_key(x, key, out));
        }
        Value::Array(a) => a.iter().for_each(|x| find_key(x, key, out)),
        _ => {}
    }
}

fn urlencoding_decode(s: &str) -> String {
    s.replace("%3D", "=")
}

/// plain YouTube's search (what isn't on YouTube Music): videos, and playlists. A long video
/// (15 minutes or more) is listed to open, as it's often a whole album: its chapters, songs
pub fn youtube(query: &str) -> Result<Vec<Found>, String> {
    let body = json!({"context": {"client": {"clientName": "WEB", "clientVersion": "2.20241106.01.00", "hl": "en"}}, "query": query});
    let v: Value = ureq::post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
        .send_json(&body)
        .map_err(|e| crate::tr!("YouTube didn't answer: {e}", e = e))?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    Ok(parse_youtube(&v))
}

pub fn parse_youtube(v: &Value) -> Vec<Found> {
    let text = |x: &Value| x["runs"].as_array().map(|r| r.iter().filter_map(|t| t["text"].as_str()).collect::<String>()).or_else(|| x["simpleText"].as_str().map(str::to_string)).unwrap_or_default();
    let mut out = Vec::new();
    let mut videos = Vec::new();
    find_key(v, "videoRenderer", &mut videos);
    for x in videos {
        let Some(id) = x["videoId"].as_str().filter(|i| valid_id(i)) else { continue };
        let title = text(&x["title"]);
        let by = text(&x["ownerText"]);
        let length = text(&x["lengthText"]);
        let duration = seconds(&length);
        if duration.is_some_and(|d| d >= 15.0 * 60.0) {
            out.push(Found::List { title, by: format!("{by} · {length}"), url: format!("yt:{id}") });
        } else {
            out.push(Found::Song(Track {
                yt: Some(id.to_string()),
                title,
                artist: by,
                duration,
                art: x["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string),
                video: true,
                ..Default::default()
            }));
        }
    }
    let mut lists = Vec::new();
    find_key(v, "lockupViewModel", &mut lists);
    for x in lists {
        let id = x["contentId"].as_str().unwrap_or("");
        // mixes ("RD...") are YouTube's own radio, not playlists
        if x["contentType"].as_str() != Some("LOCKUP_CONTENT_TYPE_PLAYLIST") || id.starts_with("RD") || id.is_empty() {
            continue;
        }
        let title = x["metadata"]["lockupMetadataViewModel"]["title"]["content"].as_str().unwrap_or("").to_string();
        out.push(Found::List { title, by: "playlist".into(), url: format!("https://www.youtube.com/playlist?list={id}") });
    }
    out
}

/// a long video's chapters as an album's songs. Its title "Artist - Album (Full Album)" names
/// the artist and the album when it's written that way; the channel otherwise
pub fn chapters(id: &str, video_title: &str, channel: &str, chapters: &[(f64, f64, String)]) -> (String, Vec<Track>) {
    let clean = |s: &str| {
        let mut s = s.to_string();
        for noise in ["(Full Album)", "[Full Album]", "(full album)", "Full Album", "(Album)", "[Album]"] {
            s = s.replace(noise, "");
        }
        s.trim().trim_matches(['-', '|', ' ']).trim().to_string()
    };
    let (artist, album) = match video_title.split_once(" - ") {
        Some((a, b)) => (a.trim().to_string(), clean(b)),
        None => (channel.trim_end_matches(" - Topic").to_string(), clean(video_title)),
    };
    let tracks = chapters
        .iter()
        .enumerate()
        .map(|(i, (start, end, title))| {
            // "01. Title", "1 - Title": the number goes
            let t = title.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['.', ')', '-', ' ']).trim();
            Track {
                yt: Some(id.to_string()),
                title: if t.is_empty() { title.clone() } else { t.to_string() },
                artist: artist.clone(),
                album: album.clone(),
                number: Some(i as u32 + 1),
                duration: Some(end - start),
                start: Some(*start),
                end: Some(*end),
                ..Default::default()
            }
        })
        .collect();
    (album, tracks)
}

/// a song on YouTube Music that is surely this one: the same artist and title, and the length
/// within 5 seconds (no length known: no match, it can't be sure)
pub fn confident_match(t: &Track) -> Option<String> {
    let want = t.duration?;
    let norm = |s: &str| crate::mb::plain_title(s).to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let (artist, title) = (norm(&t.artist), norm(&t.title));
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    search(&format!("{} {}", t.artist, t.title), Kind::Songs).ok()?.into_iter().find_map(|f| match f {
        Found::Song(s) if norm(&s.title) == title && norm(&s.artist).contains(&artist) && s.duration.is_some_and(|d| (d - want).abs() <= 5.0) => s.yt,
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_in_addresses() {
        assert_eq!(id_in("https://music.youtube.com/watch?v=sWcLccMuCA8&list=x").as_deref(), Some("sWcLccMuCA8"));
        assert_eq!(id_in("https://youtu.be/sWcLccMuCA8").as_deref(), Some("sWcLccMuCA8"));
        assert_eq!(id_in("/home/me/song.flac"), None);
    }
    #[test]
    fn album_videos() {
        let (album, t) = chapters("0S3owK3pN64", "Woob - Woob 1194 (Full Album)", "Richard Holter", &[(0.0, 420.0, "01. Emotion Formula".into()), (420.0, 800.0, "2 - Tsuthoc".into())]);
        assert_eq!(album, "Woob 1194");
        assert_eq!((t[0].artist.as_str(), t[0].title.as_str(), t[1].title.as_str()), ("Woob", "Emotion Formula", "Tsuthoc"));
        assert_eq!((t[1].start, t[1].end, t[1].duration), (Some(420.0), Some(800.0), Some(380.0)));
        assert_ne!(t[0].key(), t[1].key());
        let v: Value = serde_json::from_str(r#"{"a":[{"videoRenderer":{"videoId":"0S3owK3pN64","title":{"runs":[{"text":"Woob - Woob 1194 (Full Album)"}]},"ownerText":{"runs":[{"text":"Richard Holter"}]},"lengthText":{"simpleText":"1:11:51"}}},
            {"videoRenderer":{"videoId":"sWcLccMuCA8","title":{"runs":[{"text":"Xtal"}]},"ownerText":{"runs":[{"text":"Aphex Twin"}]},"lengthText":{"simpleText":"4:54"}}},
            {"lockupViewModel":{"contentType":"LOCKUP_CONTENT_TYPE_PLAYLIST","contentId":"RD0S3owK3pN64","metadata":{"lockupMetadataViewModel":{"title":{"content":"Mix"}}}}},
            {"lockupViewModel":{"contentType":"LOCKUP_CONTENT_TYPE_PLAYLIST","contentId":"PLp5VPWaW11ymJJ2qp6kfpXAhj6eJroIsO","metadata":{"lockupMetadataViewModel":{"title":{"content":"woob - woob 1194"}}}}}]}"#).unwrap();
        let f = parse_youtube(&v);
        assert_eq!(f.len(), 3);
        assert!(matches!(&f[0], Found::List { url, .. } if url == "yt:0S3owK3pN64"));
        assert!(matches!(&f[1], Found::Song(t) if t.duration == Some(294.0)));
    }

    #[test]
    fn lengths() {
        assert_eq!(seconds("4:54"), Some(294.0));
        assert_eq!(seconds("1:02:03"), Some(3723.0));
        assert_eq!(seconds("Aphex Twin"), None);
    }
}

#[cfg(test)]
mod album_of {
    use serde_json::json;

    #[test]
    fn the_songs_own_album_is_read_from_its_byline() {
        let album = |id: &str| json!({"text": "A Night At The Opera", "navigationEndpoint": {"browseEndpoint": {"browseId": id,
            "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ALBUM"}}}}});
        let artist = json!({"text": "Queen", "navigationEndpoint": {"browseEndpoint": {"browseId": "UCabc",
            "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}});
        let v = json!({"contents": [
            {"playlistPanelVideoRenderer": {"videoId": "otherSong01", "longBylineText": {"runs": [artist.clone(), album("MPREb_other")]}}},
            {"playlistPanelVideoRenderer": {"videoId": "BSTsnWoslP4", "longBylineText": {"runs": [artist.clone(), {"text": " • "}, album("MPREb_eEpQf8QskKl"), {"text": "1975"}]}}},
            {"playlistPanelVideoRenderer": {"videoId": "aVideoNoAlb", "longBylineText": {"runs": [artist]}}},
        ]});
        assert_eq!(super::album_in_next(&v, "BSTsnWoslP4").as_deref(), Some("MPREb_eEpQf8QskKl"));
        assert_eq!(super::album_in_next(&v, "aVideoNoAlb"), None);
        assert_eq!(super::album_in_next(&v, "notThere000"), None);
    }
}
