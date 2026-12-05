//! Podcasts: found by name (Apple's podcast search: no key, but Apple's) or added by their
//! feed's address; subscriptions kept in the data folder; episodes read from the feed (RSS).

use crate::search::Found;
use crate::source::{enc, get_json, get_text, Source};
use crate::store;
use crate::track::{web_url, Track};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Show {
    pub title: String,
    pub by: String,
    pub feed: String,
}

fn subs_file() -> std::path::PathBuf {
    store::data_dir().join("podcasts.json")
}
/// each podcast's cover (its address), by its feed: from the search that found it, or its feed
fn art_file() -> std::path::PathBuf {
    store::state_dir().join("podcast-art.json")
}

pub fn art(feed: &str) -> Option<String> {
    let all: std::collections::HashMap<String, String> = store::load(&art_file());
    all.get(feed).cloned()
}

fn remember_art(found: &[(String, String)]) {
    if found.is_empty() {
        return;
    }
    let mut all: std::collections::HashMap<String, String> = store::load(&art_file());
    let mut changed = false;
    for (feed, url) in found {
        if all.get(feed) != Some(url) {
            all.insert(feed.clone(), url.clone());
            changed = true;
        }
    }
    if changed {
        store::save(&art_file(), &all);
    }
}

pub fn subscriptions() -> Vec<Show> {
    store::load(&subs_file())
}
pub fn subscribe(s: &Show) {
    let mut all = subscriptions();
    if !all.iter().any(|x| x.feed == s.feed) {
        all.push(s.clone());
        store::save(&subs_file(), &all);
    }
}
pub fn unsubscribe(feed: &str) {
    let mut all = subscriptions();
    all.retain(|x| x.feed != feed);
    store::save(&subs_file(), &all);
}

/// a subscription moved one place up (or down) in your list
pub fn move_subscription(feed: &str, up: bool) {
    let mut all = subscriptions();
    let Some(i) = all.iter().position(|x| x.feed == feed) else { return };
    let j = if up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < all.len()) };
    if let Some(j) = j {
        all.swap(i, j);
        store::save(&subs_file(), &all);
    }
}

fn hidden_file() -> std::path::PathBuf {
    store::state_dir().join("podcasts-hidden.json")
}

/// the shows you hid from the ones shown to start with
pub fn hidden() -> Vec<String> {
    store::load(&hidden_file())
}

pub fn hide(feed: &str) {
    let mut all = hidden();
    if !all.iter().any(|f| f == feed) {
        all.push(feed.to_string());
        store::save(&hidden_file(), &all);
    }
}

pub fn find(q: &str) -> Result<Vec<Show>, String> {
    shows_in(&get_json(&format!("https://itunes.apple.com/search?media=podcast&limit=30&term={}", enc(q)))?)
}

/// the music podcasts shown when you follow none: picked by hand (about music itself: its
/// history, songwriting, albums, genres), not a chart, so nothing gets in by being popular
/// (charts change daily and carry talk shows of any kind). Apple's numbers, in this order
const STARTERS: [u64; 19] = [
    788236947,  // Song Exploder
    1437402802, // A History of Rock Music in 500 Songs
    934552872,  // Switched on Pop
    94793843,   // Sound Opinions
    120315823,  // Popcast (The New York Times)
    1880097970, // All Songs Considered (NPR)
    1311004083, // Broken Record
    1143845868, // Dissect
    1443417194, // Strong Songs
    1635211340, // 60 Songs That Explain the '90s
    1671021737, // Bandsplain
    1215386938, // Sticky Notes: The Classical Music Podcast
    1342674932, // You'll Hear It (jazz)
    1304192102, // Cocaine & Rhinestones: The History of Country Music
    1485250501, // The Questlove Show
    479679002,  // Sodajerker On Songwriting
    121393815,  // In Our Headphones (KEXP)
    1481398762, // Dolly Parton's America
    1855128495, // Rolling Stone Music Now
];

/// the hand-picked music podcasts, to start from when you follow none
pub fn starters() -> Result<Vec<Show>, String> {
    let ids: Vec<String> = STARTERS.iter().map(|i| i.to_string()).collect();
    // (looked up by their numbers for today's feed addresses, kept in this order)
    let found = get_json(&format!("https://itunes.apple.com/lookup?entity=podcast&id={}", ids.join(",")))?;
    let by_id = |id: &str| found["results"].as_array().into_iter().flatten().find(|r| r["collectionId"].as_u64().map(|n| n.to_string()).as_deref() == Some(id)).cloned();
    let ordered: Vec<serde_json::Value> = ids.iter().filter_map(|i| by_id(i)).collect();
    let gone = hidden();
    Ok(shows_in(&serde_json::json!({"results": ordered}))?.into_iter().filter(|s| !gone.contains(&s.feed)).collect())
}

