//! The song's own sound, decoded here (symphonia) apart from Android's player, ahead of it:
//! for MilkDrop, the waveform and the loudness levelling. No microphone permission (Android's
//! own Visualizer needs one), and nothing fetched twice: YouTube's audio comes from the proxy's
//! pieces. A station's only feeds MilkDrop.

use crate::proxy::{Audio, PIECE};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// a song's sound, read apart from the player: for MilkDrop, the waveform and the levelling
#[derive(Default)]
pub struct Spectrum {
    /// the sound itself, mono at half its rate, for MilkDrop (milk.rs)
    pcm: Mutex<Vec<i16>>,
    pcm_rate: Mutex<f64>,
    /// a live stream's: the samples dropped from pcm's front (only the last minute is kept)
    pcm_base: Mutex<usize>,
    stop: AtomicBool,
    /// each quarter of a second's mean square: the waveform and the loudness
    blocks: Mutex<Vec<f32>>,
    /// the whole song was read (its waveform and loudness are as they'll stay)
    pub done: AtomicBool,
    /// how many thousand bits a second its file takes (0: not known), for a Winamp skin's window
    pub kbps: std::sync::atomic::AtomicU32,
    /// the song's file opened once more from its start (None: a live stream), for what needs
    /// its whole sound and not MilkDrop's half of it (stretch.rs)
    again: Mutex<Option<Again>>,
}

type Again = Arc<dyn Fn() -> Option<Box<dyn MediaSource>> + Send + Sync>;

/// the waveform's blocks: a quarter of a second each
pub const BLOCK: f64 = 0.25;

impl Spectrum {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    /// its reading was stopped (another song came)
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    /// the sound from secs to secs + len, as MilkDrop takes it
    pub fn pcm_at(&self, secs: f64, len: f64) -> Vec<f32> {
        let rate = *self.pcm_rate.lock().unwrap();
        let base = *self.pcm_base.lock().unwrap();
        let pcm = self.pcm.lock().unwrap();
        let from = ((secs * rate).max(0.0) as usize).saturating_sub(base).min(pcm.len());
        let to = (((secs + len) * rate) as usize).saturating_sub(base).min(pcm.len());
        pcm[from..to].iter().map(|s| *s as f32 / 32768.0).collect()
    }

    /// how many samples a second pcm_at gives
    pub fn rate(&self) -> f64 {
        *self.pcm_rate.lock().unwrap()
    }

    /// the song's file, opened again from its start
    pub fn open_again(&self) -> Option<Box<dyn MediaSource>> {
        let again = self.again.lock().unwrap().clone();
        again.and_then(|f| f())
    }

    /// the blocks as they are, to keep (the waveform's cache)
    pub fn blocks(&self) -> Vec<f32> {
        self.blocks.lock().unwrap().clone()
    }

    /// how loud it is, in dB of full scale (the loudest half of its blocks, so quiet intros and
    /// silences don't count): once 20 seconds are read
    pub fn loudness(&self) -> Option<f32> {
        loudness_of(&self.blocks.lock().unwrap(), self.done.load(Ordering::Relaxed))
    }

}

/// YouTube's audio, read from the proxy's pieces
struct Pieces {
    audio: Arc<Audio>,
    at: u64,
}

impl Read for Pieces {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.audio.size {
            return Ok(0);
        }
        let i = self.at / PIECE;
        let p = self.audio.piece(i)?;
        let from = (self.at - i * PIECE) as usize;
        let n = buf.len().min(p.len() - from);
        buf[..n].copy_from_slice(&p[from..from + n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Pieces {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.at = match pos {
            SeekFrom::Start(n) => n,
            SeekFrom::End(n) => (self.audio.size as i64 + n).max(0) as u64,
            SeekFrom::Current(n) => (self.at as i64 + n).max(0) as u64,
        };
        Ok(self.at)
    }
}

impl MediaSource for Pieces {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.audio.size)
    }
}

/// the waveform from blocks of mean squares: n bars over the song's length, each its loudness
/// in dB between the song's quiet parts (its tenth quietest bar) and its loudest, so every song
/// shows its shape however loud it's mastered
pub fn wave_of(blocks: &[f32], n: usize, duration: f64) -> Vec<f32> {
    if blocks.is_empty() || n == 0 {
        return Vec::new();
    }
    let total = if duration > 0.0 { duration } else { blocks.len() as f64 * BLOCK };
    let db: Vec<Option<f32>> = (0..n)
        .map(|i| {
            let from = (i as f64 * total / n as f64 / BLOCK) as usize;
            let to = (((i + 1) as f64 * total / n as f64 / BLOCK) as usize).max(from + 1);
            let part = &blocks[from.min(blocks.len())..to.min(blocks.len())];
            (!part.is_empty()).then(|| 10.0 * (part.iter().sum::<f32>() / part.len() as f32).max(1e-10).log10())
        })
        .collect();
    let mut known: Vec<f32> = db.iter().flatten().cloned().collect();
    if known.is_empty() {
        return vec![0.0; n];
    }
    known.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let hi = *known.last().unwrap_or(&0.0);
    let lo = known[known.len() / 10].min(hi - 6.0);
    db.into_iter()
        .map(|d| match d {
            Some(d) => 0.15 + 0.85 * ((d - lo) / (hi - lo)).clamp(0.0, 1.0).powf(1.3),
            None => 0.0,
        })
        .collect()
}

