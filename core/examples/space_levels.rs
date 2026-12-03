//! How loud each room comes back for steady noise going in (the room's own sound alone,
//! against what went in): for setting the reverbs' levels by numbers.
use nekozame_tunes_core::space::{Ps1, Room, PLACES, PS1};

fn main() {
    let mut s = 12345u32;
    let noise: Vec<f32> = (0..48000 * 6)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 8) as f32 / 8388608.0 - 1.0) * 0.25
        })
        .collect();
    let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
    let dry = rms(&noise);
    for (i, p) in PS1.iter().enumerate() {
        let mut r = Ps1::new(48000, i);
        let wet: Vec<f32> = noise.iter().map(|x| r.run(*x, *x).0).collect();
        println!("ps1 {:16} {:.3}", p.0, rms(&wet[48000 * 3..]) / dry);
    }
    for (i, p) in PLACES.iter().enumerate() {
        let mut r = Room::new(48000, i, 1.0, 1.0);
        let wet: Vec<f32> = noise.iter().map(|x| r.run(*x, *x).0).collect();
        println!("place {:16} {:.3}", p.0, rms(&wet[48000 * 3..]) / dry);
    }
}
