//! Winamp's classic skins (.wsz: a zip of small pictures), for the player: Winamp's main window
//! drawn from the skin's own pieces as Winamp laid them out (275 by 116 pixels, shown as large
//! as the screen is wide), with the song's time, its name going by, the bars of its sound and
//! the buttons, which work. No skin comes with the app: they're the user's own files, or fetched
//! from the Winamp Skin Museum when picked (app.rs).
//!
//! The window is drawn here, on the window's own thread, from what the screens already know
//! (App's position, title, playing); a touch on it is answered here too and passed on as the
//! player's own callbacks.

use crate::motion::LIVE;
use crate::{App, AppWindow, Theme};
use image::RgbaImage;
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::io::Read;
use std::path::Path;
use std::time::Instant;

pub const W: u32 = 275;
pub const H: u32 = 116;

type Rgb = [u8; 3];

/// a skin's pieces (those it has: what's missing isn't drawn, main.bmp shows there)
pub struct Skin {
    main: RgbaImage,
    titlebar: Option<RgbaImage>,
    cbuttons: Option<RgbaImage>,
    numbers: Option<RgbaImage>,
    text: Option<RgbaImage>,
    playpaus: Option<RgbaImage>,
    posbar: Option<RgbaImage>,
    volume: Option<RgbaImage>,
    balance: Option<RgbaImage>,
    shufrep: Option<RgbaImage>,
    monoster: Option<RgbaImage>,
    pledit: Option<RgbaImage>,
    eqmain: Option<RgbaImage>,
    general: Option<RgbaImage>,
    /// the playlist's colours (pledit.txt): a line, the song on, the background, a picked line
    pub list: [Rgb; 4],
    /// the visualizer's colours (viscolor.txt): 2 to 17 the bars from the top down, 23 the peaks
    vis: [Rgb; 24],
    /// the colour the skin's letters are printed in (for names its letters can't write)
    pub ink: Rgb,
}

const VIS: [Rgb; 24] = [
    [0, 0, 0], [24, 33, 41], [239, 49, 16], [206, 41, 16], [214, 90, 0], [214, 102, 0], [214, 115, 0], [198, 123, 8],
    [222, 165, 24], [214, 181, 33], [189, 222, 41], [148, 222, 33], [41, 206, 16], [50, 190, 16], [57, 181, 16], [49, 156, 8],
    [41, 148, 0], [24, 132, 8], [255, 255, 255], [214, 214, 222], [181, 189, 189], [160, 170, 175], [148, 156, 165], [150, 150, 150],
];

fn hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    let n = u32::from_str_radix(s.get(..6)?, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// a skin file read: its pictures (whatever their names' capitals, wherever in the zip) and
/// its two text files
pub fn load(path: &Path) -> Result<Skin, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "Not a Winamp skin".to_string())?;
    let mut files: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
    for i in 0..zip.len() {
        let Ok(mut f) = zip.by_index(i) else { continue };
        let name = f.name().rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
        if !(name.ends_with(".bmp") || name.ends_with(".txt")) || f.size() > 8 << 20 {
            continue;
        }
        let mut bytes = Vec::new();
        if f.read_to_end(&mut bytes).is_ok() {
            files.entry(name).or_insert(bytes);
        }
    }
    let pic = |name: &str| files.get(name).and_then(|b| image::load_from_memory_with_format(b, image::ImageFormat::Bmp).ok()).map(|i| i.into_rgba8());
    let main = pic("main.bmp").ok_or("Not a Winamp skin")?;
    let text = pic("text.bmp");
    let mut list = [[0, 255, 0], [255, 255, 255], [0, 0, 0], [0, 0, 198]];
    if let Some(t) = files.get("pledit.txt") {
        for line in String::from_utf8_lossy(t).lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let at = match k.trim().to_lowercase().as_str() {
                "normal" => 0,
                "current" => 1,
                "normalbg" => 2,
                "selectedbg" => 3,
                _ => continue,
            };
            if let Some(c) = hex(v) {
                list[at] = c;
            }
        }
    }
    let mut vis = VIS;
    if let Some(t) = files.get("viscolor.txt") {
        for (at, line) in String::from_utf8_lossy(t).lines().take(24).enumerate() {
            let n: Vec<u8> = line.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).take(3).filter_map(|x| x.parse::<u32>().ok().map(|v| v.min(255) as u8)).collect();
            if n.len() == 3 {
                vis[at] = [n[0], n[1], n[2]];
            }
        }
    }
    // the letters' colour: in the first row of letters, the colour most seen is the ground, the
    // next the letters
    let ink = text
        .as_ref()
        .map(|t| {
            let mut seen: Vec<(Rgb, u32)> = Vec::new();
            for y in 0..6.min(t.height()) {
                for x in 0..130.min(t.width()) {
                    let p = t.get_pixel(x, y);
                    let c = [p[0], p[1], p[2]];
                    match seen.iter_mut().find(|(k, _)| *k == c) {
                        Some((_, n)) => *n += 1,
                        None => seen.push((c, 1)),
                    }
                }
            }
            seen.sort_by(|a, b| b.1.cmp(&a.1));
            seen.get(1).map(|(c, _)| *c).unwrap_or([0, 255, 0])
        })
        .unwrap_or([0, 255, 0]);
    Ok(Skin {
        main,
        titlebar: pic("titlebar.bmp"),
        cbuttons: pic("cbuttons.bmp"),
        numbers: pic("numbers.bmp").or_else(|| pic("nums_ex.bmp")),
        text,
        playpaus: pic("playpaus.bmp"),
        posbar: pic("posbar.bmp"),
        volume: pic("volume.bmp"),
        balance: pic("balance.bmp"),
        shufrep: pic("shufrep.bmp"),
        monoster: pic("monoster.bmp"),
        pledit: pic("pledit.bmp"),
        general: pic("gen.bmp").filter(|g| g.width() >= 178 && g.height() >= 86),
        eqmain: pic("eqmain.bmp").filter(|e| e.width() >= 275 && e.height() >= 292),
        list,
        vis,
        ink,
    })
}

/// a colour as someone who can't tell red from green (1) or blue from yellow (2) can still
/// tell it: what they'd lose of it moved into what they do see (the usual way: the colour as
/// their eyes take it, and the difference added back on the other channels)
fn told_apart(c: Rgb, kind: i32) -> Rgb {
    let [r, g, b] = [c[0] as f32, c[1] as f32, c[2] as f32];
    let l = 17.8824 * r + 43.5161 * g + 4.11935 * b;
    let m = 3.45565 * r + 27.1554 * g + 3.86714 * b;
    let s = 0.0299566 * r + 0.184309 * g + 1.46709 * b;
    let (l, m, s) = if kind == 2 { (l, m, -0.395913 * l + 0.801109 * m) } else { (l, 0.494207 * l + 1.24827 * s, s) };
    let seen = [0.0809444479 * l - 0.130504409 * m + 0.116721066 * s, -0.0102485335 * l + 0.0540193266 * m - 0.113614708 * s, -0.000365296938 * l - 0.00412161469 * m + 0.693511405 * s];
    let (er, eg, eb) = (r - seen[0], g - seen[1], b - seen[2]);
    let out = if kind == 2 { [r + 0.7 * eb, g + 0.7 * eb, b] } else { [r, g + 0.7 * er, b + 0.7 * er + eb * 0.0] };
    let _ = eg;
    out.map(|v| v.round().clamp(0.0, 255.0) as u8)
}

