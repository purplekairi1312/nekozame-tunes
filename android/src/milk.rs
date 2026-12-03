//! MilkDrop: projectM 4 (built from its source with the NDK, build.sh), drawing in a small GL
//! surface Android holds over the cover's photo (Milkdrop.java). Java only hosts the surface
//! and passes its moments here (made, resized, a frame, gone, swiped); projectM is told
//! everything from Rust: the song's own sound, decoded for the visualizer (viz.rs), the
//! presets (MilkDrop's "Cream of the Crop", fetched once), a new one every 25 seconds, 30
//! frames a second at most.
//!
//! The presets are kept packed, all in one file (a zip, about a tenth of what ten thousand
//! small files take on a phone); the one to show is unpacked alone, and which comes next is
//! chosen here (projectM's own playlist wants each preset as a file).

use crate::motion::LIVE;
use jni::objects::JClass;
use jni::sys::jint;
use jni::JNIEnv;
use nekozame_tunes_core::store;
use std::ffi::{c_char, c_void, CString};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[allow(non_camel_case_types)]
type handle = *mut c_void;

unsafe extern "C" {
    fn projectm_create() -> handle;
    fn projectm_destroy(pm: handle);
    fn projectm_set_window_size(pm: handle, w: usize, h: usize);
    fn projectm_set_fps(pm: handle, fps: i32);
    fn projectm_set_preset_duration(pm: handle, secs: f64);
    fn projectm_set_soft_cut_duration(pm: handle, secs: f64);
    fn projectm_set_hard_cut_enabled(pm: handle, on: bool);
    fn projectm_set_aspect_correction(pm: handle, on: bool);
    fn projectm_set_texture_search_paths(pm: handle, paths: *const *const c_char, count: usize);
    fn projectm_pcm_add_float(pm: handle, samples: *const f32, count: u32, channels: i32);
    fn projectm_opengl_render_frame(pm: handle);
    fn projectm_load_preset_file(pm: handle, file: *const c_char, smooth: bool);
    fn glGetString(name: u32) -> *const c_char;
    fn glGetError() -> u32;
}

/// what the app asks of MilkDrop (app.rs writes, the thread that draws reads): the presets
/// kept as favourites (their paths from the presets' folder), only those shown, and what to do
/// at the next frame
#[derive(Default)]
pub struct Wish {
    pub favs: Vec<String>,
    pub only: bool,
    /// the list of presets to be made again (only favourites turned on or off, or changed)
    pub again: bool,
    pub next: bool,
    /// this preset now
    pub show: Option<String>,
}

pub static WISH: Mutex<Wish> = Mutex::new(Wish { favs: Vec::new(), only: false, again: false, next: false, show: None });

/// the preset that's on: its path from the presets' folder ("" before the first)
pub static NOW: Mutex<String> = Mutex::new(String::new());

pub fn now() -> String {
    NOW.lock().unwrap().clone()
}

/// a preset's name to show: its file's, without the folders and ".milk"
pub fn name(preset: &str) -> String {
    let file = preset.rsplit('/').next().unwrap_or(preset);
    file.strip_suffix(".milk").unwrap_or(file).to_string()
}

/// the names in the pack (read once: its list of ten thousand)
static NAMES: Mutex<Option<std::sync::Arc<Vec<String>>>> = Mutex::new(None);

fn names() -> std::sync::Arc<Vec<String>> {
    let mut kept = NAMES.lock().unwrap();
    if let Some(n) = kept.as_ref() {
        return n.clone();
    }
    let mut out: Vec<String> = std::fs::File::open(pack_file())
        .ok()
        .and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).ok())
        .map(|z| z.file_names().filter(|n| n.ends_with(".milk")).map(str::to_string).collect())
        .unwrap_or_default();
    out.sort_by_key(|p| name(p).to_lowercase());
    let out = std::sync::Arc::new(out);
    if !out.is_empty() {
        *kept = Some(out.clone());
    }
    out
}

/// every preset there is (its path in the pack), by name
pub fn all() -> Vec<String> {
    names().to_vec()
}

