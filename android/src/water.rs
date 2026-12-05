//! The background: under the window (drawn transparent on top), on the GPU, in the GL context
//! Slint's renderer draws with. One shader: a gradient of the picture's colours (the picture
//! itself is an image over it, app.slint; the gradient shows when it's picked instead). Or
//! MilkDrop (projectM), behind
//! Playing. Drawn when the window is; motion.rs asks for frames (20 a second, MilkDrop 30) only
//! while something should move.

use crate::AppWindow;
use glow::HasContext;
use slint::{ComponentHandle, GraphicsAPI, RenderingState};
use std::cell::{Cell, RefCell};

const VERTEX: &str = r#"#version 300 es
void main() {
    // one triangle over the whole window
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAGMENT: &str = r#"#version 300 es
precision highp float;
uniform vec2 size;
uniform float t;
uniform float dark;
uniform float alpha;
uniform vec3 base;
uniform vec3 c1;
uniform vec3 c2;
uniform vec3 c3;
// how far the phone's tilt moves the gradient (Settings, Motion), as a part of the screen
uniform vec2 shift;
out vec4 colour;

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }

float blob(vec2 p, vec2 at, float r) {
    float d = distance(p, at) / r;
    return exp(-d * d);
}

void main() {
    // a gradient of the app's colours as they are now (the paper, the fill, the two others:
    // they follow the cover that plays, or the phone's own colours): soft lights drifting on a
    // page bent like silk, fine bright folds over it
    vec2 uv = gl_FragCoord.xy / size - shift;
    float aspect = size.x / size.y;
    vec2 p = vec2(uv.x * aspect, uv.y);
    float s = t * 0.06;
    vec2 q = p;
    q += 0.11 * vec2(sin(q.y * 3.1 + s * 1.7), cos(q.x * 2.7 - s * 1.3));
    q += 0.06 * vec2(sin(q.y * 6.3 - s * 1.1 + 1.7), cos(q.x * 5.9 + s * 0.9 + 0.6));
    // (on a dark page the colours are held back, so the words over them read)
    float hold = mix(1.0, 0.72, dark);
    float k = mix(0.80, 0.62, dark);
    vec3 a = c1 * hold, b = c2 * hold, d = c3 * hold;
    vec3 c = mix(base, base * mix(0.97, 0.35, dark), smoothstep(0.15, 1.0, uv.y));
    c = mix(c, a, k * blob(q, vec2(aspect * (0.85 + 0.10 * sin(s * 0.7)), 0.22 + 0.08 * cos(s * 0.9)), 0.55));
    c = mix(c, b, k * blob(q, vec2(aspect * (0.10 + 0.12 * cos(s * 0.6)), 0.62 + 0.10 * sin(s * 0.8)), 0.60));
    c = mix(c, d, 0.6 * k * blob(q, vec2(aspect * (0.55 + 0.20 * sin(s * 0.5 + 2.0)), 0.97 + 0.05 * cos(s)), 0.38));
    c = mix(c, mix(a, b, 0.5) * 0.8, 0.5 * k * blob(q, vec2(aspect * (0.35 + 0.20 * cos(s * 0.4 + 1.0)), 0.03), 0.45));
    float fold = sin((q.x * 1.2 + q.y * 2.0) * 9.0 + s * 2.0);
    c += mix(0.03, 0.05, dark) * smoothstep(0.55, 1.0, fold) * a;
    // a little noise, so the steps between colours don't show
    c += (hash(gl_FragCoord.xy) - 0.5) * 0.03;
    colour = vec4(c, alpha);
}
"#;

/// the last picture again over the new one (Reduce flashing): `alpha` of it kept, or (`black`
/// 1) only a shade over it all
const CALM: &str = r#"#version 300 es
precision mediump float;
uniform sampler2D last;
uniform vec2 size;
uniform vec2 origin;
uniform float alpha;
uniform float black;
out vec4 colour;
void main() {
    colour = vec4(texture(last, (gl_FragCoord.xy - origin) / size).rgb * (1.0 - black), alpha);
}
"#;

