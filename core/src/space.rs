//! Rooms for the sound: two kinds of reverb, both run on what's playing.
//!
//! `Ps1` is the PlayStation's own: the SPU's reverb formula and its preset tables (Room, the
//! Studios, Hall, the Echoes, Delay), as written down in Martin Korth's PSX specifications
//! ("SPU Reverb Formula", "SPU Reverb Examples"). The same sums on the same 16-bit buffer at
//! 22050 Hz, so it rings the way the console's did. Getting the song's rate down to that and
//! back is ours (the console's own filter isn't copied).
//!
//! `Room` is places: the I3DL2 environment presets (the numbers games gave their sound cards:
//! decay time, how fast the highs die, the first reflections and when they come, how dense and
//! diffuse the tail is), as OpenSL ES's header lists them. The reverb that plays those numbers
//! is our own (a feedback delay network), not Creative's EAX code: the numbers are theirs, the
//! sound is close to but not the same as a sound card's.
//!
//! `distance` moves the listener away from the music in either: the direct sound falls and
//! loses its highs, what the room gives back stays.

/// what's set, as the app keeps it
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Set {
    /// 0 none, 1 the PlayStation's, 2 places
    pub kind: u8,
    pub preset: usize,
    /// the mix: 0 the music alone, 1 the room alone, the two crossed between
    pub amount: f32,
    /// the room's size against the preset's own, 0.5 to 2
    pub size: f32,
    /// places: the decay against the preset's own, 0.3 to 3
    pub decay: f32,
    /// how far the music is, 0 (here) to 1
    pub distance: f32,
    /// the PlayStation's four, each on one part of its algorithm (as GameVerb's PSX page
    /// has them). `comb`: the early echo's delays against the preset's own, 0 to 1 (its size)
    #[serde(default = "one")]
    pub comb: f32,
    /// what the walls give back: -1 to 1, a half the console's own, under 0 turned over
    #[serde(default = "half")]
    pub fb: f32,
    /// the walls' dulling: 0 the preset's own, toward 1 duller, toward -1 brighter
    #[serde(default)]
    pub damp: f32,
    /// how much of each side's reflections goes to the other side: 0 to 1, 1 the console's own
    #[serde(default = "one")]
    pub cross: f32,
    /// before the room and after it: a low-pass (24 dB an octave), 0 to 1 from 200 Hz up to
    /// open (1: none)
    #[serde(default = "one")]
    pub pre: f32,
    #[serde(default = "one")]
    pub post: f32,
    /// everything at a console's sample rate: 11025, 22050, 32000, 44100 (0: as it is), with
    /// or without the filter that takes the harshness off
    #[serde(default)]
    pub rate: u32,
    #[serde(default = "yes")]
    pub smooth: bool,
    /// what goes in: 0 both sides, 1 their sum, 2 the left alone, 3 the right alone, 4 only
    /// what both share
    #[serde(default)]
    pub input: u8,
}

fn one() -> f32 {
    1.0
}

fn half() -> f32 {
    0.5
}

fn yes() -> bool {
    true
}

impl Default for Set {
    fn default() -> Set {
        Set { kind: 0, preset: 0, amount: 0.35, size: 1.0, decay: 1.0, distance: 0.0, comb: 1.0, fb: 0.5, damp: 0.0, cross: 1.0, pre: 1.0, post: 1.0, rate: 0, smooth: true, input: 0 }
    }
}

// ---------------------------------------------------------------------------------- the PS1

