//! Covers (the Cover Art Archive's through MusicBrainz, else YouTube's picture) and the music
//! on the phone itself.

use nekozame_tunes_core::track::Track;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::path::Path;

/// YouTube's pictures come small; its server makes any size asked for
fn bigger(url: &str) -> String {
    if url.contains("googleusercontent.com")
        && let Some(i) = url.rfind("=w")
    {
        return format!("{}=w544-h544-l90-rj", &url[..i]);
    }
    // (Bandcamp's: 700 pixels across is plenty for the player, and far quicker than 1200)
    if url.contains("bcbits.com/img/") {
        return url.replace("_10.jpg", "_16.jpg");
    }
    url.replace("/front-250", "/front-500")
}

/// a picture as big as its site has it, for looking at on the whole screen (YouTube's asked
/// for 1200 pixels, Bandcamp's 1200, the Cover Art Archive's 1200 version)
fn biggest(url: &str) -> String {
    if url.contains("googleusercontent.com")
        && let Some(i) = url.rfind("=w")
    {
        return format!("{}=w1200-h1200-l90-rj", &url[..i]);
    }
    if url.contains("bcbits.com/img/") {
        return url.replace("_16.jpg", "_10.jpg").replace("_9.jpg", "_10.jpg");
    }
    if url.contains("i.ytimg.com/vi/") {
        return url.replace("/mqdefault.jpg", "/maxresdefault.jpg").replace("/hqdefault.jpg", "/maxresdefault.jpg");
    }
    url.replace("/front-250", "/front-1200").replace("/front-500", "/front-1200")
}

/// a picture at full size, or (when that size isn't there) as the address has it
pub fn full(url: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let get = |u: &str| -> Option<image::RgbaImage> {
        let mut r = ureq::get(u).header("User-Agent", "nekozame-tunes/1.0").call().ok()?;
        let bytes = r.body_mut().with_config().limit(16 << 20).read_to_vec().ok()?;
        Some(image::load_from_memory(&bytes).ok()?.into_rgba8())
    };
    let big = biggest(url);
    let img = get(&big).or_else(|| (big != url).then(|| get(url)).flatten())?;
    // (no bigger than a screen needs: 2000 pixels across)
    let img = if img.width() > 2000 { image::imageops::resize(&img, 2000, 2000 * img.height() / img.width(), image::imageops::FilterType::Triangle) } else { img };
    Some(SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

pub type Rgb = (u8, u8, u8);

/// a cover: its pixels, its bytes as they came (for the lock screen), the accents it gives,
/// and where it's from (the photo's credit, the magazine's way)
pub struct Cover {
    pub pixels: SharedPixelBuffer<Rgba8Pixel>,
    pub bytes: Vec<u8>,
    pub accents: [Rgb; 4],
    pub credit: &'static str,
}

/// whose picture it is, by its address
fn credit(url: &str) -> &'static str {
    let host = url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("");
    match host {
        h if h.contains("coverartarchive") || h.contains("archive.org") => "Cover Art Archive",
        h if h.contains("ytimg") || h.contains("googleusercontent") => "YouTube",
        h if h.contains("bcbits") => "Bandcamp",
        h if h.contains("somafm") => "SomaFM",
        h if h.contains("kexp") => "KEXP",
        h if h.contains("sndcdn") => "SoundCloud",
        _ => "",
    }
}

pub fn fetch(url: &str) -> Option<Cover> {
    let mut r = ureq::get(&bigger(url)).header("User-Agent", "nekozame-tunes/1.0").call().ok()?;
    let bytes = r.body_mut().with_config().limit(10 << 20).read_to_vec().ok()?;
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height());
    let small = image::imageops::resize(&img, 40, 40, image::imageops::FilterType::Triangle);
    Some(Cover { pixels, bytes, accents: accents(&small), credit: credit(url) })
}

pub fn hsl(c: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h * 60.0, s, l)
}