/// the loudness in dBFS from the blocks: the loudest half's mean (once 20 seconds are read)
pub fn loudness_of(blocks: &[f32], done: bool) -> Option<f32> {
    if blocks.len() < 80 && !(done && !blocks.is_empty()) {
        return None;
    }
    let mut v: Vec<f32> = blocks.iter().cloned().filter(|b| *b > 1e-7).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let half = &v[..v.len().div_ceil(2)];
    let mean = half.iter().sum::<f32>() / half.len() as f32;
    Some(10.0 * mean.max(1e-9).log10())
}

/// a song's bytes to read from their start: a file's, or what the proxy holds whole (for the
/// engine, which reads the song itself)
pub fn media_of(url: &str) -> Option<Box<dyn MediaSource>> {
    if url.starts_with('/') {
        return std::fs::File::open(url).ok().map(|f| Box::new(f) as Box<dyn MediaSource>);
    }
    crate::proxy::audio_of(url).map(|a| Box::new(Pieces { audio: a, at: 0 }) as Box<dyn MediaSource>)
}

pub fn from_audio(a: Arc<Audio>) -> Arc<Spectrum> {
    let b = a.clone();
    let s = start(Box::new(Pieces { audio: a, at: 0 }));
    *s.again.lock().unwrap() = Some(Arc::new(move || Some(Box::new(Pieces { audio: b.clone(), at: 0 }) as Box<dyn MediaSource>)));
    s
}

/// a live stream's bytes, as they come (radio)
struct LiveBytes {
    live: Arc<crate::proxy::Live>,
    at: u64,
}

impl Read for LiveBytes {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(self.live.read_at(&mut self.at, buf))
    }
}

impl Seek for LiveBytes {
    fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::other("a live stream"))
    }
}

impl MediaSource for LiveBytes {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

pub fn from_live(l: Arc<crate::proxy::Live>) -> Arc<Spectrum> {
    start(Box::new(LiveBytes { live: l, at: 0 }))
}

pub fn from_file(path: &str) -> Option<Arc<Spectrum>> {
    let f = std::fs::File::open(path).ok()?;
    let s = start(Box::new(f));
    let path = path.to_string();
    *s.again.lock().unwrap() = Some(Arc::new(move || std::fs::File::open(&path).ok().map(|f| Box::new(f) as Box<dyn MediaSource>)));
    Some(s)
}

fn start(src: Box<dyn MediaSource>) -> Arc<Spectrum> {
    let s = Arc::new(Spectrum::default());
    let me = s.clone();
    std::thread::spawn(move || {
        if let Err(e) = analyse(src, &me) {
            log::info!("visualizer: {e}");
        }
    });
    s
}

fn analyse(src: Box<dyn MediaSource>, out: &Spectrum) -> Result<(), String> {
    let seekable = src.is_seekable();
    let bytes = src.byte_len();
    let mss = MediaSourceStream::new(src, Default::default());
    let probed = symphonia::default::get_probe().format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default()).map_err(|e| e.to_string())?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("no audio")?.clone();
    let rate = track.codec_params.sample_rate.unwrap_or(44100) as f64;
    *out.pcm_rate.lock().unwrap() = rate / 2.0;
    if let (Some(b), Some(frames)) = (bytes, track.codec_params.n_frames.filter(|f| *f > 0)) {
        out.kbps.store((b as f64 * 8.0 / (frames as f64 / rate) / 1000.0).round() as u32, Ordering::Relaxed);
    }
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|e| e.to_string())?;
    let mut mono: Vec<f32> = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;
    // the waveform's block being summed: its samples' squares and how many
    let per_block = (rate * BLOCK) as usize;
    let (mut sq, mut count) = (0.0f64, 0usize);
    while !out.stop.load(Ordering::Relaxed) {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(_) => break,
        };
        if packet.track_id() != track.id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else { continue };
        if !seekable {
            // live: decoded as it plays, not ahead (there's nothing ahead)
        }
        let ch = decoded.spec().channels.count().max(1);
        let b = buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, *decoded.spec()));
        if b.capacity() < decoded.capacity() {
            *b = SampleBuffer::new(decoded.capacity() as u64, *decoded.spec());
        }
        b.copy_interleaved_ref(decoded);
        let before = mono.len();
        mono.extend(b.samples().chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32));
        if seekable {
            let mut done = Vec::new();
            for v in &mono[before..] {
                sq += (*v as f64) * (*v as f64);
                count += 1;
                if count >= per_block {
                    done.push((sq / count as f64) as f32);
                    sq = 0.0;
                    count = 0;
                }
            }
            if !done.is_empty() {
                out.blocks.lock().unwrap().extend(done);
            }
        }
        // MilkDrop's: every other sample, enough for it
        {
            let mut pcm = out.pcm.lock().unwrap();
            pcm.extend(mono[before..].iter().step_by(2).map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16));
            // a live stream: only its last minute kept
            let keep = (rate / 2.0 * 60.0) as usize;
            if !seekable && pcm.len() > keep * 2 {
                let drop = pcm.len() - keep;
                pcm.drain(..drop);
                *out.pcm_base.lock().unwrap() += drop;
            }
        }
        // only what MilkDrop and the blocks need is kept: nothing behind
        mono.clear();
    }
    if seekable && !out.stop.load(Ordering::Relaxed) {
        if count > 0 {
            out.blocks.lock().unwrap().push((sq / count as f64) as f32);
        }
        out.done.store(true, Ordering::Relaxed);
    }
    Ok(())
}
