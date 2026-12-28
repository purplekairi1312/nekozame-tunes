//! The app's own sound engine: the song decoded here (symphonia), kept in 32-bit float from the
//! file to Android's output, written at the song's own rate. Nothing is rounded to 16 bits and
//! nothing is resampled here; with every setting at rest the samples that leave are the samples
//! the decoder gave. Songs follow one another in the same stream of samples (gapless to the
//! sample), or fade into one another.
//!
//! What it plays: files, and what the proxy holds whole (YouTube Music's, Bandcamp's,
//! SoundCloud's MP3s, your servers'), Opus too (opus.rs). What it can't open (a station, a
//! stretched song, a codec it doesn't have) goes to Android's player as before: `java.rs` sends each call to
//! whichever of the two has the song.
//!
//! The sound's way: each song's levelling gain, the two songs of a crossfade added, then the
//! preamp, the equalizer (ten bands, 64-bit filters), bass, mono, the balance, and a limiter
//! that only moves when a peak would clip.

use crate::java::Event;
use jni::objects::{GlobalRef, JClass, JFloatArray, JValue};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Settings: the engine plays what it can
static ON: AtomicBool = AtomicBool::new(false);
/// the song on is the engine's (not Android's player's)
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TX: Mutex<Option<Sender<Cmd>>> = Mutex::new(None);
static STATE: Mutex<crate::java::State> = Mutex::new(crate::java::State { position: 0.0, duration: 0.0, playing: false, loading: false });
static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
static SOUND: Mutex<Sound> = Mutex::new(Sound::new());

