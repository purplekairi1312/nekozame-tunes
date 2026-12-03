//! YouTube only gives its audio a megabyte or so at a time (a bigger or open-ended range is
//! refused), and Android's player asks for the whole file. So the player asks this instead: a
//! little server on 127.0.0.1 that answers any range from YouTube's audio, fetched in pieces.
//! The pieces are kept while the song is on, so the visualizer reads the same audio (viz.rs)
//! without fetching it twice.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

pub const PIECE: u64 = 1 << 20;

pub struct Audio {
    url: String,
    pub size: u64,
    mime: String,
    pieces: Mutex<HashMap<u64, Arc<Vec<u8>>>>,
    busy: Mutex<HashSet<u64>>,
    done: Condvar,
}

impl Audio {
    /// piece i, fetched once whoever asks first (the player or the visualizer)
    pub fn piece(&self, i: u64) -> std::io::Result<Arc<Vec<u8>>> {
        {
            let mut busy = self.busy.lock().unwrap();
            loop {
                if let Some(p) = self.pieces.lock().unwrap().get(&i) {
                    return Ok(p.clone());
                }
                if !busy.contains(&i) {
                    busy.insert(i);
                    break;
                }
                busy = self.done.wait(busy).unwrap();
            }
        }
        let (from, to) = (i * PIECE, ((i + 1) * PIECE).min(self.size) - 1);
        let got = ureq::get(&self.url)
            .header("Range", &format!("bytes={from}-{to}"))
            .call()
            .and_then(|mut r| r.body_mut().with_config().limit(PIECE + 1).read_to_vec())
            .map_err(|e| std::io::Error::other(e.to_string()))
            .and_then(|b| if b.len() as u64 == to - from + 1 { Ok(Arc::new(b)) } else { Err(std::io::Error::other("YouTube stopped early")) });
        if let Ok(p) = &got {
            self.pieces.lock().unwrap().insert(i, p.clone());
        }
        self.busy.lock().unwrap().remove(&i);
        self.done.notify_all();
        got
    }
}

/// a live stream (radio): its bytes as they come, the player's and the visualizer's alike
pub struct Live {
    url: String,
    /// the latest bytes, and how many came before them
    buf: Mutex<(std::collections::VecDeque<u8>, u64)>,
    more: Condvar,
    closed: std::sync::atomic::AtomicBool,
}

const KEEP: usize = 2 << 20;

impl Live {
    /// bytes from this place on (the oldest kept, if it's gone already); none: it's over
    pub fn read_at(&self, at: &mut u64, out: &mut [u8]) -> usize {
        let mut b = self.buf.lock().unwrap();
        loop {
            let (data, base) = &*b;
            if *at < *base {
                *at = *base;
            }
            let have = *base + data.len() as u64;
            if *at < have {
                let from = (*at - *base) as usize;
                let n = out.len().min(data.len() - from);
                for (i, o) in out[..n].iter_mut().enumerate() {
                    *o = data[from + i];
                }
                *at += n as u64;
                return n;
            }
            if self.closed.load(std::sync::atomic::Ordering::Relaxed) {
                return 0;
            }
            b = self.more.wait_timeout(b, std::time::Duration::from_secs(10)).unwrap().0;
        }
    }

    pub fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::Relaxed);
        self.more.notify_all();
    }

    fn push(&self, chunk: &[u8]) {
        let mut b = self.buf.lock().unwrap();
        b.0.extend(chunk);
        while b.0.len() > KEEP {
            let drop = b.0.len() - KEEP;
            b.0.drain(..drop);
            b.1 += drop as u64;
        }
        self.more.notify_all();
    }
}

struct Proxy {
    port: u16,
    audio: Mutex<HashMap<u64, Arc<Audio>>>,
    live: Mutex<HashMap<u64, Arc<Live>>>,
    /// sound made here as it's played (stretch.rs): what writes it to whoever asks
    made: Mutex<HashMap<u64, Made>>,
    next: Mutex<u64>,
}

type Made = Arc<dyn Fn(&mut dyn Write) -> std::io::Result<()> + Send + Sync>;

static PROXY: OnceLock<Option<Proxy>> = OnceLock::new();

