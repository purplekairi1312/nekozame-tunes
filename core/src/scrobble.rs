//! ListenBrainz (optional, with your token from listenbrainz.org/settings): what's playing now,
//! and each song once it has played half its length or four minutes, with its MusicBrainz ids.
//! And Libre.fm (GNU FM's Audioscrobbler 2.0 API: a session from the user's name and password,
//! then the same two things told to it).

use crate::track::Track;
use serde_json::{json, Value};

fn payload(t: &Track) -> Value {
    let mut extra = json!({"media_player": "nekozame-tunes", "submission_client": "nekozame-tunes"});
    if let Some(r) = &t.mb_recording {
        extra["recording_mbid"] = json!(r);
    }
    if let Some(r) = &t.mb_release {
        extra["release_mbid"] = json!(r);
    }
    if let Some(d) = t.duration {
        extra["duration_ms"] = json!((d * 1000.0) as u64);
    }
    if let Some(id) = &t.yt {
        extra["origin_url"] = json!(format!("https://music.youtube.com/watch?v={id}"));
    }
    let mut meta = json!({"artist_name": t.artist, "track_name": t.title, "additional_info": extra});
    if !t.album.is_empty() {
        meta["release_name"] = json!(t.album);
    }
    meta
}

fn submit(token: &str, kind: &str, listen: Value) -> Result<(), String> {
    ureq::post("https://api.listenbrainz.org/1/submit-listens")
        .header("Authorization", &format!("Token {token}"))
        .send_json(json!({"listen_type": kind, "payload": [listen]}))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn playing_now(token: &str, t: &Track) -> Result<(), String> {
    submit(token, "playing_now", json!({"track_metadata": payload(t)}))
}

/// a listen: when it started (unix seconds)
pub fn listened(token: &str, t: &Track, started: u64) -> Result<(), String> {
    submit(token, "single", json!({"listened_at": started, "track_metadata": payload(t)}))
}

/// whether a song has been listened to enough to count: half of it, or four minutes
pub fn counts(played: f64, duration: Option<f64>) -> bool {
    played >= 240.0 || duration.is_some_and(|d| d > 30.0 && played >= d / 2.0)
}

/// whose token this is (ListenBrainz's own check of it)
pub fn lb_user(token: &str) -> Result<String, String> {
    let v: Value = ureq::get("https://api.listenbrainz.org/1/validate-token")
        .header("Authorization", &format!("Token {}", token.trim()))
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    match (v["valid"].as_bool(), v["user_name"].as_str()) {
        (Some(true), Some(name)) => Ok(name.to_string()),
        _ => Err("That token isn't valid".to_string()),
    }
}

pub const LIBRE_FM: &str = "https://libre.fm/2.0/";

fn hex(s: &str) -> String {
    format!("{:x}", md5::compute(s.as_bytes()))
}

pub const LAST_FM: &str = "https://ws.audioscrobbler.com/2.0/";

/// one of these services: its address, and the app's key and secret there (Last.fm gives
/// them to whoever registers an app; GNU FM takes any key and asks for no signature)
#[derive(Clone, Debug, Default)]
pub struct Fm {
    pub base: String,
    pub key: String,
    pub secret: String,
}

impl Fm {
    pub fn libre() -> Fm {
        Fm { base: LIBRE_FM.into(), key: hex("nekozame-tunes"), secret: String::new() }
    }
    pub fn last(key: &str, secret: &str) -> Fm {
        Fm { base: LAST_FM.into(), key: key.trim().into(), secret: secret.trim().into() }
    }
}

/// Last.fm's signature: every parameter but the format, by name, each name and value run
/// together, the secret after them, as an MD5
pub fn signature(form: &[(&str, &str)], secret: &str) -> String {
    let mut sorted: Vec<&(&str, &str)> = form.iter().filter(|(k, _)| *k != "format" && *k != "callback").collect();
    sorted.sort_by_key(|(k, _)| *k);
    let mut all: String = sorted.iter().map(|(k, v)| format!("{k}{v}")).collect();
    all.push_str(secret);
    hex(&all)
}

fn fm(app: &Fm, form: &[(&str, &str)]) -> Result<Value, String> {
    let mut all: Vec<(&str, &str)> = form.to_vec();
    all.push(("api_key", &app.key));
    let sig = signature(&all, &app.secret);
    if !app.secret.is_empty() {
        all.push(("api_sig", &sig));
    }
    all.push(("format", "json"));
    // (an error comes as JSON too, under a 4xx: read all the same)
    let mut r = ureq::post(&app.base).config().http_status_as_error(false).build().send_form(all).map_err(|e| e.to_string())?;
    let v: Value = r.body_mut().read_json().map_err(|e| e.to_string())?;
    match v["message"].as_str().filter(|_| !v["error"].is_null()) {
        Some(m) => Err(m.to_string()),
        None => Ok(v),
    }
}

/// a session there for this user: its key (the password itself isn't kept)
pub fn fm_login(app: &Fm, user: &str, password: &str) -> Result<String, String> {
    let user = user.trim();
    // (Last.fm takes the password itself, signed, over https; GNU FM the old token made of it)
    let v = if app.secret.is_empty() {
        let token = hex(&format!("{}{}", user.to_lowercase(), hex(password)));
        fm(app, &[("method", "auth.getMobileSession"), ("username", user), ("authToken", &token)])?
    } else {
        fm(app, &[("method", "auth.getMobileSession"), ("username", user), ("password", password)])?
    };
    v["session"]["key"].as_str().map(str::to_string).ok_or_else(|| "no session key in the answer".to_string())
}

fn fm_song<'a>(t: &'a Track, more: &mut Vec<(&'a str, String)>) {
    more.push(("artist", t.artist.clone()));
    more.push(("track", t.title.clone()));
    if !t.album.is_empty() {
        more.push(("album", t.album.clone()));
    }
    if let Some(d) = t.duration {
        more.push(("duration", (d as u64).to_string()));
    }
    if let Some(r) = &t.mb_recording {
        more.push(("mbid", r.clone()));
    }
}

pub fn fm_now(app: &Fm, session: &str, t: &Track) -> Result<(), String> {
    let mut f = vec![("method", "track.updateNowPlaying".to_string()), ("sk", session.to_string())];
    fm_song(t, &mut f);
    let f: Vec<(&str, &str)> = f.iter().map(|(k, v)| (*k, v.as_str())).collect();
    fm(app, &f).map(|_| ())
}

pub fn fm_scrobble(app: &Fm, session: &str, t: &Track, started: u64) -> Result<(), String> {
    let mut f = vec![("method", "track.scrobble".to_string()), ("sk", session.to_string()), ("timestamp", started.to_string())];
    fm_song(t, &mut f);
    let f: Vec<(&str, &str)> = f.iter().map(|(k, v)| (*k, v.as_str())).collect();
    fm(app, &f).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_as_last_fm_says() {
        // its own documentation's way: the names in order, each with its value, then the secret
        let sig = signature(&[("method", "auth.getSession"), ("api_key", "xxxxxxxx"), ("token", "yyyyyy"), ("format", "json")], "ilovecher");
        assert_eq!(sig, format!("{:x}", md5::compute("api_keyxxxxxxxxmethodauth.getSessiontokenyyyyyyilovecher")));
    }
}

/// a user's most played artists on Last.fm or Libre.fm, the last year (asked unsigned: it's public)
pub fn fm_top_artists(app: &Fm, user: &str, how_many: usize) -> Result<Vec<(String, Option<String>)>, String> {
    let n = how_many.to_string();
    let v: Value = ureq::get(&app.base)
        .query("method", "user.gettopartists")
        .query("user", user)
        .query("period", "12month")
        .query("limit", &n)
        .query("api_key", &app.key)
        .query("format", "json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    let a = &v["topartists"]["artist"];
    // (one artist alone comes as an object, not a list)
    let list: Vec<&Value> = match a {
        Value::Array(x) => x.iter().collect(),
        Value::Object(_) => vec![a],
        _ => Vec::new(),
    };
    Ok(list.into_iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["mbid"].as_str().filter(|m| !m.is_empty()).map(str::to_string)))).collect())
}