/// the equalizer's bands, in Hz
pub const BANDS: [f64; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// its presets: their names and each band's dB
const PRESETS: [(&str, [f32; 10]); 8] = [
    ("Flat", [0.0; 10]),
    ("Bass", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 4.0, 5.0, 6.0]),
    ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
    ("Rock", [4.0, 3.0, 2.0, 0.0, -1.0, -1.0, 1.0, 3.0, 4.0, 4.0]),
    ("Pop", [-1.0, 0.0, 2.0, 3.0, 3.0, 2.0, 0.0, -1.0, -1.0, -1.0]),
    ("Jazz", [3.0, 2.0, 1.0, 2.0, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Classical", [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0]),
];

/// what's set, read by the engine's thread when `version` moved
#[derive(Clone)]
struct Sound {
    version: u64,
    eq_on: bool,
    /// each band's dB
    levels: [f32; 10],
    /// 0 to 1
    bass: f32,
    preamp_db: f32,
    /// the song on's levelling
    gain_db: f32,
    balance: f32,
    mono: bool,
    crossfade_ms: u32,
    speed: f32,
    /// the headphone's correction: its preamp in dB, and each filter (0 a bell, 1 a low
    /// shelf, 2 a high one; its Hz, dB and Q)
    correction: Option<(f32, Vec<(u8, f64, f64, f64)>)>,
    /// the room the sound is put in (core's space)
    space: Option<nekozame_tunes_core::space::Set>,
    /// surround on headphones: how much of it, 0 (none) to 1
    surround: f32,
    /// stereo spread over a 5.1 output, when one is connected
    multi: bool,
}

impl Sound {
    const fn new() -> Sound {
        Sound { version: 1, eq_on: false, levels: [0.0; 10], bass: 0.0, preamp_db: 0.0, gain_db: 0.0, balance: 0.0, mono: false, crossfade_ms: 0, speed: 1.0, correction: None, space: None, surround: 0.0, multi: false }
    }
}

fn set(f: impl FnOnce(&mut Sound)) {
    let mut s = SOUND.lock().unwrap();
    f(&mut s);
    s.version += 1;
}

#[derive(Clone, Default)]
pub struct Meta {
    pub url: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub live: bool,
}

enum Cmd {
    /// a song, and which asking it is (java.rs's ASKED)
    Play(Meta, u64),
    Opened(u64, Option<Box<Deck>>, Meta, u64),
    Preload(Meta, f32),
    NextReady(u64, Box<Deck>, Meta, f32),
    DropNext,
    Toggle,
    Pause,
    Resume,
    Seek(f64),
    Stop,
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// the rate the engine's output is open at (0: it isn't)
static RATE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// the sample rate of the song the engine is playing (0 when Android's player has it)
pub fn rate_now() -> u32 {
    if active() { RATE.load(Ordering::Relaxed) } else { 0 }
}

/// a song the engine can try: a file, or one the proxy holds whole
pub fn could(url: &str, live: bool) -> bool {
    on() && !live && (url.starts_with('/') || crate::proxy::audio_of(url).is_some())
}

fn send(c: Cmd) {
    let mut tx = TX.lock().unwrap();
    if tx.is_none() {
        let (t, r) = std::sync::mpsc::channel();
        let again = t.clone();
        let made = std::thread::Builder::new().name("engine".into()).spawn(move || run(r, again));
        if made.is_err() {
            return;
        }
        *tx = Some(t);
    }
    let _ = tx.as_ref().unwrap().send(c);
}

/// the asking the engine's news is wanted for (0: none). Its thread may still be on the song
/// before for a moment: what that one says then (it ended, it failed) is dropped, or it would
/// be taken for the new song's and skip it
static WANTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn want(n: u64) {
    let mut e = EVENTS.lock().unwrap();
    WANTED.store(n, Ordering::Relaxed);
    e.clear();
}

/// the engine's news, from the song of asking `n`
fn tell(n: u64, e: Event) {
    let mut q = EVENTS.lock().unwrap();
    if WANTED.load(Ordering::Relaxed) == n {
        q.push_back(e);
    }
}

/// Android's player takes the song over (java.rs's hand_over)
pub fn let_go() {
    ACTIVE.store(false, Ordering::Relaxed);
    want(0);
}

pub fn play(m: Meta, n: u64) {
    want(n);
    ACTIVE.store(true, Ordering::Relaxed);
    *STATE.lock().unwrap() = crate::java::State { position: 0.0, duration: 0.0, playing: false, loading: true };
    // (the song before's sound isn't this one's)
    SOUND_NOW.lock().unwrap().clear();
    send(Cmd::Play(m, n));
}

/// Android's player has the song now: the engine lets go of its own
pub fn quiet() {
    want(0);
    if ACTIVE.swap(false, Ordering::Relaxed) {
        send(Cmd::Stop);
    }
}

pub fn stop() {
    want(0);
    ACTIVE.store(false, Ordering::Relaxed);
    if TX.lock().unwrap().is_some() {
        send(Cmd::Stop);
    }
}

pub fn toggle() {
    send(Cmd::Toggle);
}

pub fn pause() {
    send(Cmd::Pause);
}

/// on again after a pause that wasn't asked for (another app's sound is over)
pub fn resume() {
    send(Cmd::Resume);
}

pub fn seek(secs: f64) {
    send(Cmd::Seek(secs));
}

pub fn preload(m: Meta, gain_db: f32) {
    send(Cmd::Preload(m, gain_db));
}

pub fn drop_next() {
    send(Cmd::DropNext);
}

pub fn state() -> crate::java::State {
    *STATE.lock().unwrap()
}

pub fn event() -> Option<Event> {
    EVENTS.lock().unwrap().pop_front()
}

pub fn set_speed(v: f32) {
    set(|s| s.speed = v);
}

pub fn set_crossfade(ms: i32) {
    set(|s| s.crossfade_ms = ms.max(0) as u32);
}

pub fn set_balance(b: f32) {
    set(|s| s.balance = b.clamp(-1.0, 1.0));
}

pub fn set_preamp(db: f32) {
    set(|s| s.preamp_db = db);
}

pub fn set_gain(db: f32) {
    set(|s| s.gain_db = db);
}

pub fn set_mono(mono: bool) {
    set(|s| s.mono = mono);
}

/// stereo spread over a 5.1 output when one is connected (from the next song on)
pub fn set_multi(on: bool) {
    set(|s| s.multi = on);
}

/// how many channels the engine's output is open with (0: it isn't)
static CHANNELS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// the sound of the song the engine is playing, in a few characters (a Deck's `sound`)
static SOUND_NOW: Mutex<String> = Mutex::new(String::new());

pub fn sound_now() -> String {
    if active() { SOUND_NOW.lock().unwrap().clone() } else { String::new() }
}

pub fn channels_now() -> u32 {
    if active() { CHANNELS.load(Ordering::Relaxed) } else { 0 }
}

/// surround on headphones: how much of it, 0 (none) to 1
pub fn set_surround(depth: f32) {
    set(|s| s.surround = depth.clamp(0.0, 1.0));
}

/// the room the sound is put in (a reverb), or none
pub fn set_space(space: Option<nekozame_tunes_core::space::Set>) {
    set(|s| s.space = space.filter(|x| x.kind != 0));
}

/// the headphone's correction (AutoEq's profile for it), or none
pub fn set_correction(c: Option<&nekozame_tunes_core::headphones::Correction>) {
    use nekozame_tunes_core::headphones::Kind;
    let c = c.map(|c| {
        (
            c.preamp_db,
            c.filters
                .iter()
                .map(|f| {
                    (
                        match f.kind {
                            Kind::Peak => 0u8,
                            Kind::LowShelf => 1,
                            Kind::HighShelf => 2,
                        },
                        f.hz as f64,
                        f.db as f64,
                        f.q.max(0.05) as f64,
                    )
                })
                .collect(),
        )
    });
    set(|s| s.correction = c);
}

/// the equalizer as the app sets Android's: a preset (or -1 and each band's millibels), bass
/// 0 to 1000
pub fn set_eq(on: bool, preset: i32, levels: &[i32], bass: i32) {
    set(|s| {
        s.eq_on = on;
        match usize::try_from(preset).ok().and_then(|p| PRESETS.get(p)) {
            Some(p) => s.levels = p.1,
            None => {
                for (i, l) in s.levels.iter_mut().enumerate() {
                    *l = levels.get(i).copied().unwrap_or(0) as f32 / 100.0;
                }
            }
        }
        s.bass = bass.clamp(0, 1000) as f32 / 1000.0;
    });
}

/// what the equalizer offers, as Sound.java's info says Android's: "bands min max", the
/// centres, the presets' names, "bass space", each band's level now, the preset in use
pub fn eq_info() -> String {
    let s = SOUND.lock().unwrap().clone();
    let centres: Vec<String> = BANDS.iter().map(|b| (*b as i64).to_string()).collect();
    let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
    let levels: Vec<String> = s.levels.iter().map(|l| ((l * 100.0).round() as i64).to_string()).collect();
    format!("10 -1200 1200\n{}\n{}\n1 0\n{}\n-1", centres.join(","), names.join("\t"), levels.join(","))
}

// ---- a song being read

struct Deck {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    frames: Option<u64>,
    buf: Option<SampleBuffer<f32>>,
    /// decoded and not handed out yet: left and right in turn
    ready: Vec<f32>,
    at: usize,
    /// frames handed out since its start (or since where it was sought to)
    played: u64,
    ended: bool,
    /// its levelling, in dB
    gain_db: f32,
    /// its sound in a few characters ("FLAC 24/192", "AAC 128k")
    sound: String,
}

impl Deck {
    fn open(url: &str) -> Option<Deck> {
        let src = crate::viz::media_of(url)?;
        let mss = MediaSourceStream::new(src, Default::default());
        let probed = symphonia::default::get_probe().format(&Hint::new(), mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default()).ok()?;
        let format = probed.format;
        let track = format.default_track()?.clone();
        let decoder = crate::opus::codecs().make(&track.codec_params, &DecoderOptions::default()).ok()?;
        let rate = track.codec_params.sample_rate?;
        let p = &track.codec_params;
        use symphonia::core::codecs as c;
        let codec = match p.codec {
            c::CODEC_TYPE_FLAC => "FLAC",
            c::CODEC_TYPE_ALAC => "ALAC",
            c::CODEC_TYPE_MP3 => "MP3",
            c::CODEC_TYPE_AAC => "AAC",
            c::CODEC_TYPE_VORBIS => "Vorbis",
            c::CODEC_TYPE_OPUS => "Opus",
            c::CODEC_TYPE_WAVPACK => "WavPack",
            t if p.bits_per_sample.is_some() && t != c::CODEC_TYPE_NULL => "PCM",
            _ => "",
        };
        // a compressed one: its size over its length, how many bits a second it takes
        let size = if url.starts_with('/') { std::fs::metadata(url).map(|m| m.len()).ok() } else { crate::proxy::audio_of(url).map(|a| a.size) };
        let secs = p.n_frames.filter(|f| *f > 0).map(|f| f as f64 / rate as f64).filter(|s| *s > 1.0);
        let kbps = size.zip(secs).map(|(bytes, secs)| (bytes as f64 * 8.0 / secs / 1000.0).round() as u32);
        let sound = nekozame_tunes_core::track::sound_words(codec, p.bits_per_sample, rate, kbps, p.channels.map(|ch| ch.count() as u32).unwrap_or(2));
        let mut d = Deck { format, decoder, track: track.id, rate, frames: track.codec_params.n_frames.filter(|f| *f > 0), buf: None, ready: Vec::new(), at: 0, played: 0, ended: false, gain_db: 0.0, sound };
        // (a first piece decoded: a file that can't be is known now, not once it's on)
        d.fill();
        if d.ended && d.ready.is_empty() {
            return None;
        }
        Some(d)
    }

    fn duration(&self) -> f64 {
        self.frames.map(|f| f as f64 / self.rate as f64).unwrap_or(0.0)
    }

    /// one more piece decoded, as two channels
    fn fill(&mut self) {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => {
                    self.ended = true;
                    return;
                }
            };
            if packet.track_id() != self.track {
                continue;
            }
            let Ok(decoded) = self.decoder.decode(&packet) else { continue };
            let ch = decoded.spec().channels.count().max(1);
            let spec = *decoded.spec();
            let cap = decoded.capacity();
            let b = self.buf.get_or_insert_with(|| SampleBuffer::new(cap as u64, spec));
            if b.capacity() < cap {
                *b = SampleBuffer::new(cap as u64, spec);
            }
            b.copy_interleaved_ref(decoded);
            if self.at > 0 {
                self.ready.drain(..self.at);
                self.at = 0;
            }
            for c in b.samples().chunks_exact(ch) {
                match ch {
                    1 => self.ready.extend_from_slice(&[c[0], c[0]]),
                    2 => self.ready.extend_from_slice(c),
                    // more than two (front left and right, centre, low, the backs): folded to
                    // two as ITU-R BS.775 has it, the low channel left out
                    _ => {
                        let centre = c.get(2).copied().unwrap_or(0.0) * std::f32::consts::FRAC_1_SQRT_2;
                        let (bl, br) = (c.get(4).copied().unwrap_or(0.0), c.get(5).copied().unwrap_or(0.0));
                        self.ready.push(c[0] + centre + bl * std::f32::consts::FRAC_1_SQRT_2);
                        self.ready.push(c[1] + centre + br * std::f32::consts::FRAC_1_SQRT_2);
                    }
                }
            }
            return;
        }
    }

    /// up to out.len() / 2 frames into `out`: how many came (fewer: the song's end)
    fn read(&mut self, out: &mut [f32]) -> usize {
        let mut n = 0;
        while n < out.len() {
            if self.at >= self.ready.len() {
                if self.ended {
                    break;
                }
                self.fill();
                continue;
            }
            let take = (out.len() - n).min(self.ready.len() - self.at);
            out[n..n + take].copy_from_slice(&self.ready[self.at..self.at + take]);
            self.at += take;
            n += take;
        }
        self.played += (n / 2) as u64;
        n / 2
    }

    /// how many frames are left, when the file says how long it is
    fn left(&self) -> Option<u64> {
        self.frames.map(|f| f.saturating_sub(self.played))
    }

    /// to this place: where it really is now, in seconds
    fn seek(&mut self, secs: f64) -> f64 {
        let to = SeekTo::Time { time: Time::from(secs.max(0.0)), track_id: Some(self.track) };
        let at = match self.format.seek(SeekMode::Accurate, to) {
            Ok(s) => s.actual_ts as f64 / self.rate as f64,
            Err(_) => {
                // nothing to jump by (a stream put together from pieces, with no index): read
                // on to the place when it's ahead; a place behind stays where it is
                let mut skip = ((secs - self.played as f64 / self.rate as f64).max(0.0) * self.rate as f64) as u64 * 2;
                while skip > 0 {
                    let have = (self.ready.len() - self.at) as u64;
                    let take = have.min(skip) as usize;
                    self.at += take;
                    self.played += (take / 2) as u64;
                    skip -= take as u64;
                    if skip > 0 {
                        if self.ended {
                            break;
                        }
                        self.fill();
                    }
                }
                return self.played as f64 / self.rate as f64;
            }
        };
        self.decoder.reset();
        self.ready.clear();
        self.at = 0;
        self.ended = false;
        self.played = (at * self.rate as f64) as u64;
        at
    }
}

// ---- the sound's way out

/// a filter of two poles and two zeros, its sums kept in 64 bits (each channel's own)
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    /// a bell at `hz`, `db` up or down, an octave wide (the Audio EQ Cookbook's)
    fn peak(hz: f64, db: f64, rate: f64) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * std::f64::consts::PI * hz / rate;
        let alpha = w.sin() / (2.0 * std::f64::consts::SQRT_2);
        let a0 = 1.0 + alpha / a;
        Biquad { b: [(1.0 + alpha * a) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * a) / a0], a: [-2.0 * w.cos() / a0, (1.0 - alpha / a) / a0], z: [[0.0; 2]; 2] }
    }

    /// everything under `hz` lifted by `db` (the Cookbook's low shelf)
    fn low_shelf(hz: f64, db: f64, rate: f64) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * std::f64::consts::PI * hz / rate;
        let (cos, alpha) = (w.cos(), w.sin() / 2.0 * std::f64::consts::SQRT_2);
        let beta = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos + beta;
        Biquad {
            b: [a * ((a + 1.0) - (a - 1.0) * cos + beta) / a0, 2.0 * a * ((a - 1.0) - (a + 1.0) * cos) / a0, a * ((a + 1.0) - (a - 1.0) * cos - beta) / a0],
            a: [-2.0 * ((a - 1.0) + (a + 1.0) * cos) / a0, ((a + 1.0) + (a - 1.0) * cos - beta) / a0],
            z: [[0.0; 2]; 2],
        }
    }

    /// a bell at `hz`, `db` up or down, as wide as `q` says (the Cookbook's peaking EQ)
    fn peak_q(hz: f64, db: f64, q: f64, rate: f64) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * std::f64::consts::PI * hz / rate;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Biquad { b: [(1.0 + alpha * a) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * a) / a0], a: [-2.0 * w.cos() / a0, (1.0 - alpha / a) / a0], z: [[0.0; 2]; 2] }
    }

    /// a shelf with its Q: everything under `hz` (`low`) or over it moved by `db` (the
    /// Cookbook's low and high shelves)
    fn shelf(low: bool, hz: f64, db: f64, q: f64, rate: f64) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * std::f64::consts::PI * hz / rate;
        let cos = w.cos();
        let beta = 2.0 * a.sqrt() * w.sin() / (2.0 * q);
        // (the high shelf is the low one with the cosine's sign turned)
        let k = if low { 1.0 } else { -1.0 };
        let a0 = (a + 1.0) + k * (a - 1.0) * cos + beta;
        Biquad {
            b: [a * ((a + 1.0) - k * (a - 1.0) * cos + beta) / a0, k * 2.0 * a * ((a - 1.0) - k * (a + 1.0) * cos) / a0, a * ((a + 1.0) - k * (a - 1.0) * cos - beta) / a0],
            a: [k * -2.0 * ((a - 1.0) + k * (a + 1.0) * cos) / a0, ((a + 1.0) + k * (a - 1.0) * cos - beta) / a0],
            z: [[0.0; 2]; 2],
        }
    }

    #[inline]
    fn run(&mut self, c: usize, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[c][0];
        self.z[c][0] = self.b[1] * x - self.a[0] * y + self.z[c][1];
        self.z[c][1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// how far ahead the limiter looks, in frames
const AHEAD: usize = 96;

struct Chain {
    version: u64,
    rate: u32,
    sound: Sound,
    filters: Vec<Biquad>,
    space: Option<nekozame_tunes_core::space::Space>,
    surround: Option<nekozame_tunes_core::surround::Surround>,
    /// everything at rest: the samples pass as they are
    plain: bool,
    lin: f32,
    /// the limiter: what it holds back, its gain now
    held: VecDeque<[f32; 2]>,
    gain: f32,
}

impl Chain {
    fn new() -> Chain {
        Chain { version: 0, rate: 0, sound: Sound::new(), filters: Vec::new(), space: None, surround: None, plain: true, lin: 1.0, held: VecDeque::new(), gain: 1.0 }
    }

    fn refresh(&mut self, rate: u32) {
        let s = SOUND.lock().unwrap().clone();
        if s.version == self.version && rate == self.rate {
            return;
        }
        let same_filters = rate == self.rate && s.eq_on == self.sound.eq_on && s.levels == self.sound.levels && s.bass == self.sound.bass && s.correction == self.sound.correction;
        if !same_filters {
            // (the filters' sums kept when only their gains moved: no click)
            let old = std::mem::take(&mut self.filters);
            if let Some((_, filters)) = &s.correction {
                for (kind, hz, db, q) in filters.iter().filter(|f| f.1 < rate as f64 * 0.45) {
                    self.filters.push(match kind {
                        0 => Biquad::peak_q(*hz, *db, *q, rate as f64),
                        k => Biquad::shelf(*k == 1, *hz, *db, *q, rate as f64),
                    });
                }
            }
            if s.eq_on {
                for (i, hz) in BANDS.iter().enumerate() {
                    if s.levels[i].abs() > 0.01 && *hz < rate as f64 * 0.45 {
                        self.filters.push(Biquad::peak(*hz, s.levels[i] as f64, rate as f64));
                    }
                }
                if s.bass > 0.001 {
                    self.filters.push(Biquad::low_shelf(110.0, s.bass as f64 * 9.0, rate as f64));
                }
            }
            if old.len() == self.filters.len() && rate == self.rate {
                for (f, o) in self.filters.iter_mut().zip(old.iter()) {
                    f.z = o.z;
                }
            }
        }
        if rate != self.rate || s.surround != self.sound.surround {
            self.surround = (s.surround > 0.0 && CHANNELS.load(Ordering::Relaxed) != 6).then(|| nekozame_tunes_core::surround::Surround::new(rate, s.surround));
        }
        if rate != self.rate || s.space != self.sound.space {
            use nekozame_tunes_core::space::Space;
            match (&mut self.space, &s.space, &self.sound.space) {
                // (the same room, more or less of it: it keeps ringing)
                (Some(room), Some(new), Some(old)) if rate == self.rate && Space::same_room(new, old) => room.tune(new),
                _ => self.space = s.space.as_ref().and_then(|set| Space::new(rate, set)),
            }
        }
        let db = if s.eq_on { s.preamp_db } else { 0.0 } + s.correction.as_ref().map(|c| c.0).unwrap_or(0.0);
        self.lin = 10f32.powf(db / 20.0);
        self.plain = self.filters.is_empty() && db.abs() < 0.001 && s.balance.abs() < 0.001 && !s.mono && self.space.is_none() && self.surround.is_none();
        if self.plain {
            self.held.clear();
            self.gain = 1.0;
        }
        self.version = s.version;
        self.rate = rate;
        self.sound = s;
    }

    /// the frames in `io` (left and right in turn) through the preamp, the equalizer, mono, the
    /// balance and the limiter: how many frames are in `io` after (the limiter holds a few
    /// back at the start)
    fn run(&mut self, io: &mut Vec<f32>) {
        if self.plain {
            // (peaks over full scale from the levelling or a crossfade: brought under it)
            for v in io.iter_mut() {
                if v.abs() > 1.0 {
                    *v = v.clamp(-1.0, 1.0);
                }
            }
            return;
        }
        let (left, right) = (if self.sound.balance > 0.0 { 1.0 - self.sound.balance } else { 1.0 }, if self.sound.balance < 0.0 { 1.0 + self.sound.balance } else { 1.0 });
        let release = (-1.0 / (0.25 * self.rate.max(1) as f32)).exp();
        let mut out = Vec::with_capacity(io.len());
        for f in io.chunks_exact(2) {
            let (mut l, mut r) = ((f[0] * self.lin) as f64, (f[1] * self.lin) as f64);
            for q in self.filters.iter_mut() {
                l = q.run(0, l);
                r = q.run(1, r);
            }
            if self.sound.mono {
                let m = (l + r) * 0.5;
                l = m;
                r = m;
            }
            let (mut l, mut r) = (l as f32, r as f32);
            if let Some(surround) = &mut self.surround {
                (l, r) = surround.run(l, r);
            }
            if let Some(space) = &mut self.space {
                (l, r) = space.run(l, r);
            }
            // (the balance last: it's the ears', after the surround and the room)
            let (l, r) = (l * left, r * right);
            // the limiter: the gain falls ahead of a peak that would clip (it sees it coming
            // AHEAD frames before it leaves), and rises again slowly after
            let peak = l.abs().max(r.abs());
            let want = if peak > 0.98 { 0.98 / peak } else { 1.0 };
            self.held.push_back([l, r]);
            if want < self.gain {
                self.gain += (want - self.gain) * (4.0 / AHEAD as f32).min(1.0);
                // (and never less than what the loudest sample held needs once it leaves)
                let need = self.held.iter().fold(0f32, |m, s| m.max(s[0].abs()).max(s[1].abs()));
                if need * self.gain > 0.98 && need > 0.0 {
                    self.gain = self.gain.min(0.98 / need + (self.gain - 0.98 / need) * 0.5);
                }
            } else {
                self.gain = want + (self.gain - want) * release;
            }
            if self.held.len() > AHEAD {
                let s = self.held.pop_front().unwrap();
                out.push((s[0] * self.gain).clamp(-1.0, 1.0));
                out.push((s[1] * self.gain).clamp(-1.0, 1.0));
            }
        }
        *io = out;
    }

    /// what the limiter still holds, at a song's end with nothing after it
    fn rest(&mut self) -> Vec<f32> {
        self.held.drain(..).flat_map(|s| [(s[0] * self.gain).clamp(-1.0, 1.0), (s[1] * self.gain).clamp(-1.0, 1.0)]).collect()
    }
}

/// Android's AudioTrack, through Bridge's hifi* calls, from the engine's own thread
struct Out<'a> {
    env: jni::JNIEnv<'a>,
    bridge: GlobalRef,
    array: GlobalRef,
    room: usize,
    rate: u32,
    /// 2, or 6 with a 5.1 output connected and asked for
    channels: usize,
    upmix: Option<nekozame_tunes_core::surround::Upmix>,
}

impl Out<'_> {
    fn class(&self) -> &JClass<'_> {
        <&JClass>::from(self.bridge.as_obj())
    }

    fn call(&mut self, name: &str) {
        let bridge = self.bridge.clone();
        let _ = self.env.call_static_method(<&JClass>::from(bridge.as_obj()), name, "()V", &[]);
        self.clear();
    }

    fn clear(&mut self) {
        if self.env.exception_check().unwrap_or(false) {
            let _ = self.env.exception_clear();
        }
    }

    fn open(&mut self, rate: u32) -> bool {
        let bridge = self.bridge.clone();
        // six channels when asked for and something connected takes them; two otherwise
        let mut want = 2;
        if SOUND.lock().unwrap().multi {
            let most = self.env.call_static_method(<&JClass>::from(bridge.as_obj()), "hifiMaxChannels", "()I", &[]).and_then(|v| v.i()).unwrap_or(2);
            self.clear();
            if most >= 6 {
                want = 6;
            }
        }
        if self.rate == rate && self.channels == want {
            self.call("hifiFlush");
            return true;
        }
        let mut ok = false;
        for ch in if want == 6 { vec![6, 2] } else { vec![2] } {
            ok = self.env.call_static_method(<&JClass>::from(bridge.as_obj()), "hifiOpen", "(II)Z", &[JValue::Int(rate as i32), JValue::Int(ch as i32)]).and_then(|v| v.z()).unwrap_or(false);
            self.clear();
            if ok {
                self.channels = ch;
                break;
            }
        }
        self.rate = if ok { rate } else { 0 };
        self.upmix = (ok && self.channels == 6).then(|| nekozame_tunes_core::surround::Upmix::new(rate));
        // (whole frames in each piece written)
        self.room = CHUNK * 2 / self.channels.max(2) * self.channels.max(2);
        RATE.store(self.rate, Ordering::Relaxed);
        CHANNELS.store(if ok { self.channels as u32 } else { 0 }, Ordering::Relaxed);
        ok
    }

    /// samples written (it waits for room): false when the track is gone
    fn write(&mut self, data: &[f32]) -> bool {
        // (a 5.1 output: each stereo frame spread over its six speakers)
        let spread: Vec<f32>;
        let data = match &mut self.upmix {
            Some(u) => {
                spread = data.chunks_exact(2).flat_map(|f| u.run(f[0], f[1])).collect();
                &spread[..]
            }
            None => data,
        };
        let (bridge, array) = (self.bridge.clone(), self.array.clone());
        for piece in data.chunks(self.room) {
            let arr = <&JFloatArray>::from(array.as_obj());
            if self.env.set_float_array_region(arr, 0, piece).is_err() {
                self.clear();
                return false;
            }
            let n = self.env.call_static_method(<&JClass>::from(bridge.as_obj()), "hifiWrite", "([FI)I", &[JValue::Object(array.as_obj()), JValue::Int(piece.len() as i32)]).and_then(|v| v.i()).unwrap_or(-1);
            self.clear();
            if n < 0 {
                return false;
            }
        }
        true
    }

    fn head(&mut self) -> u64 {
        let bridge = self.bridge.clone();
        let h = self.env.call_static_method(<&JClass>::from(bridge.as_obj()), "hifiHead", "()J", &[]).and_then(|v| v.j()).unwrap_or(0);
        self.clear();
        h.max(0) as u64
    }

    fn speed(&mut self, v: f32) {
        let bridge = self.bridge.clone();
        let _ = self.env.call_static_method(<&JClass>::from(bridge.as_obj()), "hifiSpeed", "(F)V", &[JValue::Float(v)]);
        self.clear();
    }

    fn tell(&mut self, s: crate::java::State) {
        let bridge = self.bridge.clone();
        let _ = self.env.call_static_method(
            <&JClass>::from(bridge.as_obj()),
            "engineState",
            "(ZZJJ)V",
            &[JValue::Bool(s.playing as u8), JValue::Bool(s.loading as u8), JValue::Long((s.position * 1000.0) as i64), JValue::Long((s.duration * 1000.0) as i64)],
        );
        self.clear();
    }

    fn song(&mut self, m: &Meta) {
        let bridge = self.bridge.clone();
        let r = (|| -> jni::errors::Result<()> {
            let args = [self.env.new_string(&m.title)?, self.env.new_string(&m.artist)?, self.env.new_string(&m.album)?];
            self.env.call_static_method(
                <&JClass>::from(bridge.as_obj()),
                "engineSong",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&args[0]), JValue::Object(&args[1]), JValue::Object(&args[2])],
            )?;
            Ok(())
        })();
        let _ = r;
        self.clear();
    }
}

