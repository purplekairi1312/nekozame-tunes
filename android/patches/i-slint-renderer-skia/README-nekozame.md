Slint's Skia renderer, version 1.19.0 from crates.io, with one change for nekozame-tunes
(marked "nekozame-tunes:" in lib.rs): after the BeforeRendering notifier, Skia's GL context
is reset, so a callback can draw with its own GL calls under the window (the app's underwater
background, and MilkDrop behind Playing) without Skia drawing with stale state.

Slint's licence is unchanged (LICENSES/). Drop this copy once Slint does the same.
