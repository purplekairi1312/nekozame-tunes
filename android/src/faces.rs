//! Artists with their pictures, for "What do you like?": YouTube Music's own artist search
//! (fast, and it has pictures; MusicBrainz has none), its artists' related ones when
//! ListenBrainz knows nothing like them, and the artists to start with when nothing's been
//! played yet: a plain list of very well known names, a few more for Spanish and Catalan.

use nekozame_tunes_core::search::find_key;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct Face {
    pub name: String,
    /// YouTube Music's id for the artist (UC...)
    pub id: String,
    pub picture: Option<String>,
}

/// to start with, before anything's been played (edit freely: any names YouTube Music knows)
const EVERYONE: &[&str] = &[
    "Taylor Swift", "The Beatles", "Beyoncé", "Bad Bunny", "Daft Punk", "Billie Eilish", "Bob Marley", "Nirvana", "Kendrick Lamar", "ABBA",
    "Radiohead", "Miles Davis", "Adele", "Metallica", "BTS", "Frank Ocean", "Fleetwood Mac", "Aphex Twin", "Shakira", "Dua Lipa",
];
const SPANISH: &[&str] = &["Rosalía", "Mecano", "Estopa", "C. Tangana", "Héroes del Silencio", "Vetusta Morla", "Camarón de la Isla", "Karol G", "Bad Gyal", "Amaral"];
const CATALAN: &[&str] = &["Manel", "Txarango", "Oques Grasses", "Antònia Font", "Lluís Llach", "Els Catarres", "Sopa de Cabra", "Rosalía", "Estopa", "Bad Gyal"];

/// the names to start with, for the app's language
pub fn starters() -> Vec<&'static str> {
    let local: &[&str] = match crate::i18n::code() {
        "es" => SPANISH,
        "ca" => CATALAN,
        _ => &[],
    };
    let mut out: Vec<&str> = Vec::new();
    // the language's own and everyone's, taken in turn
    for k in 0..EVERYONE.len().max(local.len()) {
        for n in [local.get(k), EVERYONE.get(k)].into_iter().flatten() {
            if !out.contains(n) {
                out.push(n);
            }
        }
    }
    out.truncate(24);
    out
}

fn runs(v: &Value) -> String {
    v["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect::<String>()).unwrap_or_default()
}

/// a picture a size for a round face (YouTube's addresses carry their size: "=w60-h60...")
fn bigger(url: &str) -> String {
    match url.find("=w") {
        Some(i) => format!("{}=w240-h240-p-l90-rj", &url[..i]),
        None => url.to_string(),
    }
}

fn ask(path: &str, body: Value) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(10))).build().into();
    agent
        .post(&format!("https://music.youtube.com/youtubei/v1/{path}?prettyPrint=false"))
        .header("Origin", "https://music.youtube.com")
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
        .send_json(&body)
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())
}

fn context() -> Value {
    json!({"client": {"clientName": "WEB_REMIX", "clientVersion": "1.20241106.01.00", "hl": crate::i18n::code()}})
}

/// artists by that name on YouTube Music, with their pictures
pub fn search(query: &str, how_many: usize) -> Vec<Face> {
    let Ok(v) = ask("search", json!({"context": context(), "query": query, "params": "EgWKAQIgAWoKEAkQAxAEEAkQBQ%3D%3D"})) else { return Vec::new() };
    let mut items = Vec::new();
    find_key(&v, "musicResponsiveListItemRenderer", &mut items);
    items
        .iter()
        .filter_map(|it| {
            let id = it["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().filter(|i| i.starts_with("UC"))?.to_string();
            let name = runs(&it["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
            let picture = it["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(bigger);
            (!name.is_empty()).then_some(Face { name, id, picture })
        })
        .take(how_many)
        .collect()
}

/// the one artist by that name (YouTube Music's best match)
pub fn one(name: &str) -> Option<Face> {
    search(name, 3).into_iter().find(|f| f.name.eq_ignore_ascii_case(name)).or_else(|| search(name, 1).into_iter().next())
}

/// these names' faces, looked up side by side, in the same order
pub fn many(names: &[String]) -> Vec<Face> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = names.iter().map(|n| s.spawn(move || one(n))).collect();
        jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
    })
}

/// the artists YouTube Music shows on an artist's page as related ("fans might also like")
pub fn related(id: &str, how_many: usize) -> Vec<Face> {
    let Ok(v) = ask("browse", json!({"context": context(), "browseId": id})) else { return Vec::new() };
    let mut shelves = Vec::new();
    find_key(&v, "musicCarouselShelfRenderer", &mut shelves);
    for s in shelves {
        let Some(items) = s["contents"].as_array() else { continue };
        let faces: Vec<Face> = items
            .iter()
            .filter_map(|x| {
                let it = x.get("musicTwoRowItemRenderer")?;
                let id = it["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().filter(|i| i.starts_with("UC"))?.to_string();
                let picture = it["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(bigger);
                Some(Face { name: runs(&it["title"]), id, picture })
            })
            .collect();
        // the shelf made only of artists
        if !faces.is_empty() && faces.len() == items.len() {
            return faces.into_iter().take(how_many).collect();
        }
    }
    Vec::new()
}