pub fn rgb(h: f32, s: f32, l: f32) -> Rgb {
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |t: f32| {
        let t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 { p + (q - p) * 6.0 * t } else if t < 0.5 { q } else if t < 2.0 / 3.0 { p + (q - p) * (2.0 / 3.0 - t) * 6.0 } else { p };
        (v * 255.0).round() as u8
    };
    let h = h / 360.0;
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

/// nekozame's accents (pink, soft, lilac, butter), each turned a little toward the cover's own
/// colour: never more than 24 degrees (butter 10), so they stay nekozame's
pub fn accents(img: &image::RgbaImage) -> [Rgb; 4] {
    let (mut x, mut y, mut weight) = (0.0f32, 0.0f32, 0.0f32);
    for p in img.pixels() {
        let (h, s, l) = hsl((p[0], p[1], p[2]));
        let w = s * (1.0 - (l - 0.5).abs() * 2.0);
        x += w * h.to_radians().cos();
        y += w * h.to_radians().sin();
        weight += w;
    }
    let n = img.pixels().len().max(1) as f32;
    let hue = y.atan2(x).to_degrees();
    // how colourful the cover is, all told: a grey one changes nothing
    let strength = ((x * x + y * y).sqrt() / n * 3.0).min(1.0) * (weight > 0.0) as u8 as f32;
    // butter turns least: yellow goes green quickly
    let reach = [24.0, 24.0, 24.0, 10.0];
    let mut i = 0;
    PALETTE.map(|c| {
        let (h, s, l) = hsl(c);
        let diff = (hue - h + 540.0).rem_euclid(360.0) - 180.0;
        let r: f32 = reach[i];
        i += 1;
        rgb(h + diff.clamp(-r, r) * strength, s, l)
    })
}

// (the picture's own: its teal, a paler one, its violet, its sand)
pub const PALETTE: [Rgb; 4] = [(0x8f, 0xd3, 0xcf), (0xb5, 0xe3, 0xdf), (0x9a, 0x94, 0xd0), (0xd9, 0xd3, 0xc0)];

/// a station's playlist (.pls, .m3u): its first stream, as the player can't read these
pub fn station(url: &str) -> String {
    let l = url.to_lowercase();
    let l = l.split('?').next().unwrap_or("");
    if !(l.ends_with(".pls") || l.ends_with(".m3u")) {
        return url.to_string();
    }
    let text = ureq::get(url).header("User-Agent", "nekozame-tunes/1.0").call().ok().and_then(|mut r| r.body_mut().read_to_string().ok()).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .map(|x| x.split_once('=').filter(|(k, _)| k.to_lowercase().starts_with("file")).map(|(_, v)| v).unwrap_or(x))
        .find(|x| nekozame_tunes_core::track::web_url(x))
        .map(str::to_string)
        .unwrap_or_else(|| url.to_string())
}

const AUDIO: [&str; 9] = ["mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "oga", "wma"];

/// the songs in these folders (and theirs), with their tags
/// a file as a song: what its tags say (its name when they say nothing)
pub fn song_of(p: &Path) -> Track {
    use lofty::prelude::*;
    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut t = Track { path: Some(p.display().to_string()), title: name, ..Default::default() };
    if let Ok(f) = lofty::read_from_path(p) {
        t.duration = Some(f.properties().duration().as_secs_f64()).filter(|d| *d > 0.0);
        // what it is: the kind of file, and for a lossless one its bits and rate (only those
        // say how many bits a sample has), for a compressed one its bits a second
        let p = f.properties();
        let lossless = p.bit_depth().is_some();
        let codec = match f.file_type() {
            lofty::file::FileType::Flac => "FLAC",
            lofty::file::FileType::Mpeg => "MP3",
            lofty::file::FileType::Mp4 => if lossless { "ALAC" } else { "AAC" },
            lofty::file::FileType::Opus => "Opus",
            lofty::file::FileType::Vorbis => "Vorbis",
            lofty::file::FileType::Wav => "WAV",
            lofty::file::FileType::Aiff => "AIFF",
            lofty::file::FileType::Ape => "APE",
            lofty::file::FileType::WavPack => "WavPack",
            lofty::file::FileType::Aac => "AAC",
            _ => "",
        };
        if !codec.is_empty() {
            t.sound = nekozame_tunes_core::track::sound_words(codec, p.bit_depth().map(u32::from), p.sample_rate().unwrap_or(0), p.audio_bitrate(), p.channels().map(u32::from).unwrap_or(2));
        }
        if let Some(tag) = f.primary_tag().or(f.first_tag()) {
            if let Some(x) = tag.title() {
                t.title = x.to_string();
            }
            t.artist = tag.artist().map(|x| x.to_string()).unwrap_or_default();
            t.album = tag.album().map(|x| x.to_string()).unwrap_or_default();
            t.number = tag.track();
            t.disc = tag.disk();
            t.year = tag.date().map(|d| d.year.to_string());
            t.mb_recording = tag.get_string(lofty::prelude::ItemKey::MusicBrainzRecordingId).map(str::to_string);
        }
    }
    t
}

/// the folder a music file counts under in Settings' list: the first one under its storage
/// ("Music", "Download"; an SD card's with its name before it)
pub fn top_folder(path: &str) -> String {
    let rest = path.strip_prefix("/storage/").unwrap_or(path);
    let mut parts = rest.split('/');
    let volume = parts.next().unwrap_or("");
    // (the phone's own storage: "emulated/0", or another user's number)
    let (card, first) = if volume == "emulated" {
        parts.next();
        ("", parts.next().unwrap_or(""))
    } else {
        (volume, parts.next().unwrap_or(""))
    };
    // (a file right in the storage's own folder has no folder of its own)
    let first = if parts.next().is_none() { "" } else { first };
    match (card.is_empty(), first.is_empty()) {
        (true, true) => "/".into(),
        (true, false) => first.to_string(),
        (false, true) => card.to_string(),
        (false, false) => format!("{card}/{first}"),
    }
}

/// a music file's folder for choosing what's in the library: its top folder, and the folder
/// under it when the file is deeper ("Music/Rock" for Music/Rock/Album/song.flac, "Music" for
/// Music/song.flac)
pub fn music_folder(path: &str) -> String {
    let top = top_folder(path);
    let rest = path.strip_prefix("/storage/").unwrap_or(path);
    let parts: Vec<&str> = rest.split('/').collect();
    // (past "emulated/0", or a card's name)
    let skip = if parts.first() == Some(&"emulated") { 2 } else { 1 };
    let dirs = &parts[skip.min(parts.len())..parts.len().saturating_sub(1)];
    match dirs.get(1) {
        Some(sub) if !top.is_empty() && top != "/" => format!("{top}/{sub}"),
        _ => top,
    }
}

/// these files as songs, in the library's order
pub fn songs_of(paths: &[String]) -> Vec<Track> {
    let mut out: Vec<Track> = paths.iter().filter(|p| Path::new(p).extension().is_some_and(|x| AUDIO.contains(&x.to_string_lossy().to_lowercase().as_str()))).map(|p| song_of(Path::new(p))).collect();
    out.sort_by(|a, b| (a.artist.to_lowercase(), a.album.to_lowercase(), a.place_in_album(), a.title.to_lowercase()).cmp(&(b.artist.to_lowercase(), b.album.to_lowercase(), b.place_in_album(), b.title.to_lowercase())));
    out
}

pub fn scan(dirs: &[&Path]) -> Vec<Track> {
    let mut out = Vec::new();
    let mut todo: Vec<std::path::PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                    todo.push(p);
                }
                continue;
            }
            let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !AUDIO.contains(&ext.as_str()) {
                continue;
            }
            let t = song_of(&p);
            out.push(t);
        }
    }
    out.sort_by(|a, b| (a.artist.to_lowercase(), a.album.to_lowercase(), a.place_in_album(), a.title.to_lowercase()).cmp(&(b.artist.to_lowercase(), b.album.to_lowercase(), b.place_in_album(), b.title.to_lowercase())));
    out
}

#[cfg(test)]
mod folder_tests {
    #[test]
    fn music_folders() {
        assert_eq!(super::music_folder("/storage/emulated/0/Music/Rock/Album/a.flac"), "Music/Rock");
        assert_eq!(super::music_folder("/storage/emulated/0/Music/a.flac"), "Music");
        assert_eq!(super::music_folder("/storage/1234-ABCD/Music/Jazz/a.mp3"), "1234-ABCD/Music/Jazz");
        assert_eq!(super::music_folder("/storage/emulated/0/a.mp3"), "/");
    }
}
