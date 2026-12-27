//! The equalizer as the phone offers it (Android's own, on the player's sound: Sound.java):
//! its bands, their range, its presets, whether there's bass and space.

#[derive(Clone, Debug, Default)]
pub struct Eq {
    pub available: bool,
    /// the bands' centres in Hz
    pub freqs: Vec<i32>,
    /// a band's range, in millibels
    pub min: i32,
    pub max: i32,
    pub presets: Vec<String>,
    pub bass: bool,
    pub virt: bool,
    /// the bands' levels now (after a preset, its own)
    pub levels: Vec<i32>,
}

impl Eq {
    /// Sound.info's lines
    pub fn parse(text: &str) -> Eq {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() < 4 {
            return Eq::default();
        }
        let head: Vec<i32> = lines[0].split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let nums = |l: &str| -> Vec<i32> { l.split(',').filter_map(|x| x.trim().parse().ok()).collect() };
        let fx: Vec<i32> = lines[3].split_whitespace().filter_map(|x| x.parse().ok()).collect();
        Eq {
            available: head.first().is_some_and(|n| *n > 0),
            min: head.get(1).copied().unwrap_or(-1500),
            max: head.get(2).copied().unwrap_or(1500),
            freqs: nums(lines[1]),
            // (Android's names can end in NULs)
            presets: lines[2].split('\t').map(|p| p.trim_matches(|c: char| c == '\0' || c.is_whitespace())).filter(|p| !p.is_empty()).map(str::to_string).collect(),
            bass: fx.first() == Some(&1),
            virt: fx.get(1) == Some(&1),
            levels: lines.get(4).map(|l| nums(l)).unwrap_or_default(),
        }
    }

    /// a band's level as the screen shows it, -1 to 1
    pub fn shown(&self, level: i32) -> f32 {
        let half = ((self.max - self.min) as f32 / 2.0).max(1.0);
        let mid = (self.max + self.min) as f32 / 2.0;
        ((level as f32 - mid) / half).clamp(-1.0, 1.0)
    }

    pub fn level(&self, shown: f32) -> i32 {
        let half = (self.max - self.min) as f32 / 2.0;
        let mid = (self.max + self.min) as f32 / 2.0;
        (mid + shown.clamp(-1.0, 1.0) * half).round() as i32
    }
}

/// a band's name: its centre, "60", "910", "3.6k", "14k"
pub fn label(hz: i32) -> String {
    if hz >= 10_000 {
        format!("{}k", hz / 1000)
    } else if hz >= 1000 {
        let k = hz as f32 / 1000.0;
        format!("{:.1}k", k).replace(".0k", "k")
    } else {
        hz.to_string()
    }
}

/// a level as someone types it: "3", "-4.5", "+2,5 dB"
pub fn typed_db(text: &str) -> Option<f32> {
    let t = text.trim().to_lowercase().replace("db", "").replace(',', ".").replace('\u{2212}', "-");
    let t = t.trim().trim_start_matches('+');
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    #[test]
    fn typed() {
        assert_eq!(super::typed_db(" +2,5 dB"), Some(2.5));
        assert_eq!(super::typed_db("-3"), Some(-3.0));
        assert_eq!(super::typed_db("\u{2212}3"), Some(-3.0));
        assert_eq!(super::typed_db("loud"), None);
    }
}