impl Skin {
    /// the skin as Settings' colours ask: for colour blindness (1 red-green, 2 blue-yellow)
    /// its colours moved to ones told apart, with high contrast (3) its list in black and
    /// white, inverted its negative; its pictures and its colours alike
    pub fn recolour(&mut self, inverted: bool, colours: i32) {
        if !inverted && !(1..=3).contains(&colours) {
            return;
        }
        let f = |c: Rgb| {
            let c = if colours == 1 || colours == 2 { told_apart(c, colours) } else { c };
            if inverted { [255 - c[0], 255 - c[1], 255 - c[2]] } else { c }
        };
        let mut pics: Vec<&mut RgbaImage> = vec![&mut self.main];
        for p in [&mut self.titlebar, &mut self.cbuttons, &mut self.numbers, &mut self.text, &mut self.playpaus, &mut self.posbar, &mut self.volume, &mut self.balance, &mut self.shufrep, &mut self.monoster, &mut self.pledit, &mut self.eqmain, &mut self.general] {
            if let Some(p) = p.as_mut() {
                pics.push(p);
            }
        }
        for img in pics {
            for p in img.pixels_mut() {
                let c = f([p[0], p[1], p[2]]);
                p.0 = [c[0], c[1], c[2], p[3]];
            }
        }
        self.list = self.list.map(f);
        self.vis = self.vis.map(f);
        self.ink = f(self.ink);
        if colours == 3 {
            // the list in black and white: the ground whichever it's nearer, the letters the other
            let dark = light(self.list[2]) < 0.5;
            let (ground, ink) = if dark { ([0, 0, 0], [255, 255, 255]) } else { ([255, 255, 255], [0, 0, 0]) };
            self.list = [ink, if dark { [255, 255, 0] } else { [0, 0, 160] }, ground, if dark { [70, 70, 70] } else { [200, 200, 200] }];
        }
    }
}

/// what the window shows
#[derive(Clone, Default, PartialEq)]
pub struct View {
    pub active: bool,
    pub playing: bool,
    /// the time, in whole seconds
    pub secs: u32,
    /// how far the song is, of the bar's 219 steps
    pub at: u32,
    pub title: String,
    /// how many letters the title has gone by
    pub going: usize,
    pub repeat: bool,
    pub shuffle: bool,
    /// the button held (BUTTONS' place), the bar's thumb held
    pub held: Option<usize>,
    pub seeking: bool,
    /// the song's thousands of bits a second and of samples a second (0: not known)
    pub kbps: u32,
    pub khz: u32,
    /// the screen on its side: the thin bar drawn, not the whole window
    pub side: bool,
    /// the phone's volume (0 to 27, the slider's steps) and the balance (-24 left to 24 right)
    pub volume: u32,
    pub balance: i32,
    /// which of the two is held (1 the volume, 2 the balance)
    pub sliding: u8,
    /// the equalizer's window shown under this one
    pub eq: bool,
    /// the bars' heights (0 to 15) and their peaks
    pub bars: [u8; 19],
    pub peaks: [u8; 19],
}

fn blit(to: &mut RgbaImage, from: &RgbaImage, sx: u32, sy: u32, w: u32, h: u32, dx: u32, dy: u32) {
    for y in 0..h {
        for x in 0..w {
            if sx + x < from.width() && sy + y < from.height() && dx + x < to.width() && dy + y < to.height() {
                to.put_pixel(dx + x, dy + y, *from.get_pixel(sx + x, sy + y));
            }
        }
    }
}

/// where a letter is in text.bmp (its column and row; each 5 by 6): Winamp's own layout
fn glyph(c: char) -> Option<(u32, u32)> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        'a'..='z' => (c as u32 - 'a' as u32, 0),
        '"' => (26, 0),
        '@' => (27, 0),
        ' ' => (30, 0),
        '0'..='9' => (c as u32 - '0' as u32, 1),
        '…' => (10, 1),
        '.' => (11, 1),
        ':' => (12, 1),
        '(' => (13, 1),
        ')' => (14, 1),
        '-' => (15, 1),
        '\'' => (16, 1),
        '!' => (17, 1),
        '_' => (18, 1),
        '+' => (19, 1),
        '\\' => (20, 1),
        '/' => (21, 1),
        '[' | '<' | '{' => (22, 1),
        ']' | '>' | '}' => (23, 1),
        '^' => (24, 1),
        '&' => (25, 1),
        '%' => (26, 1),
        ',' => (27, 1),
        '=' => (28, 1),
        '$' => (29, 1),
        '#' => (30, 1),
        'å' => (0, 2),
        'ö' => (1, 2),
        'ä' => (2, 2),
        '?' => (3, 2),
        '*' => (4, 2),
        _ => return None,
    })
}

/// a letter as the skin can write it: accents taken off, typographic marks made plain
fn plain(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'ø' | 'Ø' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        'Å' => 'å',
        'Ö' => 'ö',
        'Ä' => 'ä',
        '’' | '‘' | '`' | '´' => '\'',
        '“' | '”' | '«' | '»' => '"',
        '–' | '—' | '·' | '•' => '-',
        c => c,
    }
}

/// the name as the skin's letters write it; None when too much of it can't be written (another
/// alphabet): the screen's own letters show it then
pub fn written(title: &str) -> Option<String> {
    let all: Vec<char> = title.chars().map(plain).collect();
    let missing = all.iter().filter(|c| glyph(**c).is_none()).count();
    if all.is_empty() || missing * 4 > all.len() {
        return None;
    }
    Some(all.into_iter().map(|c| if glyph(c).is_some() { c } else { ' ' }).collect())
}

impl Skin {
    /// Winamp's thin bar (its "windowshade"), 275 by 14: the skin's own picture of it (the top
    /// of its main window when it has none), the time in its small letters, how far the song is
    pub fn draw_shade(&self, v: &View) -> RgbaImage {
        let mut to = RgbaImage::new(W, 14);
        match &self.titlebar {
            Some(t) if t.height() >= 43 && t.width() >= 302 => blit(&mut to, t, 27, 29, 275, 14, 0, 0),
            _ => blit(&mut to, &self.main, 0, 0, 275, 14, 0, 0),
        }
        if let (true, Some(t)) = (v.active, &self.text) {
            let (m, s) = (v.secs / 60, v.secs % 60);
            for (x, d) in [(130, (m / 10) % 10), (135, m % 10), (142, s / 10), (147, s % 10)] {
                blit(&mut to, t, d * 5, 6, 5, 6, x, 4);
            }
        }
        if let (true, Some(t)) = (v.active, self.titlebar.as_ref().filter(|t| t.height() >= 43)) {
            blit(&mut to, t, 0, 36, 17, 7, 226, 4);
            blit(&mut to, t, 20, 36, 3, 7, 226 + v.at.min(219) * 14 / 219, 4);
        }
        to
    }
}

/// what the equalizer's window shows
#[derive(Clone, Default, PartialEq)]
pub struct EqView {
    pub on: bool,
    /// the phone's bands, each -1 to 1
    pub levels: Vec<f32>,
    /// the preamp, -1 to 1
    pub pre: f32,
    /// the slider held (0 the preamp, 1 to 10 the bands), the button held (0 on, 1 auto, 2 presets)
    pub held: Option<usize>,
    pub button: Option<usize>,
}

/// which of the phone's bands (it has `n`) one of Winamp's ten sliders moves: the ten spread
/// over them, neighbours sharing one when the phone has fewer
fn band(slider: usize, n: usize) -> usize {
    (slider * n / 10).min(n.saturating_sub(1))
}

/// where a slider is in the equalizer's window (its left edge; they all start 38 down, 63 tall)
fn slider_x(s: usize) -> u32 {
    if s == 0 { 21 } else { 78 + 18 * (s as u32 - 1) }
}