/// one preset out of the pack, as a file projectM can read: where it is
fn unpacked(preset: &str) -> Option<PathBuf> {
    use std::io::Read;
    let f = std::fs::File::open(pack_file()).ok()?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut text = Vec::new();
    z.by_name(preset).ok()?.read_to_end(&mut text).ok()?;
    let out = store::data_dir().join("milkdrop-now.milk");
    std::fs::write(&out, text).ok()?;
    Some(out)
}

/// this preset on (logged: MilkDrop's presets vary a lot, some draw little)
fn show(m: &mut Milk, preset: &str, smooth: bool) {
    if let Some(c) = unpacked(preset).and_then(|p| CString::new(p.display().to_string()).ok()) {
        unsafe { projectm_load_preset_file(m.pm, c.as_ptr(), smooth) };
        log::info!("MilkDrop: preset {preset}");
        *NOW.lock().unwrap() = preset.to_string();
        m.since = Instant::now();
    }
}

/// the presets to go through: the favourites when only they are wanted (those still there),
/// else every preset
fn fill(m: &mut Milk) {
    let (favs, only) = {
        let w = WISH.lock().unwrap();
        (w.favs.clone(), w.only)
    };
    let all = names();
    let mine: Vec<String> = if only { favs.into_iter().filter(|f| all.contains(f)).collect() } else { Vec::new() };
    m.list = if mine.is_empty() { all } else { std::sync::Arc::new(mine) };
}

/// another preset, any of the list's but the one on
fn another(m: &mut Milk, smooth: bool) {
    if m.list.is_empty() {
        return;
    }
    // (a small generator of its own: xorshift, started from the clock)
    m.seed ^= m.seed << 13;
    m.seed ^= m.seed >> 7;
    m.seed ^= m.seed << 17;
    let mut i = (m.seed % m.list.len() as u64) as usize;
    if m.list.len() > 1 && m.list[i] == *NOW.lock().unwrap() {
        i = (i + 1) % m.list.len();
    }
    let preset = m.list[i].clone();
    show(m, &preset, smooth);
}

/// what the app asked since the last frame; and a new preset when this one has had its time
fn wishes(m: &mut Milk) {
    let (again, next, shown) = {
        let mut w = WISH.lock().unwrap();
        (std::mem::take(&mut w.again), std::mem::take(&mut w.next), w.show.take())
    };
    if again {
        fill(m);
    }
    if let Some(preset) = shown {
        show(m, &preset, true);
    } else if next || again || m.since.elapsed() >= Duration::from_secs(25) {
        another(m, true);
    }
}

fn gl(name: u32) -> String {
    let p = unsafe { glGetString(name) };
    if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

const PACK: &str = "https://github.com/projectM-visualizer/presets-cream-of-the-crop/archive/refs/heads/master.tar.gz";
const TEXTURES: &str = "https://github.com/projectM-visualizer/presets-milkdrop-texture-pack/archive/refs/heads/master.tar.gz";

/// where the presets were before, each a file of its own (packed and removed when found)
pub fn presets_dir() -> PathBuf {
    store::data_dir().join("milkdrop-presets")
}

/// the presets, packed
pub fn pack_file() -> PathBuf {
    store::data_dir().join("milkdrop-presets.zip")
}

fn textures_dir() -> PathBuf {
    store::data_dir().join("milkdrop-textures")
}

/// the presets are here (else they're fetched first, about 11 MB)
pub fn ready() -> bool {
    pack_file().exists()
}

fn unpack(url: &str, into: &PathBuf) -> Result<(), String> {
    let body = ureq::get(url).call().map_err(|e| format!("MilkDrop's presets: {e}"))?.into_body();
    let gz = flate2::read::GzDecoder::new(body.into_reader());
    let _ = std::fs::remove_dir_all(into);
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    tar::Archive::new(gz).unpack(into).map_err(|e| format!("MilkDrop's presets didn't unpack: {e}"))?;
    std::fs::write(into.join(".done"), "").map_err(|e| e.to_string())
}

/// the presets as they come (a tar of files), packed into our one file as they're read: none
/// of them is ever a file of its own
fn pack(mut each: impl FnMut(&mut dyn FnMut(&str, &[u8]) -> Result<(), String>) -> Result<(), String>) -> Result<(), String> {
    use std::io::Write;
    let part = pack_file().with_extension("part");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&part).map_err(|e| e.to_string())?);
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut n = 0;
    each(&mut |name, bytes| {
        if name.ends_with(".milk") {
            z.start_file(name, how).map_err(|e| e.to_string())?;
            z.write_all(bytes).map_err(|e| e.to_string())?;
            n += 1;
        }
        Ok(())
    })?;
    z.finish().map_err(|e| e.to_string())?;
    if n == 0 {
        let _ = std::fs::remove_file(&part);
        return Err("no presets in the pack".into());
    }
    std::fs::rename(&part, pack_file()).map_err(|e| e.to_string())?;
    *NAMES.lock().unwrap() = None;
    Ok(())
}

