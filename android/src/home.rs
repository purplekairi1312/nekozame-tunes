//! The small pictures for Search's shelves and the radio's stations, kept on disk so each is
//! fetched once. (The shelves are the app's: what you played, liked and saved, and songs by
//! artists like the ones you play.)

use nekozame_tunes_core::store;
use slint::{Rgba8Pixel, SharedPixelBuffer};

fn name(url: &str) -> String {
    // FNV-1a: a short name for a picture's file
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}.png")
}

/// a picture, small (at most 200 pixels across), from its address or from the disk
pub fn picture(url: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let dir = store::state_dir().join("pictures");
    let file = dir.join(name(url));
    let img = match std::fs::read(&file).ok().and_then(|b| image::load_from_memory(&b).ok()) {
        Some(i) => i,
        None => {
            // (Bandcamp's covers come 1200 pixels across: its 210-pixel one for a small picture)
            let small = if url.contains("bcbits.com/img/") { url.replace("_10.jpg", "_9.jpg") } else { url.to_string() };
            let get = |u: &str| -> Option<image::DynamicImage> {
                let mut r = ureq::get(u).header("User-Agent", "nekozame-tunes/1.0").call().ok()?;
                let bytes = r.body_mut().with_config().limit(8 << 20).read_to_vec().ok()?;
                image::load_from_memory(&bytes).ok()
            };
            let i = get(&small).or_else(|| (small != url).then(|| get(url)).flatten())?;
            let i = if i.width() > 200 { i.resize(200, 200, image::imageops::FilterType::Triangle) } else { i };
            let _ = std::fs::create_dir_all(&dir);
            let _ = i.save(&file);
            i
        }
    };
    let i = img.into_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(i.as_raw(), i.width(), i.height()))
}