impl Skin {
    /// Winamp's equalizer window as it is now (None: the skin has none)
    pub fn draw_eq(&self, v: &EqView) -> Option<RgbaImage> {
        let e = self.eqmain.as_ref()?;
        let mut to = RgbaImage::new(W, H);
        blit(&mut to, e, 0, 0, W, H, 0, 0);
        blit(&mut to, e, 0, 134, 275, 14, 0, 0);
        let on = match (v.on, v.button == Some(0)) {
            (false, false) => 10,
            (false, true) => 128,
            (true, false) => 69,
            (true, true) => 187,
        };
        blit(&mut to, e, on, 119, 26, 12, 14, 18);
        blit(&mut to, e, if v.button == Some(1) { 154 } else { 36 }, 119, 32, 12, 40, 18);
        blit(&mut to, e, 224, if v.button == Some(2) { 176 } else { 164 }, 44, 12, 217, 18);
        // each slider's level, 0 (down) to 1 (up)
        let n = v.levels.len();
        let level = |s: usize| if s == 0 { (v.pre + 1.0) / 2.0 } else if n == 0 { 0.5 } else { (v.levels[band(s - 1, n)] + 1.0) / 2.0 };
        for s in 0..11 {
            let l = level(s).clamp(0.0, 1.0);
            let frame = (l * 27.0).round() as u32;
            blit(&mut to, e, 13 + (frame % 14) * 15, 164 + (frame / 14) * 65, 14, 63, slider_x(s), 38);
            blit(&mut to, e, 0, if v.held == Some(s) { 176 } else { 164 }, 11, 11, slider_x(s) + 1, 38 + ((1.0 - l) * 51.0).round() as u32);
        }
        // the curve: its ground, the preamp's line, then the bands' levels joined up, each
        // height in the colour the skin gives it
        if e.height() >= 315 && e.width() >= 116 {
            blit(&mut to, e, 0, 294, 113, 19, 86, 17);
            blit(&mut to, e, 0, 314, 113, 1, 86, 26);
            let mut last: Option<u32> = None;
            for gx in 0..113u32 {
                let at = (gx as f32 / 112.0) * 9.0;
                let (a, f) = (at.floor() as usize, at.fract());
                let l = level(a + 1) + (level((a + 2).min(10)) - level(a + 1)) * f;
                let y = ((1.0 - l.clamp(0.0, 1.0)) * 18.0).round() as u32;
                let (from, till) = match last {
                    Some(p) if p < y => (p + 1, y),
                    Some(p) if p > y => (y, p - 1),
                    _ => (y, y),
                };
                for yy in from..=till {
                    to.put_pixel(86 + gx, 17 + yy, *e.get_pixel(115, 294 + yy));
                }
                last = Some(y);
            }
        }
        Some(to)
    }
}

/// the buttons: where each is in the window (x, y, width, height), and where its picture is in
/// cbuttons.bmp (x; held, the row under)
const BUTTONS: [(u32, u32, u32, u32, u32); 6] = [(16, 88, 23, 18, 0), (39, 88, 23, 18, 23), (62, 88, 23, 18, 46), (85, 88, 23, 18, 69), (108, 88, 22, 18, 92), (136, 89, 22, 16, 114)];

impl Skin {
    /// Winamp's main window as it is now
    pub fn draw(&self, v: &View) -> RgbaImage {
        let mut to = RgbaImage::new(W, H);
        blit(&mut to, &self.main, 0, 0, W, H, 0, 0);
        if let Some(t) = &self.titlebar {
            blit(&mut to, t, 27, 0, 275, 14, 0, 0);
        }
        // playing, paused, stopped
        if let Some(p) = &self.playpaus {
            let sx = if !v.active { 18 } else if v.playing { 0 } else { 9 };
            blit(&mut to, p, sx, 0, 9, 9, 26, 28);
        }
        // the time
        if let Some(n) = &self.numbers {
            let (m, s) = (v.secs / 60 % 100, v.secs % 60);
            for (d, x) in [(m / 10, 48), (m % 10, 60), (s / 10, 78), (s % 10, 90)] {
                blit(&mut to, n, if v.active { d * 9 } else { 90 }, 0, 9, 13, x, 26);
            }
        }
        if let Some(t) = &self.text {
            // how many kbps (three figures' room) and kHz (two) the song is, where Winamp writes them
            for (n, x, room) in [(v.kbps, 111u32, 3usize), (v.khz, 156, 2)] {
                if v.active && n > 0 {
                    let figures = format!("{n:>room$}");
                    for (i, c) in figures.chars().rev().take(room).collect::<Vec<_>>().into_iter().rev().enumerate() {
                        if let Some((col, row)) = glyph(c) {
                            blit(&mut to, t, col * 5, row * 6, 5, 6, x + i as u32 * 5, 43);
                        }
                    }
                }
            }
            // the song's name, going by when it's longer than its window (31 letters)
            let letters: Vec<char> = v.title.chars().collect();
            let shown: Vec<char> = if letters.len() <= 31 {
                letters
            } else {
                let round: Vec<char> = letters.iter().copied().chain("  ***  ".chars()).collect();
                (0..31).map(|i| round[(v.going + i) % round.len()]).collect()
            };
            for (i, c) in shown.iter().enumerate() {
                if let Some((col, row)) = glyph(*c) {
                    blit(&mut to, t, col * 5, row * 6, 5, 6, 111 + i as u32 * 5, 27);
                }
            }
        }
        if let Some(m) = &self.monoster {
            // stereo lit, mono not
            blit(&mut to, m, 0, if v.active { 0 } else { 12 }, 29, 12, 239, 41);
            blit(&mut to, m, 29, 12, 27, 12, 212, 41);
        }
        // the volume (the phone's own) and the balance: each slider's ground one of 28 pictures,
        // by how far it is, and its thumb
        if let Some(p) = &self.volume {
            let at = v.volume.min(27);
            blit(&mut to, p, 0, at * 15, 68, 13, 107, 57);
            if p.height() > 422 {
                blit(&mut to, p, if v.sliding == 1 { 0 } else { 15 }, 422, 14, 11, 107 + at * 2, 58);
            }
        }
        if let Some(p) = &self.balance {
            let far = (v.balance.unsigned_abs() * 27 / 24).min(27);
            blit(&mut to, p, 9, far * 15, 38, 13, 177, 57);
            if p.height() > 422 {
                blit(&mut to, p, if v.sliding == 2 { 0 } else { 15 }, 422, 14, 11, (177 + 12 + v.balance / 2) as u32, 58);
            }
        }
        if let Some(p) = &self.shufrep {
            // the equalizer's and the playlist's buttons: the playlist's lit (it's under the
            // window), the equalizer's when its window is too
            blit(&mut to, p, 0, if v.eq { 73 } else { 61 }, 23, 12, 219, 58);
            blit(&mut to, p, 23, 73, 23, 12, 242, 58);
            blit(&mut to, p, 28, if v.shuffle { 30 } else { 0 }, 47, 15, 164, 89);
            blit(&mut to, p, 0, if v.repeat { 30 } else { 0 }, 28, 15, 210, 89);
        }
        if let Some(p) = &self.posbar {
            blit(&mut to, p, 0, 0, 248, 10, 16, 72);
            if v.active {
                blit(&mut to, p, if v.seeking { 278 } else { 248 }, 0, 29, 10, 16 + v.at.min(219), 72);
            }
        }
        if let Some(c) = &self.cbuttons {
            for (i, (x, y, w, h, sx)) in BUTTONS.iter().enumerate() {
                let sy = if v.held == Some(i) { *h } else { 0 };
                blit(&mut to, c, *sx, sy, *w, *h, *x, *y);
            }
        }
        // the bars: 19 of them, 3 wide, 16 tall at most, each with its peak, on the ground the
        // skin gives them (its colour, dotted with the next), as Winamp lays it over the window
        if v.active {
            for y in 0..16 {
                for x in 0..76 {
                    let c = self.vis[if x % 4 == 0 && y % 2 == 1 { 1 } else { 0 }];
                    to.put_pixel(24 + x, 43 + y, image::Rgba([c[0], c[1], c[2], 255]));
                }
            }
            for (i, (bar, peak)) in v.bars.iter().zip(&v.peaks).enumerate() {
                let x = 24 + i as u32 * 4;
                for h in 0..(*bar as u32).min(16) {
                    let c = self.vis[(17 - h.min(15)) as usize];
                    for dx in 0..3 {
                        to.put_pixel(x + dx, 58 - h, image::Rgba([c[0], c[1], c[2], 255]));
                    }
                }
                if *peak > 0 {
                    let c = self.vis[23];
                    for dx in 0..3 {
                        to.put_pixel(x + dx, 58 - (*peak as u32).min(15), image::Rgba([c[0], c[1], c[2], 255]));
                    }
                }
            }
        }
        to
    }
}