/// the presets of before (a folder of ten thousand files) packed, and the folder gone
fn pack_old() -> Result<(), String> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, put: &mut dyn FnMut(&str, &[u8]) -> Result<(), String>) -> Result<(), String> {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, put)?;
            } else if p.extension().is_some_and(|x| x == "milk")
                && let (Ok(rel), Ok(bytes)) = (p.strip_prefix(root), std::fs::read(&p))
            {
                put(&rel.display().to_string(), &bytes)?;
            }
        }
        Ok(())
    }
    let root = presets_dir();
    pack(|put| walk(&root, &root, put))?;
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// MilkDrop's presets and the pictures they draw with, fetched once
pub fn fetch() -> Result<(), String> {
    if !textures_dir().join(".done").exists() {
        // presets that find no picture still draw: not having them isn't a failure
        let _ = unpack(TEXTURES, &textures_dir());
    }
    if presets_dir().join(".done").exists() && pack_old().is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(presets_dir());
    let body = ureq::get(PACK).call().map_err(|e| format!("MilkDrop's presets: {e}"))?.into_body();
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(body.into_reader()));
    pack(|put| {
        use std::io::Read;
        for entry in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let name = entry.path().map_err(|e| e.to_string())?.display().to_string();
            if name.ends_with(".milk") {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
                put(&name, &bytes)?;
            }
        }
        Ok(())
    })
}

/// projectM on the GL thread (Java's GLSurfaceView): made when its surface is, gone with it
struct Milk {
    pm: handle,
    /// the presets gone through, when the one on came on, and what the next is drawn from
    list: std::sync::Arc<Vec<String>>,
    since: Instant,
    seed: u64,
    last: Instant,
    frames: u64,
    size: (u32, u32),
}

thread_local! {
    static MILK: std::cell::RefCell<Option<Milk>> = const { std::cell::RefCell::new(None) };
}

fn drop_milk() {
    MILK.with(|m| {
        if let Some(m) = m.borrow_mut().take() {
            unsafe { projectm_destroy(m.pm) };
        }
    });
}

extern "system" fn created(_env: JNIEnv, _class: JClass) {
    created_inner();
}

fn created_inner() {
    drop_milk();
    unsafe {
        let pm = projectm_create();
        if pm.is_null() {
            log::warn!("MilkDrop: projectM didn't start");
            return;
        }
        projectm_set_fps(pm, 30);
        projectm_set_preset_duration(pm, 25.0);
        projectm_set_soft_cut_duration(pm, 3.0);
        projectm_set_hard_cut_enabled(pm, false);
        projectm_set_aspect_correction(pm, true);
        if let Ok(t) = CString::new(textures_dir().display().to_string()) {
            let paths = [t.as_ptr()];
            projectm_set_texture_search_paths(pm, paths.as_ptr(), 1);
        }
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
        let mut milk = Milk { pm, list: std::sync::Arc::new(Vec::new()), since: Instant::now(), seed, last: Instant::now(), frames: 0, size: (0, 0) };
        fill(&mut milk);
        log::info!("MilkDrop: {} on {} ({}), {} presets", gl(0x1F02), gl(0x1F01), gl(0x1F00), milk.list.len());
        another(&mut milk, false);
        MILK.with(|m| *m.borrow_mut() = Some(milk));
    }
}