/// MilkDrop with its flashes smoothed away (Settings, Reduce flashing)
pub static CALMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Calm {
    program: glow::Program,
    size: Option<glow::UniformLocation>,
    alpha: Option<glow::UniformLocation>,
    black: Option<glow::UniformLocation>,
    last: glow::Texture,
    origin: Option<glow::UniformLocation>,
    /// MilkDrop's picture, to be put where a skin's window is
    moved: glow::Texture,
    /// the size the last picture was kept at (None: none kept, the next one starts afresh)
    kept: Cell<Option<(i32, i32)>>,
}

struct Under {
    calm: Option<Calm>,
    gl: glow::Context,
    program: glow::Program,
    size: Option<glow::UniformLocation>,
    t: Option<glow::UniformLocation>,
    dark: Option<glow::UniformLocation>,
    colours: [Option<glow::UniformLocation>; 4],
    alpha: Option<glow::UniformLocation>,
    shift: Option<glow::UniformLocation>,
}

thread_local! {
    static UNDER: RefCell<Option<Under>> = const { RefCell::new(None) };
    /// the water's time, in seconds: it only goes on while the water moves (motion.rs)
    pub static CLOCK: Cell<f32> = const { Cell::new(20.0) };
}

fn make_calm(gl: &glow::Context) -> Option<Calm> {
    unsafe {
        let program = gl.create_program().ok()?;
        for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, CALM)] {
            let sh = gl.create_shader(kind).ok()?;
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                log::warn!("water (calm): {}", gl.get_shader_info_log(sh));
                return None;
            }
            gl.attach_shader(program, sh);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            log::warn!("water (calm): {}", gl.get_program_info_log(program));
            return None;
        }
        let texture = || {
            let t = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::NEAREST), (glow::TEXTURE_MAG_FILTER, glow::NEAREST), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            Some(t)
        };
        let (last, moved) = (texture()?, texture()?);
        Some(Calm { origin: gl.get_uniform_location(program, "origin"), moved, program, size: gl.get_uniform_location(program, "size"), alpha: gl.get_uniform_location(program, "alpha"), black: gl.get_uniform_location(program, "black"), last, kept: Cell::new(None) })
    }
}

/// MilkDrop's picture just drawn made calm: mostly the last one shown again (a sixteenth of
/// the new one let in each frame, so a flash comes and goes over a second and more, not at
/// once), and the whole a good deal darker. No promise of safety: flashes are smoothed, not judged
unsafe fn calm(gl: &glow::Context, c: &Calm, w: i32, h: i32) {
    unsafe {
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(c.last));
        gl.use_program(Some(c.program));
        gl.uniform_2_f32(c.size.as_ref(), w as f32, h as f32);
        gl.uniform_2_f32(c.origin.as_ref(), 0.0, 0.0);
        gl.bind_vertex_array(None);
        gl.enable(glow::BLEND);
        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
        if c.kept.get() == Some((w, h)) {
            gl.uniform_1_f32(c.alpha.as_ref(), 0.94);
            gl.uniform_1_f32(c.black.as_ref(), 0.0);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB, 0, 0, w, h, 0);
        c.kept.set(Some((w, h)));
        gl.uniform_1_f32(c.alpha.as_ref(), 0.4);
        gl.uniform_1_f32(c.black.as_ref(), 1.0);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.disable(glow::BLEND);
        gl.use_program(None);
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

/// MilkDrop's picture, drawn in the window's bottom left corner `w` by `h`, put where a skin's
/// visualizer window is (`x`, `y` from the bottom left): the corner itself is under the skin
unsafe fn fit(gl: &glow::Context, c: &Calm, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(c.moved));
        gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB, 0, 0, w, h, 0);
        gl.viewport(x, y, w, h);
        gl.use_program(Some(c.program));
        gl.uniform_2_f32(c.size.as_ref(), w as f32, h as f32);
        gl.uniform_2_f32(c.origin.as_ref(), x as f32, y as f32);
        gl.uniform_1_f32(c.alpha.as_ref(), 1.0);
        gl.uniform_1_f32(c.black.as_ref(), 0.0);
        gl.bind_vertex_array(None);
        gl.disable(glow::BLEND);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.use_program(None);
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

