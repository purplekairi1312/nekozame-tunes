//! The little that has to be Java: Android's player (MediaPlayer), the foreground service that
//! keeps it playing with the screen off, and the media session (lock screen, notification,
//! headphone buttons). All of it is in Bridge.java and PlayerService.java; this calls them.
//! Java only plays what it's told and says what happened (poll); every choice is made here.

use jni::objects::{GlobalRef, JClass, JDoubleArray, JIntArray, JObject, JValue};
use jni::JavaVM;
use std::sync::Mutex;

struct Java {
    vm: JavaVM,
    bridge: GlobalRef,
    activity: GlobalRef,
}

static JAVA: Mutex<Option<Java>> = Mutex::new(None);

/// the app's classes are only found through the activity's class loader (a thread made in
/// Rust only sees Android's own)
pub fn init(app: &slint::android::AndroidApp) {
    let run = || -> jni::errors::Result<Java> {
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _)? };
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
        let (bridge, activity) = {
            let mut env = vm.attach_current_thread_permanently()?;
            let loader = env.call_method(&activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
            let name = env.new_string("org.nekozame.tunes.Bridge")?;
            let class = env.call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
            env.call_static_method(<&JClass>::from(&class), "init", "(Landroid/app/Activity;)V", &[JValue::Object(&activity)])?;
            // MilkDrop's GL thread calls back into Rust (milk.rs)
            env.register_native_methods(<&JClass>::from(&class), &crate::milk::natives())?;
            (env.new_global_ref(class)?, env.new_global_ref(activity)?)
        };
        Ok(Java { vm, bridge, activity })
    };
    match run() {
        Ok(j) => *JAVA.lock().unwrap() = Some(j),
        Err(e) => log::error!("Java: {e}"),
    }
}

/// a call into Bridge, from any thread
fn with<T>(f: impl FnOnce(&mut jni::JNIEnv, &JClass, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let guard = JAVA.lock().unwrap();
    let j = guard.as_ref()?;
    let mut env = j.vm.attach_current_thread_permanently().ok()?;
    let r = f(&mut env, <&JClass>::from(j.bridge.as_obj()), j.activity.as_obj());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    r.map_err(|e| log::error!("Java: {e}")).ok()
}

/// the Java machine and Bridge, for a thread that makes many calls of its own (the engine's:
/// its writes wait, and mustn't hold up everyone else's calls)
pub fn handles() -> Option<(JavaVM, GlobalRef)> {
    let guard = JAVA.lock().unwrap();
    let j = guard.as_ref()?;
    let vm = unsafe { JavaVM::from_raw(j.vm.get_java_vm_pointer()).ok()? };
    Some((vm, j.bridge.clone()))
}

/// play this address (a stream or a file), with what the lock screen shows: the app's own
/// engine when it's on and the song is one it can read, Android's player otherwise
pub fn play(url: &str, title: &str, artist: &str, album: &str, live: bool) {
    // (one asking at a time, each with its number: see ASKED)
    let mut asked = ASKED.lock().unwrap();
    *asked += 1;
    let n = *asked;
    if crate::engine::could(url, live) {
        with(|env, c, _| {
            let args = [env.new_string(title)?, env.new_string(artist)?, env.new_string(album)?];
            env.call_static_method(
                c,
                "playEngine",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V",
                &[JValue::Object(&args[0]), JValue::Object(&args[1]), JValue::Object(&args[2]), JValue::Bool(live as u8)],
            )?;
            Ok(())
        });
        crate::engine::play(crate::engine::Meta { url: url.into(), title: title.into(), artist: artist.into(), album: album.into(), live }, n);
        return;
    }
    crate::engine::quiet();
    play_android(url, title, artist, album, live);
}

/// Which song was asked for last: each `play` and `stop` counts one up, under this lock. The
/// engine opens a song on a thread of its own and hands it to Android's player when it can't
/// read it; by then another song may have been asked for (slowly, with the network gone), and
/// the old one would start beside the new. So that hand-over is only made for the asking it
/// belongs to, under the same lock.
static ASKED: Mutex<u64> = Mutex::new(0);

/// the engine couldn't read asking `n`'s song: Android's player takes it, when it is still the
/// song asked for (false: it isn't, nothing done)
pub fn hand_over(n: u64, url: &str, title: &str, artist: &str, album: &str, live: bool) -> bool {
    let asked = ASKED.lock().unwrap();
    if *asked != n {
        return false;
    }
    crate::engine::let_go();
    play_android(url, title, artist, album, live);
    true
}

/// Android's own player (MediaPlayer) plays this
pub fn play_android(url: &str, title: &str, artist: &str, album: &str, live: bool) {
    with(|env, c, _| {
        let args = [env.new_string(url)?, env.new_string(title)?, env.new_string(artist)?, env.new_string(album)?];
        env.call_static_method(
            c,
            "play",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V",
            &[JValue::Object(&args[0]), JValue::Object(&args[1]), JValue::Object(&args[2]), JValue::Object(&args[3]), JValue::Bool(live as u8)],
        )?;
        Ok(())
    });
}

fn call(name: &str) {
    with(|env, c, _| env.call_static_method(c, name, "()V", &[]).map(|_| ()));
}

pub fn toggle() {
    if crate::engine::active() {
        return crate::engine::toggle();
    }
    call("toggle");
}

pub fn stop() {
    let mut asked = ASKED.lock().unwrap();
    *asked += 1;
    crate::engine::stop();
    call("stop");
}

pub fn seek(secs: f64) {
    if crate::engine::active() {
        return crate::engine::seek(secs);
    }
    with(|env, c, _| env.call_static_method(c, "seek", "(J)V", &[JValue::Long((secs * 1000.0) as i64)]).map(|_| ()));
}

/// what the title and artist became (MusicBrainz's words), for the lock screen
pub fn describe(title: &str, artist: &str, album: &str) {
    with(|env, c, _| {
        let args = [env.new_string(title)?, env.new_string(artist)?, env.new_string(album)?];
        env.call_static_method(
            c,
            "describe",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&args[0]), JValue::Object(&args[1]), JValue::Object(&args[2])],
        )?;
        Ok(())
    });
}

