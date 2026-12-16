//! Downloads: into Music/nekozame-tunes on the phone, named and tagged the TUI's way (what
//! MusicBrainz says the song is; Artist/Album/NN Title), the cover in the file. YouTube's audio
//! as it is (AAC, m4a: no re-encoding), anything else as its source gives it; Bandcamp
//! purchases in the format bought, unpacked.

use crate::proxy;
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, Tag};
use nekozame_tunes_core::bandcamp_fan::Fan;
use nekozame_tunes_core::mb;
use nekozame_tunes_core::source::Source;
use nekozame_tunes_core::track::Track;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn music_dir() -> PathBuf {
    PathBuf::from("/storage/emulated/0/Music/nekozame-tunes")
}

fn clean(s: &str) -> String {
    s.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_").trim().to_string()
}

/// Artist/Album, as the TUI makes them
fn folder(t: &Track) -> PathBuf {
    let artist = if t.artist.is_empty() { "Unknown artist".into() } else { clean(&t.artist) };
    let album = if t.album.is_empty() { "Singles".into() } else { clean(&t.album) };
    music_dir().join(artist).join(album)
}

fn name(t: &Track) -> String {
    match t.number {
        Some(n) => format!("{n:02} {}", clean(&t.title)),
        None => clean(&t.title),
    }
}

fn ext(mime: &str) -> &'static str {
    match mime {
        m if m.contains("mp4") || m.contains("m4a") => "m4a",
        m if m.contains("mpeg") || m.contains("mp3") => "mp3",
        m if m.contains("flac") => "flac",
        m if m.contains("opus") => "opus",
        m if m.contains("ogg") => "ogg",
        m if m.contains("webm") => "webm",
        m if m.contains("aac") => "aac",
        _ => "mp3",
    }
}

fn get(url: &str) -> Result<(Vec<u8>, String), String> {
    let mut r = ureq::get(url).header("User-Agent", "nekozame-tunes/1.0").call().map_err(|e| format!("the download didn't start: {e}"))?;
    let mime = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let b = r.body_mut().with_config().limit(2 << 30).read_to_vec().map_err(|e| format!("the download stopped: {e}"))?;
    Ok((b, mime))
}

/// the proxy's audio, every piece of it
fn whole(a: &proxy::Audio) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(a.size as usize);
    let mut i = 0;
    while (out.len() as u64) < a.size {
        out.extend_from_slice(&a.piece(i).map_err(|e| e.to_string())?);
        i += 1;
    }
    Ok(out)
}

/// the cover: the Cover Art Archive's (MusicBrainz's release), else the song's own picture
fn cover(t: &Track) -> Option<(Vec<u8>, MimeType)> {
    let url = t.mb_release.as_deref().map(|r| mb::cover_url(r).replace("/front-250", "/front-500")).or_else(|| t.art.clone())?;
    let (b, mime) = get(&url).ok()?;
    let kind = if mime.contains("png") || b.starts_with(b"\x89PNG") { MimeType::Png } else { MimeType::Jpeg };
    Some((b, kind))
}

/// the TUI's tags (local.rs), and the cover in the file
fn tag(path: &Path, t: &Track) -> Result<(), String> {
    let mut f = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let kind = f.primary_tag_type();
    if f.tag(kind).is_none() {
        f.insert_tag(Tag::new(kind));
    }
    let tag = f.tag_mut(kind).ok_or("no tag")?;
    tag.set_title(t.title.clone());
    tag.set_artist(t.artist.clone());
    if !t.album.is_empty() {
        tag.set_album(t.album.clone());
    }
    if let Some(n) = t.number {
        tag.set_track(n);
    }
    let mut put = |k: ItemKey, v: &Option<String>| {
        if let Some(v) = v {
            tag.insert_text(k, v.clone());
        }
    };
    put(ItemKey::Year, &t.year);
    put(ItemKey::RecordingDate, &t.year);
    put(ItemKey::MusicBrainzRecordingId, &t.mb_recording);
    put(ItemKey::MusicBrainzReleaseId, &t.mb_release);
    put(ItemKey::MusicBrainzArtistId, &t.mb_artist);
    if let Some((bytes, mime)) = cover(t) {
        tag.push_picture(Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(mime).build());
    }
    f.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())
}