impl Skin {
    /// the playlist window's frame, from pledit.bmp as Winamp cuts it: its top 275 wide (with
    /// its name when `named`, else only the bar), its bottom 275 wide, a piece of its left side
    /// and of its right
    pub fn frame(&self, named: bool) -> Option<[RgbaImage; 4]> {
        let p = self.pledit.as_ref()?;
        let mut top = RgbaImage::new(W, 20);
        for i in 0..11 {
            blit(&mut top, p, 127, 0, 25, 20, i * 25, 0);
        }
        if named {
            blit(&mut top, p, 26, 0, 100, 20, 87, 0);
        }
        blit(&mut top, p, 0, 0, 25, 20, 0, 0);
        blit(&mut top, p, 153, 0, 25, 20, 250, 0);
        let mut bottom = RgbaImage::new(W, 38);
        blit(&mut bottom, p, 0, 72, 125, 38, 0, 0);
        blit(&mut bottom, p, 126, 72, 150, 38, 125, 0);
        let mut left = RgbaImage::new(12, 29);
        blit(&mut left, p, 0, 42, 12, 29, 0, 0);
        let mut right = RgbaImage::new(20, 29);
        blit(&mut right, p, 31, 42, 20, 29, 0, 0);
        Some([top, bottom, left, right])
    }

    /// the frame of a window with no name of its own (the visualizer's): top, bottom, a piece of
    /// each side, and how wide the sides and how tall the bottom are. Winamp's own for such
    /// windows (gen.bmp) when the skin has it, else the playlist's
    pub fn plain_frame(&self) -> Option<([RgbaImage; 4], [u32; 3])> {
        if let Some(g) = &self.general {
            let mut top = RgbaImage::new(W, 20);
            for i in 0..11 {
                blit(&mut top, g, 104, 0, 25, 20, i * 25, 0);
            }
            blit(&mut top, g, 0, 0, 25, 20, 0, 0);
            blit(&mut top, g, 130, 0, 25, 20, 250, 0);
            let mut bottom = RgbaImage::new(W, 14);
            blit(&mut bottom, g, 127, 72, 25, 14, 125, 0);
            blit(&mut bottom, g, 0, 42, 125, 14, 0, 0);
            blit(&mut bottom, g, 0, 57, 125, 14, 150, 0);
            let mut left = RgbaImage::new(11, 29);
            blit(&mut left, g, 127, 42, 11, 29, 0, 0);
            let mut right = RgbaImage::new(8, 29);
            blit(&mut right, g, 139, 42, 8, 29, 0, 0);
            return Some(([top, bottom, left, right], [11, 8, 14]));
        }
        self.frame(false).map(|f| (f, [12, 20, 38]))
    }
}

/// a picture four times as large, each pixel a square of sixteen: the screen then fits it to
/// its width smoothly, and the pixels stay even (fitted straight from its own size, some come
/// out wider than others)
fn large(img: &RgbaImage) -> SharedPixelBuffer<Rgba8Pixel> {
    let (w, h) = (img.width(), img.height());
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w * 4, h * 4);
    let to = out.make_mut_bytes();
    let from = img.as_raw();
    let line = (w * 16) as usize;
    for y in 0..h as usize {
        let at = y * 4 * line;
        for x in 0..w as usize {
            let px = &from[(y * w as usize + x) * 4..][..4];
            for k in 0..4 {
                to[at + (x * 4 + k) * 4..][..4].copy_from_slice(px);
            }
        }
        let (first, rest) = to[at..].split_at_mut(line);
        for k in 0..3 {
            rest[k * line..][..line].copy_from_slice(first);
        }
    }
    out
}

fn blend(a: Rgb, b: Rgb, f: f32) -> Rgb {
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * f).round() as u8)
}