/// the SPU's presets: the name, the buffer's size in bytes, and its 32 registers in the
/// order of ports 1F801DC0h to 1F801DFEh
pub const PS1: [(&str, u32, [u16; 32]); 9] = [
    ("Room", 0x26C0, [0x007D, 0x005B, 0x6D80, 0x54B8, 0xBED0, 0x0000, 0x0000, 0xBA80, 0x5800, 0x5300, 0x04D6, 0x0333, 0x03F0, 0x0227, 0x0374, 0x01EF, 0x0334, 0x01B5, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x01B4, 0x0136, 0x00B8, 0x005C, 0x8000, 0x8000]),
    ("Studio Small", 0x1F40, [0x0033, 0x0025, 0x70F0, 0x4FA8, 0xBCE0, 0x4410, 0xC0F0, 0x9C00, 0x5280, 0x4EC0, 0x03E4, 0x031B, 0x03A4, 0x02AF, 0x0372, 0x0266, 0x031C, 0x025D, 0x025C, 0x018E, 0x022F, 0x0135, 0x01D2, 0x00B7, 0x018F, 0x00B5, 0x00B4, 0x0080, 0x004C, 0x0026, 0x8000, 0x8000]),
    ("Studio Medium", 0x4840, [0x00B1, 0x007F, 0x70F0, 0x4FA8, 0xBCE0, 0x4510, 0xBEF0, 0xB4C0, 0x5280, 0x4EC0, 0x0904, 0x076B, 0x0824, 0x065F, 0x07A2, 0x0616, 0x076C, 0x05ED, 0x05EC, 0x042E, 0x050F, 0x0305, 0x0462, 0x02B7, 0x042F, 0x0265, 0x0264, 0x01B2, 0x0100, 0x0080, 0x8000, 0x8000]),
    ("Studio Large", 0x6FE0, [0x00E3, 0x00A9, 0x6F60, 0x4FA8, 0xBCE0, 0x4510, 0xBEF0, 0xA680, 0x5680, 0x52C0, 0x0DFB, 0x0B58, 0x0D09, 0x0A3C, 0x0BD9, 0x0973, 0x0B59, 0x08DA, 0x08D9, 0x05E9, 0x07EC, 0x04B0, 0x06EF, 0x03D2, 0x05EA, 0x031D, 0x031C, 0x0238, 0x0154, 0x00AA, 0x8000, 0x8000]),
    ("Hall", 0xADE0, [0x01A5, 0x0139, 0x6000, 0x5000, 0x4C00, 0xB800, 0xBC00, 0xC000, 0x6000, 0x5C00, 0x15BA, 0x11BB, 0x14C2, 0x10BD, 0x11BC, 0x0DC1, 0x11C0, 0x0DC3, 0x0DC0, 0x09C1, 0x0BC4, 0x07C1, 0x0A00, 0x06CD, 0x09C2, 0x05C1, 0x05C0, 0x041A, 0x0274, 0x013A, 0x8000, 0x8000]),
    ("Half Echo", 0x3C00, [0x0017, 0x0013, 0x70F0, 0x4FA8, 0xBCE0, 0x4510, 0xBEF0, 0x8500, 0x5F80, 0x54C0, 0x0371, 0x02AF, 0x02E5, 0x01DF, 0x02B0, 0x01D7, 0x0358, 0x026A, 0x01D6, 0x011E, 0x012D, 0x00B1, 0x011F, 0x0059, 0x01A0, 0x00E3, 0x0058, 0x0040, 0x0028, 0x0014, 0x8000, 0x8000]),
    ("Space Echo", 0xF6C0, [0x033D, 0x0231, 0x7E00, 0x5000, 0xB400, 0xB000, 0x4C00, 0xB000, 0x6000, 0x5400, 0x1ED6, 0x1A31, 0x1D14, 0x183B, 0x1BC2, 0x16B2, 0x1A32, 0x15EF, 0x15EE, 0x1055, 0x1334, 0x0F2D, 0x11F6, 0x0C5D, 0x1056, 0x0AE1, 0x0AE0, 0x07A2, 0x0464, 0x0232, 0x8000, 0x8000]),
    ("Echo", 0x18040, [0x0001, 0x0001, 0x7FFF, 0x7FFF, 0x0000, 0x0000, 0x0000, 0x8100, 0x0000, 0x0000, 0x1FFF, 0x0FFF, 0x1005, 0x0005, 0x0000, 0x0000, 0x1005, 0x0005, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x1004, 0x1002, 0x0004, 0x0002, 0x8000, 0x8000]),
    ("Delay", 0x18040, [0x0001, 0x0001, 0x7FFF, 0x7FFF, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x1FFF, 0x0FFF, 0x1005, 0x0005, 0x0000, 0x0000, 0x1005, 0x0005, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x1004, 0x1002, 0x0004, 0x0002, 0x8000, 0x8000]),
];

// the registers' places
const D_APF1: usize = 0;
const D_APF2: usize = 1;
const V_IIR: usize = 2;
const V_COMB1: usize = 3;
const V_WALL: usize = 7;
const V_APF1: usize = 8;
const V_APF2: usize = 9;
const M_LSAME: usize = 10;
const M_RSAME: usize = 11;
const M_LCOMB1: usize = 12;
const M_RCOMB1: usize = 13;
const M_LCOMB2: usize = 14;
const M_RCOMB2: usize = 15;
const D_LSAME: usize = 16;
const D_RSAME: usize = 17;
const M_LDIFF: usize = 18;
const M_RDIFF: usize = 19;
const M_LCOMB3: usize = 20;
const M_RCOMB3: usize = 21;
const M_LCOMB4: usize = 22;
const M_RCOMB4: usize = 23;
const D_LDIFF: usize = 24;
const D_RDIFF: usize = 25;
const M_LAPF1: usize = 26;
const M_RAPF1: usize = 27;
const M_LAPF2: usize = 28;
const M_RAPF2: usize = 29;
const V_LIN: usize = 30;
const V_RIN: usize = 31;

/// the SPU's reverb itself: its buffer and registers, one step each 22050 Hz cycle
pub struct Spu {
    buf: Vec<i16>,
    at: usize,
    /// the volumes as they are (signed 16 bits), the addresses in samples
    r: [i32; 32],
    /// the walls' reflection for what crosses to the other side (vWALL, by the width)
    cross: i32,
}

fn sat(v: i32) -> i16 {
    v.clamp(-0x8000, 0x7FFF) as i16
}

impl Spu {
    /// the console's own numbers
    pub fn new(preset: usize) -> Spu {
        Spu::tuned(preset, 1.0, 0.5, 0.0, 1.0)
    }

