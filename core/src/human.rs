//! An attempt to show less mass-made AI "music", and no more than an attempt: nothing here can
//! tell whether a song was generated. It gathers what can be looked up about an artist, and the
//! listener decides in Settings which of it counts:
//!
//! - signs of a person: the artist is on MusicBrainz; has pages of their own there (a site,
//!   Bandcamp, Discogs, Wikipedia or Wikidata, concerts on Songkick or setlist.fm); released
//!   something before 2023 (before the generators that make whole songs were around)
//! - signs of a catalogue made in bulk: more releases in a year than a person makes, with
//!   nothing before 2023; MusicBrainz's users' tags that say AI outright, with votes standing
//!   (the only sign that catches the AI acts everyone knows of)
//!
//! And one thing said outright: YouTube's own "Made with AI" label on a video (its uploader
//! declared it: "Sounds or visuals were altered or fully generated"). It's about that one
//! song, it also covers a real song with generated pictures, and not every uploader declares.
//!
//! An artist with no sign either way is left alone unless the listener asks for the stricter
//! rule. The release dates are Deezer's (its open API, by the artist's name: no account).

use crate::store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// what was found about an artist
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Signs {
    pub on_musicbrainz: bool,
    /// a site, Bandcamp, Discogs, Wikipedia, Wikidata or concert pages linked on MusicBrainz
    pub pages: bool,
    /// MusicBrainz's users tagged it "ai-generated" (or the like)
    pub tagged_ai: bool,
    /// the year of the first release known (0: none known)
    pub first_year: u16,
    /// the most releases (albums, singles, EPs) dated within one year
    pub most_in_a_year: u32,
    /// when it was looked up (unix seconds)
    #[serde(default)]
    pub at: u64,
}

/// what the listener set
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// counts against a song: YouTube's "Made with AI" label on it
    pub by_youtube: bool,
    /// 0 nothing, 1 lower in searches, 2 hide
    pub action: u8,
    /// counts against: more than `mass` releases in a year with nothing before 2023
    pub by_mass: bool,
    pub mass: u32,
    /// counts against: MusicBrainz's "ai-generated" tag
    pub by_tag: bool,
    /// counts against: no sign of a person at all (the strict rule)
    pub by_nothing: bool,
    /// count as a person: on MusicBrainz; pages of their own; music before 2023
    pub trust_musicbrainz: bool,
    pub trust_pages: bool,
    pub trust_before: bool,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules { by_youtube: true, action: 1, by_mass: true, mass: 24, by_tag: true, by_nothing: false, trust_musicbrainz: true, trust_pages: true, trust_before: true }
    }
}

/// whether the rules put this artist down, and in a few words why
pub fn against(s: &Signs, r: &Rules) -> Option<&'static str> {
    if r.action == 0 {
        return None;
    }
    if r.by_tag && s.tagged_ai {
        return Some("tagged AI-generated on MusicBrainz");
    }
    let person = (r.trust_musicbrainz && s.on_musicbrainz) || (r.trust_pages && s.pages) || (r.trust_before && s.first_year > 0 && s.first_year < 2023);
    if person {
        return None;
    }
    if r.by_mass && s.most_in_a_year > r.mass && s.first_year >= 2023 {
        return Some("a great many releases in a year, none before 2023");
    }
    if r.by_nothing {
        return Some("no sign of a person found");
    }
    None
}

/// whether YouTube shows its "Made with AI" label on this video (asked in English, so the
/// label's words are the ones looked for; kept: a labelled one for good, the rest a month)
pub fn youtube_says_ai(id: &str) -> Option<bool> {
    if !crate::track::valid_id(id) {
        return None;
    }
    let path = store::state_dir().join("youtube-ai.json");
    let kept: HashMap<String, (bool, u64)> = store::load(&path);
    if let Some((yes, at)) = kept.get(id)
        && (*yes || now().saturating_sub(*at) < 30 * 86400)
    {
        return Some(*yes);
    }
    let body = serde_json::json!({"context": {"client": {"clientName": "WEB", "clientVersion": "2.20241106.01.00", "hl": "en"}}, "videoId": id});
    let v: Value = ureq::post("https://www.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Origin", "https://www.youtube.com")
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
        .send_json(&body)
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    let yes = says_ai(&v);
    let mut kept: HashMap<String, (bool, u64)> = store::load(&path);
    kept.insert(id.to_string(), (yes, now()));
    store::save(&path, &kept);
    Some(yes)
}