fn light(c: Rgb) -> f32 {
    (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0
}

// ---- on the screen

/// the window with nothing playing: a skin's picture in the list of skins
pub fn preview(skin: &Skin) -> SharedPixelBuffer<Rgba8Pixel> {
    let img = skin.draw(&View::default());
    SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(img.as_raw(), W, H)
}

/// the skin on and the window as last drawn
struct On {
    skin: Skin,
    view: View,
    drawn: Option<View>,
    eq: EqView,
    eq_drawn: Option<EqView>,
    /// when a band held was last given to the phone
    eq_sent: Instant,
    /// when the phone's volume was last read (or set from here)
    vol_at: Instant,
    /// when the title last went a letter on, when the bars were last read
    went: Instant,
    heard: Instant,
    levels: [f32; 19],
    falling: [f32; 19],
    /// where the finger went down
    down: Option<(f32, f32)>,
}

thread_local! {
    static ON: RefCell<Option<On>> = const { RefCell::new(None) };
}

/// how bright a colour is to the eye, 0 to 1 (the web's way of weighing it)
fn weight(c: Rgb) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// how far apart two colours are to read one on the other (1 the same, 21 black on white)
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (weight(a), weight(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// the words' colour made readable on this ground: as the skin gives it when it is (4.5 to 1,
/// what's asked of small text), else taken towards white or black, whichever is further from
/// the ground, only as far as it takes. Many skins' playlists were drawn for a tiny window
/// and are too faint for whole pages
fn readable(ink: Rgb, ground: Rgb) -> Rgb {
    if contrast(ink, ground) >= 4.5 {
        return ink;
    }
    let to: Rgb = if contrast([255, 255, 255], ground) >= contrast([0, 0, 0], ground) { [255, 255, 255] } else { [0, 0, 0] };
    for step in 1..=20 {
        let c = blend(ink, to, step as f32 / 20.0);
        if contrast(c, ground) >= 4.5 {
            return c;
        }
    }
    to
}

fn colour(c: Rgb) -> slint::Color {
    slint::Color::from_rgb_u8(c[0], c[1], c[2])
}

/// the whole app in four colours (a skin's playlist's, or a theme kept from one and tuned):
/// the ground the paper, the letters the ink, a colour for what stands out (when it can be
/// told from the ground, else the letters'), one for the spine. Made readable where they
/// aren't
pub fn paint(theme: &Theme, ground: Rgb, ink: Rgb, now: Rgb, picked: Rgb) {
    let ink = readable(ink, ground);
    let now = readable(now, ground);
    let stands = if (light(now) - light(ground)).abs() > 0.25 { now } else { ink };
    let alpha = |c: Rgb, a: f32| slint::Color::from_argb_u8((a * 255.0) as u8, c[0], c[1], c[2]);
    theme.set_k_dark(light(ground) < 0.5);
    theme.set_k_paper(colour(ground));
    theme.set_k_sheet(colour(blend(ground, ink, 0.07)));
    theme.set_k_glass(alpha(ground, 0.94));
    theme.set_k_glass_strong(alpha(blend(ground, ink, 0.05), 0.97));
    theme.set_k_ink(colour(ink));
    theme.set_k_ink1(colour(stands));
    theme.set_k_ink2(colour(blend(ink, ground, 0.35)));
    theme.set_k_fill(colour(ink));
    theme.set_k_on_pink(colour(ground));
    theme.set_k_accent(colour(stands));
    theme.set_k_press(alpha(ink, 0.14));
    theme.set_k_hair(alpha(ink, 0.22));
    theme.set_k_frame(colour(blend(ink, ground, 0.2)));
    theme.set_k_spine(colour(blend(ground, picked, 0.6)));
    theme.set_k_spine_text(colour(ink));
    theme.set_k_placeholder(colour(blend(ground, ink, 0.16)));
}

/// a theme of four colours on the app's own pages and player (no skin's windows), or none:
/// the app's own colours
pub fn theme(ui: &AppWindow, colours: Option<[Rgb; 4]>) {
    let theme = ui.global::<Theme>();
    theme.set_skinned(colours.is_some());
    if let Some([ground, ink, now, picked]) = colours {
        paint(&theme, ground, ink, now, picked);
    }
}

/// the four colours the app is in now (a skin's, a theme's or its own): to keep as a theme
pub fn colours_now(ui: &AppWindow) -> [Rgb; 4] {
    let theme = ui.global::<Theme>();
    let c = |c: slint::Color| [c.red(), c.green(), c.blue()];
    [c(theme.get_paper()), c(theme.get_ink()), c(theme.get_accent()), c(theme.get_spine())]
}

/// this skin from now on (None: the app's own player)
pub fn set(ui: &AppWindow, skin: Option<Skin>) {
    let app = ui.global::<App>();
    let theme = ui.global::<Theme>();
    app.set_skin_on(skin.is_some());
    theme.set_skinned(skin.is_some());
    if let Some(s) = &skin {
        let [ink, now, ground, picked] = s.list;
        // (the app's own buttons and words in the skin's player: readable on its ground; the
        // skin's own windows and their letters stay as it gives them)
        app.set_skin_list_ink(colour(readable(ink, ground)));
        app.set_skin_list_now(colour(readable(now, picked)));
        app.set_skin_list_ground(colour(ground));
        app.set_skin_list_picked(colour(picked));
        app.set_skin_ink(colour(s.ink));
        paint(&theme, ground, ink, now, picked);
        // the playlist window's frame, for the player's list and (the bar alone) the pages' top
        let pic = |i: &RgbaImage| slint::Image::from_rgba8(large(i));
        let frame = s.frame(true);
        app.set_skin_has_eq(s.eqmain.is_some());
        // the visualizer's window
        let plain = s.plain_frame();
        app.set_skin_vis_framed(plain.is_some());
        if let Some(([top, bottom, left, right], [lw, rw, bh])) = &plain {
            let pic = |i: &RgbaImage| slint::Image::from_rgba8(large(i));
            app.set_skin_vis_top(pic(top));
            app.set_skin_vis_bottom(pic(bottom));
            app.set_skin_vis_left(pic(left));
            app.set_skin_vis_right(pic(right));
            app.set_skin_vis_lw(*lw as i32);
            app.set_skin_vis_rw(*rw as i32);
            app.set_skin_vis_bh(*bh as i32);
        }
        app.set_skin_framed(frame.is_some());
        if let Some([top, bottom, left, right]) = &frame {
            app.set_skin_top(pic(top));
            app.set_skin_bottom(pic(bottom));
            app.set_skin_left(pic(left));
            app.set_skin_right(pic(right));
        }
        if let Some([bar, ..]) = &s.frame(false) {
            app.set_skin_bar(pic(bar));
        }
    }
    ON.with(|o| {
        *o.borrow_mut() = skin.map(|skin| On { skin, view: View::default(), drawn: None, eq: EqView::default(), eq_drawn: None, eq_sent: Instant::now(), vol_at: Instant::now() - std::time::Duration::from_secs(5), went: Instant::now(), heard: Instant::now(), levels: [0.0; 19], falling: [0.0; 19], down: None });
    });
    // (what was written in the last skin's letters, written again in this one's)
    app.set_skin_serial(app.get_skin_serial().wrapping_add(1).max(0));
    relist(ui);
    tick(ui);
}

thread_local! {
    /// the queue's lines (what each says, its length, whether it's the song on), kept for
    /// when the skin changes
    static LIST: RefCell<Vec<(String, String, bool)>> = const { RefCell::new(Vec::new()) };
}

/// the list's width in the skin's pixels (the playlist window's, between its sides), and how
/// many lines at most are drawn (the rest in the screen's own letters)
const LINE: u32 = 243;
const LINES: usize = 500;

impl Skin {
    /// the queue's lines in the skin's own letters, coloured as its playlist says: "1. Artist -
    /// Title" and the length at the right; None where the letters can't write the name
    fn lines(&self, list: &[(String, String, bool)]) -> Vec<Option<SharedPixelBuffer<Rgba8Pixel>>> {
        let Some(text) = &self.text else { return vec![None; list.len()] };
        if text.width() < 155 || text.height() < 18 {
            return vec![None; list.len()];
        }
        // the letters cut out of their sheet: as far from its ground (the space's colour) as
        // each pixel is, that solid
        let ground = text.get_pixel(151, 2).0;
        let far = |p: &[u8; 4]| (0..3).map(|i| (p[i] as i32 - ground[i] as i32).abs()).max().unwrap_or(0);
        let most = text.pixels().map(|p| far(&p.0)).max().unwrap_or(0).max(1);
        let cols = (LINE / 5) as usize;
        list.iter()
            .enumerate()
            .map(|(i, (name, right, current))| {
                if i >= LINES {
                    return None;
                }
                let name = written(name)?;
                let right: Vec<char> = written(right).unwrap_or_default().chars().collect();
                let room = cols.saturating_sub(right.len() + 1);
                let mut left: Vec<char> = format!("{}. {name}", i + 1).chars().collect();
                if left.len() > room {
                    left.truncate(room.saturating_sub(1));
                    left.push('…');
                }
                let ink = self.list[if *current { 1 } else { 0 }];
                // (twice as large: the screen fits it smoothly, the pixels stay even)
                let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(LINE * 2, 12);
                let width = (LINE * 2) as usize;
                let to = out.make_mut_bytes();
                to.fill(0);
                let mut put = |c: char, col: usize| {
                    let Some((gx, gy)) = glyph(c) else { return };
                    for y in 0..6 {
                        for x in 0..5 {
                            let a = (far(&text.get_pixel(gx * 5 + x, gy * 6 + y).0) * 255 / most) as u8;
                            if a < 40 {
                                continue;
                            }
                            // (colours kept as the screen wants them: times their solidness)
                            let px = [0, 1, 2].map(|k| (ink[k] as u32 * a as u32 / 255) as u8);
                            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                                let at = ((y as usize * 2 + dy) * width + (col * 5 + x as usize) * 2 + dx) * 4;
                                to[at..at + 3].copy_from_slice(&px);
                                to[at + 3] = a;
                            }
                        }
                    }
                };
                for (col, c) in left.into_iter().enumerate() {
                    put(c, col);
                }
                for (k, c) in right.iter().enumerate() {
                    put(*c, cols - right.len() + k);
                }
                Some(out)
            })
            .collect()
    }
}

/// how many letters a line of words written for the screen holds (lyrics)
const COLS: usize = 26;

impl Skin {
    /// words in the skin's own letters, in its playlist's colour (the song on's when `now`),
    /// broken into lines of COLS at most, each in the middle; None when the letters can't
    /// write them
    fn write(&self, words: &str, now: bool) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        let text = self.text.as_ref().filter(|t| t.width() >= 155 && t.height() >= 18)?;
        let words = written(words.trim())?;
        let mut rows: Vec<String> = Vec::new();
        for w in words.split_whitespace() {
            let mut w: Vec<char> = w.chars().collect();
            // (a word longer than a line: cut)
            while w.len() > COLS {
                rows.push(w.drain(..COLS).collect());
            }
            let w: String = w.into_iter().collect();
            match rows.last_mut() {
                Some(last) if last.chars().count() + 1 + w.chars().count() <= COLS => {
                    last.push(' ');
                    last.push_str(&w);
                }
                _ => rows.push(w),
            }
        }
        if rows.is_empty() {
            return None;
        }
        let ground = text.get_pixel(151, 2).0;
        let far = |p: &[u8; 4]| (0..3).map(|i| (p[i] as i32 - ground[i] as i32).abs()).max().unwrap_or(0);
        let most = text.pixels().map(|p| far(&p.0)).max().unwrap_or(0).max(1);
        let ink = self.list[if now { 1 } else { 0 }];
        let width = COLS * 5;
        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(width as u32, rows.len() as u32 * 8);
        let to = out.make_mut_bytes();
        to.fill(0);
        for (row, line) in rows.iter().enumerate() {
            let n = line.chars().count();
            let left = (width - n * 5) / 2;
            for (col, c) in line.chars().enumerate() {
                let Some((gx, gy)) = glyph(c) else { continue };
                for y in 0..6 {
                    for x in 0..5 {
                        let a = (far(&text.get_pixel(gx * 5 + x, gy * 6 + y).0) * 255 / most) as u8;
                        if a < 40 {
                            continue;
                        }
                        let at = ((row * 8 + 1 + y as usize) * width + left + col * 5 + x as usize) * 4;
                        for k in 0..3 {
                            to[at + k] = (ink[k] as u32 * a as u32 / 255) as u8;
                        }
                        to[at + 3] = a;
                    }
                }
            }
        }
        Some(out)
    }
}

/// the queue's lines given to the skin's player (as they change), drawn if a skin's on
pub fn list(ui: &AppWindow, lines: Vec<(String, String, bool)>) {
    LIST.with(|l| *l.borrow_mut() = lines);
    relist(ui);
}

fn relist(ui: &AppWindow) {
    let drawn = ON.with(|o| o.borrow().as_ref().map(|on| LIST.with(|l| on.skin.lines(&l.borrow()))));
    let pics: Vec<slint::Image> = drawn.unwrap_or_default().into_iter().map(|p| p.map(slint::Image::from_rgba8_premultiplied).unwrap_or_default()).collect();
    ui.global::<App>().set_skin_lines(slint::ModelRc::new(slint::VecModel::from(pics)));
}

/// how loud each of 19 notes is in this sound, low to high (Goertzel's way: one sum a note)
fn notes(pcm: &[f32], rate: f64) -> [f32; 19] {
    let mut out = [0.0; 19];
    if pcm.len() < 64 {
        return out;
    }
    for (i, o) in out.iter_mut().enumerate() {
        let hz = 70.0 * (120.0f64).powf(i as f64 / 18.0);
        if hz > rate / 2.2 {
            break;
        }
        let w = 2.0 * std::f64::consts::PI * hz / rate;
        let k = 2.0 * w.cos() as f32;
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for (n, s) in pcm.iter().enumerate() {
            // (a window, so a note between two doesn't spill)
            let win = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / pcm.len() as f32).cos();
            let c = s * win + k * a - b;
            b = a;
            a = c;
        }
        let power = (a * a + b * b - k * a * b).max(0.0).sqrt() / pcm.len() as f32;
        // (the high notes are quieter in music: lifted, so the bars are even)
        let db = 20.0 * (power * (1.0 + i as f32 * 0.35)).max(1e-6).log10();
        *o = ((db + 52.0) / 40.0).clamp(0.0, 1.0);
    }
    out
}