/// the cover for the lock screen and notification (a JPEG or PNG as it came)
pub fn art(bytes: &[u8]) {
    with(|env, c, _| {
        let a = env.byte_array_from_slice(bytes)?;
        env.call_static_method(c, "art", "([B)V", &[JValue::Object(&a)]).map(|_| ())
    });
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct State {
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
    pub loading: bool,
}

pub fn state() -> State {
    if crate::engine::active() {
        return crate::engine::state();
    }
    with(|env, c, _| {
        let a = JDoubleArray::from(env.call_static_method(c, "state", "()[D", &[])?.l()?);
        let mut v = [0.0; 4];
        env.get_double_array_region(&a, 0, &mut v)?;
        Ok(State { position: v[0] / 1000.0, duration: v[1] / 1000.0, playing: v[2] > 0.0, loading: v[3] > 0.0 })
    })
    .unwrap_or_default()
}

#[derive(Debug, PartialEq)]
pub enum Event {
    /// Android's answer to ask_write
    WriteAllowed(bool),
    Ended,
    Next,
    Prev,
    Failed,
    /// the login page closed, logged in
    LoggedIn,
    Exported,
    /// a file picked to import, its text
    Imported(String),
    /// the file couldn't be written or read
    NotSaved,
    /// the Bandcamp login page closed, logged in
    BandcampIn,
    /// MilkDrop tapped: back to the cover
    MilkTap,
    /// the song got ready ahead is on now (gapless, or after the crossfade)
    Advanced,
    /// Android's Back
    Back,
    /// a picture picked for the background: where its copy is
    PicturePicked(String),
    /// a skin file picked: where its copy is, and its name
    SkinPicked(String, String),
    /// a link, or a music file (its copy's path), opened with the app
    Opened(String),
}

/// what happened since last asked: a song ended, a button on the lock screen or headphones
pub fn poll() -> Option<Event> {
    if let Some(e) = crate::engine::event() {
        return Some(e);
    }
    let code = with(|env, c, _| env.call_static_method(c, "poll", "()I", &[])?.i())?;
    match code {
        // the lock screen's and the headphones' buttons while the engine plays: the engine's
        15 => {
            crate::engine::toggle();
            None
        }
        16 => {
            crate::engine::pause();
            None
        }
        21 => {
            crate::engine::resume();
            None
        }
        17 => {
            let ms = with(|env, c, _| env.get_static_field(c, "engineSeek", "J")?.j()).unwrap_or(0);
            crate::engine::seek(ms as f64 / 1000.0);
            None
        }
        1 => Some(Event::Ended),
        2 => Some(Event::Next),
        3 => Some(Event::Prev),
        4 => Some(Event::Failed),
        5 => Some(Event::LoggedIn),
        6 => Some(Event::Exported),
        7 => Some(Event::Imported(text("takeImported"))),
        8 => Some(Event::NotSaved),
        9 => Some(Event::BandcampIn),
        10 => Some(Event::MilkTap),
        11 => Some(Event::Advanced),
        12 => Some(Event::Back),
        13 => Some(Event::PicturePicked(text("takePicked"))),
        14 => {
            let t = text("takePicked");
            let (path, name) = t.split_once('\n').unwrap_or((&t, "skin"));
            Some(Event::SkinPicked(path.to_string(), name.to_string()))
        }
        18 => Some(Event::Opened(text("takeOpened"))),
        19 => Some(Event::WriteAllowed(true)),
        20 => Some(Event::WriteAllowed(false)),
        _ => None,
    }
}

/// asks for the music on the phone (Android shows its own question once)
/// every music file the phone's own list knows (the SD card's too): their paths
pub fn audio_files() -> Vec<String> {
    with(|env, c, _| {
        let o = env.call_static_method(c, "audioFiles", "()Ljava/lang/String;", &[])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(o))?.into();
        Ok(s)
    })
    .map(|s| s.lines().map(str::to_string).collect())
    .unwrap_or_default()
}

