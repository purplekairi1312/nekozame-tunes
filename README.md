<p align="center"><img src="android/fastlane/metadata/android/en-US/images/icon.png" width="128" alt="nekozame Tunes' icon"></p>

# nekozame Tunes

<p align="center">
<img src="android/fastlane/metadata/android/en-US/images/phoneScreenshots/1.png" width="19%" alt="The player">
<img src="android/fastlane/metadata/android/en-US/images/phoneScreenshots/2.png" width="19%" alt="A Winamp skin with its equalizer and MilkDrop">
<img src="android/fastlane/metadata/android/en-US/images/phoneScreenshots/3.png" width="19%" alt="Home">
<img src="android/fastlane/metadata/android/en-US/images/phoneScreenshots/4.png" width="19%" alt="Search">
<img src="android/fastlane/metadata/android/en-US/images/phoneScreenshots/5.png" width="19%" alt="An artist page">
</p>

*The player, a Winamp skin, Home, Search and an artist page.*

A music player for Android, written in Rust. It plays streaming services and local files in one app, with no ads and no tracking.

It's a beta, so expect bugs.

## Features

### Sources

- YouTube Music and YouTube, with or without an account
- Local files, by folder
- Subsonic and Jellyfin servers
- Bandcamp, with the account's purchases
- SoundCloud
- Internet radio and podcasts

### Player

- Home from the artists you pick and what you play, with [MusicBrainz](https://musicbrainz.org) and [ListenBrainz](https://listenbrainz.org) data
- Artist and album pages
- Library with filters
- Search as you type, in one source or in all of them
- Waveform seek bar
- Synced lyrics from [lrclib.net](https://lrclib.net)
- Queue, sleep timer and playback speed
- Source and audio format on each song (FLAC 24/192, AAC 128k)
- Scrobbling to ListenBrainz, Libre.fm and Last.fm
- Downloads with tags and covers
- Tag editor with MusicBrainz lookup
- AI music filter for search results
- Home screen widget

### Sound

- Own audio engine: 32-bit float at the song's sample rate
- Gapless playback and crossfade
- 10-band equalizer, mono and balance
- Loudness normalization
- Headphone correction with [AutoEq](https://github.com/jaakkopasanen/AutoEq) profiles
- Headphone surround, and 5.1 on a 5.1 output
- Reverb: the PlayStation's, with its presets, and rooms
- Paulstretch

### Look

- Background picture, gradient or a picture of your own, with background opacity
- MilkDrop visualizer with Reduce flashing
- Winamp skins (`.wsz`), from a file or the [Winamp Skin Museum](https://skins.webamp.org)
- Color themes, Material colors and colors from the cover
- Light and dark
- Color blindness palettes
- Phone and tablet layouts
- English, Spanish and Catalan

More detail on each: [android/README.md](android/README.md).

## Install

Android 8 or newer, on a 64-bit ARM phone or tablet.

1. In the F-Droid app, open Settings → Repositories → +.
2. Add `https://git.softnoise.space/fdroid/site/repo`.
3. Search for nekozame Tunes and install it. Updates come through F-Droid.

Or download the APK from the [releases](https://git.softnoise.space/nekozame-tunes/releases.html).

Both are the same build, signed with the same key:

```
SHA-256 09:86:CF:CD:0B:41:02:D6:18:C1:01:DE:8B:EB:6B:CA:35:14:41:AA:DB:3F:80:7D:CB:1D:67:B8:3D:6C:24:8D
```

## Build

```sh
RELEASE=1 ABI=arm64-v8a ./android/build.sh
```

What it needs and how the releases are made: [android/README.md](android/README.md#build).

## Source

The source is at [git.softnoise.space](https://git.softnoise.space/nekozame-tunes/). [GitHub](https://github.com/purplekairi1312/nekozame-tunes) has a mirror.

## Credits

- Background picture and icon: purplekairi1312 (`android/art/CREDITS.md`)
- Interface: [Slint](https://slint.dev)
- MilkDrop: [projectM](https://github.com/projectM-visualizer/projectm)
- Paulstretch: Nasca Octavian Paul, from Audacity's effect
- Headphone profiles: AutoEq
- Surround: MIT's KEMAR head measurements (Gardner and Martin, 1994)
- Song details: MusicBrainz
- Lyrics: lrclib.net
- Covers: the [Cover Art Archive](https://coverartarchive.org)
- Symbols: Google's Material Symbols
- Service marks: [Simple Icons](https://simpleicons.org)
- The Winamp skin in the screenshot is Winamp's default one, by Nullsoft. Skins don't come with the app

## License

- Code: GPL-3.0-or-later (`LICENSE`)
- Background picture and icon: [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/)

nekozame Tunes isn't affiliated with Google, YouTube, Bandcamp, SoundCloud, Last.fm, Sony or Winamp. Their names and marks belong to their owners.