/// the window drawn again if what it shows changed: called 30 times a second while the app's
/// up (motion.rs); nothing done without a skin or with the player closed
pub fn tick(ui: &AppWindow) {
    ON.with(|o| {
        let mut o = o.borrow_mut();
        let Some(on) = o.as_mut() else { return };
        let app = ui.global::<App>();
        if !app.get_sheet_open() && on.drawn.is_some() {
            return;
        }
        let v = &mut on.view;
        v.active = app.get_active();
        v.playing = app.get_playing();
        let (mut pos, dur) = (app.get_position(), app.get_duration());
        // (the player says where the song is now and then; between, the clock goes on)
        if let Some(l) = LIVE.lock().unwrap().as_ref().filter(|l| l.playing) {
            pos = (l.position + l.at.elapsed().as_secs_f64()) as f32;
        }
        v.secs = pos.max(0.0) as u32;
        if !v.seeking {
            v.at = if dur > 0.0 { ((pos / dur).clamp(0.0, 1.0) * 219.0) as u32 } else { 0 };
        }
        v.repeat = app.get_repeat_mode() != 0;
        v.eq = app.get_skin_eq();
        v.side = app.get_skin_side();
        if let Some(s) = LIVE.lock().unwrap().as_ref().and_then(|l| l.spectrum.clone()) {
            v.kbps = s.kbps.load(std::sync::atomic::Ordering::Relaxed).min(999);
            v.khz = (s.rate() * 2.0 / 1000.0).round() as u32;
        } else {
            v.kbps = 0;
            v.khz = 0;
        }
        // (the phone's volume, as its own buttons may have turned it: read twice a second)
        if v.sliding == 0 && on.vol_at.elapsed().as_millis() >= 500 {
            on.vol_at = Instant::now();
            v.volume = (crate::java::volume().clamp(0.0, 1.0) * 27.0).round() as u32;
        }
        v.shuffle = app.get_shuffle();
        let (title, artist) = (app.get_now_title().to_string(), app.get_now_artist().to_string());
        let name = if artist.is_empty() { title } else { format!("{artist} - {title}") };
        // (where it comes from, its sound and YouTube's AI label, as Winamp would say them:
        // in the title's own line)
        let more: Vec<String> = [app.get_now_origin().to_string(), app.get_now_q().to_string(), if app.get_now_ai() { "AI".to_string() } else { String::new() }].into_iter().filter(|x| !x.is_empty()).collect();
        let name = if more.is_empty() { name } else { format!("{name} [{}]", more.join(" / ")) };
        let name = if v.active { name } else { "nekozame Tunes".to_string() };
        match written(&name) {
            Some(w) => {
                if w != v.title {
                    v.title = w;
                    v.going = 0;
                    app.set_skin_title("".into());
                }
            }
            None => {
                if app.get_skin_title() != name.as_str() {
                    v.title = String::new();
                    app.set_skin_title(name.into());
                }
            }
        }
        if v.title.chars().count() > 31 && on.went.elapsed().as_millis() >= 220 {
            on.went = Instant::now();
            v.going += 1;
        }
        // the bars: read 15 times a second, rising at once, falling slowly, the peaks slower
        if on.heard.elapsed().as_millis() >= 66 {
            on.heard = Instant::now();
            let now = {
                let live = LIVE.lock().unwrap();
                live.as_ref().filter(|l| l.playing).and_then(|l| {
                    let at = l.position + l.at.elapsed().as_secs_f64();
                    l.spectrum.as_ref().map(|s| (s.pcm_at(at, 0.045), s.rate()))
                })
            };
            let heard = now.map(|(pcm, rate)| notes(&pcm, rate)).unwrap_or([0.0; 19]);
            for i in 0..19 {
                on.levels[i] = heard[i].max(on.levels[i] - 0.09);
                on.falling[i] = on.levels[i].max(on.falling[i] - 0.03);
                v.bars[i] = (on.levels[i] * 16.0) as u8;
                v.peaks[i] = (on.falling[i] * 15.0) as u8;
            }
        }
        if on.drawn.as_ref() != Some(&*v) {
            let img = if v.side { on.skin.draw_shade(v) } else { on.skin.draw(v) };
            app.set_skin_frame(slint::Image::from_rgba8(large(&img)));
            on.drawn = Some(v.clone());
        }
        // the equalizer's window, while it's shown (a slider held stays where the finger has it)
        if app.get_skin_eq() {
            let e = &mut on.eq;
            e.on = app.get_eq_on();
            if e.held.is_none() && on.eq_sent.elapsed().as_millis() > 600 {
                use slint::Model;
                e.levels = app.get_eq_bands().iter().map(|b| b.level).collect();
                e.pre = app.get_eq_preamp();
            }
            if on.eq_drawn.as_ref() != Some(&*e) {
                if let Some(img) = on.skin.draw_eq(e) {
                    app.set_skin_eq_frame(slint::Image::from_rgba8(large(&img)));
                }
                on.eq_drawn = Some(e.clone());
            }
        }
    });
}

fn inside(x: f32, y: f32, r: (u32, u32, u32, u32), slack: f32) -> bool {
    x >= r.0 as f32 - slack && x < (r.0 + r.2) as f32 + slack && y >= r.1 as f32 - slack && y < (r.1 + r.3) as f32 + slack
}

/// what a finger can be on in the main window
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    /// one of BUTTONS
    Button(usize),
    Volume,
    Balance,
    Seek,
    Shuffle,
    Repeat,
    Eq,
    Close,
    Menu,
}

/// where each is, in the window's own pixels (x, y, width, height)
const SPOTS: [(Spot, (u32, u32, u32, u32)); 14] = [
    (Spot::Button(0), (16, 88, 23, 18)),
    (Spot::Button(1), (39, 88, 23, 18)),
    (Spot::Button(2), (62, 88, 23, 18)),
    (Spot::Button(3), (85, 88, 23, 18)),
    (Spot::Button(4), (108, 88, 22, 18)),
    (Spot::Button(5), (136, 89, 22, 16)),
    (Spot::Volume, (107, 57, 68, 13)),
    (Spot::Balance, (177, 57, 38, 13)),
    (Spot::Seek, (16, 72, 248, 10)),
    (Spot::Shuffle, (164, 89, 47, 15)),
    (Spot::Repeat, (210, 89, 28, 15)),
    (Spot::Eq, (219, 58, 23, 12)),
    (Spot::Close, (244, 3, 29, 9)),
    (Spot::Menu, (6, 3, 9, 9)),
];