pub fn ask_audio() {
    with(|env, c, a| env.call_static_method(c, "askAudio", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// how much of each side Android's bars cover, in pixels: top, bottom, left, right
pub fn insets() -> [i32; 4] {
    with(|env, c, a| {
        let arr = JIntArray::from(env.call_static_method(c, "insets", "(Landroid/app/Activity;)[I", &[JValue::Object(a)])?.l()?);
        let mut v = [0; 4];
        env.get_int_array_region(&arr, 0, &mut v)?;
        Ok(v)
    })
    .unwrap_or([0; 4])
}

fn text(method: &str) -> String {
    with(|env, c, _| {
        let o = env.call_static_method(c, method, "()Ljava/lang/String;", &[])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(o))?.into();
        Ok(s)
    })
    .unwrap_or_default()
}

/// a site's login page ("youtube": Google's; "bandcamp"), in a WebView (LoginActivity)
pub fn login(site: &str) {
    with(|env, c, a| {
        let s = env.new_string(site)?;
        env.call_static_method(c, "login", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(a), JValue::Object(&s)]).map(|_| ())
    });
}

/// a cookie into the WebView's store (pasted cookies), as a Set-Cookie line
pub fn set_cookie(url: &str, line: &str) {
    with(|env, c, _| {
        let (u, l) = (env.new_string(url)?, env.new_string(line)?);
        env.call_static_method(c, "setCookie", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&u), JValue::Object(&l)]).map(|_| ())
    });
    call("flushCookies");
}

