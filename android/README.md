# nekozame-tunes for Android

The player on a phone, in Rust: the screens are [Slint](https://slint.dev), the music is `nekozame-tunes-core`. Package `org.nekozame.tunes`, Android 8 and newer.

- Home: For you, made from the artists you pick and what you play (MusicBrainz and ListenBrainz); logged in to YouTube Music, its own picks for your account after them (a switch), and new releases (ListenBrainz Fresh Releases)
- Search YouTube Music for songs, artists, albums and playlists, without ads or a login; your servers, podcasts and files too
- Library: everything you played, liked, saved and downloaded, and your files; filters, order, find, shuffle; your playlists
- Radio: SomaFM, KEXP and any station on radio-browser.info
- Artist pages (photo, who they are from MusicBrainz and Wikipedia, songs, albums, singles, similar artists) and album pages
- Long-press anything: play next, add to queue, add to playlist, start a radio, go to the artist or album, like, download, share the link
- The player: a mini player over the tabs, the full player as a sheet (swipe the cover for next or previous), the song's own waveform as the seek bar, repeat, shuffle, the queue and the synced lyrics inside it (hold a line to go there), the album, year and genres, a sleep timer, the speed
- Stretch: the song on slowed to many times its length with its pitch kept, made as it plays. It's Paulstretch as Audacity's effect has it (Nasca Octavian Paul's, GPL-2.0-or-later), brought to Rust line by line (`core/src/paulstretch.rs`), with presets by stretch factor and time resolution, up to "an hour long"
- Sound: the app's own engine (`src/engine.rs`) decodes the music and hands Android 32-bit float samples at the song's own rate; songs follow each other in one stream, so gapless is exact. In it: a 10-band equalizer with a preamp and bass, a limiter that only acts when something would clip, mono, balance, loudness evened out between songs, crossfade. It decodes with [symphonia](https://github.com/pdeljanov/Symphonia), and Opus (what YouTube downloads are) with [libopus](https://opus-codec.org) as [unsafe-libopus](https://github.com/DCNick3/unsafe-libopus) has it in Rust. Stations and stretched songs still play through Android's MediaPlayer
- Headphone correction: [AutoEq](https://github.com/jaakkopasanen/AutoEq)'s published equalizer settings for a headphone model, picked by name and applied as they are
- Headphone surround: stereo spread over five speakers that aren't there, each heard through MIT's KEMAR dummy-head measurements (`core/src/surround.rs`); and with a 5.1 output connected, stereo spread over its six real speakers
- Reverb (`core/src/space.rs`): the PlayStation's own (the SPU's formula and presets, as the PSX specifications document them, with size, feedback, damping and width on the parts of the algorithm GameVerb's PSX mode puts them on), or places (the I3DL2 environment presets, played by the app's own reverb); a mix, a distance, and around the room a console's sample rate and low-pass filters
- ListenBrainz, Libre.fm and Last.fm: what's playing and what you listened to, told to the ones you log in to (Last.fm with an API key of your own)
- A music file's details set right from MusicBrainz, cover included: kept in the app only, or written into the file
- Less AI music: an attempt, with its rules to set, at lowering or hiding mass-made AI music in searches (MusicBrainz's users' AI tags, a great many releases a year with nothing before 2023, YouTube's own "Made with AI" label). It can't tell for sure, and says so
- Share: a song's clean address (and for a YouTube song its song.link page), or a music file itself
- Storage: what the app keeps on the phone, part by part, and clearing it
- A home screen widget, and the lock screen's and headphones' buttons
- Subsonic (Navidrome...) or Jellyfin; Bandcamp (and your collection when logged in); SoundCloud's search; podcasts
- Likes and dislikes, kept here and sent to YouTube Music when you're logged in; your plays added to its history too if you switch that on (off by default); everything of yours in one file (Backup and Restore)
- Your listening: every play is logged on the phone (never sent anywhere) and counted into top artists, songs and albums
- Downloads, tagged, with their covers; Bandcamp purchases as bought
- The look: glass pages over a picture, `art/mallwave.png`, a street at night drawn by hand by purplekairi1312 (or a picture of your own, or a gradient of the app's colours), with the colours taken from the song's cover or from the phone; inverted colours and colour-blind palettes
- MilkDrop (projectM) behind the pages or in the player: its presets browsed, searched and kept as favourites, and Reduce flashing, which smooths sudden flashes (it can't promise a picture that is safe with photosensitive epilepsy)
- Classic Winamp skins (`.wsz`, `src/skin.rs`): the player as Winamp's main, equalizer and playlist windows, the whole app in the skin's colours, the visualizer, cover and lyrics in a window of the skin's own; skins from a file or from the [Winamp Skin Museum](https://skins.webamp.org)
- Color themes: the four colours the app is in (a Winamp skin's too) kept under a name, each tuned by hue, saturation and lightness; the gradient follows them
- Motion: the picture behind the app moving with the phone's tilt (parallax), or more with the pages moving against it (depth); the tilt sensor is listened to only while that's on and the app is on the screen
- Light and dark; phones and tablets (tabs as a rail on a wide screen). In English for now: Spanish and Catalan are written (`translations/`) and switched off until they've been read through (`LANGUAGES` in `src/app.rs`)

## Install

- From F-Droid, with updates: in the F-Droid app, Settings → Repositories → +, and add `https://git.softnoise.space/fdroid/site/repo`. Then search for nekozame Tunes
- Or the APK from the releases (where: [Get it](../README.md#get-it)), for phones and tablets with a 64-bit ARM processor (nearly all of them)

Both are the same build, signed with the same key (SHA-256 `09:86:CF:CD:0B:41:02:D6:18:C1:01:DE:8B:EB:6B:CA:35:14:41:AA:DB:3F:80:7D:CB:1D:67:B8:3D:6C:24:8D`).

## What isn't Rust

- A little Java (`app/src/main/java`), where Android wants its own classes: the service that keeps the music playing in the background, the media session (lock screen, notification, headphone buttons), the AudioTrack the engine writes its samples to (`Hifi.java`), and Android's own player, MediaPlayer, for stations and stretched songs; the login pages (a WebView: the sites' own pages, no password reaches the app; their cookies stay in the WebView); Android's file picker for Export and Import; and sealing your servers' passwords with Android's keystore. The Java only does what Rust asks and says what happened
- C and C++ that Rust crates build: Skia (Slint draws with it on Android), QuickJS (RustyPipe's)
- projectM 4.1.3 for MilkDrop (C++, LGPL-2.1), built from its source by `build.sh` with the SDK's CMake 4.1.2; drawn under the window in Slint's own GL context (`src/water.rs`, `src/milk.rs`). The presets (MilkDrop's "Cream of the Crop") and their textures are fetched the first time MilkDrop is opened, about 25 MB
- Slint's own small Java helper, built with it, for the keyboard and Back
- The home screen widget (`Widget.java`) and the equalizer's effects (`Sound.java`)

The waveform, the loudness levelling and MilkDrop come from decoding the song a second time, in Rust (symphonia), apart from Android's player, so no microphone permission is needed (Android's own Visualizer needs one). It reads the same pieces of YouTube's audio the player does, so nothing is fetched twice. Each waveform is kept once the whole song has been read.

YouTube's audio is found by asking YouTube's player API as its visionOS app does: plain addresses, no PO token, no JavaScript to solve. YouTube gives its audio a megabyte or so at a time, so a little proxy in the app (`src/proxy.rs`) fetches it in pieces for Android's player. Playlists are read with [RustyPipe](https://codeberg.org/ThetaDev/rustypipe).

## Build

It needs Rust with the `aarch64-linux-android` target (`x86_64-linux-android` for the emulator), a JDK 17 or newer, and the Android SDK in `ANDROID_HOME` with NDK 30.0.16248370, platform 36, build-tools 36.1.0 and CMake 4.1.2. Then:

```sh
ABI=arm64-v8a android/build.sh    # or ABI=x86_64
```

It builds the Rust library (in the `android` profile: thin LTO, LLVM crashes on a fat one), then Gradle (9.9.1, fetched once and checked) packs it into `android/app/build/outputs/apk/debug/app-debug.apk`. `GRADLE_TASK=assembleRelease` makes an unsigned release one. `Containerfile` is a build machine with all but the SDK.

## Releases

They make themselves, on the machine that holds the signing key (`auto-release.sh`, run by two timers there):

- A tag `android-v1.2.3` (with the same `versionName`, and a new `versionCode`, in `app/build.gradle.kts`) is built, signed and put in nekozame's F-Droid repo within a quarter of an hour. The GitHub mirror then attaches that APK to the tag's release (`.github/workflows/android-release.yml`)
- Once a week the crates it's built from are brought up to date (`cargo update`). When any changed, the tests pass and the new build starts in an emulator (`smoke-test.sh`), it's released as the next version by itself. That's how fixes in the libraries reach phones (RustyPipe's above all, which follows YouTube's changes) without anyone doing anything
- Commits made since the last tag are never released by themselves: they wait for their tag
- YouTube changes how it gives its audio now and then. The ways the app asks for it are in `youtube.json`: several, the next one used when one fails. The app fetches the newest list from this repository's `youtube` branch, twice a day, and `auto-release.sh youtube` tries them and puts a better list there (from yt-dlp's clients), so a fix needs no new version
- Slint stays at its exact version (three of its crates are patched here, `patches/`), as do Gradle, the NDK and projectM: those change by hand

## For F-Droid

- No Google Play Services, Firebase, AndroidX or other libraries: only Android's own classes. No tracking
- Pinned: `Cargo.lock`, the Android Gradle plugin, the NDK, build-tools, Gradle (checked by its sha256), projectM (its release tarball, by sha256). No Gradle wrapper jar and no prebuilt binaries in the repo
- `RELEASE=1 ./build.sh` builds the release APK from source only:
  - Skia (Slint's renderer) is built from its own pinned source (`FORCE_SKIA_BUILD=1`) with the system's gn and ninja (Debian's `generate-ninja` and `ninja-build`), instead of skia-bindings' download
  - the same bytes from the same source: build paths mapped away (`--remap-path-prefix`, `-ffile-prefix-map`), symbols stripped, the last commit's time as `SOURCE_DATE_EPOCH`, no git details in the APK
- Signed only when `NZT_KEYSTORE` and `NZT_KEYSTORE_PASS` point at the key and a file with its password; the key is never in the repo. Without them the APK comes out unsigned, for F-Droid to sign
- One patched crate: Slint's Android backend, in `patches/` (see its README-nekozame.md)
- QuickJS's bindings are made at build time with bindgen and the NDK's libclang (`build.sh` sets this up)
- Store texts and screenshots: `fastlane/metadata/android`. A draft recipe: `fdroid/org.nekozame.tunes.yml`
- Anti-features: NonFreeNet (YouTube Music, YouTube, SoundCloud; Deezer's open API for release dates), NonFreeAssets (the icon and the background picture in `art/` are CC BY-NC-SA 4.0, see `art/CREDITS.md`; the headings' font in `fonts/` is OFL, the symbols in `ui/icons/` Apache-2.0)
- versionCode and versionName are in `app/build.gradle.kts`

## License

The code is GPL-3.0-or-later. The art in `art/` is CC BY-NC-SA 4.0, the font in `fonts/` OFL 1.1 and the symbols in `ui/icons/` (Material Symbols) Apache-2.0, each with its credits there.