/// how far from a button a finger still counts as on it, in the skin's pixels. The buttons are
/// drawn as small as the skin has them (a quarter of a fingertip on a phone); what they answer
/// to is larger: a touch beside one goes to the nearest
const REACH: f32 = 10.0;

/// what the finger is on: the spot it's inside, else the nearest within REACH
fn spot(x: f32, y: f32) -> Option<Spot> {
    let far = |r: &(u32, u32, u32, u32)| {
        let dx = (r.0 as f32 - x).max(x - (r.0 + r.2) as f32).max(0.0);
        let dy = (r.1 as f32 - y).max(y - (r.1 + r.3) as f32).max(0.0);
        dx.hypot(dy)
    };
    SPOTS.iter().map(|(s, r)| (*s, far(r))).filter(|(_, d)| *d <= REACH).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(s, _)| s)
}

/// one of the six buttons pressed: back, play, pause, stop, on, eject
fn press(app: &App, n: usize) {
    match n {
        0 => app.invoke_prev(),
        // play (only when paused), pause (only when playing)
        1 if !app.get_playing() => app.invoke_play_pause(),
        2 if app.get_playing() => app.invoke_play_pause(),
        // stop: paused at the start
        3 => {
            if app.get_playing() {
                app.invoke_play_pause();
            }
            app.invoke_seek(0.0);
        }
        4 => app.invoke_next(),
        // eject: the skins
        5 => app.invoke_open_skins(),
        _ => {}
    }
}

/// a finger lifted from the thin bar (in its own pixels, 275 by 14): its small buttons, its
/// small bar of how far the song is, its menu and its close
fn touch_shade(ui: &AppWindow, kind: i32, x: f32) {
    if kind != 2 {
        return;
    }
    let app = ui.global::<App>();
    const BUTTONS: [(f32, f32); 6] = [(168.0, 177.0), (177.0, 187.0), (187.0, 196.0), (196.0, 205.0), (205.0, 215.0), (215.0, 225.0)];
    if let Some(n) = BUTTONS.iter().position(|b| x >= b.0 && x < b.1) {
        press(&app, n);
    } else if (225.0..246.0).contains(&x) {
        if app.get_active() {
            app.invoke_seek(((x - 227.0) / 15.0).clamp(0.0, 1.0));
        }
    } else if x >= 250.0 {
        app.set_sheet_open(false);
    } else if x < 18.0 {
        app.invoke_player_menu();
    }
    tick(ui);
}

/// a finger on the window (0 down, 1 moved, 2 up, 3 gone), in the window's own pixels
fn touch(ui: &AppWindow, kind: i32, x: f32, y: f32) {
    let app = ui.global::<App>();
    let mut act: Option<usize> = None;
    let mut tap: Option<(f32, f32)> = None;
    let mut seek: Option<f32> = None;
    // (which slider, where the finger is)
    let mut slide: Option<(u8, f32)> = None;
    let mut slid: Option<(u8, f32)> = None;
    ON.with(|o| {
        let mut o = o.borrow_mut();
        let Some(on) = o.as_mut() else { return };
        let v = &mut on.view;
        let button = |x: f32, y: f32| match spot(x, y) {
            Some(Spot::Button(n)) => Some(n),
            _ => None,
        };
        let along = |x: f32| ((x - 16.0 - 14.0) / 219.0).clamp(0.0, 1.0);
        match kind {
            0 => {
                on.down = Some((x, y));
                let on_what = spot(x, y);
                v.held = button(x, y);
                // the volume's slider, the balance's (its middle catching it)
                if on_what == Some(Spot::Volume) {
                    v.sliding = 1;
                } else if on_what == Some(Spot::Balance) {
                    v.sliding = 2;
                }
                if v.sliding != 0 {
                    slide = Some((v.sliding, x));
                } else if v.active && on_what == Some(Spot::Seek) {
                    v.seeking = true;
                    v.at = (along(x) * 219.0) as u32;
                }
            }
            1 if v.sliding != 0 => slide = Some((v.sliding, x)),
            1 => {
                if v.seeking {
                    v.at = (along(x) * 219.0) as u32;
                } else if v.held.is_some() && v.held != button(x, y) {
                    v.held = None;
                }
            }
            2 => {
                if v.sliding != 0 {
                    slide = Some((v.sliding, x));
                } else if v.seeking {
                    seek = Some(v.at as f32 / 219.0);
                } else if v.held.is_some() {
                    act = v.held;
                } else if on.down.is_some_and(|d| (d.0 - x).abs() < 6.0 && (d.1 - y).abs() < 6.0) {
                    tap = Some((x, y));
                }
                v.held = None;
                v.seeking = false;
                on.down = None;
            }
            _ => {
                v.held = None;
                v.seeking = false;
                on.down = None;
            }
        }
        // a slider moved: shown where the finger is, then given to the phone
        match slide {
            Some((1, x)) => {
                let f = ((x - 107.0 - 7.0) / 54.0).clamp(0.0, 1.0);
                v.volume = (f * 27.0).round() as u32;
                slid = Some((1, f));
            }
            Some((_, x)) => {
                let f = (((x - 177.0 - 7.0) / 24.0).clamp(0.0, 1.0) * 2.0 - 1.0) as f32;
                let f = if f.abs() < 0.15 { 0.0 } else { f };
                v.balance = (f * 24.0).round() as i32;
                slid = Some((2, f));
            }
            None => {}
        }
        if kind >= 2 {
            v.sliding = 0;
        }
        if slid.is_some() {
            on.vol_at = Instant::now();
        }
    });
    match slid {
        Some((1, f)) => crate::java::set_volume(f),
        Some((_, f)) => crate::java::set_balance(f),
        None => {}
    }
    if let Some(f) = seek {
        app.invoke_seek(f);
    }
    if let Some(n) = act {
        press(&app, n);
    }
    if let Some((x, y)) = tap {
        let on_what = spot(x, y);
        if on_what == Some(Spot::Shuffle) {
            app.invoke_toggle_shuffle();
        } else if on_what == Some(Spot::Repeat) {
            app.invoke_cycle_repeat();
        } else if on_what == Some(Spot::Eq) {
            // the skin's own equalizer window (the app's page when it has none, or the phone
            // no equalizer)
            if app.get_skin_has_eq() && app.get_eq_available() {
                app.set_skin_eq(!app.get_skin_eq());
            } else {
                app.set_eq_open(true);
            }
        } else if on_what == Some(Spot::Close) {
            // minimise, shade, close: the player away
            app.set_sheet_open(false);
        } else if on_what == Some(Spot::Menu) {
            app.invoke_player_menu();
        }
    }
    tick(ui);
}