    /// with its four parts moved (see `Set`): the early echo's delays (`comb`), what the walls
    /// give back (`fb`), their dulling (`damp`), and how much crosses sides (`cross`)
    pub fn tuned(preset: usize, comb: f32, fb: f32, damp: f32, cross: f32) -> Spu {
        let (_, bytes, regs) = PS1[preset.min(PS1.len() - 1)];
        let mut r = [0i32; 32];
        for (i, v) in regs.iter().enumerate() {
            let volume = (V_IIR..=V_APF2).contains(&i) || i >= V_LIN;
            // (an address counts 8 bytes: 4 samples of 16 bits)
            r[i] = if volume { *v as i16 as i32 } else { (*v as i32 * 4).max(1) };
        }
        // the size: each comb filter's delay. The buffer moves on a sample each cycle, so what
        // is written at one address is read at a lower one that many cycles later: a comb's
        // delay is how far it reads under the address its sound was written at (the nearest
        // one over it). That distance is what's scaled, shorter for a smaller room
        let written = [r[M_LSAME], r[M_RSAME], r[M_LDIFF], r[M_RDIFF], r[M_LAPF1], r[M_RAPF1], r[M_LAPF2], r[M_RAPF2]];
        for m in [M_LCOMB1, M_RCOMB1, M_LCOMB2, M_RCOMB2, M_LCOMB3, M_RCOMB3, M_LCOMB4, M_RCOMB4] {
            if let Some(from) = written.iter().copied().filter(|w| *w >= r[m]).min() {
                let delay = (((from - r[m]) as f32 * comb.clamp(0.02, 1.0)) as i32).max(1);
                r[m] = (from - delay).max(1);
            }
        }
        // the feedback: the walls give back up to twice the console's own, never more than all
        r[V_WALL] = ((r[V_WALL] as f32 * fb.clamp(-1.0, 1.0) * 2.0) as i32).clamp(-0x7FFF, 0x7FFF);
        // the damping: the preset's own number (how much of each new sound gets into the
        // walls' filter) made smaller, duller, or brought toward all of it, brighter
        let iir = r[V_IIR] as f32;
        let d = damp.clamp(-1.0, 1.0);
        r[V_IIR] = (if d >= 0.0 { iir * (1.0 - 0.85 * d) } else { iir + (32767.0 * iir.signum() - iir) * -d }) as i32;
        r[V_IIR] = r[V_IIR].clamp(-0x7FFF, 0x7FFF);
        let cross = (r[V_WALL] as f32 * cross.clamp(0.0, 1.0)) as i32;
        Spu { buf: vec![0; (bytes as usize / 2).max(16)], at: 0, r, cross }
    }

    #[inline]
    fn rd(&self, a: i32) -> i32 {
        let len = self.buf.len() as i32;
        self.buf[(self.at as i32 + a).rem_euclid(len) as usize] as i32
    }

    #[inline]
    fn wr(&mut self, a: i32, v: i32) {
        let len = self.buf.len() as i32;
        let i = (self.at as i32 + a).rem_euclid(len) as usize;
        self.buf[i] = sat(v);
    }

    /// one cycle: what came in (16 bits a side), what the room gives back
    pub fn step(&mut self, left: i32, right: i32) -> (i32, i32) {
        let r = self.r;
        let lin = (r[V_LIN] * left) >> 15;
        let rin = (r[V_RIN] * right) >> 15;
        // the same side's reflection, and the other side's
        for (m, d, x, wall) in [(M_LSAME, D_LSAME, lin, r[V_WALL]), (M_RSAME, D_RSAME, rin, r[V_WALL]), (M_LDIFF, D_RDIFF, lin, self.cross), (M_RDIFF, D_LDIFF, rin, self.cross)] {
            let before = self.rd(r[m] - 1);
            let v = (((x + ((self.rd(r[d]) * wall) >> 15) - before) * r[V_IIR]) >> 15) + before;
            self.wr(r[m], v);
        }
        // the early echo: four combs
        let mut out = [0i32; 2];
        for (side, combs) in [[M_LCOMB1, M_LCOMB2, M_LCOMB3, M_LCOMB4], [M_RCOMB1, M_RCOMB2, M_RCOMB3, M_RCOMB4]].iter().enumerate() {
            for (i, m) in combs.iter().enumerate() {
                out[side] += (r[V_COMB1 + i] * self.rd(r[*m])) >> 15;
            }
        }
        // the late reverb: two all-pass filters
        for (v, d, ms) in [(V_APF1, D_APF1, [M_LAPF1, M_RAPF1]), (V_APF2, D_APF2, [M_LAPF2, M_RAPF2])] {
            for side in 0..2 {
                let o = out[side] - ((r[v] * self.rd(r[ms[side]] - r[d])) >> 15);
                self.wr(r[ms[side]], o);
                out[side] = ((sat(o) as i32 * r[v]) >> 15) + self.rd(r[ms[side]] - r[d]);
            }
        }
        self.at = (self.at + 1) % self.buf.len();
        (out[0].clamp(-0x8000, 0x7FFF), out[1].clamp(-0x8000, 0x7FFF))
    }
}

/// the SPU's reverb on sound at any rate: brought down to 22050 Hz for it, and back
pub struct Ps1 {
    spu: Spu,
    /// how far into the SPU's next cycle
    phase: f64,
    step: f64,
    /// low-pass: two poles in, two out, each side
    k: f32,
    low_in: [[f32; 2]; 2],
    low_out: [[f32; 2]; 2],
    before: [f32; 2],
    now: [f32; 2],
}

impl Ps1 {
    pub fn new(rate: u32, preset: usize) -> Ps1 {
        Ps1::with(rate, Spu::new(preset))
    }

    pub fn with(rate: u32, spu: Spu) -> Ps1 {
        let rate = rate.max(8000) as f64;
        Ps1 {
            spu,
            phase: 0.0,
            step: 22050.0 / rate,
            // (under half of 22050 Hz, or of the song's own rate when that's lower)
            k: (1.0 - (-2.0 * std::f64::consts::PI * 9000.0f64.min(rate * 0.4) / rate).exp()) as f32,
            low_in: [[0.0; 2]; 2],
            low_out: [[0.0; 2]; 2],
            before: [0.0; 2],
            now: [0.0; 2],
        }
    }