/// frames decoded and written at a time (about a twentieth of a second: the engine answers
/// within that)
const CHUNK: usize = 2048;

/// the engine's thread: it takes what's asked, and while a song plays it decodes and writes
fn run(rx: Receiver<Cmd>, tx: Sender<Cmd>) {
    let Some((vm, bridge)) = crate::java::handles() else { return };
    let Ok(mut env) = vm.attach_current_thread_permanently() else { return };
    // (the sound's own thread: ahead of the screen's work, so a busy phone doesn't cut the song)
    let _ = env.call_static_method("android/os/Process", "setThreadPriority", "(I)V", &[jni::objects::JValue::Int(-16)]);
    let _ = env.exception_clear();
    let Ok(array) = env.new_float_array((CHUNK * 2) as i32).and_then(|a| env.new_global_ref(a)) else { return };
    let _ = env.exception_clear();
    let mut out = Out { env, bridge, array, room: CHUNK * 2, rate: 0, channels: 2, upmix: None };
    let _ = out.class();

    let mut cur: Option<Box<Deck>> = None;
    let mut next: Option<(Box<Deck>, Meta, f32)> = None;
    let mut chain = Chain::new();
    let mut token = 0u64;
    // which asking the song on is (see WANTED)
    let mut asking = 0u64;
    let mut playing = false;
    let mut loading = false;
    // frames written since the track was opened or emptied; the song's place when none were
    let (mut written, mut base) = (0u64, 0i64);
    let mut duration = 0.0f64;
    // the next song's first frame is this far into what's written: once it's heard, it's on
    let mut coming: Option<(u64, i64, f64, Meta)> = None;
    // the crossfade under way: where (in frames written) the next song began
    let mut fading: Option<u64> = None;
    // the last song's end is written: waiting to hear it out
    let mut ending = false;
    let mut speed = 1.0f32;
    let mut told = Instant::now() - Duration::from_secs(1);
    let mut last = crate::java::State::default();
    let (mut a, mut b) = (vec![0f32; CHUNK * 2], vec![0f32; CHUNK * 2]);

    loop {
        let cmd = if playing && cur.is_some() && !ending { rx.try_recv().ok() } else { rx.recv_timeout(Duration::from_millis(if playing { 20 } else { 200 })).ok() };
        match cmd {
            Some(Cmd::Play(m, n)) => {
                token += 1;
                asking = n;
                out.call("hifiPause");
                out.call("hifiFlush");
                (cur, next, coming, fading, ending) = (None, None, None, None, false);
                (written, base, duration, playing, loading) = (0, 0, 0.0, false, true);
                chain.held.clear();
                let (tx, t) = (tx.clone(), token);
                std::thread::spawn(move || {
                    let deck = Deck::open(&m.url).map(Box::new);
                    let _ = tx.send(Cmd::Opened(t, deck, m, n));
                });
            }
            Some(Cmd::Opened(t, deck, m, n)) if t == token => {
                loading = false;
                match deck {
                    Some(mut d) if out.open(d.rate) => {
                        *SOUND_NOW.lock().unwrap() = d.sound.clone();
                        d.gain_db = SOUND.lock().unwrap().gain_db;
                        duration = d.duration();
                        cur = Some(d);
                        (written, base, playing) = (0, 0, true);
                        out.speed(speed);
                        out.call("hifiStart");
                    }
                    // not the engine's to play: Android's player takes it (when it's still
                    // the song asked for)
                    _ => {
                        crate::java::hand_over(n, &m.url, &m.title, &m.artist, &m.album, m.live);
                    }
                }
            }
            Some(Cmd::Opened(..)) => {}
            Some(Cmd::Preload(m, gain)) => {
                next = None;
                let (tx, t) = (tx.clone(), token);
                std::thread::spawn(move || {
                    if let Some(d) = Deck::open(&m.url) {
                        let _ = tx.send(Cmd::NextReady(t, Box::new(d), m, gain));
                    }
                });
            }
            Some(Cmd::NextReady(t, mut d, m, gain)) => {
                if t == token && cur.is_some() && fading.is_none() && coming.is_none() {
                    d.gain_db = gain;
                    next = Some((d, m, gain));
                }
            }
            Some(Cmd::DropNext) => {
                if fading.is_none() {
                    next = None;
                }
            }
            Some(Cmd::Toggle) | Some(Cmd::Pause) if cur.is_some() => {
                let pause = playing || matches!(cmd, Some(Cmd::Pause));
                if pause && playing {
                    playing = false;
                    out.call("hifiPause");
                } else if !pause {
                    playing = true;
                    out.call("hifiStart");
                }
            }
            Some(Cmd::Toggle) | Some(Cmd::Pause) => {}
            Some(Cmd::Resume) => {
                if cur.is_some() && !playing {
                    playing = true;
                    out.call("hifiStart");
                }
            }
            Some(Cmd::Seek(secs)) => {
                if let Some(d) = cur.as_mut() {
                    // (a crossfade or a song to come let go: this song again, from there)
                    if fading.take().is_some() || coming.take().is_some() {
                        next = None;
                    }
                    // (a file that doesn't say how long it is, a stream joined from pieces:
                    // the place asked for as it is, not held to a length of nothing)
                    let at = d.seek(if duration > 0.0 { secs.min((duration - 0.5).max(0.0)) } else { secs.max(0.0) });
                    out.call("hifiPause");
                    out.call("hifiFlush");
                    chain.held.clear();
                    (written, base, ending) = (0, (at * d.rate as f64) as i64, false);
                    if playing {
                        out.call("hifiStart");
                    }
                }
            }
            Some(Cmd::Stop) => {
                token += 1;
                out.call("hifiClose");
                out.rate = 0;
                (cur, next, coming, fading, ending) = (None, None, None, None, false);
                (playing, loading, written, base, duration) = (false, false, 0, 0, 0.0);
                *STATE.lock().unwrap() = crate::java::State::default();
            }
            None => {}
        }

        // the sound as set (and the speed, which is the track's own)
        if let Some(d) = cur.as_ref() {
            chain.refresh(d.rate);
            if chain.sound.speed != speed {
                speed = chain.sound.speed;
                out.speed(speed);
            }
        }

        // a chunk more, while a song plays
        if playing && !ending && let Some(d) = cur.as_mut() {
            let rate = d.rate;
            // (the levelling of the song on follows what's set: the app sets it as it's known)
            if fading.is_none() && coming.is_none() {
                d.gain_db = chain.sound.gain_db;
            }
            let fade_frames = chain.sound.crossfade_ms as u64 * rate as u64 / 1000;
            let mate = next.as_ref().is_some_and(|n| n.0.rate == rate);
            if fading.is_none() && mate && fade_frames > 0 && d.left().is_some_and(|l| l <= fade_frames) {
                fading = Some(written);
            }
            let lin = |db: f32| 10f32.powf(db / 20.0);
            let n = d.read(&mut a);
            let g = lin(d.gain_db);
            if g != 1.0 {
                a[..n * 2].iter_mut().for_each(|v| *v *= g);
            }
            let mut frames = n;
            let mut over = n < CHUNK;
            if let (Some(_), Some((nd, _, _))) = (fading, next.as_mut()) {
                // the crossfade: this song down as the next comes up, by how much of it is left
                let left = d.left().unwrap_or(0) + n as u64;
                let m = nd.read(&mut b[..CHUNK * 2]);
                let ng = lin(nd.gain_db);
                for i in 0..m.max(n) {
                    let f = if fade_frames == 0 { 1.0 } else { 1.0 - (left.saturating_sub(i as u64)) as f32 / fade_frames as f32 }.clamp(0.0, 1.0);
                    for c in 0..2 {
                        let old = if i < n { a[i * 2 + c] * (1.0 - f) } else { 0.0 };
                        let new = if i < m { b[i * 2 + c] * ng * f } else { 0.0 };
                        a[i * 2 + c] = old + new;
                    }
                }
                frames = m.max(n);
                over = n < CHUNK;
            } else if over && mate && fade_frames == 0 {
                // no gap: the next song's first samples right after this one's last
                if let Some((nd, _, _)) = next.as_mut() {
                    let m = nd.read(&mut a[n * 2..]);
                    let ng = lin(nd.gain_db);
                    if ng != 1.0 {
                        a[n * 2..(n + m) * 2].iter_mut().for_each(|v| *v *= ng);
                    }
                    frames = n + m;
                }
            }
            let boundary = written + n as u64;
            let mut block: Vec<f32> = a[..frames * 2].to_vec();
            chain.run(&mut block);
            if over && next.is_none() {
                block.extend(chain.rest());
            }
            if !block.is_empty() && !out.write(&block) {
                tell(asking, Event::Failed);
                playing = false;
                cur = None;
                continue;
            }
            written += (block.len() / 2) as u64;
            if over {
                match next.take() {
                    // the next song is in the same stream already (or fading in): it's the
                    // one read from now; it's "on" once its first frame is heard
                    Some((nd, m, _)) if nd.rate == rate => {
                        let began = fading.take().unwrap_or(boundary);
                        coming = Some((if fade_frames > 0 { written } else { boundary }, -(began as i64), nd.duration(), m));
                        *SOUND_NOW.lock().unwrap() = nd.sound.clone();
                        cur = Some(nd);
                    }
                    // another rate: this one heard out first, then a new track at that rate
                    other => {
                        next = other;
                        ending = true;
                    }
                }
            }
        }

        let head = if cur.is_some() { out.head() } else { 0 };
        // the next song's first frame was heard: it's the song on
        if let Some((at, new_base, d, m)) = coming.as_ref()
            && head >= *at
        {
            base = *new_base;
            duration = *d;
            out.song(m);
            coming = None;
            tell(asking, Event::Advanced);
        }
        // the last frame was heard
        if ending && head + 64 >= written {
            ending = false;
            match next.take() {
                Some((nd, m, _)) if out.open(nd.rate) => {
                    *SOUND_NOW.lock().unwrap() = nd.sound.clone();
                    duration = nd.duration();
                    cur = Some(nd);
                    (written, base) = (0, 0);
                    chain.held.clear();
                    out.speed(speed);
                    out.call("hifiStart");
                    out.song(&m);
                    tell(asking, Event::Advanced);
                }
                _ => {
                    playing = false;
                    cur = None;
                    out.call("hifiPause");
                    tell(asking, Event::Ended);
                }
            }
        }

        let rate = cur.as_ref().map(|d| d.rate).unwrap_or(44100) as f64;
        let s = crate::java::State { position: ((base + head as i64).max(0) as f64 / rate).min(if duration > 0.0 { duration } else { f64::MAX }), duration, playing, loading };
        if active() || cur.is_some() {
            *STATE.lock().unwrap() = s;
        }
        if s.playing != last.playing || s.loading != last.loading || s.duration != last.duration || told.elapsed() > Duration::from_millis(900) {
            out.tell(s);
            told = Instant::now();
            last = s;
        }
    }
}