/// a finger on the equalizer's window (as `touch`)
fn touch_eq(ui: &AppWindow, kind: i32, x: f32, y: f32) {
    let app = ui.global::<App>();
    let mut set: Option<(Option<usize>, f32)> = None;
    let mut act: Option<usize> = None;
    let mut close = false;
    ON.with(|o| {
        let mut o = o.borrow_mut();
        let Some(on) = o.as_mut() else { return };
        let e = &mut on.eq;
        let n = e.levels.len();
        // a slider's level where the finger is (the middle catching it, as Winamp's do)
        let level = |y: f32| {
            let l = (1.0 - ((y - 38.0 - 5.5) / 51.0).clamp(0.0, 1.0)) * 2.0 - 1.0;
            if l.abs() < 0.07 { 0.0 } else { l }
        };
        let moved = |e: &mut EqView, s: usize, y: f32| {
            // (None the preamp, else the phone's band)
            if s == 0 {
                e.pre = level(y);
                return Some((None, e.pre));
            }
            if n == 0 {
                return None;
            }
            let (b, l) = (band(s - 1, n), level(y));
            e.levels[b] = l;
            Some((Some(b), l))
        };
        const BUTTONS: [(u32, u32, u32, u32); 3] = [(14, 18, 26, 12), (40, 18, 32, 12), (217, 18, 44, 12)];
        match kind {
            0 => {
                on.down = Some((x, y));
                e.held = (0..11).find(|s| inside(x, y, (slider_x(*s), 38, 14, 63), 2.0));
                e.button = if e.held.is_none() { BUTTONS.iter().position(|b| inside(x, y, *b, 7.0)) } else { None };
                if let Some(s) = e.held {
                    set = moved(e, s, y);
                }
            }
            1 => {
                if let Some(s) = e.held {
                    // (given to the phone a few times a second while it moves)
                    let now = moved(e, s, y);
                    if on.eq_sent.elapsed().as_millis() >= 150 {
                        set = now;
                    }
                } else if e.button.is_some() && e.button != BUTTONS.iter().position(|b| inside(x, y, *b, 7.0)) {
                    e.button = None;
                }
            }
            2 => {
                if let Some(s) = e.held {
                    set = moved(e, s, y);
                } else if e.button.is_some() {
                    act = e.button;
                } else if inside(x, y, (264, 3, 9, 9), 9.0) {
                    close = true;
                }
                e.held = None;
                e.button = None;
                on.down = None;
            }
            _ => {
                e.held = None;
                e.button = None;
                on.down = None;
            }
        }
        if set.is_some() {
            on.eq_sent = Instant::now();
        }
    });
    if let Some((b, l)) = set {
        match b {
            Some(b) => app.invoke_set_eq_band(b as i32, l),
            None => app.invoke_set_eq_preamp(l),
        }
        // (a slider moved: the equalizer on, or nothing would be heard of it)
        if !app.get_eq_on() {
            app.invoke_set_eq_on(true);
        }
    }
    match act {
        Some(0) => app.invoke_set_eq_on(!app.get_eq_on()),
        // the presets: the app's own equalizer page has them
        Some(2) => app.set_eq_open(true),
        _ => {}
    }
    if close {
        app.set_skin_eq(false);
    }
    tick(ui);
}

/// the window's touches answered from now on
pub fn install(ui: &AppWindow) {
    // (asked while the screen is drawn: never while the skin is being changed, so its being
    // borrowed then means no letters, and the screen's own are used)
    ui.global::<App>().on_skin_write(|words, now| {
        ON.with(|o| o.try_borrow().ok().and_then(|o| o.as_ref().and_then(|on| on.skin.write(&words, now))))
            .map(slint::Image::from_rgba8_premultiplied)
            .unwrap_or_default()
    });
    let weak = ui.as_weak();
    ui.global::<App>().on_skin_shade_touch(move |kind, x, _| {
        if let Some(ui) = weak.upgrade() {
            touch_shade(&ui, kind, x);
        }
    });
    let weak = ui.as_weak();
    ui.global::<App>().on_skin_eq_touch(move |kind, x, y| {
        if let Some(ui) = weak.upgrade() {
            touch_eq(&ui, kind, x, y);
        }
    });
    let weak = ui.as_weak();
    ui.global::<App>().on_skin_touch(move |kind, x, y| {
        if let Some(ui) = weak.upgrade() {
            touch(&ui, kind, x, y);
        }
    });
}

// ---- the skins kept, and the Winamp Skin Museum's (skins.webamp.org)

pub fn dir() -> std::path::PathBuf {
    nekozame_tunes_core::store::data_dir().join("skins")
}

/// a file's name made a skin's: no folders, no odd letters, ".wsz"
pub fn file_name(name: &str) -> String {
    let stem = name.rsplit(['/', '\\']).next().unwrap_or(name);
    // (its ending off, when it's a skin's or a zip's: "base-2.91" keeps its ".91")
    let stem = [".wsz", ".zip", ".WSZ", ".ZIP"].iter().find_map(|e| stem.strip_suffix(e)).unwrap_or(stem);
    let clean: String = stem.chars().map(|c| if c.is_alphanumeric() || " -_()".contains(c) { c } else { '_' }).take(60).collect();
    format!("{}.wsz", if clean.trim().is_empty() { "skin" } else { clean.trim() })
}

/// the skins kept, by name
pub fn kept() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir()).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|n| n.ends_with(".wsz")).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// a skin file from elsewhere (picked on the phone, fetched) kept, if it is one: its name
pub fn keep(from: &Path, name: &str) -> Result<String, String> {
    load(from)?;
    let name = file_name(name);
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    std::fs::copy(from, dir().join(&name)).map_err(|e| e.to_string())?;
    Ok(name)
}

/// one of the museum's skins
#[derive(Clone)]
pub struct Listed {
    pub name: String,
    pub shot: String,
    pub url: String,
}

const MUSEUM: &str = "https://api.webamp.org/graphql";

/// the museum's skins for these words (none: its own choice), from this one on: the classic
/// ones it doesn't mark as not for everyone, and how many it gave in all
pub fn museum(query: &str, offset: usize) -> Result<(Vec<Listed>, usize), String> {
    let fields = "md5 filename nsfw screenshot_url download_url";
    let q = if query.trim().is_empty() {
        format!("query($first: Int!, $offset: Int!) {{ skins(first: $first, offset: $offset, sort: MUSEUM) {{ nodes {{ {fields} }} }} }}")
    } else {
        format!("query($q: String!, $first: Int!, $offset: Int!) {{ search_skins(query: $q, first: $first, offset: $offset) {{ {fields} }} }}")
    };
    let body = serde_json::json!({ "query": q, "variables": { "q": query.trim(), "first": 40, "offset": offset } }).to_string();
    let text = ureq::post(MUSEUM)
        .header("Content-Type", "application/json")
        .header("User-Agent", "nekozame-tunes/1.0")
        .send(body)
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let nodes = v["data"]["search_skins"].as_array().or_else(|| v["data"]["skins"]["nodes"].as_array()).cloned().unwrap_or_default();
    let all = nodes.len();
    let list = nodes
        .iter()
        .filter(|n| n["nsfw"].as_bool() != Some(true))
        .filter_map(|n| {
            let name = n["filename"].as_str()?;
            let lower = name.to_lowercase();
            // (.wal: Winamp 3's other kind of skin, not these)
            if lower.ends_with(".wal") {
                return None;
            }
            Some(Listed { name: name.rsplit_once('.').map(|(a, _)| a).unwrap_or(name).replace('_', " "), shot: n["screenshot_url"].as_str()?.to_string(), url: n["download_url"].as_str()?.to_string() })
        })
        .collect();
    Ok((list, all))
}

/// one of the museum's skins fetched and kept: its name
pub fn fetch(skin: &Listed) -> Result<String, String> {
    let mut r = ureq::get(&skin.url).header("User-Agent", "nekozame-tunes/1.0").call().map_err(|e| e.to_string())?;
    let bytes = r.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(|e| e.to_string())?;
    let tmp = nekozame_tunes_core::store::state_dir().join("skin-fetched");
    let _ = std::fs::create_dir_all(nekozame_tunes_core::store::state_dir());
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    let kept = keep(&tmp, &skin.name);
    let _ = std::fs::remove_file(&tmp);
    kept
}

#[cfg(test)]
mod reach {
    use super::{spot, Spot};

    #[test]
    fn a_touch_beside_a_button_is_on_it() {
        // inside play
        assert_eq!(spot(50.0, 95.0), Some(Spot::Button(1)));
        // under the buttons' row, and left of the first
        assert_eq!(spot(50.0, 113.0), Some(Spot::Button(1)));
        assert_eq!(spot(9.0, 97.0), Some(Spot::Button(0)));
        // between the seek bar and the buttons: whichever is nearer
        assert_eq!(spot(50.0, 84.0), Some(Spot::Seek));
        assert_eq!(spot(50.0, 86.0), Some(Spot::Button(1)));
        // the small close and menu corners
        assert_eq!(spot(270.0, 14.0), Some(Spot::Close));
        assert_eq!(spot(2.0, 2.0), Some(Spot::Menu));
        // the title's place: nothing
        assert_eq!(spot(150.0, 35.0), None);
    }
}
