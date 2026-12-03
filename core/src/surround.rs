//! Surround on headphones. The stereo sound is spread over five speakers that aren't there
//! (left and right in front at 30 degrees, a centre, two behind at 110), and each of them
//! reaches each ear the way the MIT KEMAR dummy head measured it (kemar.rs): later and duller
//! at the far ear. So the music is heard around the head and in front of it, not inside it.
//!
//! The spreading is a plain matrix, not a decoder of anyone's: what left and right share goes
//! to the centre, what they don't share (the room, the width) goes behind, a little late.

use crate::kemar;

/// one speaker's way to the two ears: what each ear gets of it
struct Way {
    near: Vec<f32>,
    far: Vec<f32>,
}

/// the measurement brought to the song's rate (it was taken at 44100 Hz)
fn at_rate(h: &[i16; 128], rate: u32) -> Vec<f32> {
    let step = 44100.0 / rate as f64;
    // (a very high rate: the same time kept, every other point of it; the sums stay payable)
    let n = ((128.0 / step) as usize).min(256);
    (0..n)
        .map(|i| {
            let x = i as f64 * step * (128.0 / step / n as f64);
            let (a, f) = (x as usize, x.fract());
            let v = |j: usize| h.get(j).map(|v| *v as f64 / 32768.0).unwrap_or(0.0);
            ((v(a) + (v(a + 1) - v(a)) * f) * step * (128.0 / step / n as f64)) as f32
        })
        .collect()
}

pub struct Surround {
    /// the centre, a front speaker, a rear one
    centre: Way,
    front: Way,
    rear: Way,
    /// what the five speakers played, newest last (each a ring)
    played: [Vec<f32>; 5],
    at: usize,
    len: usize,
    /// the rears' lateness
    late: [Vec<f32>; 2],
    late_at: usize,
    late_len: [usize; 2],
    /// the rears' highs taken off
    k: f32,
    low: [f32; 2],
    depth: f32,
}

impl Surround {
    /// `depth`: how much of it against the plain stereo, 0 to 1
    pub fn new(rate: u32, depth: f32) -> Surround {
        let rate = rate.max(8000);
        let way = |near: &[i16; 128], far: &[i16; 128]| Way { near: at_rate(near, rate), far: at_rate(far, rate) };
        let centre = way(&kemar::AZ0_L, &kemar::AZ0_R);
        // (measured on the right: its right ear is the near one)
        let front = way(&kemar::AZ30_R, &kemar::AZ30_L);
        let rear = way(&kemar::AZ110_R, &kemar::AZ110_L);
        let len = centre.near.len().max(front.near.len()).max(rear.near.len());
        let ms = |v: f32| (v * rate as f32 / 1000.0) as usize + 1;
        Surround {
            centre,
            front,
            rear,
            played: std::array::from_fn(|_| vec![0.0; len]),
            at: 0,
            len,
            late: [vec![0.0; ms(12.0) + 1], vec![0.0; ms(15.0) + 1]],
            late_at: 0,
            late_len: [ms(12.0), ms(15.0)],
            k: 1.0 - (-2.0 * std::f32::consts::PI * 7000.0 / rate as f32).exp(),
            low: [0.0; 2],
            depth: depth.clamp(0.0, 1.0),
        }
    }

    #[inline]
    fn heard(&self, speaker: usize, way: &[f32]) -> f32 {
        let ring = &self.played[speaker];
        let mut sum = 0.0;
        let mut i = self.at;
        for h in way {
            sum += ring[i] * h;
            i = if i == 0 { self.len - 1 } else { i - 1 };
        }
        sum
    }

    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        // the five speakers: what both sides share to the centre, the rest in front; what
        // they don't share behind, late and a little dull
        let (mid, side) = ((l + r) * 0.5, (l - r) * 0.5);
        let c = mid * 0.6;
        let (fl, fr) = (l - c * 0.5, r - c * 0.5);
        let mut back = [0f32; 2];
        for (i, v) in [side, -side].into_iter().enumerate() {
            let n = self.late[i].len();
            self.late[i][self.late_at % n] = v;
            let was = self.late[i][(self.late_at + n - self.late_len[i].min(n - 1)) % n];
            self.low[i] += self.k * (was - self.low[i]);
            back[i] = self.low[i] * 0.7;
        }
        self.late_at = self.late_at.wrapping_add(1);
        self.at = (self.at + 1) % self.len;
        for (ring, v) in self.played.iter_mut().zip([c, fl, fr, back[0], back[1]]) {
            ring[self.at] = v;
        }
        // each ear: the centre, its own side's speakers the near way, the other side's the far
        let left = self.heard(0, &self.centre.near) + self.heard(1, &self.front.near) + self.heard(2, &self.front.far) + self.heard(3, &self.rear.near) + self.heard(4, &self.rear.far);
        let right = self.heard(0, &self.centre.far) + self.heard(2, &self.front.near) + self.heard(1, &self.front.far) + self.heard(4, &self.rear.near) + self.heard(3, &self.rear.far);
        // (the measured head is louder than plain stereo: brought back to about its level)
        let (left, right) = (left * 0.7, right * 0.7);
        (l + (left - l) * self.depth, r + (right - r) * self.depth)
    }
}