fn shows_in(v: &serde_json::Value) -> Result<Vec<Show>, String> {
    let arts: Vec<(String, String)> = v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r["feedUrl"].as_str()?.to_string(), r["artworkUrl600"].as_str().or(r["artworkUrl100"].as_str())?.to_string())))
        .collect();
    remember_art(&arts);
    Ok(v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(Show {
                title: r["collectionName"].as_str()?.to_string(),
                by: r["artistName"].as_str().unwrap_or("").to_string(),
                feed: r["feedUrl"].as_str().filter(|u| web_url(u))?.to_string(),
            })
        })
        .collect())
}

/// "1:02:03", "3723" or "62:03" as seconds
fn duration(s: &str) -> Option<f64> {
    s.split(':').try_fold(0.0, |acc, p| p.trim().parse::<f64>().ok().map(|n| acc * 60.0 + n))
}

/// a feed's title and its episodes, newest first (as feeds list them)
pub fn episodes(xml: &str) -> Result<(String, Vec<Track>), String> {
    episodes_and_image(xml).map(|(s, e, _)| (s, e))
}

/// the same, and the show's own picture (<itunes:image href> or <image><url>)
fn episodes_and_image(xml: &str) -> Result<(String, Vec<Track>, Option<String>), String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| crate::tr!("that feed isn't readable: {e}", e = e))?;
    let channel = doc.descendants().find(|n| n.has_tag_name("channel")).ok_or(crate::tr!("that isn't a podcast feed"))?;
    let child_text = |n: roxmltree::Node, name: &str| n.children().find(|c| c.tag_name().name() == name).and_then(|c| c.text()).map(|t| t.trim().to_string());
    let show = child_text(channel, "title").unwrap_or_default();
    let author = child_text(channel, "author").unwrap_or_default();
    let image = channel.children().find(|c| c.tag_name().name() == "image").and_then(|i| i.attribute("href").map(str::to_string).or_else(|| child_text(i, "url")));
    let eps = channel
        .children()
        .filter(|c| c.has_tag_name("item"))
        .filter_map(|item| {
            let url = item.children().find(|c| c.has_tag_name("enclosure"))?.attribute("url").filter(|u| web_url(u))?.to_string();
            let date = child_text(item, "pubDate").unwrap_or_default();
            Some(Track {
                title: child_text(item, "title").unwrap_or_default(),
                artist: if author.is_empty() { show.clone() } else { author.clone() },
                album: show.clone(),
                // "Tue, 05 Mar 2024 ...": the date part
                year: Some(date.split(' ').skip(1).take(3).collect::<Vec<_>>().join(" ")).filter(|d| !d.is_empty()),
                duration: child_text(item, "duration").and_then(|d| duration(&d)),
                url: Some(url),
                kind: Some("podcast".into()),
                art: item.children().find(|c| c.tag_name().name() == "image").and_then(|i| i.attribute("href")).map(str::to_string).or(image.clone()),
                ..Default::default()
            })
        })
        .collect();
    Ok((show, eps, image))
}

pub struct Podcasts;

impl Source for Podcasts {
    fn id(&self) -> &'static str {
        "podcast"
    }
    fn label(&self) -> String {
        crate::tr!("Podcasts").into()
    }
    /// nothing asked: your subscriptions (or, with none, hand-picked music podcasts); an address: that feed; else Apple's podcast search
    fn search(&self, q: &str) -> Result<Vec<Found>, String> {
        let q = q.trim();
        let shows = if q.is_empty() {
            // (none followed yet: hand-picked music podcasts, as examples)
            let yours = subscriptions();
            if yours.is_empty() { starters().unwrap_or_default() } else { yours }
        } else if web_url(q) {
            vec![Show { title: q.to_string(), by: String::new(), feed: q.to_string() }]
        } else {
            find(q)?
        };
        Ok(shows.into_iter().map(|s| Found::List { title: s.title, by: s.by, url: format!("podcast:{}", s.feed) }).collect())
    }
    fn open(&self, list: &str) -> Result<(String, Vec<Track>), String> {
        let feed = list.strip_prefix("podcast:").filter(|u| web_url(u)).ok_or("not a podcast's feed")?;
        let (show, eps, image) = episodes_and_image(&get_text(feed)?)?;
        if let Some(i) = image.filter(|i| web_url(i)) {
            remember_art(&[(feed.to_string(), i)]);
        }
        Ok((show, eps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feed() {
        let xml = r#"<?xml version="1.0"?><rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>Song Exploder</title><itunes:author>Hrishikesh Hirway</itunes:author>
            <item><title>Björk - Hidden Place</title><pubDate>Tue, 05 Mar 2024 08:00:00 -0000</pubDate><itunes:duration>1:02:03</itunes:duration><enclosure url="https://example.org/a.mp3" type="audio/mpeg"/></item>
            <item><title>no audio</title></item></channel></rss>"#;
        let (show, eps) = episodes(xml).unwrap();
        assert_eq!(show, "Song Exploder");
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].duration, Some(3723.0));
        assert_eq!(eps[0].artist, "Hrishikesh Hirway");
        assert_eq!(eps[0].year.as_deref(), Some("05 Mar 2024"));
    }
}
