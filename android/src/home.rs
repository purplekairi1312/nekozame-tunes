//! The small pictures for Search's shelves and the radio's stations, kept on disk so each is
//! fetched once. (The shelves are the app's: what you played, liked and saved, and songs by
//! artists like the ones you play.)

use nekozame_tunes_core::store;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// one connection pool for every picture, and a time limit, so a slow server can't hold up the rest
static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into()
});

/// fetch many pictures at once (`threads` at a time, in the order given); `got` gets each one
pub fn many<K: Send + 'static>(jobs: Vec<(K, String)>, threads: usize, got: impl Fn(K, &str, SharedPixelBuffer<Rgba8Pixel>) + Send + Sync + 'static) {
    if jobs.is_empty() {
        return;
    }
    let queue = Arc::new(Mutex::new(std::collections::VecDeque::from(jobs)));
    let got = Arc::new(got);
    for _ in 0..threads {
        let (queue, got) = (queue.clone(), got.clone());
        std::thread::spawn(move || {
            loop {
                let Some((k, u)) = queue.lock().unwrap().pop_front() else { break };
                if let Some(p) = picture(&u) {
                    got(k, &u, p);
                }
            }
        });
    }
}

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
            let small = smaller(url);
            let get = |u: &str| -> Option<image::DynamicImage> {
                let mut r = AGENT.get(u).header("User-Agent", "nekozame-tunes/1.0").call().ok()?;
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

/// the address of a smaller copy, where the site has one: Bandcamp's covers come 1200 pixels
/// across (its 210-pixel one instead), YouTube's say their size after "=" (asked for 226)
fn smaller(url: &str) -> String {
    if url.contains("bcbits.com/img/") {
        return url.replace("_10.jpg", "_9.jpg").replace("_16.jpg", "_9.jpg");
    }
    if url.contains("googleusercontent.com")
        && let Some(i) = url.rfind('=')
        && url[i + 1..].starts_with('w')
    {
        return format!("{}=w226-h226-l90-rj", &url[..i]);
    }
    url.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn smaller_copies() {
        assert_eq!(super::smaller("https://f4.bcbits.com/img/a1_10.jpg"), "https://f4.bcbits.com/img/a1_9.jpg");
        assert_eq!(super::smaller("https://lh3.googleusercontent.com/x=w544-h544-l90-rj"), "https://lh3.googleusercontent.com/x=w226-h226-l90-rj");
        assert_eq!(super::smaller("https://i.ytimg.com/vi/a/hq.jpg"), "https://i.ytimg.com/vi/a/hq.jpg");
    }
}