/// stereo spread over a real 5.1 set of speakers: the same plain matrix, each speaker's
/// sound given out as it is (front left, front right, centre, the bass speaker, back left,
/// back right: Android's order)
pub struct Upmix {
    late: [Vec<f32>; 2],
    at: usize,
    k_dull: f32,
    k_bass: f32,
    low: [f32; 2],
    bass: [f32; 2],
}

impl Upmix {
    pub fn new(rate: u32) -> Upmix {
        let rate = rate.max(8000) as f32;
        let ms = |v: f32| (v * rate / 1000.0) as usize + 1;
        let k = |hz: f32| 1.0 - (-2.0 * std::f32::consts::PI * hz / rate).exp();
        Upmix { late: [vec![0.0; ms(12.0)], vec![0.0; ms(15.0)]], at: 0, k_dull: k(7000.0), k_bass: k(110.0), low: [0.0; 2], bass: [0.0; 2] }
    }

    pub fn run(&mut self, l: f32, r: f32) -> [f32; 6] {
        let (mid, side) = ((l + r) * 0.5, (l - r) * 0.5);
        let c = mid * 0.6;
        let mut back = [0f32; 2];
        for (i, v) in [side, -side].into_iter().enumerate() {
            let n = self.late[i].len();
            // (read before it's written: what went in n frames ago)
            let was = self.late[i][self.at % n];
            self.late[i][self.at % n] = v;
            self.low[i] += self.k_dull * (was - self.low[i]);
            back[i] = self.low[i] * 0.7;
        }
        self.at = self.at.wrapping_add(1);
        // the bass speaker: what's under 110 Hz of both sides (two poles)
        self.bass[0] += self.k_bass * (mid - self.bass[0]);
        self.bass[1] += self.k_bass * (self.bass[0] - self.bass[1]);
        [l - c * 0.5, r - c * 0.5, c, self.bass[1] * 0.7, back[0], back[1]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize) -> Vec<f32> {
        let mut s = 12345u32;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 8) as f32 / 8388608.0 - 1.0
            })
            .collect()
    }

    fn loud(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn the_middle_stays_in_the_middle() {
        let mut s = Surround::new(44100, 1.0);
        for x in noise(4000) {
            let (l, r) = s.run(x * 0.3, x * 0.3);
            assert!((l - r).abs() < 1e-5);
        }
    }

    #[test]
    fn the_left_is_heard_on_the_left_and_a_little_on_the_right() {
        for rate in [44100, 48000, 96000, 192000] {
            let mut s = Surround::new(rate, 1.0);
            let (mut ls, mut rs) = (Vec::new(), Vec::new());
            for x in noise(20000) {
                let (l, r) = s.run(x * 0.3, 0.0);
                assert!(l.is_finite() && r.is_finite());
                ls.push(l);
                rs.push(r);
            }
            let (a, b) = (loud(&ls), loud(&rs));
            assert!(a > b * 1.3, "{rate}: left {a}, right {b}");
            // (the far ear hears it too: that's what puts it outside the head)
            assert!(b > a * 0.05, "{rate}: left {a}, right {b}");
            // about as loud as it came in (0.3 of the noise's 0.577)
            assert!(a > 0.08 && a < 0.4, "{rate}: {a}");
        }
    }

    #[test]
    fn six_speakers() {
        let mut u = Upmix::new(48000);
        // the same on both sides: nothing behind, the centre has it
        let mut back = 0f32;
        let mut centre = 0f32;
        for x in noise(8000) {
            let o = u.run(x * 0.3, x * 0.3);
            back = back.max(o[4].abs()).max(o[5].abs());
            centre = centre.max(o[2].abs());
        }
        assert!(back < 1e-6 && centre > 0.05);
        // one side only: it comes behind too
        let mut u = Upmix::new(48000);
        let mut back = 0f32;
        for x in noise(8000) {
            back = back.max(u.run(x * 0.3, 0.0)[4].abs());
        }
        assert!(back > 0.01);
    }

    #[test]
    fn none_of_it_is_the_plain_sound() {
        let mut s = Surround::new(44100, 0.0);
        let (l, r) = s.run(0.25, -0.5);
        assert_eq!((l, r), (0.25, -0.5));
    }
}