fn proxy() -> Option<&'static Proxy> {
    PROXY
        .get_or_init(|| {
            let listener = TcpListener::bind("127.0.0.1:0").ok()?;
            let port = listener.local_addr().ok()?.port();
            std::thread::spawn(move || {
                for conn in listener.incoming().flatten() {
                    std::thread::spawn(move || {
                        if let Err(e) = answer(conn) {
                            log::debug!("proxy: {e}");
                        }
                    });
                }
            });
            Some(Proxy { port, audio: Mutex::new(HashMap::new()), live: Mutex::new(HashMap::new()), made: Mutex::new(HashMap::new()), next: Mutex::new(0) })
        })
        .as_ref()
}

/// the address the player opens for this audio (YouTube's address, its size in bytes)
pub fn serve(url: &str, size: u64, mime: &str) -> Option<(String, Arc<Audio>)> {
    let p = proxy()?;
    let mut next = p.next.lock().unwrap();
    *next += 1;
    let n = *next;
    let a = Arc::new(Audio {
        url: url.to_string(),
        size,
        mime: mime.to_string(),
        pieces: Mutex::new(HashMap::new()),
        busy: Mutex::new(HashSet::new()),
        done: Condvar::new(),
    });
    let mut audio = p.audio.lock().unwrap();
    // the song on and the one before (the player may still be reading it): no more in memory
    audio.retain(|k, _| *k + 2 > n);
    audio.insert(n, a.clone());
    Some((format!("http://127.0.0.1:{}/{n}", p.port), a))
}

/// the audio behind one of our addresses (for the visualizer)
pub fn audio_of(local: &str) -> Option<Arc<Audio>> {
    let p = proxy()?;
    let n: u64 = local.strip_prefix(&format!("http://127.0.0.1:{}/", p.port))?.parse().ok()?;
    p.audio.lock().unwrap().get(&n).cloned()
}

/// any song's address that answers ranges (a podcast's, a server's, Bandcamp's): served
/// through here, so the visualizer reads the same bytes the player does
pub fn serve_remote(url: &str) -> Option<(String, Arc<Audio>)> {
    let r = ureq::get(url).header("Range", "bytes=0-0").call().ok()?;
    let total: u64 = r.headers().get("content-range")?.to_str().ok()?.rsplit('/').next()?.parse().ok()?;
    let mime = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("audio/mpeg").split(';').next().unwrap_or("audio/mpeg").to_string();
    if r.status() != 206 || total == 0 {
        return None;
    }
    serve(url, total, &mime)
}

/// sound made as it's played, a WAV with no end known: written by `f` to each one who asks
/// (the one before it is let go)
pub fn serve_made(f: Made) -> Option<String> {
    let p = proxy()?;
    let mut next = p.next.lock().unwrap();
    *next += 1;
    let n = *next;
    let mut made = p.made.lock().unwrap();
    made.clear();
    made.insert(n, f);
    Some(format!("http://127.0.0.1:{}/made/{n}", p.port))
}

/// a live stream (radio), passed through to the player and kept a little for the visualizer
pub fn serve_live(url: &str) -> Option<(String, Arc<Live>)> {
    let p = proxy()?;
    let mut next = p.next.lock().unwrap();
    *next += 1;
    let n = *next;
    let l = Arc::new(Live { url: url.to_string(), buf: Mutex::new((Default::default(), 0)), more: Condvar::new(), closed: Default::default() });
    let mut live = p.live.lock().unwrap();
    for (_, old) in live.drain() {
        old.close();
    }
    live.insert(n, l.clone());
    Some((format!("http://127.0.0.1:{}/live/{n}", p.port), l))
}

/// what the station on says it plays now (its ICY StreamTitle, "Artist - Title"), "" for nothing
pub static ON_AIR: Mutex<String> = Mutex::new(String::new());

pub fn on_air() -> String {
    ON_AIR.lock().unwrap().clone()
}

