<div align="center">

<img src="https://git.sr.ht/~purplekairi1312/nekozame-tunes/blob/android/android/fastlane/metadata/android/en-US/images/icon.png" width="128" alt="">

# nekozame Tunes

A music player for Android, written in Rust: streaming and your own files in one place, with no ads and no tracking.

**Beta.** It works day to day on the phone it's made on, and a lot of it is new: expect rough edges, and please say what you find.

[Get it](#get-it) · [What it does](#what-it-does) · [Build it](#build-it) · [Credits](#credits)

<img src="https://git.sr.ht/~purplekairi1312/nekozame-tunes/blob/android/android/fastlane/metadata/android/en-US/images/phoneScreenshots/1.png" width="19%" alt="The player">
<img src="https://git.sr.ht/~purplekairi1312/nekozame-tunes/blob/android/android/fastlane/metadata/android/en-US/images/phoneScreenshots/2.png" width="19%" alt="A Winamp skin, its equalizer and MilkDrop">
<img src="https://git.sr.ht/~purplekairi1312/nekozame-tunes/blob/android/android/fastlane/metadata/android/en-US/images/phoneScreenshots/3.png" width="19%" alt="Home">
<img src="https://git.sr.ht/~purplekairi1312/nekozame-tunes/blob/android/android/fastlane/metadata/android/en-US/images/phoneScreenshots/4.png" width="19%" alt="Search">
<img src="https://git.sr.ht/~purplekairi1312/nekozame-tunes/blob/android/android/fastlane/metadata/android/en-US/images/phoneScreenshots/5.png" width="19%" alt="An artist's page">

</div>

## Get it

- **F-Droid, with updates**: in the F-Droid app, Settings → Repositories → +, and add `https://purplekairi1312.github.io/fdroid/repo`. Then search for nekozame Tunes
- **Obtainium**: add `https://github.com/purplekairi1312/nekozame-tunes` and it follows the releases
- **The APK**: from the releases on [sourcehut](https://git.sr.ht/~purplekairi1312/nekozame-tunes/refs) or [GitHub](https://github.com/purplekairi1312/nekozame-tunes/releases), for phones and tablets with a 64-bit ARM processor (nearly all of them)

All three are the same build, signed with the same key (SHA-256 `09:86:CF:CD:0B:41:02:D6:18:C1:01:DE:8B:EB:6B:CA:35:14:41:AA:DB:3F:80:7D:CB:1D:67:B8:3D:6C:24:8D`). Android 8 or newer.

The source lives on [sourcehut](https://git.sr.ht/~purplekairi1312/nekozame-tunes). GitHub has a copy of it. Both have the releases.

## What it does

**Where the music comes from** (you pick which)

- YouTube Music and YouTube, with or without your account
- Music files on the phone and its SD card, by folder
- Your own Subsonic (Navidrome...) or Jellyfin server
- Bandcamp and SoundCloud, and your Bandcamp purchases
- Internet radio (SomaFM, KEXP, radio-browser.info) and podcasts

**Listening**

- Home made from the artists you pick and what you play, with [MusicBrainz](https://musicbrainz.org) and [ListenBrainz](https://listenbrainz.org) data; logged in, YouTube Music's own picks for your account after them, if you want them
- Artist and album pages, a library with filters, search as you type, in one source or in all of them at once
- A full player: the song's waveform as the seek bar, synced lyrics, the queue, a sleep timer, speed
- Each song says where it comes from and what its sound really is (FLAC 24/192, AAC 128k)
- Scrobbling to ListenBrainz, Libre.fm and Last.fm
- Downloads with tags and covers; a file's details set right from MusicBrainz, in the app only or written into the file

**Sound**

- Its own engine: 32-bit float at the song's own sample rate, exact gapless, crossfade, a 10-band equalizer, mono and balance
- Headphone correction with [AutoEq](https://github.com/jaakkopasanen/AutoEq)'s settings for your model
- Surround on headphones, and 5.1 when a 5.1 output is connected
- Reverb: the PlayStation's own (its documented formula and presets), or places like a cave or a stone corridor, with a console's sample rate and filters around it
- Paulstretch: a song slowed to many times its length without changing its pitch

**Look**

- Glass pages over a picture of a street at night, drawn by hand, or over a picture of your own
- MilkDrop as a visualizer, with ten thousand presets and a setting that reduces flashing
- Classic Winamp skins that recolour the whole app
- Color themes of your own: keep the colours on the screen (a Winamp skin's too) and tune them
- The picture can move with the phone's tilt, for a little depth
- Light and dark, colours from the cover or from the phone, colour-blind palettes; phones and tablets

**And an honest attempt at less AI music** in searches, with rules you set. It can't tell for sure, and says so.

More, in detail: [android/README.md](android/README.md).

## Build it

It's Rust: the player, the sound engine and everything behind the screens, which [Slint](https://slint.dev) draws. A little Java sits where Android wants its own classes, and MilkDrop is projectM's C++.

```sh
RELEASE=1 ABI=arm64-v8a ./android/build.sh
```

What it needs, and how the releases are made: [android/README.md](android/README.md#build).

## Credits

- The picture behind the app and the icon are by purplekairi1312, made by hand: [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) (`android/art/CREDITS.md`)
- MilkDrop is [projectM](https://github.com/projectM-visualizer/projectm); Paulstretch is Nasca Octavian Paul's, from Audacity's effect; headphone settings are AutoEq's; the surround uses MIT's KEMAR head measurements (Gardner and Martin, 1994)
- Song details are MusicBrainz's, lyrics [lrclib.net](https://lrclib.net)'s, covers the [Cover Art Archive](https://coverartarchive.org)'s
- The Winamp skin in the screenshot is Winamp's own default one, Nullsoft's; skins don't come with the app
- The symbols are Google's Material Symbols; the services' marks are from [Simple Icons](https://simpleicons.org) and belong to their owners

YouTube Music, YouTube, SoundCloud and Deezer aren't free services; the app only reads from them.

## License

GPL-3.0-or-later (`LICENSE`). The picture and the icon are not under it: see Credits.