    /// what the room gives back for this frame
    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let x = [l, r];
        for c in 0..2 {
            self.low_in[c][0] += self.k * (x[c] - self.low_in[c][0]);
            self.low_in[c][1] += self.k * (self.low_in[c][0] - self.low_in[c][1]);
        }
        self.phase += self.step;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            let (a, b) = self.spu.step((self.low_in[0][1].clamp(-1.0, 1.0) * 32767.0) as i32, (self.low_in[1][1].clamp(-1.0, 1.0) * 32767.0) as i32);
            self.before = self.now;
            self.now = [a as f32 / 32768.0, b as f32 / 32768.0];
        }
        let f = self.phase as f32;
        let mut out = [0.0; 2];
        for c in 0..2 {
            let v = self.before[c] + (self.now[c] - self.before[c]) * f;
            self.low_out[c][0] += self.k * (v - self.low_out[c][0]);
            self.low_out[c][1] += self.k * (self.low_out[c][0] - self.low_out[c][1]);
            out[c] = self.low_out[c][1];
        }
        (out[0], out[1])
    }
}

// ------------------------------------------------------------------------------------ places

/// the I3DL2 environment presets, in OpenSL ES's order of fields: the room's level and its
/// highs' (millibels), the decay time (ms), the highs' decay against it (thousandths), the
/// reflections' level (mB) and delay (ms), the late reverb's level (mB) and delay (ms), the
/// diffusion and the density (thousandths). -32768 is "none".
pub const PLACES: [(&str, [i32; 10]); 29] = [
    ("Generic", [-1000, -100, 1490, 830, -2602, 7, 200, 11, 1000, 1000]),
    ("Padded cell", [-1000, -6000, 170, 100, -1204, 1, 207, 2, 1000, 1000]),
    ("Room", [-1000, -454, 400, 830, -1646, 2, 53, 3, 1000, 1000]),
    ("Bathroom", [-1000, -1200, 1490, 540, -370, 7, 1030, 11, 1000, 600]),
    ("Living room", [-1000, -6000, 500, 100, -1376, 3, -1104, 4, 1000, 1000]),
    ("Stone room", [-1000, -300, 2310, 640, -711, 12, 83, 17, 1000, 1000]),
    ("Auditorium", [-1000, -476, 4320, 590, -789, 20, -289, 30, 1000, 1000]),
    ("Concert hall", [-1000, -500, 3920, 700, -1230, 20, -2, 29, 1000, 1000]),
    ("Cave", [-1000, 0, 2910, 1300, -602, 15, -302, 22, 1000, 1000]),
    ("Arena", [-1000, -698, 7240, 330, -1166, 20, 16, 30, 1000, 1000]),
    ("Hangar", [-1000, -1000, 10050, 230, -602, 20, 198, 30, 1000, 1000]),
    ("Carpeted hallway", [-1000, -4000, 300, 100, -1831, 2, -1630, 30, 1000, 1000]),
    ("Hallway", [-1000, -300, 1490, 590, -1219, 7, 441, 11, 1000, 1000]),
    ("Stone corridor", [-1000, -237, 2700, 790, -1214, 13, 395, 20, 1000, 1000]),
    ("Alley", [-1000, -270, 1490, 860, -1204, 7, -4, 11, 1000, 1000]),
    ("Forest", [-1000, -3300, 1490, 540, -2560, 162, -613, 88, 790, 1000]),
    ("City", [-1000, -800, 1490, 670, -2273, 7, -2217, 11, 500, 1000]),
    ("Mountains", [-1000, -2500, 1490, 210, -2780, 300, -2014, 100, 270, 1000]),
    ("Quarry", [-1000, -1000, 1490, 830, -32768, 61, 500, 25, 1000, 1000]),
    ("Plain", [-1000, -2000, 1490, 500, -2466, 179, -2514, 100, 210, 1000]),
    ("Parking lot", [-1000, 0, 1650, 1500, -1363, 8, -1153, 12, 1000, 1000]),
    ("Sewer pipe", [-1000, -1000, 2810, 140, 429, 14, 648, 21, 800, 600]),
    ("Underwater", [-1000, -4000, 1490, 100, -449, 7, 1700, 11, 1000, 1000]),
    ("Small room", [-1000, -600, 1100, 830, -400, 5, 500, 10, 1000, 1000]),
    ("Medium room", [-1000, -600, 1300, 830, -1000, 20, -200, 20, 1000, 1000]),
    ("Large room", [-1000, -600, 1500, 830, -1600, 5, -1000, 40, 1000, 1000]),
    ("Medium hall", [-1000, -600, 1800, 700, -1300, 15, -800, 30, 1000, 1000]),
    ("Large hall", [-1000, -600, 1800, 700, -2000, 30, -1400, 60, 1000, 1000]),
    ("Plate", [-1000, -200, 1300, 900, 0, 2, 0, 10, 1000, 750]),
];

fn millibels(mb: i32) -> f32 {
    if mb <= -9600 { 0.0 } else { 10f32.powf(mb as f32 / 2000.0) }
}

struct Line {
    buf: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(len: usize) -> Line {
        Line { buf: vec![0.0; len.max(2)], at: 0 }
    }
    #[inline]
    fn read(&self, back: usize) -> f32 {
        let len = self.buf.len();
        self.buf[(self.at + len - back.clamp(1, len - 1)) % len]
    }
    #[inline]
    fn write(&mut self, v: f32) {
        self.buf[self.at] = v;
        self.at = (self.at + 1) % self.buf.len();
    }
}

/// the late reverb's delays, in ms at size 1: none a multiple of another
const LATE_MS: [f32; 8] = [29.7, 37.1, 41.1, 43.7, 47.9, 53.3, 59.3, 61.7];
/// the reflections: when each comes after the first (ms), how strong, and on which side more
const TAPS: [(f32, f32, f32); 6] = [(0.0, 1.0, -0.6), (3.1, 0.82, 0.7), (7.3, 0.7, -0.3), (11.9, 0.6, 0.5), (17.3, 0.5, -0.8), (23.9, 0.42, 0.9)];