fn make(gl: glow::Context) -> Option<Under> {
    unsafe {
        let program = gl.create_program().ok()?;
        for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
            let sh = gl.create_shader(kind).ok()?;
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                log::warn!("water: {}", gl.get_shader_info_log(sh));
                return None;
            }
            gl.attach_shader(program, sh);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            log::warn!("water: {}", gl.get_program_info_log(program));
            return None;
        }
        let size = gl.get_uniform_location(program, "size");
        let t = gl.get_uniform_location(program, "t");
        let dark = gl.get_uniform_location(program, "dark");
        let colours = ["base", "c1", "c2", "c3"].map(|n| gl.get_uniform_location(program, n));
        let alpha = gl.get_uniform_location(program, "alpha");
        let shift = gl.get_uniform_location(program, "shift");
        let calm = make_calm(&gl);
        Some(Under { calm, gl, program, size, t, dark, colours, alpha, shift })
    }
}

fn draw(ui: &AppWindow) {
    let size = ui.window().size();
    // MilkDrop as much as it's faded in (motion.rs: in while music plays, out when it pauses)
    let mix = if crate::milk::ready() { MILK_MIX.with(|m| m.get()) } else { 0.0 };
    UNDER.with(|u| {
        let u = u.borrow();
        let Some(u) = u.as_ref() else { return };
        unsafe {
            u.gl.viewport(0, 0, size.width as i32, size.height as i32);
            u.gl.disable(glow::BLEND);
            u.gl.disable(glow::SCISSOR_TEST);
            u.gl.disable(glow::DEPTH_TEST);
            u.gl.disable(glow::STENCIL_TEST);
            // (in a Winamp skin's player: as large as its visualizer's window, and put there)
            let app = ui.global::<crate::App>();
            let f = ui.window().scale_factor();
            let hole = if app.get_skin_on() && app.get_skin_vis() && app.get_sheet_open() && u.calm.is_some() {
                let (x, y, w, h) = ((app.get_vis_x() * f) as i32, (app.get_vis_y() * f) as i32, (app.get_vis_w() * f) as i32, (app.get_vis_h() * f) as i32);
                (w > 8 && h > 8 && x >= 0 && y >= 0 && x + w <= size.width as i32 && y + h <= size.height as i32).then_some((x, size.height as i32 - y - h, w, h))
            } else {
                None
            };
            let (w, h) = hole.map(|h| (h.2, h.3)).unwrap_or((size.width as i32, size.height as i32));
            let drawn = mix > 0.0 && crate::milk::draw_here(w as u32, h as u32);
            if let Some(c) = &u.calm {
                if drawn && CALMED.load(std::sync::atomic::Ordering::Relaxed) {
                    u.gl.viewport(0, 0, w, h);
                    calm(&u.gl, c, w, h);
                } else {
                    c.kept.set(None);
                }
                if let (true, Some((x, y, w, h))) = (drawn, hole) {
                    fit(&u.gl, c, x, y, w, h);
                }
            }
            u.gl.viewport(0, 0, size.width as i32, size.height as i32);
            let alpha = if drawn { 1.0 - mix } else { 1.0 };
            if alpha <= 0.001 {
                return;
            }
            if alpha < 1.0 {
                // the water over MilkDrop, as see-through as MilkDrop is faded in
                u.gl.enable(glow::BLEND);
                u.gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            }
            u.gl.use_program(Some(u.program));
            u.gl.uniform_1_f32(u.alpha.as_ref(), alpha);
            u.gl.uniform_2_f32(u.size.as_ref(), size.width as f32, size.height as f32);
            u.gl.uniform_1_f32(u.t.as_ref(), CLOCK.with(|c| c.get()));
            u.gl.uniform_1_f32(u.dark.as_ref(), if ui.get_dark_now() { 1.0 } else { 0.0 });
            // (moved with the phone's tilt as the picture is: Parallax a little, Depth more)
            let drift = match app.get_motion() {
                1 => 0.03,
                2 => 0.06,
                _ => 0.0,
            };
            u.gl.uniform_2_f32(u.shift.as_ref(), drift * app.get_tilt_x(), drift * app.get_tilt_y());
            // the app's colours as they are now (the two that aren't the theme's own made
            // negatives here with Inverted colours)
            let theme = ui.global::<crate::Theme>();
            let inv = theme.get_inverted();
            let flip = |c: slint::Color| if inv { slint::Color::from_rgb_u8(255 - c.red(), 255 - c.green(), 255 - c.blue()) } else { c };
            // (a Winamp skin on: its own colours all four)
            let four = if theme.get_skinned() { [theme.get_paper(), theme.get_spine(), theme.get_accent(), theme.get_placeholder()] } else { [theme.get_paper(), theme.get_fill(), flip(theme.get_grad_b()), flip(theme.get_grad_c())] };
            for (at, c) in u.colours.iter().zip(four) {
                u.gl.uniform_3_f32(at.as_ref(), c.red() as f32 / 255.0, c.green() as f32 / 255.0, c.blue() as f32 / 255.0);
            }
            u.gl.bind_vertex_array(None);
            u.gl.draw_arrays(glow::TRIANGLES, 0, 3);
            u.gl.use_program(None);
            u.gl.disable(glow::BLEND);
        }
    });
}