/// logged out: the cookies at these addresses, of this domain, gone
pub fn clear_cookies(urls: &[&str], domain: &str) {
    with(|env, c, _| {
        let list = env.new_object_array(urls.len() as i32, "java/lang/String", JObject::null())?;
        for (i, u) in urls.iter().enumerate() {
            let s = env.new_string(u)?;
            env.set_object_array_element(&list, i as i32, s)?;
        }
        let d = env.new_string(domain)?;
        env.call_static_method(c, "clearCookies", "([Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&list), JValue::Object(&d)]).map(|_| ())
    });
}

/// the WebView's cookies for this address, as a Cookie header
pub fn cookies(url: &str) -> String {
    with(|env, c, _| {
        let u = env.new_string(url)?;
        let o = env.call_static_method(c, "cookies", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&u)])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(o))?.into();
        Ok(s)
    })
    .unwrap_or_default()
}

/// Android's picker asks where; the text is written there
pub fn export_to(name: &str, json: &str) {
    with(|env, c, a| {
        let (n, j) = (env.new_string(name)?, env.new_string(json)?);
        env.call_static_method(c, "exportTo", "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(a), JValue::Object(&n), JValue::Object(&j)]).map(|_| ())
    });
}

/// Android's picker asks which file; its text comes back as Event::Imported
/// Android's picker, for a Winamp skin file
pub fn pick_skin() {
    with(|env, c, a| env.call_static_method(c, "pickSkin", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// Android's picker, for a picture of the phone's (the background)
pub fn pick_picture() {
    with(|env, c, a| env.call_static_method(c, "pickPicture", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

pub fn import_from() {
    with(|env, c, a| env.call_static_method(c, "importFrom", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// a server's password or token, sealed with Android's keystore (Secrets.java)
pub fn keep_secret(name: &str, secret: &str) -> bool {
    with(|env, c, _| {
        let (n, s) = (env.new_string(name)?, env.new_string(secret)?);
        env.call_static_method(c, "keepSecret", "(Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(&n), JValue::Object(&s)])?.z()
    })
    .unwrap_or(false)
}

pub fn secret(name: &str) -> Option<String> {
    with(|env, c, _| {
        let n = env.new_string(name)?;
        let o = env.call_static_method(c, "secret", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&n)])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(o))?.into();
        Ok(s)
    })
    .filter(|s| !s.is_empty())
}

/// Android's battery saver is on
pub fn power_save() -> bool {
    with(|env, c, _| env.call_static_method(c, "powerSave", "()Z", &[])?.z()).unwrap_or(false)
}


/// a new file in Music: Android's media library told
pub fn scan(path: &str) {
    with(|env, c, _| {
        let p = env.new_string(path)?;
        env.call_static_method(c, "scan", "(Ljava/lang/String;)V", &[JValue::Object(&p)]).map(|_| ())
    });
}

/// the phone's language ("es", "ca", "en"...)
pub fn language() -> String {
    with(|env, c, _| {
        let o = env.call_static_method(c, "language", "()Ljava/lang/String;", &[])?.l()?;
        let s: String = env.get_string(&jni::objects::JString::from(o))?.into();
        Ok(s)
    })
    .unwrap_or_default()
}

/// the music on the phone may be read (Android's permission)
pub fn audio_allowed() -> bool {
    with(|env, c, _| env.call_static_method(c, "audioAllowed", "()Z", &[])?.z()).unwrap_or(true)
}

/// the status bar's icons for the theme (light ones on the dark theme)
pub fn bars(dark: bool) {
    let _ = with(|env, c, a| env.call_static_method(c, "bars", "(Landroid/app/Activity;Z)V", &[JValue::Object(a), JValue::Bool(dark as u8)]).map(|_| ()));
}

/// the launcher's icon: 0 the bubble with ♫, 1 with ♪
pub fn set_icon(which: i32) {
    let _ = with(|env, c, _| env.call_static_method(c, "icon", "(I)V", &[JValue::Int(which)]).map(|_| ()));
}

/// which icon the launcher shows
pub fn icon() -> i32 {
    with(|env, c, _| env.call_static_method(c, "iconNow", "()I", &[])?.i()).unwrap_or(0)
}

/// the next song, got ready to follow the one on (gapless, or for the crossfade), with its
/// levelling's gain
pub fn preload(url: &str, title: &str, artist: &str, album: &str, gain_db: f32) {
    let engines = crate::engine::could(url, false);
    if crate::engine::active() {
        // (a song the engine can't read isn't got ready: it starts when this one ends)
        if engines {
            crate::engine::preload(crate::engine::Meta { url: url.into(), title: title.into(), artist: artist.into(), album: album.into(), live: false }, gain_db);
        }
        return;
    }
    // (Android's player is on and the next is the engine's: it starts there when this one ends)
    if engines {
        return;
    }
    with(|env, c, _| {
        let args = [env.new_string(url)?, env.new_string(title)?, env.new_string(artist)?, env.new_string(album)?];
        env.call_static_method(
            c,
            "preload",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;F)V",
            &[JValue::Object(&args[0]), JValue::Object(&args[1]), JValue::Object(&args[2]), JValue::Object(&args[3]), JValue::Float(gain_db)],
        )?;
        Ok(())
    });
}

/// nothing got ready to follow (the queue changed)
pub fn drop_next() {
    crate::engine::drop_next();
    call("dropNext");
}

pub fn set_speed(speed: f32) {
    crate::engine::set_speed(speed);
    with(|env, c, _| env.call_static_method(c, "setSpeed", "(F)V", &[JValue::Float(speed)]).map(|_| ()));
}

/// the crossfade in milliseconds (0: gapless)
pub fn set_crossfade(ms: i32) {
    crate::engine::set_crossfade(ms);
    with(|env, c, _| env.call_static_method(c, "setCrossfade", "(I)V", &[JValue::Int(ms)]).map(|_| ()));
}

/// the balance between left and right, -1 to 1
pub fn set_balance(b: f32) {
    crate::engine::set_balance(b);
    with(|env, c, _| env.call_static_method(c, "setBalance", "(F)V", &[JValue::Float(b)]).map(|_| ()));
}

/// pause while another app has the sound for a moment, or play on over it
pub fn set_pause_for_others(on: bool) {
    with(|env, c, _| env.call_static_method(c, "setPauseForOthers", "(Z)V", &[JValue::Bool(on as u8)]).map(|_| ()));
}

/// the phone's music volume, 0 to 1
pub fn volume() -> f32 {
    with(|env, c, _| env.call_static_method(c, "volume", "()F", &[])?.f()).unwrap_or(1.0)
}

pub fn set_volume(v: f32) {
    with(|env, c, _| env.call_static_method(c, "setVolume", "(F)V", &[JValue::Float(v)]).map(|_| ()));
}

/// a web page, in the browser
pub fn open_url(url: &str) {
    with(|env, c, a| {
        let u = env.new_string(url)?;
        env.call_static_method(c, "openUrl", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(a), JValue::Object(&u)]).map(|_| ())
    });
}

/// Android's page where the links this app opens are chosen
/// asks Android to let the app change this music file: false when it can't be asked
pub fn ask_write(path: &str) -> bool {
    with(|env, c, a| {
        let p = env.new_string(path)?;
        env.call_static_method(c, "askWrite", "(Landroid/app/Activity;Ljava/lang/String;)Z", &[JValue::Object(a), JValue::Object(&p)])?.z()
    })
    .unwrap_or(false)
}

/// what the login pages left behind, cleared: their cache and the sites' own storage. The
/// cookies stay (they are the logins)
pub fn trim_web() {
    with(|env, c, a| env.call_static_method(c, "trimWeb", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// the phone's tilt listened to (for the picture behind the app), or not
pub fn tilt(on: bool) {
    with(|env, c, _| env.call_static_method(c, "tilt", "(Z)V", &[JValue::Bool(on as u8)]).map(|_| ()));
}

/// how the phone is tilted against how it's usually held: left-right and up-down, -1 to 1
pub fn tilt_now() -> (f32, f32) {
    with(|env, c, _| env.call_static_method(c, "tiltNow", "()J", &[])?.j()).map(|v| (f32::from_bits((v >> 32) as u32), f32::from_bits(v as u32))).unwrap_or((0.0, 0.0))
}

pub fn open_defaults() {
    with(|env, c, a| env.call_static_method(c, "openDefaults", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// a picture picked for a home-screen shortcut with it as its icon
pub fn pick_icon() {
    with(|env, c, a| env.call_static_method(c, "pickIcon", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// Android's accessibility settings (where its mono sound is)
pub fn open_accessibility() {
    with(|env, c, a| env.call_static_method(c, "openAccessibility", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// the equalizer's preamp, in dB
pub fn set_preamp(db: f32) {
    crate::engine::set_preamp(db);
    with(|env, c, _| env.call_static_method(c, "setPreamp", "(F)V", &[JValue::Float(db)]).map(|_| ()));
}

/// the levelling's gain for the song on, in dB
pub fn set_gain(db: f32) {
    crate::engine::set_gain(db);
    with(|env, c, _| env.call_static_method(c, "setGain", "(F)V", &[JValue::Float(db)]).map(|_| ()));
}

/// the equalizer: on, a preset (or -1 and the bands' levels in millibels), bass and space (0 to
/// 1000)
pub fn set_eq(on: bool, preset: i32, levels: &[i32], bass: i32, virt: i32) {
    if crate::engine::on() {
        // (its own equalizer; Android's, which is only on Android's player, stays off)
        crate::engine::set_eq(on, preset, levels, bass);
        with(|env, c, _| {
            let arr = env.new_int_array(0)?;
            env.call_static_method(c, "setEq", "(ZI[III)V", &[JValue::Bool(0), JValue::Int(-1), JValue::Object(&arr), JValue::Int(0), JValue::Int(0)]).map(|_| ())
        });
        return;
    }
    with(|env, c, _| {
        let arr = env.new_int_array(levels.len() as i32)?;
        env.set_int_array_region(&arr, 0, levels)?;
        env.call_static_method(c, "setEq", "(ZI[III)V", &[JValue::Bool(on as u8), JValue::Int(preset), JValue::Object(&arr), JValue::Int(bass), JValue::Int(virt)]).map(|_| ())
    });
}

/// what the phone's equalizer offers (see Sound.java's info), "" for none
pub fn eq_info() -> String {
    if crate::engine::on() {
        return crate::engine::eq_info();
    }
    text("eqInfo")
}

/// Android's share sheet, with this text
pub fn share(text: &str) {
    with(|env, c, a| {
        let t = env.new_string(text)?;
        env.call_static_method(c, "share", "(Landroid/app/Activity;Ljava/lang/String;)V", &[JValue::Object(a), JValue::Object(&t)]).map(|_| ())
    });
}

/// a music file handed to another app (Android's own list of them), with these words: false
/// when the phone's music list doesn't know the file
pub fn share_file(path: &str, text: &str) -> bool {
    with(|env, c, a| {
        let (p, t) = (env.new_string(path)?, env.new_string(text)?);
        env.call_static_method(c, "shareFile", "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(a), JValue::Object(&p), JValue::Object(&t)])?.z()
    })
    .unwrap_or(false)
}

/// the app to the back (Back with nothing open), the music going on
pub fn to_back() {
    with(|env, c, a| env.call_static_method(c, "toBack", "(Landroid/app/Activity;)V", &[JValue::Object(a)]).map(|_| ()));
}

/// how far the phone's clock is from UTC now, in seconds
pub fn utc_offset() -> i64 {
    with(|env, c, _| env.call_static_method(c, "utcOffset", "()I", &[])?.i()).unwrap_or(0) as i64
}

/// the phone's own colours (Android 12+, Bridge.materialColors), as ARGB; none before
pub fn material_colors() -> Vec<u32> {
    with(|env, c, _| {
        let arr = JIntArray::from(env.call_static_method(c, "materialColors", "()[I", &[])?.l()?);
        let n = env.get_array_length(&arr)? as usize;
        let mut v = vec![0i32; n];
        env.get_int_array_region(&arr, 0, &mut v)?;
        Ok(v.into_iter().map(|x| x as u32).collect())
    })
    .unwrap_or_default()
}