/// a place: the first reflections off its walls, then its tail (eight delays feeding each
/// other, each losing what the decay time says, the highs faster)
pub struct Room {
    early: [Line; 2],
    taps: [(usize, f32, f32); 6],
    early_gain: f32,
    /// the tail's own wait after the reflections
    wait: [Line; 2],
    wait_len: usize,
    diffusers: Vec<(Line, usize, f32)>,
    lines: Vec<Line>,
    lens: [usize; 8],
    gains: [f32; 8],
    damps: [f32; 8],
    lows: [f32; 8],
    late_gain: f32,
    room_gain: f32,
    /// the room's highs: how much of what's over 5 kHz goes in
    highs: f32,
    k_highs: f32,
    low_in: [f32; 2],
}

impl Room {
    pub fn new(rate: u32, preset: usize, size: f32, decay: f32) -> Room {
        let p = PLACES[preset.min(PLACES.len() - 1)].1;
        let rate_f = rate.max(8000) as f32;
        let size = size.clamp(0.25, 4.0);
        let ms = |v: f32| ((v * rate_f / 1000.0) as usize).max(1);
        let decay_s = (p[2] as f32 / 1000.0 * decay.clamp(0.1, 10.0)).clamp(0.1, 30.0);
        let hf_ratio = (p[3] as f32 / 1000.0).clamp(0.1, 2.0);
        let (diffusion, density) = (p[8] as f32 / 1000.0, p[9] as f32 / 1000.0);
        // a thin room's echoes are further apart
        let spread = size * (1.6 - 0.6 * density);
        let mut lens = [0usize; 8];
        let (mut gains, mut damps) = ([0f32; 8], [0f32; 8]);
        for i in 0..8 {
            lens[i] = ms(LATE_MS[i] * spread);
            // -60 dB after the decay time: each pass loses its share of it
            let g = 10f32.powf(-3.0 * lens[i] as f32 / (decay_s * rate_f));
            gains[i] = g;
            // the highs gone sooner (Jot's absorbing filter: one pole)
            damps[i] = if hf_ratio < 1.0 { ((10f32.ln() / 4.0) * g.log10() * (1.0 - 1.0 / (hf_ratio * hf_ratio))).clamp(0.0, 0.95) } else { 0.0 };
        }
        let first = ms(p[5] as f32 * size);
        let mut taps = [(0usize, 0f32, 0f32); 6];
        for (i, (after, gain, side)) in TAPS.iter().enumerate() {
            taps[i] = (first + ms(after * size), *gain, *side);
        }
        let diffusers = [4.7f32, 7.9, 12.1, 2.9].iter().map(|d| (Line::new(ms(*d * size.sqrt()) + 2), ms(*d * size.sqrt()), 0.62 * diffusion)).collect();
        let wait_len = ms(p[7] as f32 * size);
        Room {
            early: [Line::new(taps[5].0 + 4), Line::new(taps[5].0 + 4)],
            taps,
            early_gain: millibels(p[4]) * 0.5,
            wait: [Line::new(wait_len + 4), Line::new(wait_len + 4)],
            wait_len,
            diffusers,
            lines: lens.iter().map(|l| Line::new(*l + 2)).collect(),
            lens,
            gains,
            damps,
            lows: [0.0; 8],
            // (a long tail piles up: brought to about the same loudness whatever the decay)
            late_gain: millibels(p[6]).min(4.0) * 0.25 / decay_s.sqrt().max(0.5),
            room_gain: millibels(p[0]) * 3.0,
            highs: millibels(p[1]),
            k_highs: 1.0 - (-2.0 * std::f32::consts::PI * 5000.0 / rate_f).exp(),
            low_in: [0.0; 2],
        }
    }

    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let x = [l, r];
        let mut x_in = [0f32; 2];
        for c in 0..2 {
            self.low_in[c] += self.k_highs * (x[c] - self.low_in[c]);
            x_in[c] = self.low_in[c] + self.highs * (x[c] - self.low_in[c]);
            self.early[c].write(x_in[c]);
        }
        // the first reflections: each wall's, more on its own side
        let mut early = [0f32; 2];
        for (back, gain, side) in self.taps {
            let (a, b) = (self.early[0].read(back), self.early[1].read(back));
            let mono = (a + b) * 0.5;
            early[0] += gain * (a * 0.5 + mono * 0.5) * (1.0 - side.max(0.0));
            early[1] += gain * (b * 0.5 + mono * 0.5) * (1.0 + side.min(0.0));
        }
        // the tail: what came in, after its wait, smeared, into the eight delays
        self.wait[0].write(x_in[0]);
        self.wait[1].write(x_in[1]);
        let mut feed = [self.wait[0].read(self.wait_len), self.wait[1].read(self.wait_len)];
        let both = (feed[0] + feed[1]) * 0.5;
        let mut smeared = both;
        for (line, len, g) in self.diffusers.iter_mut() {
            let was = line.read(*len);
            let v = smeared + was * *g;
            line.write(v);
            smeared = was - v * *g;
        }
        feed = [smeared + (feed[0] - both) * 0.5, smeared + (feed[1] - both) * 0.5];
        let mut outs = [0f32; 8];
        let mut sum = 0.0;
        for i in 0..8 {
            let v = self.lines[i].read(self.lens[i]);
            self.lows[i] = v * (1.0 - self.damps[i]) + self.lows[i] * self.damps[i];
            outs[i] = self.lows[i] * self.gains[i];
            sum += outs[i];
        }
        // (each delay gets the others' sound turned round: Householder's mix, nothing lost)
        let turn = sum * 0.25;
        for i in 0..8 {
            self.lines[i].write(outs[i] - turn + feed[i % 2]);
        }
        let late = [outs[0] - outs[2] + outs[4] - outs[6], outs[1] - outs[3] + outs[5] - outs[7]];
        (
            self.room_gain * (early[0] * self.early_gain + late[0] * self.late_gain),
            self.room_gain * (early[1] * self.early_gain + late[1] * self.late_gain),
        )
    }
}

