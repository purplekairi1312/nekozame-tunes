# The art

- `spine-paper.png`: the paper of a sheet by Kawahara Keiga (川原慶賀), 1823-1829, public domain, Siebold Collection, Naturalis Biodiversity Center: the spine's paper in nekozame-emu-frontend's theme, its own copy (see that theme's CREDITS.txt)
- `icon/` (the launcher icon's layers and its 512-pixel preview, made into `app/src/main/res/mipmap-*` by `icon/make.py`, and fastlane's `icon.png`): the nekozame bubble with a chrome ♫ (and in `icon/eighth/` with a chrome ♪, the other icon to pick), by purplekairi1312, rendered in their Blender project `nekozame-tunes-icon` (`exports/tunes-icon/final`). © 2026 purplekairi1312, [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/), not under the app's GPL. The ♫ and ♪ shapes are Noto Sans JP's glyphs (SIL Open Font License 1.1)
- `mallwave.png`: the picture behind the app, a street at night. Art made by hand by purplekairi1312 (not generated), 2026, from their own work for an album to come. © 2026 purplekairi1312, [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/), not under the app's GPL

# What the sound is made with

- Headphone correction: the settings come from [AutoEq](https://github.com/jaakkopasanen/AutoEq) by Jaakko Pasanen (MIT), worked out from measurements by oratory1990, crinacle, Rtings and others. They're fetched when a headphone is picked, not kept in the app
- Headphone surround: the MIT KEMAR head measurements (`core/src/kemar.rs`), by Bill Gardner and Keith Martin, MIT Media Lab, 1994 ("HRTF Measurements of a KEMAR Dummy-Head Microphone", Perceptual Computing Technical Report 280). Free to use with the authors cited
- The PlayStation's reverb: its formula and preset tables as written down in Martin Korth's PSX specifications (psx-spx)
- Places: the I3DL2 environment presets, as the OpenSL ES 1.0.1 header lists them
- Paulstretch: Nasca Octavian Paul's algorithm, from Audacity's effect (GPL-2.0-or-later)