extern "system" fn resized(_env: JNIEnv, _class: JClass, w: jint, h: jint) {
    MILK.with(|m| {
        if let Some(m) = m.borrow().as_ref() {
            unsafe { projectm_set_window_size(m.pm, w.max(1) as usize, h.max(1) as usize) };
        }
    });
}

/// a frame: the sound of the last thirtieth of a second where the song is now, then drawn;
/// never more than 30 a second
extern "system" fn frame(_env: JNIEnv, _class: JClass) {
    MILK.with(|m| {
        let mut m = m.borrow_mut();
        let Some(m) = m.as_mut() else { return };
        wishes(m);
        let wait = Duration::from_millis(33).saturating_sub(m.last.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        m.last = Instant::now();
        let samples: Vec<f32> = {
            let live = LIVE.lock().unwrap();
            live.as_ref()
                .filter(|l| l.playing)
                .and_then(|l| {
                    let at = l.position + l.at.elapsed().as_secs_f64();
                    l.spectrum.as_ref().map(|s| s.pcm_at(at, 1.0 / 30.0))
                })
                .unwrap_or_default()
        };
        unsafe {
            if !samples.is_empty() {
                projectm_pcm_add_float(m.pm, samples.as_ptr(), samples.len() as u32, 1);
            }
            projectm_opengl_render_frame(m.pm);
            let e = glGetError();
            if e != 0 {
                log::warn!("MilkDrop: GL error {e:#x}");
            }
        }
        m.frames += 1;
        if m.frames % 150 == 1 {
            log::info!("MilkDrop: frame {} ({} samples)", m.frames, samples.len());
        }
    });
}

extern "system" fn gone(_env: JNIEnv, _class: JClass) {
    drop_milk();
}

extern "system" fn next(_env: JNIEnv, _class: JClass) {
    MILK.with(|m| {
        if let Some(m) = m.borrow_mut().as_mut() {
            another(m, true);
        }
    });
}

/// Bridge's native methods, for Milkdrop.java's GL thread
pub fn natives() -> Vec<jni::NativeMethod> {
    let n = |name: &str, sig: &str, f: *mut c_void| jni::NativeMethod { name: name.into(), sig: sig.into(), fn_ptr: f };
    vec![
        n("milkCreated", "()V", created as *mut c_void),
        n("milkSize", "(II)V", resized as *mut c_void),
        n("milkFrame", "()V", frame as *mut c_void),
        n("milkGone", "()V", gone as *mut c_void),
        n("milkNext", "()V", next as *mut c_void),
    ]
}

/// projectM in the window's own GL context (water.rs, under the window): made when first
/// needed, a frame drawn with the sound since the last one; false when it can't draw
pub fn draw_here(w: u32, h: u32) -> bool {
    MILK.with(|m| {
        if m.borrow().is_none() {
            created_here();
        }
        let mut m = m.borrow_mut();
        let Some(m) = m.as_mut() else { return false };
        wishes(m);
        if m.size != (w, h) {
            m.size = (w, h);
            unsafe { projectm_set_window_size(m.pm, w.max(1) as usize, h.max(1) as usize) };
        }
        let samples: Vec<f32> = {
            let live = LIVE.lock().unwrap();
            live.as_ref()
                .filter(|l| l.playing)
                .and_then(|l| {
                    let at = l.position + l.at.elapsed().as_secs_f64();
                    l.spectrum.as_ref().map(|s| s.pcm_at(at, m.last.elapsed().as_secs_f64().clamp(0.01, 0.1)))
                })
                .unwrap_or_default()
        };
        m.last = Instant::now();
        unsafe {
            if !samples.is_empty() {
                projectm_pcm_add_float(m.pm, samples.as_ptr(), samples.len() as u32, 1);
            }
            projectm_opengl_render_frame(m.pm);
        }
        true
    })
}

fn created_here() {
    created_inner();
}

/// projectM gone (the window's GL context is)
pub fn drop_here() {
    drop_milk();
}