// ------------------------------------------------------------------------- around the room

/// a low-pass of two poles (two of them one after the other: 24 dB an octave), each side's own
#[derive(Clone, Copy, Default)]
struct Pole2 {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
}

impl Pole2 {
    fn low(hz: f32, q: f32, rate: f32) -> Pole2 {
        let w = 2.0 * std::f32::consts::PI * (hz / rate).min(0.49);
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        let a0 = 1.0 + alpha;
        Pole2 { b: [(1.0 - cos) / 2.0 / a0, (1.0 - cos) / a0, (1.0 - cos) / 2.0 / a0], a: [-2.0 * cos / a0, (1.0 - alpha) / a0], z: [[0.0; 2]; 2] }
    }
    #[inline]
    fn run(&mut self, c: usize, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[c][0];
        self.z[c][0] = self.b[1] * x - self.a[0] * y + self.z[c][1];
        self.z[c][1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// a low-pass of four poles (Butterworth's), or none when it's open
struct Low4(Option<[Pole2; 2]>);

impl Low4 {
    /// `at`: 0 to 1, from 200 Hz up to 20 kHz; 1 (or over the song's own reach) is none
    fn new(at: f32, rate: f32) -> Low4 {
        let hz = 200.0 * 100f32.powf(at.clamp(0.0, 1.0));
        Low4((at < 0.995 && hz < rate * 0.45).then(|| [Pole2::low(hz, 0.5412, rate), Pole2::low(hz, 1.3066, rate)]))
    }
    #[inline]
    fn run(&mut self, c: usize, x: f32) -> f32 {
        match &mut self.0 {
            Some([a, b]) => b.run(c, a.run(c, x)),
            None => x,
        }
    }
}

/// what GameVerb has around its rooms, in its order: what goes in (both sides, their sum, one
/// side, what they share), a console's sample rate (each sample held until the next one of
/// that rate, with or without the filters that take the harshness off), a low-pass before the
/// room and one after it. The music itself goes through them too, not only the room's sound.
struct Around {
    input: u8,
    /// how far into the lower rate's next sample (none: the song's own rate)
    step: Option<f32>,
    phase: f32,
    held: [f32; 2],
    smooth: Option<[Low4; 2]>,
    pre: Low4,
    post: Low4,
}

impl Around {
    fn new(rate: u32, s: &Set) -> Around {
        let r = rate.max(8000) as f32;
        let lower = Some(s.rate as f32).filter(|v| *v >= 4000.0 && *v < r);
        // (the filter: under half the lower rate, as a number of the low-pass's own scale)
        let at = |hz: f32| (hz / 200.0).ln() / 100f32.ln();
        Around {
            input: s.input,
            step: lower.map(|v| v / r),
            phase: 1.0,
            held: [0.0; 2],
            smooth: lower.filter(|_| s.smooth).map(|v| [Low4::new(at(v * 0.45), r), Low4::new(at(v * 0.45), r)]),
            pre: Low4::new(s.pre, r),
            post: Low4::new(s.post, r),
        }
    }

    /// before the room
    #[inline]
    fn before(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut x = match self.input {
            1 => [(l + r) * 0.5; 2],
            2 => [l; 2],
            3 => [r; 2],
            // (what both sides share: the lesser of the two where they agree in sign)
            4 => [if l * r > 0.0 { l.abs().min(r.abs()) * l.signum() } else { 0.0 }; 2],
            _ => [l, r],
        };
        if let Some(step) = self.step {
            if let Some(f) = &mut self.smooth {
                x = [f[0].run(0, x[0]), f[0].run(1, x[1])];
            }
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.held = x;
            }
            x = self.held;
            if let Some(f) = &mut self.smooth {
                x = [f[1].run(0, x[0]), f[1].run(1, x[1])];
            }
        }
        (self.pre.run(0, x[0]), self.pre.run(1, x[1]))
    }

    /// after it
    #[inline]
    fn after(&mut self, l: f32, r: f32) -> (f32, f32) {
        (self.post.run(0, l), self.post.run(1, r))
    }
}

// ------------------------------------------------------------------------------- the whole

/// how loud each room comes back for steady sound going in, as measured (examples/
/// space_levels.rs), in the presets' order. The rooms differ twentyfold by their own numbers
/// (a padded cell or a plain gives almost nothing back); for music each is brought to the
/// same loudness here, so that every one of them is heard at the same Amount. Their character
/// (how long, how bright, how dense) is untouched; their level against each other is not the
/// presets' own any more.
const PS1_LEVELS: [f32; 9] = [0.396, 0.687, 0.550, 0.614, 0.509, 1.311, 0.673, 1.007, 0.435];
const PLACE_LEVELS: [f32; 29] = [
    0.582, 0.099, 0.328, 0.855, 0.077, 0.496, 0.333, 0.397, 0.495, 0.308, 0.362, 0.045, 0.625, 0.699, 0.449, 0.129, 0.042, 0.017, 0.594, 0.027, 0.193, 0.730, 0.322, 0.715, 0.332, 0.141, 0.180, 0.087,
    0.715,
];


enum Kind {
    Ps1(Box<Ps1>),
    Room(Box<Room>),
}

/// the room as set, on the sound at this rate: what's played, the room's own sound added
pub struct Space {
    kind: Kind,
    /// the room's loudness evened out (see PS1_LEVELS)
    even: f32,
    amount: f32,
    /// the direct sound's level, and how much its highs are kept
    dry: f32,
    k_far: f32,
    low: [f32; 2],
    far: f32,
    rate: u32,
    around: Around,
}

impl Space {
    /// none when nothing is set
    pub fn new(rate: u32, s: &Set) -> Option<Space> {
        let kind = match s.kind {
            1 => Kind::Ps1(Box::new(Ps1::with(rate, Spu::tuned(s.preset, s.comb, s.fb, s.damp, s.cross)))),
            2 => Kind::Room(Box::new(Room::new(rate, s.preset, s.size, s.decay))),
            _ => return None,
        };
        let level = match s.kind {
            1 => PS1_LEVELS[s.preset.min(PS1_LEVELS.len() - 1)],
            _ => PLACE_LEVELS[s.preset.min(PLACE_LEVELS.len() - 1)],
        };
        let mut space = Space { kind, even: 0.8 / level.max(0.01), amount: 0.0, dry: 1.0, k_far: 1.0, low: [0.0; 2], far: 0.0, rate: rate.max(8000), around: Around::new(rate, s) };
        space.tune(s);
        Some(space)
    }

    /// whether these settings are this same room (only how much of it and how far changed:
    /// `tune` is enough, the room keeps ringing)
    pub fn same_room(a: &Set, b: &Set) -> bool {
        a.kind == b.kind && a.preset == b.preset && a.size == b.size && a.decay == b.decay && a.comb == b.comb && a.fb == b.fb && a.damp == b.damp && a.cross == b.cross && a.rate == b.rate && a.smooth == b.smooth
    }

    /// how much of the room is heard, and how far the music is: set as it rings
    pub fn tune(&mut self, s: &Set) {
        let far = s.distance.clamp(0.0, 1.0);
        self.far = far;
        // (the low-passes and what goes in: set as it rings; the lower rate's own state kept)
        self.around.input = s.input;
        self.around.pre = Low4::new(s.pre, self.rate as f32);
        self.around.post = Low4::new(s.post, self.rate as f32);
        // the mix: as the room comes up the music itself goes down (at equal power: the whole
        // stays as loud), so the room takes the music's place and isn't laid over it
        let mix = s.amount.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
        self.amount = mix.sin() * self.even * (1.0 + 0.5 * far);
        // further off: the direct sound down to a quarter, its highs rolled off from 5 kHz
        self.dry = mix.cos() / (1.0 + 3.0 * far);
        self.k_far = 1.0 - (-2.0 * std::f32::consts::PI * (18000.0 - 13000.0 * far) / self.rate as f32).exp();
    }

    #[inline]
    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (l, r) = self.around.before(l, r);
        let (wl, wr) = match &mut self.kind {
            Kind::Ps1(p) => p.run(l, r),
            Kind::Room(p) => p.run(l, r),
        };
        let (mut dl, mut dr) = (l * self.dry, r * self.dry);
        if self.far > 0.0 {
            self.low[0] += self.k_far * (l - self.low[0]);
            self.low[1] += self.k_far * (r - self.low[1]);
            dl = self.low[0] * self.dry;
            dr = self.low[1] * self.dry;
        }
        self.around.after(dl + wl * self.amount, dr + wr * self.amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// how long after a click the sound is 60 dB under its loudest (seconds)
    fn ring(mut f: impl FnMut(f32, f32) -> (f32, f32), rate: usize, secs: usize, floor: f32) -> (f32, f32) {
        let n = rate * secs;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let x = if i < 8 { 0.5 } else { 0.0 };
            let (l, r) = f(x, x);
            assert!(l.is_finite() && r.is_finite());
            out.push(l.abs().max(r.abs()));
        }
        // loudness in 20 ms pieces
        let piece = rate / 50;
        let levels: Vec<f32> = out.chunks(piece).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
        let top = levels.iter().cloned().fold(0.0, f32::max);
        // (60 dB under, or what 16 bits leave: the SPU's sums end on a last bit that stays)
        let last = levels.iter().rposition(|v| *v > (top / 1000.0).max(floor)).unwrap_or(0);
        (top, last as f32 * 0.02)
    }

    #[test]
    fn the_ps1_rings_and_dies() {
        for (i, (name, _, _)) in PS1.iter().enumerate() {
            let mut p = Ps1::new(44100, i);
            let (top, secs) = ring(|l, r| p.run(l, r), 44100, 20, 0.0003);
            assert!(top > 0.0005, "{name} is silent");
            // (Chaos Echo is "almost infinite", as the specifications say)
            if *name != "Echo" {
                assert!(secs < 19.0, "{name} never dies: {secs}");
            }
            assert!(top <= 1.0, "{name} too loud: {top}");
        }
    }

    #[test]
    fn the_ps1_tuned() {
        // nothing moved: the console's own numbers, sample for sample
        let (mut a, mut b) = (Spu::new(4), Spu::tuned(4, 1.0, 0.5, 0.0, 1.0));
        for i in 0..20000 {
            let x = if i < 50 { 12000 } else { 0 };
            assert_eq!(a.step(x, -x), b.step(x, -x));
        }
        let ring = |mut s: Spu, right: bool| {
            let (mut last, mut top) = (0, 0);
            for i in 0..22050 * 20 {
                let x = if i < 50 { 12000 } else { 0 };
                // (into the left side only)
                let (l, r) = s.step(x, 0);
                let v = if right { r } else { l };
                top = top.max(v.abs());
                if v.abs() > 60 {
                    last = i;
                }
            }
            (last, top)
        };
        // more feedback rings longer; all the way up it still never grows
        assert!(ring(Spu::tuned(4, 1.0, 0.2, 0.0, 1.0), false).0 < ring(Spu::tuned(4, 1.0, 0.5, 0.0, 1.0), false).0);
        assert!(ring(Spu::tuned(4, 1.0, 1.0, 0.0, 1.0), false).1 <= 0x8000);
        assert!(ring(Spu::tuned(4, 1.0, -1.0, 0.0, 1.0), false).1 <= 0x8000);
        // no width: what went into the left side comes back less on the right
        assert!(ring(Spu::tuned(4, 1.0, 0.5, 0.0, 0.0), true).1 < ring(Spu::tuned(4, 1.0, 0.5, 0.0, 1.0), true).1);
        // the Delay preset: its echo comes sooner with a smaller size
        let first = |comb: f32| {
            let mut s = Spu::tuned(8, comb, 0.5, 0.0, 1.0);
            (0..40000).find(|i| s.step(if *i == 0 { 16000 } else { 0 }, 0).0.abs() > 1000).unwrap_or(0)
        };
        assert!(first(0.5) > 0 && first(0.5) < first(1.0));
    }

    #[test]
    fn around_the_room() {
        // open and at the song's own rate: nothing is touched
        let mut plain = Around::new(48000, &Set::default());
        assert_eq!(plain.before(0.3, -0.2), (0.3, -0.2));
        assert_eq!(plain.after(0.3, -0.2), (0.3, -0.2));
        // a console's rate: each sample held (11025 Hz in 44100: four of the same)
        let mut low = Around::new(44100, &Set { rate: 11025, smooth: false, ..Set::default() });
        let out: Vec<f32> = (0..16).map(|i| low.before(i as f32, 0.0).0).collect();
        assert!(out.windows(2).filter(|w| w[0] != w[1]).count() <= 4, "{out:?}");
        // the low-pass: a high tone nearly gone, a low one kept
        let tone = |hz: f32, at: f32| {
            let mut a = Around::new(48000, &Set { pre: at, ..Set::default() });
            let v: Vec<f32> = (0..9600).map(|i| a.before((i as f32 * hz * std::f32::consts::TAU / 48000.0).sin(), 0.0).0).collect();
            (v[4800..].iter().map(|x| x * x).sum::<f32>() / 4800.0).sqrt()
        };
        assert!(tone(8000.0, 0.5) < 0.02);
        assert!(tone(200.0, 0.5) > 0.6);
        // one side alone goes to both; their sum is their sum
        let mut left = Around::new(48000, &Set { input: 2, ..Set::default() });
        assert_eq!(left.before(0.4, -0.9), (0.4, 0.4));
    }

    #[test]
    fn the_ps1s_delay_is_one_echo() {
        // "Delay (one-shot echo)": nothing, then the click once more
        let mut s = Spu::new(8);
        let mut heard = Vec::new();
        for i in 0..40000 {
            let x = if i == 0 { 16000 } else { 0 };
            let (l, _) = s.step(x, x);
            if l.abs() > 1000 {
                heard.push(i);
            }
        }
        assert!(!heard.is_empty());
        assert!(heard[0] > 2000, "{heard:?}");
        assert!(heard.last().unwrap() - heard[0] < 8, "{heard:?}");
    }

    #[test]
    fn places_decay_as_their_numbers_say() {
        for (i, (name, p)) in PLACES.iter().enumerate() {
            let mut room = Room::new(48000, i, 1.0, 1.0);
            let want = p[2] as f32 / 1000.0;
            let (top, secs) = ring(|l, r| room.run(l, r), 48000, 30, 0.0);
            assert!(top > 0.00001 && top < 4.0, "{name}: {top}");
            assert!(secs < want * 2.0 + 0.6, "{name} rings {secs} s, its decay time is {want}");
            if p[6] > -1500 && want > 1.0 {
                assert!(secs > want * 0.35, "{name} rings only {secs} s, its decay time is {want}");
            }
        }
    }

    #[test]
    fn nothing_set_is_nothing() {
        assert!(Space::new(44100, &Set::default()).is_none());
        // no mix: the music as it is; the mix all the way: none of the music itself
        let mut none = Space::new(44100, &Set { kind: 1, amount: 0.0, ..Set::default() }).unwrap();
        assert_eq!(none.run(0.25, -0.5), (0.25, -0.5));
        let mut all = Space::new(44100, &Set { kind: 1, preset: 8, amount: 1.0, ..Set::default() }).unwrap();
        assert!(all.run(0.5, 0.5).0.abs() < 0.001);
        let mut s = Space::new(44100, &Set { kind: 2, distance: 1.0, ..Set::default() }).unwrap();
        let (l, _) = s.run(0.5, 0.5);
        assert!(l.abs() < 0.5);
        // every room about as loud as any other, at the same Amount
        let mut seed = 7u32;
        let noise: Vec<f32> = (0..48000 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                ((seed >> 8) as f32 / 8388608.0 - 1.0) * 0.25
            })
            .collect();
        for (kind, n) in [(1u8, PS1.len()), (2, PLACES.len())] {
            for preset in 0..n {
                let mut sp = Space::new(48000, &Set { kind, preset, amount: 1.0, ..Set::default() }).unwrap();
                // (the mix all the way: the room alone)
                let wet: Vec<f32> = noise.iter().map(|x| sp.run(*x, *x).0).collect();
                let level = (wet[96000..].iter().map(|v| v * v).sum::<f32>() / 96000.0).sqrt() / 0.1443;
                assert!(level > 0.45 && level < 1.4, "kind {kind} preset {preset}: {level}");
            }
        }
    }
}
