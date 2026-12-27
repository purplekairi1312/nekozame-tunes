//! What moves, on the window's own thread: the background (water.rs draws it; here its
//! clock goes on and frames are asked for: 20 a second for the water, 30 for MilkDrop behind a
//! song that plays; none at all when it's still, with Android's battery saver, with the
//! screen off or the app away), the accents turning to a new cover's.

use crate::media::Rgb;
use crate::viz::Spectrum;
use crate::{App, AppWindow, Theme};
use slint::{ComponentHandle, Timer, TimerMode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// the window is up and the screen on (android-activity's resume and pause)
pub static VISIBLE: AtomicBool = AtomicBool::new(true);

/// where the song is, for the bars: the player's last word and when it said it
pub struct Live {
    pub position: f64,
    pub at: Instant,
    pub playing: bool,
    pub spectrum: Option<Arc<Spectrum>>,
}

pub static LIVE: Mutex<Option<Live>> = Mutex::new(None);

thread_local! {
    static DARK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static TIMERS: std::cell::RefCell<Vec<Timer>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// the picture follows the phone's tilt
pub static TILT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    /// the background picked: 0 underwater, 1 MilkDrop (behind Playing); still: no motion
    static MODE: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static STILL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SAVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WATER: Timer = Timer::default();
}

/// the background as picked: its timer runs only while something should move
fn apply(ui: &AppWindow) {
    let mode = MODE.with(|m| m.get());
    ui.global::<App>().set_bg_mode(mode);
    ui.global::<App>().set_still(STILL.with(|s| s.get()));
    let weak = ui.as_weak();
    WATER.with(|t| {
        if t.running() {
            return;
        }
        let mut last = Instant::now();
        t.start(TimerMode::Repeated, Duration::from_millis(33), move || {
            let Some(ui) = weak.upgrade() else { return };
            let dt = last.elapsed().as_secs_f32().min(0.2);
            // the picture moving with the phone's tilt (Settings, Motion): told only when it
            // changed, so a phone lying still draws nothing new
            if VISIBLE.load(Ordering::Relaxed) && TILT.load(Ordering::Relaxed) {
                let (x, y) = crate::java::tilt_now();
                let app = ui.global::<App>();
                if (app.get_tilt_x() - x).abs() > 0.01 || (app.get_tilt_y() - y).abs() > 0.01 {
                    app.set_tilt_x(x);
                    app.set_tilt_y(y);
                    // (the gradient is drawn under the window: drawn again for the new tilt)
                    ui.window().request_redraw();
                }
            }
            // (a Winamp skin's window moves whatever the background does)
            if VISIBLE.load(Ordering::Relaxed) {
                crate::skin::tick(&ui);
            }
            // (the background's own animation off stops the picture's moving, not the
            // visualizer: that has a switch of its own)
            let still = STILL.with(|s| s.get());
            // (a Winamp skin's Visualizer tab was opened by hand: the battery saver stops what
            // moves by itself behind the pages, not what was asked for by name)
            let saver = SAVER.with(|s| s.get());
            let asked = {
                let app = ui.global::<App>();
                app.get_skin_on() && app.get_skin_vis() && app.get_sheet_open()
            };
            if !VISIBLE.load(Ordering::Relaxed) || (saver && !asked) {
                // nothing moves (the battery saver): no MilkDrop either, so the picture
                // stays where it is
                if VISIBLE.load(Ordering::Relaxed) && crate::water::MILK_MIX.with(|m| m.replace(0.0)) > 0.0 {
                    ui.global::<App>().set_milk_live(false);
                    ui.window().request_redraw();
                }
                last = Instant::now();
                return;
            }
            let app = ui.global::<App>();
            show_preset(&ui, false);
            // MilkDrop fades in while music plays (the visualizer on), out over a second when it
            // pauses or stops; the water goes on under it
            // (not with high contrast: the pages stay plain to read)
            // (a Winamp skin's own visualizer, in its player: on with the song paused too, as
            // Winamp's is; it was asked for by name)
            let skins = app.get_skin_on() && app.get_skin_vis() && app.get_sheet_open();
            let want = if app.get_active() && app.get_colours() != 3 && (skins || (!saver && MODE.with(|m| m.get()) == 1 && app.get_playing())) { 1.0 } else { 0.0 };
            let was = crate::water::MILK_MIX.with(|m| m.get());
            let now = if want > was { (was + dt * 1.5).min(1.0) } else { (was - dt * 1.2).max(0.0) };
            crate::water::MILK_MIX.with(|m| m.set(now));
            // (the picture gives way only to a MilkDrop that is really drawn)
            let live = now > 0.0 && crate::milk::ready();
            if app.get_milk_live() != live {
                app.set_milk_live(live);
            }
            // high contrast: solid pages, so the water stops too once MilkDrop is gone
            // (and the background's animation off: nothing to draw without the visualizer)
            if (app.get_colours() == 3 || still) && now == 0.0 && was == 0.0 {
                last = Instant::now();
                return;
            }
            // 30 frames a second (the water's clock going on under MilkDrop too)
            if dt >= 0.032 {
                last = Instant::now();
                if !still {
                    crate::water::CLOCK.with(|c| c.set(c.get() + dt));
                }
                ui.window().request_redraw();
            }
        });
    });
}

thread_local! {
    static PRESET: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// MilkDrop's preset on the screens (its name, whether it's a favourite): when it changed, or
/// when the favourites did (`anyway`)
pub fn show_preset(ui: &AppWindow, anyway: bool) {
    let now = crate::milk::now();
    if !anyway && PRESET.with(|p| *p.borrow() == now) {
        return;
    }
    let app = ui.global::<App>();
    app.set_milk_name(crate::milk::name(&now).into());
    app.set_milk_is_fav(crate::milk::WISH.lock().unwrap().favs.contains(&now));
    PRESET.with(|p| *p.borrow_mut() = now);
}

pub fn set_background(ui: &AppWindow, mode: i32, still: bool) {
    MODE.with(|m| m.set(mode));
    STILL.with(|s| s.set(still));
    apply(ui);
    ui.window().request_redraw();
}

pub fn start(ui: &AppWindow) {
    // the rest that changes slowly: Android's bars and battery saver
    let slow = Timer::default();
    let weak = ui.as_weak();
    let mut saver_at = Instant::now() - Duration::from_secs(5);
    slow.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        let Some(ui) = weak.upgrade() else { return };
        if !VISIBLE.load(Ordering::Relaxed) {
            return;
        }
        let app = ui.global::<App>();
        // (the status bar's icons light on a dark page: inverted colours turn it round)
        // (a Winamp skin on: as its own ground is)
        let theme = ui.global::<Theme>();
        let dark = if theme.get_skinned() { theme.get_k_dark() } else { ui.get_dark_now() != theme.get_inverted() };
        if DARK.with(|d| d.replace(Some(dark))) != Some(dark) {
            crate::java::bars(dark);
        }
        let f = ui.window().scale_factor();
        let [top, bottom, left, right] = crate::java::insets().map(|v| v as f32 / f);
        if (app.get_inset_top() - top).abs() > 0.5 || (app.get_inset_bottom() - bottom).abs() > 0.5 || (app.get_inset_left() - left).abs() > 0.5 || (app.get_inset_right() - right).abs() > 0.5 {
            app.set_inset_top(top);
            app.set_inset_bottom(bottom);
            app.set_inset_left(left);
            app.set_inset_right(right);
        }
        if saver_at.elapsed() > Duration::from_secs(3) {
            saver_at = Instant::now();
            let on = crate::java::power_save();
            if SAVER.with(|s| s.replace(on)) != on {
                apply(&ui);
                ui.window().request_redraw();
            }
        }
    });
    TIMERS.with(|t| {
        let mut t = t.borrow_mut();
        t.clear();
        t.push(slow);
    });
    apply(ui);
}

fn mix(a: slint::Color, b: Rgb, f: f32) -> slint::Color {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    slint::Color::from_rgb_u8(m(a.red(), b.0), m(a.green(), b.1), m(a.blue(), b.2))
}

/// the accents turned to these, over half a second
pub fn accents(ui: &AppWindow, to: [Rgb; 4]) {
    let theme = ui.global::<Theme>();
    let from = [theme.get_pink(), theme.get_soft(), theme.get_lilac(), theme.get_butter()];
    let timer = Timer::default();
    let weak = ui.as_weak();
    let mut step = 0;
    timer.start(TimerMode::Repeated, Duration::from_millis(30), move || {
        let Some(ui) = weak.upgrade() else { return };
        step += 1;
        let f = (step as f32 / 18.0).min(1.0);
        let f = f * f * (3.0 - 2.0 * f);
        let theme = ui.global::<Theme>();
        theme.set_pink(mix(from[0], to[0], f));
        theme.set_soft(mix(from[1], to[1], f));
        theme.set_lilac(mix(from[2], to[2], f));
        theme.set_butter(mix(from[3], to[3], f));
    });
    TIMERS.with(|t| {
        let mut t = t.borrow_mut();
        t.truncate(1);
        t.push(timer);
    });
}