/// one song, downloaded and tagged: where it went
pub fn song(mut t: Track, sources: &[Arc<dyn Source>]) -> Result<PathBuf, String> {
    // what it really is: MusicBrainz's (asked once, kept)
    let mut cache = mb::Cache::load();
    let found = match cache.get(&t).cloned() {
        Some(f) => f,
        None => {
            let f = mb::lookup(&t).ok().flatten();
            cache.put(&t, f.clone());
            cache.save();
            f
        }
    };
    if t.kind.is_none()
        && let Some(f) = &found
    {
        mb::apply(&mut t, f);
    }
    let (bytes, mime) = if let Some(id) = t.yt.as_deref() {
        // the best of it: opus (WebM, put into Ogg as it is), else AAC
        let found = crate::yt::best_audio_for_keeping(id)?;
        let (_, a) = crate::yt::serve(id, &found).ok_or("no proxy")?;
        let mime = found.mime;
        let b = whole(&a)?;
        if mime.contains("webm") { (webm_to_opus(b)?, "audio/opus".to_string()) } else { (b, mime) }
    } else if let Some(src) = t.item.as_deref().and_then(|i| crate::sources::owner(sources, i)) {
        let url = src.stream(&t).ok_or("it has no audio to download")?;
        match proxy::audio_of(&url) {
            Some(a) => (whole(&a)?, "audio/mp4".to_string()),
            None => get(&url)?,
        }
    } else if let Some(url) = t.url.as_deref() {
        if t.kind.as_deref() == Some("radio") {
            return Err("a station can't be downloaded".into());
        }
        let url = if crate::pages::is_bandcamp_song(url) { crate::pages::bandcamp_stream(url)? } else { url.to_string() };
        get(&url)?
    } else {
        return Err("that one's here already".into());
    };
    let dir = folder(&t);
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    let path = dir.join(format!("{}.{}", name(&t), ext(&mime)));
    std::fs::write(&path, &bytes).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    if let Err(e) = tag(&path, &t) {
        log::info!("download: not tagged ({e}): {}", path.display());
    }
    crate::java::scan(&path.display().to_string());
    Ok(path)
}

/// a Bandcamp purchase, in the format bought (flac unless asked otherwise), unpacked into its
/// Artist/Album: how many files
pub fn purchase(fan: &Fan, key: &str, format: &str) -> Result<usize, String> {
    let it = match fan.item(key) {
        Some(it) => it,
        None => {
            fan.collection()?;
            fan.item(key).ok_or("not in your collection")?
        }
    };
    let url = fan.download_link(&it, format)?;
    let (bytes, _) = get(&url)?;
    let dir = music_dir().join(clean(&it.artist)).join(clean(&it.title));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut n = 0;
    if bytes.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        for i in 0..z.len() {
            let mut f = z.by_index(i).map_err(|e| e.to_string())?;
            let Some(name) = f.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_owned())) else { continue };
            let path = dir.join(name);
            let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
            crate::java::scan(&path.display().to_string());
            n += 1;
        }
    } else {
        let ext = match format {
            "mp3-320" | "mp3-v0" => "mp3",
            "aac-hi" | "alac" => "m4a",
            "vorbis" => "ogg",
            "aiff-lossless" => "aiff",
            f => f,
        };
        let path = dir.join(format!("{}.{ext}", clean(&it.title)));
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        crate::java::scan(&path.display().to_string());
        n = 1;
    }
    Ok(n)
}

/// how many 48 kHz samples an Opus packet holds (its TOC byte: the frame size and count)
fn opus_samples(p: &[u8]) -> u64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    // tenths of a millisecond
    let frame = match config {
        0..=11 => [100, 200, 400, 600][(config % 4) as usize],
        12..=15 => [100, 200][(config % 2) as usize],
        _ => [25, 50, 100, 200][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map(|b| (b & 0x3f) as u64).unwrap_or(1),
    };
    frames * frame * 48 / 10
}

/// YouTube's opus (in WebM) into an Ogg Opus file: the same packets, only the box around them
/// changed (no re-encoding), so it can carry tags and its cover
pub fn webm_to_opus(webm: Vec<u8>) -> Result<Vec<u8>, String> {
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(webm)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("webm");
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default()).map_err(|e| format!("not WebM: {e}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("no audio in it")?.clone();
    let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2) as u8;
    // the WebM's own OpusHead (its CodecPrivate), else one made for it
    let head = match track.codec_params.extra_data.as_deref() {
        Some(h) if h.starts_with(b"OpusHead") => h.to_vec(),
        _ => {
            let mut h = b"OpusHead".to_vec();
            h.push(1);
            h.push(channels);
            h.extend_from_slice(&312u16.to_le_bytes());
            h.extend_from_slice(&48000u32.to_le_bytes());
            h.extend_from_slice(&0i16.to_le_bytes());
            h.push(0);
            h
        }
    };
    let mut out = Vec::new();
    {
        let mut w = ogg::writing::PacketWriter::new(&mut out);
        let serial = 0x6e7a_7475;
        let end_page = ogg::writing::PacketWriteEndInfo::EndPage;
        w.write_packet(head, serial, end_page, 0).map_err(|e| e.to_string())?;
        let mut tags = b"OpusTags".to_vec();
        let vendor = b"nekozame-tunes";
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes());
        w.write_packet(tags, serial, end_page, 0).map_err(|e| e.to_string())?;
        let mut granule = 0u64;
        let mut packets: Vec<Vec<u8>> = Vec::new();
        while let Ok(p) = format.next_packet() {
            if p.track_id() == track.id {
                packets.push(p.data.to_vec());
            }
        }
        let n = packets.len();
        for (i, p) in packets.into_iter().enumerate() {
            granule += opus_samples(&p);
            let end = if i + 1 == n {
                ogg::writing::PacketWriteEndInfo::EndStream
            } else if i % 50 == 49 {
                end_page
            } else {
                ogg::writing::PacketWriteEndInfo::NormalPacket
            };
            w.write_packet(p, serial, end, granule).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}
