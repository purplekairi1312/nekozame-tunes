//! An artist's page: who they are from MusicBrainz, their albums, and a few lines about them
//! from Wikipedia (found through Wikidata, MusicBrainz's link), in your language when
//! Wikipedia has them in it, else in English.

use crate::mb::{enc, get, quote};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
    /// "Group · GB · 1985–"
    pub about: String,
    pub albums: Vec<(String, String, String)>,
    /// singles and EPs: (year, title, release group id), as the albums
    #[serde(default)]
    pub singles: Vec<(String, String, String)>,
    pub wiki: String,
    pub wiki_url: String,
}

/// the artist's MusicBrainz id: given, or the best match for the name
pub fn find(name: &str) -> Result<Option<String>, String> {
    let v = get(&format!("https://musicbrainz.org/ws/2/artist?fmt=json&limit=3&query={}", enc(&format!("artist:{}", quote(name)))))?;
    Ok(v["artists"].as_array().and_then(|a| a.iter().find(|x| x["score"].as_u64().unwrap_or(0) >= 90)).and_then(|x| x["id"].as_str()).map(str::to_string))
}

/// lang: "fr", "de", "en"... (from the system's language)
pub fn fetch(id: &str, lang: &str) -> Result<Artist, String> {
    if !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err(crate::tr!("not a MusicBrainz id").into());
    }
    let v = get(&format!("https://musicbrainz.org/ws/2/artist/{id}?fmt=json&inc=url-rels"))?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let life = match (v["life-span"]["begin"].as_str(), v["life-span"]["end"].as_str()) {
        (Some(b), Some(e)) => format!("{}–{}", &b[..b.len().min(4)], &e[..e.len().min(4)]),
        (Some(b), None) => format!("{}–", &b[..b.len().min(4)]),
        _ => String::new(),
    };
    let area = v["area"]["name"].as_str().unwrap_or("").to_string();
    let about = [s("type"), area, life, s("disambiguation")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let wikidata = v["relations"].as_array().into_iter().flatten()
        .find(|r| r["type"].as_str() == Some("wikidata"))
        .and_then(|r| r["url"]["resource"].as_str())
        .and_then(|u| u.rsplit('/').next())
        .map(str::to_string);
    // the albums, singles and EPs in one question; compilations, live records and the like
    // left out
    let rg = get(&format!("https://musicbrainz.org/ws/2/release-group?fmt=json&limit=100&artist={id}&type=album%7Csingle%7Cep"))?;
    let mut albums: Vec<(String, String, String)> = Vec::new();
    let mut singles: Vec<(String, String, String)> = Vec::new();
    for g in rg["release-groups"].as_array().into_iter().flatten().filter(|g| g["secondary-types"].as_array().is_none_or(|t| t.is_empty())) {
        let item = (g["first-release-date"].as_str().unwrap_or("").to_string(), g["title"].as_str().unwrap_or("").to_string(), g["id"].as_str().unwrap_or("").to_string());
        if g["primary-type"].as_str() == Some("Album") {
            albums.push(item);
        } else {
            singles.push(item);
        }
    }
    // in the order they came out (by the whole date), then shown by year
    albums.sort();
    singles.sort();
    for a in albums.iter_mut().chain(singles.iter_mut()) {
        a.0.truncate(4);
    }
    let (wiki, wiki_url) = wikidata.map(|q| wikipedia(&q, lang)).unwrap_or_default();
    Ok(Artist { id: id.to_string(), name: s("name"), about, albums, singles, wiki, wiki_url })
}

/// Wikidata's item → its Wikipedia page in LANG (else English) → the page's first paragraph
fn wikipedia(q: &str, lang: &str) -> (String, String) {
    if !q.starts_with('Q') || !q[1..].bytes().all(|b| b.is_ascii_digit()) {
        return Default::default();
    }
    let agent = "nekozame-tunes/1.0 (https://github.com/purplekairi1312/nekozame-tunes)";
    let json = |url: &str| -> Option<Value> { ureq::get(url).header("User-Agent", agent).call().ok()?.body_mut().read_json().ok() };
    let Some(v) = json(&format!("https://www.wikidata.org/wiki/Special:EntityData/{q}.json")) else { return Default::default() };
    let links = &v["entities"][q]["sitelinks"];
    for l in [lang, "en"] {
        if let Some(title) = links[format!("{l}wiki")]["title"].as_str()
            && let Some(page) = json(&format!("https://{l}.wikipedia.org/api/rest_v1/page/summary/{}", enc(&title.replace(' ', "_"))))
        {
            let text = page["extract"].as_str().unwrap_or("").to_string();
            let url = page["content_urls"]["desktop"]["page"].as_str().unwrap_or("").to_string();
            if !text.is_empty() {
                return (text, url);
            }
        }
    }
    Default::default()
}