thread_local! {
    /// how far MilkDrop is faded in over the water, 0 to 1
    pub static MILK_MIX: Cell<f32> = const { Cell::new(0.0) };
}

/// frame times in the log (a file named "perf" in the app's folder turns it on): every five
/// seconds, the frames drawn, their average, the 95th percentile and the longest, in ms
pub static PERF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static FRAME: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static TIMES: RefCell<(std::time::Instant, Vec<f64>)> = RefCell::new((std::time::Instant::now(), Vec::new()));
}

fn perf_frame(ms: f64) {
    TIMES.with(|t| {
        let mut t = t.borrow_mut();
        t.1.push(ms);
        if t.0.elapsed().as_secs() >= 5 {
            let mut v = std::mem::take(&mut t.1);
            v.sort_by(|a, b| a.total_cmp(b));
            let n = v.len();
            if n > 0 {
                log::info!("perf: {n} frames in 5 s, average {:.1} ms, 95% under {:.1} ms, longest {:.1} ms", v.iter().sum::<f64>() / n as f64, v[(n * 95 / 100).min(n - 1)], v[n - 1]);
            }
            t.0 = std::time::Instant::now();
        }
    });
}

/// the background under this window, from now on
pub fn install(ui: &AppWindow) {
    let weak = ui.as_weak();
    let r = ui.window().set_rendering_notifier(move |state, api| match state {
        RenderingState::RenderingSetup => {
            if let GraphicsAPI::NativeOpenGL { get_proc_address } = api {
                let gl = unsafe { glow::Context::from_loader_function_cstr(|s| get_proc_address(s)) };
                let made = make(gl);
                log::info!("water: {}", if made.is_some() { "ready" } else { "no shader" });
                UNDER.with(|u| *u.borrow_mut() = made);
            } else {
                log::warn!("water: not OpenGL, no background");
            }
        }
        RenderingState::BeforeRendering => {
            FRAME.with(|f| f.set(Some(std::time::Instant::now())));
            if let Some(ui) = weak.upgrade() {
                draw(&ui);
            }
        }
        RenderingState::AfterRendering => {
            if PERF.load(std::sync::atomic::Ordering::Relaxed)
                && let Some(t) = FRAME.with(|f| f.take())
            {
                perf_frame(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        RenderingState::RenderingTeardown => {
            crate::milk::drop_here();
            UNDER.with(|u| {
                if let Some(u) = u.borrow_mut().take() {
                    unsafe { u.gl.delete_program(u.program) };
                }
            });
        }
        _ => {}
    });
    if let Err(e) = r {
        log::warn!("water: {e:?}");
    }
}