fn answer_live(mut out: TcpStream, l: Arc<Live>) -> std::io::Result<()> {
    // the station's song titles asked for too (ICY metadata, taken out before the player gets it)
    let mut r = ureq::get(&l.url).header("User-Agent", "nekozame-tunes/1.0").header("Icy-MetaData", "1").call().map_err(|e| std::io::Error::other(e.to_string()))?;
    let mime = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("audio/mpeg").to_string();
    let metaint: usize = r.headers().get("icy-metaint").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    *ON_AIR.lock().unwrap() = String::new();
    out.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\n\r\n").as_bytes())?;
    let mut body = r.body_mut().as_reader();
    let mut buf = vec![0u8; 16 << 10];
    // where in the ICY interleave it is: audio bytes left before the next metadata block
    let mut left = metaint;
    let mut audio: Vec<u8> = Vec::with_capacity(16 << 10);
    loop {
        if l.closed.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        let k = std::io::Read::read(&mut body, &mut buf)?;
        if k == 0 {
            l.close();
            return Ok(());
        }
        audio.clear();
        if metaint == 0 {
            audio.extend_from_slice(&buf[..k]);
        } else {
            let mut i = 0;
            while i < k {
                if left > 0 {
                    let n = left.min(k - i);
                    audio.extend_from_slice(&buf[i..i + n]);
                    left -= n;
                    i += n;
                } else {
                    // a metadata block: its length (in 16s), then the text, maybe across reads
                    let len = buf[i] as usize * 16;
                    i += 1;
                    let mut meta = Vec::with_capacity(len);
                    let have = len.min(k - i);
                    meta.extend_from_slice(&buf[i..i + have]);
                    i += have;
                    while meta.len() < len {
                        let mut more = vec![0u8; len - meta.len()];
                        let m = std::io::Read::read(&mut body, &mut more)?;
                        if m == 0 {
                            break;
                        }
                        meta.extend_from_slice(&more[..m]);
                    }
                    if len > 0 {
                        let text = String::from_utf8_lossy(&meta);
                        if let Some(t) = text.split("StreamTitle='").nth(1).and_then(|r| r.split("';").next()) {
                            *ON_AIR.lock().unwrap() = t.trim().to_string();
                        }
                    }
                    left = metaint;
                }
            }
        }
        l.push(&audio);
        if out.write_all(&audio).is_err() {
            // the player let go (a new song, or it reconnects)
            return Ok(());
        }
    }
}

/// audio already here (a whole file put together, like SoundCloud's pieces): served the same way
pub fn serve_bytes(data: Vec<u8>, mime: &str) -> Option<(String, Arc<Audio>)> {
    let size = data.len() as u64;
    let (url, a) = serve("", size, mime)?;
    {
        let mut pieces = a.pieces.lock().unwrap();
        for (i, chunk) in data.chunks(PIECE as usize).enumerate() {
            pieces.insert(i as u64, Arc::new(chunk.to_vec()));
        }
    }
    Some((url, a))
}

fn answer(conn: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(conn.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    if let Some(n) = path.strip_prefix("/made/").and_then(|n| n.parse::<u64>().ok()) {
        let f = proxy().and_then(|p| p.made.lock().unwrap().get(&n).cloned());
        let mut out = reader.into_inner();
        return match f {
            Some(f) => {
                out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nConnection: close\r\n\r\n")?;
                if method == "HEAD" {
                    return Ok(());
                }
                f(&mut out)
            }
            None => out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        };
    }
    if let Some(n) = path.strip_prefix("/live/").and_then(|n| n.parse::<u64>().ok()) {
        // the rest of the request doesn't matter: the stream as it comes
        let l = proxy().and_then(|p| p.live.lock().unwrap().get(&n).cloned());
        let out = reader.into_inner();
        return match l {
            Some(l) => answer_live(out, l),
            None => (&out).write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        };
    }
    let n: u64 = path.trim_start_matches('/').parse().unwrap_or(0);
    let mut range: Option<(u64, Option<u64>)> = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
            && let Some(r) = v.trim().strip_prefix("bytes=")
            && let Some((a, b)) = r.split_once('-')
            && let Ok(a) = a.parse()
        {
            range = Some((a, b.trim().parse().ok()));
        }
    }
    let mut out = conn;
    let Some(a) = proxy().and_then(|p| p.audio.lock().unwrap().get(&n).cloned()) else {
        return out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let size = a.size;
    let (start, end) = match range {
        Some((s, e)) => (s, e.unwrap_or(size - 1).min(size - 1)),
        None => (0, size - 1),
    };
    if start >= size {
        return out.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
    }
    let head = if range.is_some() {
        format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{size}\r\n")
    } else {
        "HTTP/1.1 200 OK\r\n".to_string()
    };
    out.write_all(format!("{head}Content-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n", a.mime, end - start + 1).as_bytes())?;
    if method == "HEAD" {
        return Ok(());
    }
    // piece by piece, as long as the player keeps reading
    let mut at = start;
    while at <= end {
        let i = at / PIECE;
        let p = a.piece(i)?;
        let from = (at - i * PIECE) as usize;
        let to = ((end + 1).min((i + 1) * PIECE) - i * PIECE) as usize;
        out.write_all(&p[from..to])?;
        at = i * PIECE + to as u64;
    }
    Ok(())
}
