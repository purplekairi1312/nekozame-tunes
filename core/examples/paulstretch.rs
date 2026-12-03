//! Paulstretch on a WAV file, as Audacity's effect runs it on a whole track: `paulstretch
//! in.wav out.wav [stretch factor] [time resolution]` (10 and 0.25, Audacity's own, when not
//! given). For comparing what this program makes with what his C++ makes of the same file.

use nekozame_tunes_core::paulstretch::ProcessOne;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("paulstretch in.wav out.wav [stretch] [window seconds]");
        std::process::exit(1);
    }
    let stretch: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let seconds: f64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0.25);
    let bytes = std::fs::read(&args[1]).expect("the file to read");
    // a plain WAV: its "fmt " and "data" pieces (16 bits, one or two channels)
    let (mut at, mut rate, mut channels, mut data) = (12, 44100u32, 2usize, &bytes[0..0]);
    while at + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
        match &bytes[at..at + 4] {
            b"fmt " => {
                channels = u16::from_le_bytes(body[2..4].try_into().unwrap()) as usize;
                rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            }
            b"data" => data = body,
            _ => {}
        }
        at += 8 + len + len % 2;
    }
    // smp=wavedata[1]*(1.0/32768.0); one channel is made two
    let mut smp = [Vec::new(), Vec::new()];
    for frame in data.chunks_exact(2 * channels) {
        for (c, side) in smp.iter_mut().enumerate() {
            let c = c.min(channels - 1);
            side.push(i16::from_le_bytes(frame[c * 2..c * 2 + 2].try_into().unwrap()) as f32 / 32768.0);
        }
    }
    let len = smp[0].len();
    // each channel by itself, as Audacity does each track
    let mut sides: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
    for (c, side) in sides.iter_mut().enumerate() {
        let mut one = ProcessOne::new(rate as f64, stretch as f32, seconds as f32, len).expect("a sound long enough for that time resolution");
        let mut get = |from: usize, n: usize| (from..from + n).map(|i| smp[c].get(i).copied().unwrap_or(0.0)).collect::<Vec<f32>>();
        while let Some(made) = one.turn(&mut get) {
            side.extend_from_slice(made);
        }
    }
    let mut out: Vec<i16> = Vec::with_capacity(sides[0].len() * 2);
    for i in 0..sides[0].len() {
        for side in &sides {
            out.push((side[i].clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    let mut wav = Vec::with_capacity(44 + out.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + out.len() as u32 * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(out.len() as u32 * 2).to_le_bytes());
    for v in out {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(&args[2], wav).expect("the file to write");
}
