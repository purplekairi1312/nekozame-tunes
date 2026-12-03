//! A song stretched out to many times its length without its pitch changing: Paulstretch, by
//! Nasca Octavian Paul. The stretching itself is the core's paulstretch.rs: his own C++ of
//! Audacity's Paulstretch effect, written again in Rust line for line. Here the song is read
//! from its own file once more in full (both channels, every sample), each channel is put
//! through it as Audacity puts each track, and what comes out is written as a WAV with no end
//! to the player through the proxy, as it plays.

use crate::viz::Spectrum;
use std::io::Write;
use std::sync::Arc;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// the song's sound as it's read: two channels, only what the window at hand needs kept
struct Song {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    buf: Option<SampleBuffer<f32>>,
    /// left and right, from sample `base` of the song on
    sides: [Vec<f32>; 2],
    base: usize,
    ended: bool,
    /// how many samples the song is, when its file says
    frames: Option<u64>,
    /// this many samples before the place last asked for are kept
    behind: usize,
}

impl Song {
    fn open(song: &Spectrum) -> Option<Song> {
        let src = song.open_again()?;
        let mss = MediaSourceStream::new(src, Default::default());
        let probed = symphonia::default::get_probe().format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default()).ok()?;
        let format = probed.format;
        let track = format.default_track()?.clone();
        let decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).ok()?;
        Some(Song { format, decoder, track: track.id, rate: track.codec_params.sample_rate.unwrap_or(44100), buf: None, sides: [Vec::new(), Vec::new()], base: 0, ended: false, frames: track.codec_params.n_frames.filter(|f| *f > 0), behind: 0 })
    }

    /// `n` samples of channel `c` from sample `from` on, zeros past the song's end (as
    /// Audacity's GetFloats gives); what's further back than `behind` is let go
    fn floats(&mut self, c: usize, from: usize, n: usize) -> Vec<f32> {
        while !self.ended && self.base + self.sides[0].len() < from + n {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => {
                    self.ended = true;
                    break;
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
            for c in b.samples().chunks(ch) {
                self.sides[0].push(c[0]);
                self.sides[1].push(if ch > 1 { c[1] } else { c[0] });
            }
        }
        let keep = from.saturating_sub(self.behind);
        // (a good piece at a time, not at every asking)
        if keep > self.base + 65536 {
            let drop = (keep - self.base).min(self.sides[0].len());
            for s in self.sides.iter_mut() {
                s.drain(..drop);
            }
            self.base += drop;
        }
        (from..from + n).map(|i| i.checked_sub(self.base).and_then(|i| self.sides[c].get(i)).copied().unwrap_or(0.0)).collect()
    }
}

/// the song stretched: `times` is Audacity's "Stretch Factor", `resolution` its "Time
/// Resolution" in seconds (0.25 is Audacity's own; longer ones smear more), `seconds` how long
/// the song is said to be (used when its file doesn't say). Written as it's made (a WAV, two
/// channels, 16 bits) until the song is through or the player lets go
pub fn stream(song: Arc<Spectrum>, times: f32, resolution: f32, seconds: f64, out: &mut dyn Write) -> std::io::Result<()> {
    let Some(mut sound) = Song::open(&song) else { return Ok(()) };
    let r = sound.rate;
    let len = sound.frames.map(|f| f as usize).unwrap_or((seconds * r as f64) as usize);
    let mut head = Vec::with_capacity(44);
    head.extend_from_slice(b"RIFF");
    head.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    head.extend_from_slice(b"WAVEfmt ");
    head.extend_from_slice(&16u32.to_le_bytes());
    head.extend_from_slice(&1u16.to_le_bytes());
    head.extend_from_slice(&2u16.to_le_bytes());
    head.extend_from_slice(&r.to_le_bytes());
    head.extend_from_slice(&(r * 4).to_le_bytes());
    head.extend_from_slice(&4u16.to_le_bytes());
    head.extend_from_slice(&16u16.to_le_bytes());
    head.extend_from_slice(b"data");
    head.extend_from_slice(&0xFFFF_FF00u32.to_le_bytes());
    out.write_all(&head)?;

    let make = || nekozame_tunes_core::paulstretch::ProcessOne::new(r as f64, times, resolution, len);
    // (a song too short for the time resolution: Audacity refuses it; nothing is played)
    let (Some(mut left), Some(mut right)) = (make(), make()) else { return Ok(()) };
    sound.behind = left.looks_back();
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        if song.stopped() {
            return Ok(());
        }
        let Some(l) = left.turn(&mut |from, n| sound.floats(0, from, n)).map(|m| m.to_vec()) else { return Ok(()) };
        let Some(r) = right.turn(&mut |from, n| sound.floats(1, from, n)) else { return Ok(()) };
        bytes.clear();
        for (a, b) in l.iter().zip(r.iter()) {
            bytes.extend_from_slice(&((a.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            bytes.extend_from_slice(&((b.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        out.write_all(&bytes)?;
    }
}