/// the "How this was made" part of a video's page says "Made with AI" (and not only that
/// its other languages were dubbed by a machine, which the same part says too)
pub fn says_ai(next: &Value) -> bool {
    let mut made = Vec::new();
    crate::search::find_key(next, "howThisWasMadeSectionViewModel", &mut made);
    made.iter().any(|m| m["bodyHeader"]["content"].as_str() == Some("Made with AI") || m["bodyText"]["content"].as_str().is_some_and(|t| t.contains("altered or fully generated")))
}

/// MusicBrainz's users say it's AI: one of the tags that say so outright with a vote still
/// standing, and two votes at least over all the AI tags together (a tag voted back down to
/// nothing, as on a real band someone tagged by mistake, doesn't count)
pub fn tagged_ai<'a>(tags: impl Iterator<Item = (&'a str, i64)>) -> bool {
    let (mut said, mut votes) = (false, 0);
    for (name, count) in tags {
        let outright = matches!(name, "ai-generated" | "ai generated" | "ai slop" | "generative ai" | "ai music" | "ai-generated music");
        if (outright || name == "ai") && count > 0 {
            votes += count;
            said |= outright;
        }
    }
    said && votes >= 2
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// the first year and the busiest year among these release dates ("2024-03-01")
pub fn years(dates: &[String]) -> (u16, u32) {
    let mut days: Vec<i64> = Vec::new();
    let mut first = 0u16;
    for d in dates {
        let mut p = d.split('-').filter_map(|x| x.parse::<i64>().ok());
        let (Some(y), m, day) = (p.next(), p.next().unwrap_or(1), p.next().unwrap_or(1)) else { continue };
        if !(1900..=2100).contains(&y) {
            continue;
        }
        if first == 0 || (y as u16) < first {
            first = y as u16;
        }
        days.push(y * 365 + m * 30 + day);
    }
    days.sort_unstable();
    // the most within any 365 days
    let (mut most, mut from) = (0u32, 0usize);
    for to in 0..days.len() {
        while days[to] - days[from] > 365 {
            from += 1;
        }
        most = most.max((to - from + 1) as u32);
    }
    (first, most)
}

/// which of MusicBrainz's link kinds and addresses are a page of the artist's own
pub fn is_own_page(kind: &str, url: &str) -> bool {
    matches!(kind, "official homepage" | "bandcamp" | "discogs" | "wikidata" | "wikipedia" | "songkick" | "setlistfm" | "bandsintown")
        || ["bandcamp.com", "discogs.com", "wikipedia.org", "wikidata.org", "songkick.com", "setlist.fm"].iter().any(|h| url.contains(h))
}

fn deezer(name: &str) -> Option<(u16, u32)> {
    let key = plain(name);
    let q: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let v: Value = ureq::get(&format!("https://api.deezer.com/search/artist?q={q}&limit=5")).call().ok()?.body_mut().read_json().ok()?;
    // (the one named exactly so: another artist's catalogue says nothing of this one)
    let id = v["data"].as_array()?.iter().find(|a| plain(a["name"].as_str().unwrap_or("")) == key)?["id"].as_u64()?;
    let v: Value = ureq::get(&format!("https://api.deezer.com/artist/{id}/albums?limit=200")).call().ok()?.body_mut().read_json().ok()?;
    let dates: Vec<String> = v["data"].as_array()?.iter().filter_map(|a| a["release_date"].as_str().map(str::to_string)).collect();
    Some(years(&dates))
}

/// what can be found about this artist: kept two weeks (a person found stays found)
pub fn signs(name: &str) -> Option<Signs> {
    let key = plain(name);
    if key.is_empty() {
        return None;
    }
    // (-2: the first ones kept took any AI tag, voted down or not)
    let path = store::state_dir().join("artist-signs-2.json");
    let kept: HashMap<String, Signs> = store::load(&path);
    if let Some(s) = kept.get(&key)
        && (now().saturating_sub(s.at) < 14 * 86400 || (s.on_musicbrainz && s.pages))
    {
        return Some(s.clone());
    }
    let mut s = Signs { at: now(), ..Default::default() };
    let query: String = format!("artist:\"{}\"", name.replace(['"', '\\'], " ")).bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let v = crate::mb::get(&format!("https://musicbrainz.org/ws/2/artist?query={query}&limit=5&fmt=json")).ok()?;
    let found = v["artists"].as_array().and_then(|a| {
        a.iter().find(|x| {
            x["score"].as_u64().unwrap_or(0) >= 85
                && (plain(x["name"].as_str().unwrap_or("")) == key || x["aliases"].as_array().is_some_and(|al| al.iter().any(|y| plain(y["name"].as_str().unwrap_or("")) == key)))
        })
    });
    if let Some(a) = found {
        s.on_musicbrainz = true;
        s.tagged_ai = a["tags"].as_array().is_some_and(|t| tagged_ai(t.iter().map(|x| (x["name"].as_str().unwrap_or(""), x["count"].as_i64().unwrap_or(0)))));
    }
    if let Some((first, most)) = deezer(name) {
        s.first_year = first;
        s.most_in_a_year = most;
    }
    // its pages: asked only where they could change anything (MusicBrainz answers one
    // question a second), that is for an artist that looks made in bulk or is tagged
    if let Some(id) = found.and_then(|a| a["id"].as_str()).filter(|_| s.tagged_ai || (s.first_year >= 2023 && s.most_in_a_year > 6)) {
        if let Ok(v) = crate::mb::get(&format!("https://musicbrainz.org/ws/2/artist/{id}?inc=url-rels&fmt=json")) {
            s.pages = v["relations"].as_array().is_some_and(|r| r.iter().any(|x| is_own_page(x["type"].as_str().unwrap_or(""), x["url"]["resource"].as_str().unwrap_or(""))));
        }
    }
    let mut kept: HashMap<String, Signs> = store::load(&path);
    kept.insert(key, s.clone());
    store::save(&path, &kept);
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn years_counted() {
        let d: Vec<String> = ["2024-01-05", "2024-02-01", "2024-11-30", "2025-03-01", "1999-06-01", "bad"].iter().map(|s| s.to_string()).collect();
        let (first, most) = years(&d);
        assert_eq!(first, 1999);
        assert_eq!(most, 3);
        assert_eq!(years(&[]), (0, 0));
    }

    #[test]
    fn the_rules() {
        let r = Rules::default();
        // nothing known: left alone, unless the strict rule is on
        let nothing = Signs::default();
        assert_eq!(against(&nothing, &r), None);
        assert!(against(&nothing, &Rules { by_nothing: true, ..r.clone() }).is_some());
        // a new artist with a few releases: left alone
        let new = Signs { first_year: 2024, most_in_a_year: 5, ..Default::default() };
        assert_eq!(against(&new, &r), None);
        // made in bulk, nothing before 2023: put down
        let bulk = Signs { first_year: 2024, most_in_a_year: 80, ..Default::default() };
        assert!(against(&bulk, &r).is_some());
        // the same output from someone on MusicBrainz, or with music before 2023: a person
        assert_eq!(against(&Signs { on_musicbrainz: true, ..bulk.clone() }, &r), None);
        assert_eq!(against(&Signs { first_year: 2015, ..bulk.clone() }, &r), None);
        // the tag counts (it wins over being on MusicBrainz), unless switched off
        let tagged = Signs { on_musicbrainz: true, tagged_ai: true, ..Default::default() };
        assert!(against(&tagged, &r).is_some());
        assert_eq!(against(&tagged, &Rules { by_tag: false, ..r.clone() }), None);
        // the tags as MusicBrainz has them on three artists (their votes): two AI acts, and a
        // real team whose tag was voted back to nothing
        assert!(tagged_ai([("ai", 7), ("ai generated", 5), ("ai slop", 2), ("ai-generated", 1)].into_iter()));
        assert!(tagged_ai([("country", 3), ("ai", 4), ("ai-generated", 1)].into_iter()));
        assert!(!tagged_ai([("ai-generated", 0), ("soundtrack", 6)].into_iter()));
        assert!(!tagged_ai([("ai", 9)].into_iter()));
        // switched off: nothing is
        assert_eq!(against(&bulk, &Rules { action: 0, ..r }), None);
        // YouTube's label, as its page gives it; a machine's dubbing isn't it
        let ai = serde_json::json!({"x": [{"howThisWasMadeSectionViewModel": {"bodyHeader": {"content": "Made with AI"}, "bodyText": {"content": "Sounds or visuals were altered or fully generated. Learn more"}}}]});
        let dubbed = serde_json::json!({"x": [{"howThisWasMadeSectionViewModel": {"bodyHeader": {"content": "Auto-dubbed"}, "bodyText": {"content": "Audio tracks for some languages were automatically generated. Learn more"}}}]});
        assert!(says_ai(&ai));
        assert!(!says_ai(&dubbed));
        assert!(!says_ai(&serde_json::json!({})));
        assert!(is_own_page("bandcamp", ""));
        assert!(is_own_page("free streaming", "https://someone.bandcamp.com/"));
        assert!(!is_own_page("free streaming", "https://open.spotify.com/artist/x"));
    }
}
