//! nekozame-tunes for Android. The screens are Slint (ui/app.slint), the music is the core's
//! (YouTube Music search, MusicBrainz, lyrics, radio, playlists), YouTube's audio is found by
//! RustyPipe, and Android's own player plays it (java.rs says why that part is Java).

mod app;
mod artist;
mod download;
mod engine;
mod faces;
mod home;
mod i18n;
mod java;
mod media;
mod milk;
mod motion;
mod opus;
mod pages;
mod proxy;
mod skin;
mod stats;
mod stretch;
mod tags;
mod sound;
mod sources;
mod viz;
mod water;
mod yt;

slint::include_modules!();

use std::sync::mpsc::Sender;
use std::sync::Mutex;

/// the worker, kept between activities (Android may close the screen and open it again while
/// the music goes on)
static WORKER: Mutex<Option<Sender<app::Msg>>> = Mutex::new(None);

#[unsafe(no_mangle)]
fn android_main(android: slint::android::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("nekozame-tunes"));
    let dir = android.internal_data_path().unwrap_or_else(|| "/data/local/tmp/nekozame-tunes".into());
    // the core keeps its things where XDG says: here, in the app's own folder
    for (var, sub) in [("HOME", ""), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state")] {
        unsafe { std::env::set_var(var, dir.join(sub)) };
    }
    // frame times in the log (water.rs counts them; Slint's own count too), when a file named
    // "perf" is in the app's folder
    if dir.join("perf").exists() {
        unsafe { std::env::set_var("SLINT_DEBUG_PERFORMANCE", "refresh_lazy,console") };
        water::PERF.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    java::init(&android);
    yt::init(&dir.join("rustypipe"));
    // the animations rest while the app is away or the screen off
    let listen = |e: &slint::android::android_activity::PollEvent<'_>| {
        use slint::android::android_activity::{MainEvent, PollEvent};
        match e {
            PollEvent::Main(MainEvent::Resume { .. }) | PollEvent::Main(MainEvent::GainedFocus) => motion::VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed),
            PollEvent::Main(MainEvent::Pause) | PollEvent::Main(MainEvent::TerminateWindow { .. }) => motion::VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed),
            _ => {}
        }
    };
    if let Err(e) = slint::android::init_with_event_listener(android, listen) {
        log::warn!("Slint: {e}");
    }
    // the phone's language: Spanish, Catalan, else English
    // (or the one picked in Settings)
    let lang = app::language(app::language_kept());
    i18n::set(&lang);
    let ui = AppWindow::new().expect("the window");
    // the pages' words (Slint has them once the window's made)
    if i18n::code() != "en" {
        i18n::pages();
    }
    let tx = {
        let mut w = WORKER.lock().unwrap();
        w.get_or_insert_with(app::start).clone()
    };
    app::connect(&ui, &tx);
    water::install(&ui);
    motion::start(&ui);
    skin::install(&ui);
    let _ = tx.send(app::Msg::Attach(ui.as_weak()));
    ui.run().expect("the window");
}
