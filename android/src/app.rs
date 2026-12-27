//! The worker: one thread owns everything (the queue, what's on, the lists) and answers the
//! screens' callbacks and the slow work's results, both as messages. Slow work (searching,
//! YouTube, MusicBrainz, covers, lyrics) runs on threads of its own and sends its answer back,
//! so nothing waits on the network.

use crate::viz::{self, Spectrum};
use crate::{java, media, motion, skin, sources, yt, App, AppWindow, ChipItem, Choice, Row};
use nekozame_tunes_core::source::Source;
use std::sync::Arc;
use nekozame_tunes_core::account::Account;
use nekozame_tunes_core::backup;
use nekozame_tunes_core::likes::{Likes, Mark};
use nekozame_tunes_core::learn::{self, Event as Heard};
use nekozame_tunes_core::lyrics::{self, Lyrics};
use nekozame_tunes_core::mb;
use nekozame_tunes_core::radio;
use nekozame_tunes_core::search::{self, Found, Kind};
use nekozame_tunes_core::store::{self, Playlist};
use nekozame_tunes_core::track::{clock, Track};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};

/// the first start's list, the TUI's (sources.rs); `true`: it works here already
// (logging in to YouTube Music or Bandcamp is asked on its own page; the TUI's "account" and
// "bcfan" stay in sources.json while logged in)
const SOURCES: [(&str, &str, bool); 6] = [
    ("files", "Local files", true),
    ("subsonic", "Subsonic server", true),
    ("jellyfin", "Jellyfin server", true),
    ("youtube", "YouTube Music", true),
    ("bandcamp", "Bandcamp", true),
    ("soundcloud", "SoundCloud", true),
];

/// sources.json, the same file the TUI keeps (only what's ticked is read here)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Setup {
    enabled: Vec<String>,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

impl Setup {
    fn on(&self, id: &str) -> bool {
        // (internet radio and podcasts are always there: not sources to switch on)
        id == "radio" || id == "podcast" || self.enabled.iter().any(|e| e == id)
    }
}

/// how the app looks: its own settings, apart from the TUI's files
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Look {
    /// the app's language: 0 the phone's, 1 English, 2 Spanish, 3 Catalan
    #[serde(default)]
    language: i32,
    /// 0 paper (the default), 1 the ocean, 2 still
    #[serde(default)]
    background: i32,
    /// 0 MilkDrop, 1 the bars
    #[serde(default)]
    visualizer: i32,
    /// 0 the phone's, 1 light, 2 dark
    #[serde(default)]
    theme: i32,
    /// the background: 0 underwater, 1 MilkDrop behind Playing; still: nothing moves
    #[serde(default)]
    scene: i32,
    #[serde(default)]
    still: bool,
    /// the strip down the pages' right edge shown (off unless switched on; an earlier
    /// "spine_off" is read no more: off is where everyone starts)
    #[serde(default)]
    spine: bool,
    /// the picture behind the app moving with the phone's tilt: 0 not, 1 a little (parallax),
    /// 2 more and the pages against it (depth)
    #[serde(default)]
    motion: i32,
    /// MilkDrop's flashes smoothed away
    #[serde(default)]
    calm: bool,
    /// the services already asked about logging in ("youtube", "bandcamp")
    #[serde(default)]
    asked_login: Vec<String>,
    /// the background: 0 music, 1 water light, 2 CD booklet, 3 plain, 4 the ocean (before it,
    /// `background` held 0 paper, 1 the ocean, 2 still)
    #[serde(default)]
    backdrop: Option<i32>,
    /// the equalizer: on, its preset (-1 the bands as set), the bands' levels (millibels), bass
    /// and space (0 to 1000)
    #[serde(default)]
    eq_on: bool,
    #[serde(default = "minus_one")]
    eq_preset: i32,
    #[serde(default)]
    eq_levels: Vec<i32>,
    /// the equalizer's preamp, -1 to 1 (12 dB each way)
    #[serde(default)]
    preamp: f32,
    #[serde(default)]
    bass: i32,
    #[serde(default)]
    virt: i32,
    /// the music plays on over another app's sound for a moment (off: it pauses for it)
    #[serde(default)]
    over_others: bool,
    /// songs evened out in loudness
    #[serde(default = "yes")]
    levelling: bool,
    /// the app's own sound engine plays what it can (engine.rs); its mono
    /// (on unless switched off; "engine": the first try's "hifi" was off by itself)
    #[serde(default = "yes", rename = "engine")]
    hifi: bool,
    #[serde(default)]
    mono: bool,
    /// left against right, -1 to 1
    #[serde(default)]
    balance: f32,
    /// the headphone's correction (AutoEq's profile for it)
    #[serde(default)]
    headphones: Option<nekozame_tunes_core::headphones::Correction>,
    /// those picked before, kept to go back to
    #[serde(default)]
    headphones_kept: Vec<nekozame_tunes_core::headphones::Correction>,
    /// themes kept: four colours each (the ground, the letters, what stands out, the spine),
    /// and the one on (none: the app's own colours)
    #[serde(default)]
    palettes: Vec<Palette>,
    #[serde(default)]
    palette_on: Option<usize>,
    /// the phone's music folders left out of the library (media::music_folder's names, or an
    /// earlier version's media::top_folder ones)
    #[serde(default)]
    folders_off: Vec<String>,
    /// logged in: YouTube Music's own shelves for the account on Home too, after the app's
    #[serde(default = "yes")]
    yt_feed: bool,
    /// surround on headphones
    #[serde(default)]
    surround: bool,
    /// stereo spread over a 5.1 output when one is connected
    #[serde(default)]
    multi: bool,
    /// the room the sound is put in (a reverb)
    #[serde(default)]
    space: nekozame_tunes_core::space::Set,
    /// the crossfade, in seconds (0: none, the songs follow with no gap)
    #[serde(default)]
    crossfade: i32,
    /// the library's order: 0 recent, 1 title, 2 artist
    #[serde(default)]
    lib_sort: i32,
    /// the library shown as albums (its songs gathered by album), not songs
    #[serde(default)]
    lib_albums: bool,
    /// how see-through the glass over the background is, 0 (hardly) to 1 (very)
    #[serde(default = "see_through")]
    transparency: f32,
    /// MilkDrop made the default background (once, for settings from before)
    #[serde(default)]
    milk_default: bool,
    /// colours for colour-blind people: 0 the usual, 1 red-green, 2 blue-yellow, 3 high contrast
    #[serde(default)]
    colours: i32,
    /// what's behind the pages: 0 the picture, 1 a gradient of the app's colours, 2 a picture
    /// of the user's own (own_picture())
    #[serde(default)]
    behind: i32,
    /// MilkDrop's presets kept as favourites (their paths from the presets' folder), and only
    /// those shown
    #[serde(default)]
    milk_favs: Vec<String>,
    #[serde(default)]
    milk_only: bool,
    /// the Winamp skin the player wears (its file's name among those kept; none: the app's own)
    #[serde(default)]
    skin: Option<String>,
    /// the one last worn, for switching skins back on
    #[serde(default)]
    skin_last: Option<String>,
    /// YouTube Music's results by artists MusicBrainz doesn't know: 0 as they come, 1 pushed
    /// down (the default), 2 not shown
    #[serde(default = "one")]
    unknown_artists: i32,
    /// the attempt at less AI music: what counts (core's human)
    #[serde(default)]
    ai: nekozame_tunes_core::human::Rules,
    #[serde(default)]
    ai_moved: bool,
    /// (MusicBrainz's AI tags count from the start now: switched on once for who had them off)
    #[serde(default)]
    ai_tags_on: bool,
    /// what's played told to the YouTube Music account (its history, its Recap)
    #[serde(default)]
    yt_history: bool,
    /// every colour of the app's own as its negative
    #[serde(default)]
    inverted: bool,
    /// the phone's own colours (Android 12+) instead of nekozame's
    #[serde(default)]
    material: bool,
    /// the background shown more through the pages (once, for settings from before)
    #[serde(default)]
    glass_v2: bool,
}

type Pixels = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

/// the user's own picture for the background, as the app keeps it
fn own_picture() -> std::path::PathBuf {
    store::data_dir().join("background.png")
}

fn read_picture(path: &std::path::Path) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?.into_rgba8();
    Some(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

/// a picture just picked: kept as the app's own copy (no bigger than 2000 pixels a side: a
/// phone's photo is far more than the screen shows), and its pixels
fn keep_picture(path: &str) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let _ = std::fs::remove_file(path);
    let img = if img.width().max(img.height()) > 2000 { img.resize(2000, 2000, image::imageops::FilterType::Triangle) } else { img }.into_rgba8();
    let _ = std::fs::create_dir_all(store::data_dir());
    img.save(own_picture()).ok()?;
    Some(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

fn see_through() -> f32 {
    0.5
}

impl Look {
    /// a new install's look: MilkDrop behind the player, loudness evened out
    fn new() -> Look {
        Look { scene: 1, levelling: true, hifi: true, unknown_artists: 1, yt_feed: true, ai_moved: true, ai_tags_on: true, calm: true, eq_preset: -1, transparency: see_through(), milk_default: true, glass_v2: true, ..Default::default() }
    }

    fn load() -> Look {
        if !look_file().exists() {
            return Look::new();
        }
        let mut l: Look = store::load(&look_file());
        l.hifi = true;
        // (what "Unknown artists" was set to, taken over once)
        if !l.ai_moved {
            l.ai_moved = true;
            l.ai.action = l.unknown_artists.clamp(0, 2) as u8;
        }
        if !l.ai_tags_on {
            l.ai_tags_on = true;
            l.ai.by_tag = true;
        }
        if !l.milk_default {
            l.milk_default = true;
            l.scene = 1;
            store::save(&look_file(), &l);
        }
        if !l.glass_v2 {
            l.glass_v2 = true;
            l.transparency = l.transparency.max(see_through());
            store::save(&look_file(), &l);
        }
        l
    }
}

fn minus_one() -> i32 {
    -1
}

fn yes() -> bool {
    true
}

fn one() -> i32 {
    1
}


/// the language's code for what Settings has picked (0: the phone's own)
/// a theme kept: its name and its four colours
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Palette {
    name: String,
    colours: [[u8; 3]; 4],
}

/// more languages than English offered (see `language`)
pub const LANGUAGES: bool = false;

pub fn language(pick: i32) -> String {
    // (English only for now: Spanish and Catalan are written and wait in the repo; this is
    // the one switch that brings them and Settings' language row back)
    if !LANGUAGES {
        return "en".into();
    }
    match pick {
        1 => "en".into(),
        2 => "es".into(),
        3 => "ca".into(),
        _ => java::language(),
    }
}

/// the language picked in Settings, as kept
pub fn language_kept() -> i32 {
    store::load::<Look>(&look_file()).language
}

fn look_file() -> std::path::PathBuf {
    store::data_dir().join("android.json")
}

/// the stations you added or saved
/// the songs liked here, whole (the likes keep only their keys), for the library
fn liked_file() -> std::path::PathBuf {
    store::data_dir().join("liked-songs.json")
}

/// the guide's stations you hid (their addresses)
fn hidden_stations_file() -> std::path::PathBuf {
    store::state_dir().join("stations-hidden.json")
}

fn my_stations_file() -> std::path::PathBuf {
    store::data_dir().join("my-stations.json")
}

fn setup_file() -> std::path::PathBuf {
    store::data_dir().join("sources.json")
}

pub enum Msg {
    Attach(slint::Weak<AppWindow>),
    SetTab(i32),
    Back,
    // Home
    HomeMenu(usize, usize),
    HomePlay(usize),
    HomeAll(usize),
    // Search
    ResultMenu(usize),
    PickPlayed(usize),
    PlayedMenu(usize),
    /// YouTube Music's artists for a search
    ArtistsFound(u64, Vec<crate::faces::Face>),
    // Library
    SetLibFilter(i32),
    SetLibSort(i32),
    LibSearch(String),
    LibShuffle,
    PickLib(usize),
    LibMenu(usize),
    NewPlaylist(String),
    Downloads(Vec<Track>),
    // the pages over the tabs
    CloseDetail,
    DetailScrolled(f32),
    ShuffleList,
    ListMenu(usize),
    ArtistPlay,
    PickArtistSong(usize),
    ArtistSongMenu(usize),
    PickArtistAlbum(usize),
    PickArtistSingle(usize),
    PickSimilar(usize),
    /// an artist's page, as its parts come: which showing, what came
    ArtistPart(u64, crate::artist::Part),
    // the player
    CycleRepeat,
    ToggleShuffle,
    PlayerMenu,
    GoArtist,
    QueueMenu(usize),
    SetSleep(i32),
    SetSpeed(f32),
    /// the next song's audio, got ready ahead: which song started it, the queue's place,
    /// the song's key, the address and its sound
    Preloaded(u64, usize, String, Result<(String, Option<Arc<Spectrum>>), String>),
    // the long-press sheet, the playlist chooser
    MenuPick(i32),
    /// the zoomed picture at its full size: the player's cover, the list's or the artist's
    ZoomFull(i32),
    ZoomGot(Pixels),
    PickTo(usize),
    PickNew(String),
    // sound
    SetEqOn(bool),
    SetEqBand(usize, f32),
    SetEqDb(usize, f32),
    SetPauseForOthers(bool),
    DeleteDownloads,
    DownloadsDeleted(usize, usize),
    SetEqTyped(usize, String),
    SetEqPreset(i32),
    SetPreamp(f32),
    OpenPresets,
    LyricNudge(f32),
    LyricOthers,
    LyricOthersFound(u64, Vec<(String, lyrics::Lyrics)>),
    LyricChoose(i32),
    Explore(String),
    PlayingAlbum,
    OpenMono,
    OpenRewind,
    RewindMade(i64, crate::stats::Stats),
    SetUnknown(i32),
    Unknown(u64, Vec<(String, nekozame_tunes_core::human::Signs)>),
    /// the songs of a search YouTube labels as made with AI
    AiSongs(u64, Vec<String>),
    Unhide(usize),
    SetStretch(f32),
    NowGenres(String, String),
    LyricSeek(usize),
    PickIcon,
    SetYtHistory(bool),
    OpenStats,
    StatsPeriod(i32),
    StatsMade(i32, crate::stats::Stats),
    PlayingToPlaylist,
    PresetsListed(Vec<String>),
    PresetSearch(String),
    PresetTab(i32),
    PresetPick(usize),
    PresetHeart(usize),
    SetBass(f32),
    SetVirt(f32),
    SetLevelling(bool),
    SetHifi(bool),
    OpenLink(String),
    /// a link opened with the app, once read: a song to play, or an artist's name
    LinkSong(Result<Track, String>),
    LinkArtist(Result<String, String>),
    /// a server's liked songs (Subsonic's stars, Jellyfin's favorites): which source, and them
    ServerLiked(String, Vec<Track>),
    /// a few words shown at the bottom (from a thread)
    Say(String),
    OpenDefaults,
    SetMono(bool),
    SetBalance(f32),
    BalanceMoving(f32),
    SetSurround(bool),
    SetMulti(bool),
    ListArtist,
    YtHome(Vec<(String, Vec<Found>)>),
    SetYtFeed(bool),
    SetMotion(i32),
    /// the themes: 0 keep the colours on now, 1 this one on (-1: none), 2 this one gone,
    /// 3 which colour is tuned, 4 5 6 its hue, how strong, how light (each 0 to 1)
    Palette(i32, f32),
    PalettePick(f32, f32, f32),
    ListFound(u64, String),
    PaletteName(String),
    PaletteKept([[u8; 3]; 4]),
    LocalPaths(Vec<String>),
    FolderToggle(usize),
    StationKeep(usize),
    Typed(String),
    TypedDue(u64, String),
    /// one of the song's artists tapped in the player: which
    GoArtistAt(usize),
    ShareNow,
    OpenStorage,
    Storage(Vec<(&'static str, u64, bool)>),
    ClearStorage(usize),
    /// YouTube's label for the song started n: made with AI or not
    NowAi(u64, String, bool),
    TagsFind(String, String),
    TagsFound(Result<Vec<mb::Found>, String>),
    TagsPick(usize),
    /// into the file (or the app only): the title, artist, album and year as typed
    TagsSave(bool, String),
    TagsWritten(crate::tags::Edit, Result<(), String>),
    /// the reverb: which of its settings (0 kind, 1 preset, 2 amount, 3 size, 4 decay,
    /// 5 distance), and its value
    SetSpace(i32, f32),
    SpaceMoving(i32, f32),
    ScrobbleLogin(String, String, String),
    ScrobbleIn(String, Result<(String, String), String>),
    ScrobbleLogout(String),
    OpenHeadphones,
    HeadphoneIndex(Result<Vec<nekozame_tunes_core::headphones::Entry>, String>),
    HeadphoneSearch(String),
    HeadphonePick(usize),
    HeadphoneGot(Result<nekozame_tunes_core::headphones::Correction, String>),
    HeadphoneUse(i32),
    HeadphoneForget(usize),
    SetCrossfade(i32),
    SetTransparency(f32),
    SetColours(i32),
    SetBehind(i32),
    PickPicture,
    DefaultPicture,
    OpenSkins,
    SkinsKept(Vec<(String, Option<Pixels>)>),
    SkinPick(i32),
    SkinToggle(bool),
    SkinDelete(usize),
    SkinFile,
    SkinKept(Result<String, String>),
    SkinLoaded(String, Result<Box<skin::Skin>, String>),
    MuseumSearch(String),
    MuseumMore,
    MuseumListed(u64, Result<(Vec<skin::Listed>, usize), String>),
    MuseumPic(u64, usize, Pixels),
    MuseumGet(usize),
    OwnPicture(Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>, bool),
    MilkFav,
    MilkNext,
    MilkOnly(bool),
    MilkShow(usize),
    MilkUnfav(usize),
    SetInverted(bool),
    SetMaterial(bool),
    StationMenu(usize),
    SetRadioKind(i32),
    PickPod(usize),
    PodMenu(usize),
    PodsFound(String, Result<Vec<Found>, String>),
    AddStation(String, String),
    AddPodcast(String),
    EqInfo(String),
    ForgetLearned,
    /// the song started n didn't play: the next, if nothing else was asked for meanwhile
    /// a song failed: for the song asked for then, whether to go on to the next, and whether
    /// the network answers
    SkipFailed(u64, bool, bool),
    /// For you came back empty: why (no connection)
    HomeStatus(String),
    RetryHome,
    /// songs into the queue (an album's, a radio's): next or at the end
    QueueAll(Result<Vec<Track>, String>, bool),
    // the screens
    Choose(usize),
    SetupDone,
    OpenSetup,
    Login(String),
    Logout(String),
    Paste(String, String),
    SetLanguage(i32),
    DownloadList,
    Downloaded(Result<String, String>),
    SetTheme(i32),
    /// the login page's answers: log in, not now
    LoginYes,
    LoginNo,
    SetIcon(i32),
    TasteSearch(String),
    /// MusicBrainz's genres (all of them), and the artists matching what was typed
    Genres(Vec<String>),
    /// faces to start with; YouTube Music's artists for what's typed; one tapped; more like
    /// an artist (to go after it); a picked artist's MusicBrainz id, found
    Faces(Vec<crate::faces::Face>),
    FaceResults(String, Vec<crate::faces::Face>),
    FaceTap(usize),
    Suggest(String, Vec<crate::faces::Face>),
    TasteMbid(String, String),
    TasteAdd(usize),
    TasteRemove(usize),
    TastesClose,
    OpenTastes,
    /// the genres found from what's played
    FoundGenres(Vec<String>),
    /// For you: start over, a shelf ready (its title, its songs), the picks' MusicBrainz ids
    ForYouClear,
    ForYouBusy(bool),
    /// a shelf ready: its place on the page, title, items and their pictures
    ForYouShelf(u32, String, Vec<Found>, Vec<Option<String>>),
    TasteIds(Vec<nekozame_tunes_core::tastes::Taste>),
    NeedArt(usize, usize),
    MilkReady(Result<(), String>),
    SkinVis,
    SetBg(i32),
    SetStill(bool),
    SetSpine(bool),
    SetCalm(bool),
    AddServer(String, String, String),
    CancelServer,
    ServerAdded(&'static str, Result<sources::Server, String>),
    LoginEvent(String),
    LoggedIn(String, Result<String, String>),
    Like,
    Dislike,
    ReadYouTube,
    Export,
    Import,
    // the account's answers
    Liked(Vec<Track>),
    LikeSent(String, Mark),
    LikesDone(usize),
    SaveList,
    ShareList,
    FollowArtist,
    SavedSent(Result<(), String>),
    SavedRead(Vec<nekozame_tunes_core::saved::Album>, Vec<String>),
    /// the artists the accounts say you like most (Bandcamp's purchases, the scrobblers' most
    /// played), with their MusicBrainz id when known
    AccountArtists(Vec<(String, Option<String>)>),
    /// every song you bought on Bandcamp, for the library
    Bought(Vec<Track>),
    SetLibPlace(i32),
    SetLibAlbums(bool),
    YouTubeLists(Result<Vec<Playlist>, String>),
    Synced(String, Result<String, String>),
    Search(String),
    Kind(i32),
    PickResult(usize),
    Subscribe,
    PlayList,
    PickListRow(usize),
    PlayPause,
    Next,
    Prev,
    Seek(f32),
    PickQueue(usize),
    RemoveQueue(usize),
    ClearQueue,
    /// the names logged in with: YouTube Music's, Bandcamp's
    Names(String, String),
    OpenPlaylist(usize),
    SaveQueue(String),
    DeletePlaylist,
    PickStation(usize),
    PickHome(usize, usize),
    Home(Vec<Track>),
    Picture(Pic, slint::SharedPixelBuffer<slint::Rgba8Pixel>),
    SearchRadio(String),
    RadioFound(Result<Vec<Track>, String>),
    // the slow work's answers
    Found(u64, Result<Vec<Found>, String>),
    Opened(u64, Result<(String, Vec<Track>), String>),
    Stream(u64, Result<(String, Option<Arc<Spectrum>>), String>),
    Known(u64, Option<mb::Found>, bool),
    /// a song's own words from YouTube Music again (a kept one that had been given another
    /// version's title)
    Mended(Track),
    Cover(u64, Option<media::Cover>),
    Lyrics(u64, Option<Lyrics>),
    Stations(Vec<Track>),
    Local(Vec<Track>),
}

struct State {
    tx: Sender<Msg>,
    ui: Option<slint::Weak<AppWindow>>,
    setup: Setup,
    first: bool,
    ticked: Vec<bool>,
    /// what Search looks through: a kind (6 all, 0 songs, 5 artists, 1 albums, 2 playlists) on
    /// YouTube Music, or one place (3 files, 4 podcasts, 7 YouTube, 10+ another source)
    kind: i32,
    /// the kind picked on its own row, kept while a place is picked: that place's results
    /// are kept to it (songs, or albums and playlists)
    want: i32,
    query: String,
    searches: u64,
    results: Vec<Found>,
    queue: Vec<Track>,
    at: Option<usize>,
    /// counts the songs started: an answer for an older one is dropped
    play: u64,
    playlists: Vec<Playlist>,
    stations: Vec<Track>,
    local: Vec<Track>,
    scanning: bool,
    lyrics: Option<Lyrics>,
    /// the lyrics were looked for (none: none found)
    lyrics_done: bool,
    lyric_at: i32,
    mb: mb::Cache,
    /// what you like, MusicBrainz's genres (once fetched), the genres found from what you
    /// play, what matches what's typed on the tastes page, songs for your tastes
    tastes: nekozame_tunes_core::tastes::Tastes,
    /// the services to ask about logging in, one page each; then "what do you like?"
    login_queue: Vec<String>,
    tastes_next: bool,
    genres: Vec<String>,
    found_genres: Vec<String>,
    taste_query: Arc<std::sync::Mutex<String>>,
    taste_matches: Vec<(nekozame_tunes_core::tastes::Taste, String)>,
    /// the faces: to start with and suggested (in order), found for what's typed, shown now
    /// (and its showing's number, for the pictures)
    faces_main: Vec<crate::faces::Face>,
    faces_found: Vec<crate::faces::Face>,
    faces_shown: Vec<crate::faces::Face>,
    faces_showing: u64,
    /// the home shelves' showing (a picture for an older one is dropped), their pictures'
    /// addresses; For you being made
    home_showing: u64,
    home_arts: Vec<Vec<Option<String>>>,
    for_you_busy: bool,
    for_you: Vec<(u32, String, Vec<Found>, Vec<Option<String>>)>,
    /// the pictures of the lists' lines (see Arts)
    arts: Arc<std::sync::Mutex<Arts>>,
    message_until: Option<Instant>,
    last: java::State,
    /// when the song on started loading (given up on after 30 seconds)
    loading_since: Option<Instant>,
    /// the visualizer's for the song on
    spectrum: Option<Arc<Spectrum>>,
    likes: Likes,
    /// the albums saved and the artists followed (the library's Artists: their names as shown)
    saved: nekozame_tunes_core::saved::Saved,
    lib_artists: Vec<String>,
    home: Vec<(String, Vec<Found>)>,
    /// songs by artists like the ones played (made once a start, from the history)
    more_like: Vec<Track>,
    /// YouTube Music's own shelves for the account logged in (its home), when wanted
    yt_home: Vec<(String, Vec<Found>)>,
    look: Look,
    /// your servers (sources.rs), ready to ask
    extra: Vec<Arc<dyn Source>>,
    /// the server being set up (its form open)
    form: Option<&'static str>,
    /// sending likes to YouTube Music now
    sending: bool,
    /// the pages opened over the tab, the last on top; their showings (an answer for one
    /// gone is dropped)
    details: Vec<(u64, Detail)>,
    showing: u64,
    /// how far down each open page was scrolled (by its showing), and the page last shown
    detail_scroll: std::collections::HashMap<u64, f32>,
    detail_shown: u64,
    menu_showing: u64,
    /// artists found by a search (Search's Artists)
    artists_found: Vec<crate::faces::Face>,
    /// Search's "Played recently"
    played: Vec<Track>,
    /// the library: which songs, found how, shown now; your downloads
    lib_filter: i32,
    /// the library shown from one place only (its name, as lib_place() says it)
    lib_place: Option<&'static str>,
    /// the places the library's chips stand for, in their order
    lib_places: Vec<&'static str>,
    /// the songs you bought on Bandcamp (read at start, with a login)
    bought: Vec<Track>,
    /// the library's albums when it's shown as albums: name, artist, songs
    lib_album_list: Vec<(String, String, Vec<Track>)>,
    lib_query: String,
    lib: Vec<Track>,
    downloads: Vec<Track>,
    /// what the long-press sheet is about, and what's being added to a playlist
    menu: Option<Target>,
    adding: Vec<Track>,
    /// the player: repeat (0 off, 1 all, 2 one), shuffled (and the order before), the sleep
    /// timer, the speed
    repeat: i32,
    unshuffled: Option<Vec<Track>>,
    sleep: Option<Sleep>,
    speed: f32,
    /// the song on stretched this many times over (0: as it is)
    stretch: f32,
    /// how many times over it really is ("An hour long" is as many as the song needs)
    stretch_times: f64,
    /// the address the song on is played from, and where to go in it once it has started
    /// again (moved between the engine and Android's player)
    url_on: Option<String>,
    seek_after: Option<f64>,
    /// what Settings says of who plays the song on
    hifi_said: (bool, u32, u32, String),
    /// the sound the engine read of a song (its key, the words): kept so the badge stays when
    /// the song is shown again
    now_sound: (String, String),
    scrobbling: Scrobbling,
    /// which of the theme's four colours is being tuned
    palette_slot: usize,
    /// the picker's place for the colour tuned (hue, strength, brightness, 0 to 1): kept here,
    /// since a grey or a black has no hue of its own to read back
    palette_hsv: (f32, f32, f32),
    /// every music file on the phone, and the folders they're in with how many each has
    local_paths: Vec<String>,
    folders: Vec<(String, usize)>,
    /// searching as it's typed: which keystroke was the last, and whether the search on is
    /// one of those (it isn't kept among the searches made)
    typed: u64,
    live: bool,
    scrobbling_read: bool,
    /// the file whose details are being set right, what MusicBrainz offered for it, the one
    /// picked, and what's waiting for Android's leave to be written
    tags_of: Option<Track>,
    tags_found: Vec<mb::Found>,
    tags_picked: Option<mb::Found>,
    tags_waiting: Option<crate::tags::Edit>,
    /// AutoEq's list of headphones (read when its page is first opened), and those shown
    headphone_index: Arc<Vec<nekozame_tunes_core::headphones::Entry>>,
    headphone_shown: Vec<nekozame_tunes_core::headphones::Entry>,
    /// the next song got ready ahead: the queue's place, its key, its sound; and whether the
    /// player has its levelling's gain yet
    preloaded: Option<(usize, String, Option<Arc<Spectrum>>)>,
    preload_asked: Option<(usize, String)>,
    preload_gain_sent: bool,
    /// songs that wouldn't play, in a row
    fails: u32,
    /// which play (`play`'s number) the players are on. A song asked for is only theirs once
    /// its audio is found; until then what they say (it ended, it failed) is about the song
    /// before, and must not skip the new one
    sounding: u64,
    /// a song that stopped by a failure after it was heard (its key, the place): Play goes on
    /// from there
    retry_at: Option<(String, f64)>,
    /// the equalizer band last tapped: which, where (-1 to 1) and when (a tap twice zeroes it)
    eq_tapped: Option<(usize, f32, Instant)>,
    /// what the station on says it plays (its ICY title), as last shown
    on_air: String,
    /// the radio page: your own stations (kept), the stations shown (yours first), stations or
    /// podcasts, the podcasts shown (your subscriptions, or what was searched)
    my_stations: Vec<Track>,
    /// the liked songs themselves, newest first
    liked_songs: Vec<Track>,
    shown_stations: Vec<Track>,
    radio_kind: i32,
    pods: Vec<Found>,
    pods_query: String,
    /// what it learns from what you do (core's learn), and its worker; the song on was learned
    /// from already
    learner: Arc<std::sync::Mutex<learn::Learner>>,
    learner_tx: Sender<(Track, Heard)>,
    learned: bool,
    /// the waveform as last shown (how many blocks were read), the levelling sent for the song;
    /// when the song on started
    wave_blocks: usize,
    started_at: u64,
    gain_sent: bool,
    /// MilkDrop's presets didn't come: when to try again (the first failure is said, the rest not)
    milk_again: Option<Instant>,
    milk_failed: bool,
    /// the skins kept (their names, their pictures), and the museum's as last asked: which
    /// asking it is, its words, its skins with their pictures, how many it has given, whether
    /// it may have more
    skins: Vec<(String, Option<Pixels>)>,
    museum_asked: u64,
    museum_query: String,
    /// MilkDrop's presets (their paths from the presets' folder), once listed; what the
    /// presets' page searches, its tab (0 all, 1 favourites), and the ones it shows
    stats_period: i32,
    /// the song on's lyrics set later (or sooner) by hand, in seconds; the other lyrics found
    /// for it, to choose from
    lyric_later: f64,
    lyric_others: Vec<(String, lyrics::Lyrics)>,
    /// the artists never shown (kept by core's store, in the export too)
    hidden: Vec<String>,
    /// the artists (first names of their lines, in small letters) MusicBrainz was found not to know
    unknown: std::collections::HashSet<String>,
    /// what was found about the artists searched so far, and the songs YouTube labels as
    /// made with AI
    signs: std::collections::HashMap<String, nekozame_tunes_core::human::Signs>,
    ai_songs: std::collections::HashSet<String>,
    /// the genres shown for the song on (its key, them)
    now_genres: (String, String),
    presets_all: Vec<String>,
    preset_query: String,
    preset_tab: i32,
    presets_shown: Vec<String>,
    museum: Vec<(skin::Listed, Option<Pixels>)>,
    museum_given: usize,
    museum_more: bool,
    /// the equalizer as the phone offers it
    eq: crate::sound::Eq,
}

/// a page opened over the tab
enum Detail {
    /// an album, playlist, podcast or shelf: its title, the line under it, its address, who
    /// it's by, its songs or lists, its cover, the playlist's name when it's one of yours
    List { title: String, sub: String, url: String, by: String, items: Vec<Found>, cover: Option<String>, playlist: Option<String>, busy: bool },
    Artist(crate::artist::Page),
}

/// what the long-press sheet is about: a song (and where it was: the queue's place, a
/// playlist's), or an album or playlist
#[derive(Clone)]
enum Target {
    Song(Track, Option<usize>, Option<(String, usize)>),
    List(Found),
    Playing,
    /// a station (saved as one of yours or not)
    Station(Track),
    /// a Bandcamp purchase about to be downloaded: which format (its key, name, artist, cover;
    /// and, when it was found while downloading from elsewhere, those songs, still offered)
    Formats(String, String, String, Option<String>, Vec<Track>),
    /// songs to download, some or all of them downloaded before: the missing ones, or all again
    Again(Vec<Track>),
}

enum Sleep {
    At(Instant),
    EndOfSong,
}

pub fn start() -> Sender<Msg> {
    let (tx, rx) = channel();
    let me = tx.clone();
    std::thread::spawn(move || run(me, rx));
    tx
}

/// the screens' callbacks, each a message to the worker
pub fn connect(ui: &AppWindow, tx: &Sender<Msg>) {
    let app = ui.global::<App>();
    macro_rules! on {
        ($cb:ident, |$a:ident, $b:ident, $c:ident| $msg:expr) => {{
            let tx = tx.clone();
            app.$cb(move |$a, $b, $c| {
                let _ = tx.send($msg);
            });
        }};
        ($cb:ident, |$a:ident, $b:ident| $msg:expr) => {{
            let tx = tx.clone();
            app.$cb(move |$a, $b| {
                let _ = tx.send($msg);
            });
        }};
        ($cb:ident, |$a:ident| $msg:expr) => {{
            let tx = tx.clone();
            app.$cb(move |$a| {
                let _ = tx.send($msg);
            });
        }};
        ($cb:ident, $msg:expr) => {{
            let tx = tx.clone();
            app.$cb(move || {
                let _ = tx.send($msg);
            });
        }};
    }
    on!(on_set_tab, |i| Msg::SetTab(i));
    on!(on_back, Msg::Back);
    on!(on_choose, |i| Msg::Choose(i as usize));
    on!(on_setup_done, Msg::SetupDone);
    on!(on_open_setup, Msg::OpenSetup);
    on!(on_login, |s| Msg::Login(s.to_string()));
    on!(on_logout, |s| Msg::Logout(s.to_string()));
    on!(on_paste_done, |site, text| Msg::Paste(site.to_string(), text.to_string()));
    on!(on_set_language, |i| Msg::SetLanguage(i));
    on!(on_download_list, Msg::DownloadList);
    on!(on_set_theme, |i| Msg::SetTheme(i));
    on!(on_login_yes, Msg::LoginYes);
    on!(on_login_no, Msg::LoginNo);
    on!(on_set_icon, |i| Msg::SetIcon(i));
    on!(on_taste_search, |q| Msg::TasteSearch(q.to_string()));
    on!(on_taste_add, |i| Msg::TasteAdd(i as usize));
    on!(on_face_tap, |i| Msg::FaceTap(i as usize));
    on!(on_taste_remove, |i| Msg::TasteRemove(i as usize));
    on!(on_tastes_close, Msg::TastesClose);
    on!(on_open_tastes, Msg::OpenTastes);
    on!(on_forget_learned, Msg::ForgetLearned);
    on!(on_need_art, |l, i| Msg::NeedArt(l as usize, i as usize));
    on!(on_set_bg, |i| Msg::SetBg(i));
    on!(on_set_still, |b| Msg::SetStill(b));
    on!(on_set_spine, |b| Msg::SetSpine(b));
    on!(on_set_milk_calm, |b| Msg::SetCalm(b));
    on!(on_cancel_server, Msg::CancelServer);
    {
        let tx = tx.clone();
        app.on_add_server(move |u, n, p| {
            let _ = tx.send(Msg::AddServer(u.to_string(), n.to_string(), p.to_string()));
        });
    }
    on!(on_like, Msg::Like);
    on!(on_dislike, Msg::Dislike);
    on!(on_read_youtube, Msg::ReadYouTube);
    on!(on_export, Msg::Export);
    on!(on_import, Msg::Import);
    // Home
    on!(on_pick_home, |s, j| Msg::PickHome(s as usize, j as usize));
    on!(on_home_menu, |s, j| Msg::HomeMenu(s as usize, j as usize));
    on!(on_home_play, |s| Msg::HomePlay(s as usize));
    on!(on_home_all, |s| Msg::HomeAll(s as usize));
    on!(on_retry_home, Msg::RetryHome);
    // Search
    on!(on_search, |q| Msg::Search(q.to_string()));
    on!(on_set_kind, |k| Msg::Kind(k));
    on!(on_pick_result, |i| Msg::PickResult(i as usize));
    on!(on_result_menu, |i| Msg::ResultMenu(i as usize));
    on!(on_recent_search, |q| Msg::Search(q.to_string()));
    on!(on_pick_played, |i| Msg::PickPlayed(i as usize));
    on!(on_played_menu, |i| Msg::PlayedMenu(i as usize));
    // Library
    on!(on_set_lib_filter, |i| Msg::SetLibFilter(i));
    on!(on_set_lib_place, |i| Msg::SetLibPlace(i));
    on!(on_set_lib_sort, |i| Msg::SetLibSort(i));
    on!(on_set_lib_albums, |b| Msg::SetLibAlbums(b));
    on!(on_lib_search, |q| Msg::LibSearch(q.to_string()));
    on!(on_lib_shuffle, Msg::LibShuffle);
    on!(on_pick_lib, |i| Msg::PickLib(i as usize));
    on!(on_lib_menu, |i| Msg::LibMenu(i as usize));
    on!(on_open_playlist, |i| Msg::OpenPlaylist(i as usize));
    on!(on_new_playlist, |n| Msg::NewPlaylist(n.to_string()));
    // Radio
    on!(on_pick_station, |i| Msg::PickStation(i as usize));
    on!(on_search_radio, |q| Msg::SearchRadio(q.to_string()));
    on!(on_station_menu, |i| Msg::StationMenu(i as usize));
    on!(on_set_radio_kind, |k| Msg::SetRadioKind(k));
    on!(on_pick_pod, |i| Msg::PickPod(i as usize));
    on!(on_pod_menu, |i| Msg::PodMenu(i as usize));
    on!(on_add_station, |n, u| Msg::AddStation(n.to_string(), u.to_string()));
    on!(on_add_podcast, |u| Msg::AddPodcast(u.to_string()));
    // the pages over the tabs
    on!(on_close_detail, Msg::CloseDetail);
    on!(on_detail_scrolled, |y| Msg::DetailScrolled(y));
    on!(on_play_list, Msg::PlayList);
    on!(on_shuffle_list, Msg::ShuffleList);
    on!(on_pick_list_row, |i| Msg::PickListRow(i as usize));
    on!(on_list_menu, |i| Msg::ListMenu(i as usize));
    on!(on_subscribe, Msg::Subscribe);
    on!(on_save_list, Msg::SaveList);
    on!(on_share_list, Msg::ShareList);
    on!(on_follow_artist, Msg::FollowArtist);
    on!(on_delete_playlist, Msg::DeletePlaylist);
    on!(on_artist_play, Msg::ArtistPlay);
    on!(on_pick_artist_song, |i| Msg::PickArtistSong(i as usize));
    on!(on_artist_song_menu, |i| Msg::ArtistSongMenu(i as usize));
    on!(on_pick_artist_album, |i| Msg::PickArtistAlbum(i as usize));
    on!(on_pick_artist_single, |i| Msg::PickArtistSingle(i as usize));
    on!(on_pick_similar, |i| Msg::PickSimilar(i as usize));
    // the player
    on!(on_play_pause, Msg::PlayPause);
    on!(on_next, Msg::Next);
    on!(on_prev, Msg::Prev);
    on!(on_seek, |f| Msg::Seek(f));
    on!(on_lyric_seek, |i| Msg::LyricSeek(i as usize));
    on!(on_cycle_repeat, Msg::CycleRepeat);
    on!(on_toggle_shuffle, Msg::ToggleShuffle);
    on!(on_player_menu, Msg::PlayerMenu);
    on!(on_go_artist, Msg::GoArtist);
    on!(on_pick_queue, |i| Msg::PickQueue(i as usize));
    on!(on_remove_queue, |i| Msg::RemoveQueue(i as usize));
    on!(on_queue_menu, |i| Msg::QueueMenu(i as usize));
    on!(on_clear_queue, Msg::ClearQueue);
    on!(on_save_queue, |n| Msg::SaveQueue(n.to_string()));
    on!(on_set_sleep, |m| Msg::SetSleep(m));
    on!(on_set_speed, |v| Msg::SetSpeed(v));
    on!(on_set_stretch, |v| Msg::SetStretch(v));
    // the sheets
    on!(on_menu_pick, |c| Msg::MenuPick(c));
    on!(on_zoom_full, |c| Msg::ZoomFull(c));
    on!(on_pick_to, |i| Msg::PickTo(i as usize));
    on!(on_pick_new, |n| Msg::PickNew(n.to_string()));
    // sound
    on!(on_set_eq_on, |b| Msg::SetEqOn(b));
    on!(on_set_eq_band, |i, v| Msg::SetEqBand(i as usize, v));
    on!(on_set_eq_db, |i, db| Msg::SetEqDb(i as usize, db));
    on!(on_set_eq_typed, |i, t| Msg::SetEqTyped(i as usize, t.to_string()));
    on!(on_set_eq_preset, |i| Msg::SetEqPreset(i));
    on!(on_set_bass, |v| Msg::SetBass(v));
    on!(on_set_eq_preamp, |v| Msg::SetPreamp(v));
    on!(on_set_virt, |v| Msg::SetVirt(v));
    on!(on_set_levelling, |b| Msg::SetLevelling(b));
    on!(on_set_pause_for_others, |b| Msg::SetPauseForOthers(b));
    on!(on_delete_downloads, Msg::DeleteDownloads);
    on!(on_set_hifi, |b| Msg::SetHifi(b));
    on!(on_open_link, |u| Msg::OpenLink(u.to_string()));
    on!(on_open_defaults, Msg::OpenDefaults);
    on!(on_set_mono, |b| Msg::SetMono(b));
    on!(on_set_balance, |v| Msg::SetBalance(v));
    on!(on_balance_moving, |v| Msg::BalanceMoving(v));
    on!(on_set_surround, |b| Msg::SetSurround(b));
    on!(on_set_multi, |b| Msg::SetMulti(b));
    on!(on_list_artist, Msg::ListArtist);
    on!(on_set_yt_feed, |b| Msg::SetYtFeed(b));
    on!(on_set_motion, |i| Msg::SetMotion(i));
    on!(on_palette, |what, v| Msg::Palette(what, v));
    on!(on_palette_pick, |h, s, v| Msg::PalettePick(h, s, v));
    on!(on_palette_rename, |t| Msg::PaletteName(t.to_string()));
    on!(on_folder_toggle, |i| Msg::FolderToggle(i as usize));
    on!(on_station_keep, |i| Msg::StationKeep(i as usize));
    on!(on_search_typed, |q| Msg::Typed(q.to_string()));
    on!(on_go_artist_at, |i| Msg::GoArtistAt(i as usize));
    on!(on_share_now, Msg::ShareNow);
    on!(on_open_storage, Msg::OpenStorage);
    on!(on_clear_storage, |i| Msg::ClearStorage(i as usize));
    on!(on_tags_find, |t, a| Msg::TagsFind(t.to_string(), a.to_string()));
    on!(on_tags_pick, |i| Msg::TagsPick(i as usize));
    on!(on_tags_save, |file, all| Msg::TagsSave(file, all.to_string()));
    on!(on_set_space, |what, v| Msg::SetSpace(what, v));
    on!(on_space_moving, |what, v| Msg::SpaceMoving(what, v));
    on!(on_scrobble_login, |k, a, b| Msg::ScrobbleLogin(k.to_string(), a.to_string(), b.to_string()));
    on!(on_scrobble_logout, |k| Msg::ScrobbleLogout(k.to_string()));
    on!(on_open_headphones, Msg::OpenHeadphones);
    on!(on_headphone_search, |t| Msg::HeadphoneSearch(t.to_string()));
    on!(on_headphone_pick, |i| Msg::HeadphonePick(i as usize));
    on!(on_headphone_use, |i| Msg::HeadphoneUse(i));
    on!(on_headphone_forget, |i| Msg::HeadphoneForget(i as usize));
    on!(on_set_crossfade, |s| Msg::SetCrossfade(s));
    on!(on_set_transparency, |v| Msg::SetTransparency(v));
    on!(on_set_colours, |c| Msg::SetColours(c));
    on!(on_set_behind, |i| Msg::SetBehind(i));
    on!(on_pick_picture, Msg::PickPicture);
    on!(on_pick_icon, Msg::PickIcon);
    on!(on_default_picture, Msg::DefaultPicture);
    on!(on_open_skins, Msg::OpenSkins);
    on!(on_skin_pick, |i| Msg::SkinPick(i));
    on!(on_skin_toggle, |b| Msg::SkinToggle(b));
    on!(on_skin_delete, |i| Msg::SkinDelete(i as usize));
    on!(on_skin_file, Msg::SkinFile);
    on!(on_museum_search, |q| Msg::MuseumSearch(q.to_string()));
    on!(on_museum_more, Msg::MuseumMore);
    on!(on_museum_get, |i| Msg::MuseumGet(i as usize));
    on!(on_milk_fav, Msg::MilkFav);
    on!(on_milk_next, Msg::MilkNext);
    on!(on_open_presets, Msg::OpenPresets);
    on!(on_lyric_nudge, |v| Msg::LyricNudge(v));
    on!(on_lyric_others, Msg::LyricOthers);
    on!(on_lyric_choose, |i| Msg::LyricChoose(i));
    on!(on_explore, |q| Msg::Explore(q.to_string()));
    on!(on_now_album_tap, Msg::PlayingAlbum);
    on!(on_open_mono, Msg::OpenMono);
    on!(on_open_rewind, Msg::OpenRewind);
    on!(on_set_unknown_artists, |i| Msg::SetUnknown(i));
    on!(on_unhide_artist, |i| Msg::Unhide(i as usize));
    on!(on_set_yt_history, |b| Msg::SetYtHistory(b));
    on!(on_open_stats, Msg::OpenStats);
    on!(on_stats_period_set, |i| Msg::StatsPeriod(i));
    on!(on_playing_to_playlist, Msg::PlayingToPlaylist);
    on!(on_preset_search, |q| Msg::PresetSearch(q.to_string()));
    on!(on_preset_tab_set, |i| Msg::PresetTab(i));
    on!(on_preset_pick, |i| Msg::PresetPick(i as usize));
    on!(on_preset_heart, |i| Msg::PresetHeart(i as usize));
    on!(on_skin_vis_wanted, Msg::SkinVis);
    on!(on_milk_only_set, |b| Msg::MilkOnly(b));
    on!(on_milk_show, |i| Msg::MilkShow(i as usize));
    on!(on_milk_unfav, |i| Msg::MilkUnfav(i as usize));
    on!(on_set_inverted, |b| Msg::SetInverted(b));
    on!(on_set_material, |b| Msg::SetMaterial(b));
}

/// a list's line, made in the worker (Slint's own Row holds a picture, so it's made on the
/// window's thread from this)
#[derive(Clone)]
pub struct RowData {
    title: SharedString,
    sub: SharedString,
    right: SharedString,
    tag: SharedString,
    kind: i32,
    current: bool,
    liked: bool,
    /// where a song comes from ("YouTube Music", "File"…)
    src: &'static str,
    /// YouTube labels it as made with AI; its sound in a few characters
    ai: bool,
    q: SharedString,
    /// a copy of it is in your downloads (it plays from there)
    got: bool,
}

fn rows(v: Vec<RowData>) -> ModelRc<Row> {
    ModelRc::new(VecModel::from(
        v.into_iter()
            .map(|r| Row { title: r.title, sub: r.sub, right: r.right, tag: r.tag, kind: r.kind, current: r.current, liked: r.liked, src: src_icon(r.src).into(), ai: r.ai, q: r.q, got: r.got, image: Default::default(), has_image: false })
            .collect::<Vec<_>>(),
    ))
}

fn model_of<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// which picture: a station's (its row), a home feature's (its shelf and place)
pub enum Pic {
    Station(usize),
    /// a home shelf's picture: the shelves' showing (they're made again as shelves come and go),
    /// the shelf, the place
    Home(u64, usize, usize),
    /// a list's line: which list, its showing (a list shown again starts over), the line
    Row(usize, u64, usize),
    /// a face on "What do you like?": its showing, its place
    Face(u64, usize),
    /// Search's "Played recently": its place
    Played(usize),
    /// a podcast on the radio page
    Pod(usize),
    /// the open page's cover, an artist's photo, an artist's albums, singles, similar
    /// artists (the page's showing, which, the place)
    ListCover(u64),
    ArtistPhoto(u64),
    ArtistTile(u64, usize, usize),
    /// the long-press sheet's picture
    Menu(u64),
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// your downloads (Music/nekozame-tunes), by what they are: the same song from YouTube Music,
/// Bandcamp or SoundCloud plays from its file, and its row shows it's downloaded
static DOWNLOADED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (String, String)>>> = std::sync::LazyLock::new(Default::default);

/// a song's names as downloads are known by: its artist and title (only letters and digits,
/// whatever YouTube adds to titles left out), and its MusicBrainz recording
fn download_keys(t: &Track) -> Vec<String> {
    let w = |x: &str| x.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let mut keys = Vec::new();
    let (artist, title) = (w(t.artist.split([',', '&']).next().unwrap_or(&t.artist)), w(&mb::plain_title(&t.title)));
    if !artist.is_empty() && !title.is_empty() {
        keys.push(format!("{artist}\u{1f}{title}"));
    }
    if let Some(r) = t.mb_recording.as_deref().filter(|r| !r.is_empty()) {
        keys.push(format!("mb:{r}"));
    }
    keys
}

/// the downloaded file of this song, if there is one (a file itself: none)
fn downloaded(t: &Track) -> Option<String> {
    if t.path.is_some() {
        return None;
    }
    let known = DOWNLOADED.lock().ok()?;
    download_keys(t).iter().find_map(|k| known.get(k).map(|d| d.0.clone()))
}

/// the downloaded file's sound ("Opus 160k"), when it plays from there
fn downloaded_sound(t: &Track) -> Option<String> {
    if t.path.is_some() {
        return None;
    }
    let known = DOWNLOADED.lock().ok()?;
    download_keys(t).iter().find_map(|k| known.get(k).map(|d| d.1.clone())).filter(|s| !s.is_empty())
}

fn song_row(t: &Track, current: bool, likes: &Likes) -> RowData {
    let mut sub: Vec<String> = Vec::new();
    if !t.artist.is_empty() {
        sub.push(t.artist.clone());
    }
    if !t.album.is_empty() {
        sub.push(t.album.clone());
    }
    let liked = likes.mark(&t.key()) == Mark::Like;
    let length = t.duration.map(clock).unwrap_or_default();
    RowData {
        title: t.title.clone().into(),
        sub: sub.join(" · ").into(),
        right: length.into(),
        tag: "".into(),
        kind: if t.kind.as_deref() == Some("radio") { 2 } else { 0 },
        current,
        liked,
        src: t.origin(),
        ai: false,
        q: t.sound.as_str().into(),
        got: downloaded(t).is_some(),
    }
}

fn found_row(f: &Found, likes: &Likes) -> RowData {
    match f {
        Found::Song(t) => song_row(t, false, likes),
        Found::List { title, by, .. } => RowData { title: title.into(), sub: by.into(), right: "".into(), tag: "".into(), kind: 1, current: false, liked: false, src: "", ai: false, q: "".into(), got: false },
    }
}

/// the YouTube Music login: the login page's cookies, as the account wants them (cookies.txt
/// lines). Kept by Android's WebView, never by us
fn account() -> Result<Account, String> {
    let header = java::cookies("https://music.youtube.com");
    let text: String = header
        .split(';')
        .filter_map(|kv| kv.trim().split_once('='))
        .map(|(k, v)| format!(".youtube.com\tTRUE\t/\tTRUE\t0\t{k}\t{v}\n"))
        .collect();
    Account::from_cookies(&text).map_err(|_| "not logged in to YouTube Music".to_string())
}

/// Android's player never gets going on KEXP's AAC stream: its MP3 one instead
fn playable(mut t: Track) -> Track {
    if t.url.as_deref() == Some("https://kexp.streamguys1.com/kexp160.aac") {
        t.url = Some("https://kexp.streamguys1.com/kexp128.mp3".into());
        t.sound = "MP3 128k".into();
    }
    t
}

const YT_URLS: [&str; 3] = ["https://music.youtube.com", "https://www.youtube.com", "https://youtube.com"];
const GOOGLE_URLS: [&str; 3] = ["https://accounts.google.com", "https://www.google.com", "https://google.com"];

/// logged out of YouTube Music (and Google, in the app's WebView) or Bandcamp
fn log_out(site: &str) {
    if site == "bandcamp" {
        java::clear_cookies(&["https://bandcamp.com"], ".bandcamp.com");
        sources::forget_fan();
    } else {
        java::clear_cookies(&YT_URLS, ".youtube.com");
        java::clear_cookies(&GOOGLE_URLS, ".google.com");
    }
}

/// pasted cookies (a cookies.txt from a browser, or a Cookie header line) into the WebView's
/// store, as if logged in there: how many were this site's
fn paste_cookies(site: &str, text: &str) -> usize {
    let mine = |d: &str| if site == "bandcamp" { d.ends_with("bandcamp.com") } else { d.ends_with("youtube.com") || d.ends_with("google.com") };
    let mut n = 0;
    let lines: Vec<&str> = text.lines().map(|l| l.trim().strip_prefix("#HttpOnly_").unwrap_or(l.trim())).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let netscape = lines.iter().any(|l| l.split('\t').count() >= 7);
    if netscape {
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 7 || !mine(f[0]) {
                continue;
            }
            let host = f[0].trim_start_matches('.');
            java::set_cookie(&format!("https://{host}"), &format!("{}={}; Domain={}; Path={}; Secure; Max-Age=31536000", f[5], f[6], f[0], f[2]));
            n += 1;
        }
    } else {
        // "name=value; name=value": a Cookie header, for the site's own domain
        let (url, domain) = if site == "bandcamp" { ("https://bandcamp.com", ".bandcamp.com") } else { ("https://music.youtube.com", ".youtube.com") };
        for kv in text.split(';').map(str::trim).filter(|kv| kv.contains('=')) {
            java::set_cookie(url, &format!("{kv}; Domain={domain}; Path=/; Secure; Max-Age=31536000"));
            n += 1;
        }
    }
    n
}

/// a song's address, and its sound for the visualizer: ours already (YouTube's, SoundCloud's),
/// or served through the proxy when its server answers ranges; else played as it is, without
fn with_spectrum(url: &str) -> (String, Option<Arc<Spectrum>>) {
    if let Some(a) = crate::proxy::audio_of(url) {
        return (url.to_string(), Some(viz::from_audio(a)));
    }
    match crate::proxy::serve_remote(url) {
        Some((local, a)) => (local, Some(viz::from_audio(a))),
        None => (url.to_string(), None),
    }
}

/// an address answers within 8 seconds (its first bytes; the rest isn't read)
fn answers(url: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).build().into();
    agent.get(url).header("User-Agent", "nekozame-tunes/1.0").call().is_ok()
}

/// an error in plain words: no network is "No connection", whatever library said it
fn plain(e: &str) -> String {
    let l = e.to_lowercase();
    let offline = ["failed to lookup", "lookup address", "network is unreachable", "connection refused", "timed out", "timeout", "no route to host", "dns", "connection reset"];
    if offline.iter().any(|w| l.contains(w)) { crate::i18n::t("No connection") } else { crate::i18n::t(e) }
}

/// a song's pictures for a list, best first: the source's own cover, then its MusicBrainz
/// release's (small), then the video's still
fn arts_of(t: &Track, known: &mb::Cache) -> Vec<String> {
    let release = t.mb_release.clone().or_else(|| known.get(t).and_then(|f| f.as_ref()).map(|f| f.release.clone()).filter(|r| !r.is_empty()));
    t.art.clone().into_iter().chain(release.map(|r| format!("https://coverartarchive.org/release/{r}/front-250"))).chain(art_of(t).filter(|_| t.art.is_none())).collect()
}

fn arts_of_found(f: &Found, known: &mb::Cache, local: &[Track]) -> Vec<String> {
    match f {
        Found::Song(t) => arts_of(t, known),
        Found::List { url, .. } => match url.strip_prefix("local:album:") {
            Some(a) => local.iter().find(|t| t.album == a).map(|t| arts_of(t, known)).unwrap_or_default(),
            None => nekozame_tunes_core::search::list_art(url).into_iter().collect(),
        },
    }
}

/// a song's own picture: a station's logo, the source's, else its YouTube thumbnail
fn art_of(t: &Track) -> Option<String> {
    t.art.clone().or_else(|| t.yt.as_ref().map(|id| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")))
}

/// a For you shelf's title: the genre or mood in the app's language, or because you like
fn shelf_title(shelf: &nekozame_tunes_core::foryou::Shelf) -> String {
    use nekozame_tunes_core::foryou::Kind;
    match shelf.kind {
        Kind::Because => format!("b:{}", shelf.title),
        Kind::Mood | Kind::Genre => format!("g:{}", shelf.title),
    }
}

/// a For you shelf's name in the app's language, from what's kept ("g:" a genre or mood, "b:"
/// because you like, "n:" new in a genre, "t:" words to translate; else as it is)
/// a genre's name with its initials as they're written: "idm" is IDM, "edm" EDM, "r&b" R&B
/// (MusicBrainz's genres are all in small letters)
fn genre_words(g: &str) -> String {
    const INITIALS: [&str; 16] = ["idm", "edm", "ebm", "vgm", "ost", "uk", "us", "dj", "mpb", "r&b", "rnb", "d&b", "dnb", "nwobhm", "aor", "lo-fi"];
    g.split(' ')
        .map(|w| match w.to_lowercase().as_str() {
            "lo-fi" => "lo-fi".to_string(),
            "rnb" => "R&B".to_string(),
            "dnb" => "D&B".to_string(),
            l if INITIALS.contains(&l) => l.to_uppercase(),
            _ => w.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// a colour from hue, strength and brightness (0 to 1 each)
fn hsv_rgb((h, s, v): (f32, f32, f32)) -> [u8; 3] {
    let h = (h.rem_euclid(1.0)) * 6.0;
    let (c, x) = (v * s, v * s * (1.0 - (h % 2.0 - 1.0).abs()));
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|k| ((k + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// and back: a colour's hue, strength and brightness
fn rgb_hsv(c: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|k| k as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// the formats Bandcamp has a purchase in: its name for each, and ours
const BOUGHT_FORMATS: [(&str, &str); 8] = [
    ("flac", "FLAC"),
    ("mp3-320", "MP3 320"),
    ("mp3-v0", "MP3 V0"),
    ("aac-hi", "AAC"),
    ("vorbis", "Ogg Vorbis"),
    ("alac", "ALAC"),
    ("wav", "WAV"),
    ("aiff-lossless", "AIFF"),
];

/// an album or playlist that can be kept in the library: one with an address of its own (not
/// one still being looked for, a folder of the phone's, or a podcast, which is subscribed to)
fn can_save(url: &str) -> bool {
    !(url.starts_with("find:") || url.starts_with("local:") || url.starts_with("podcast:") || url.is_empty())
}

/// a YouTube Music album or playlist opened. One that can't be read without the account (a
/// private playlist of yours, a mix made for you) is read with it, when logged in
fn open_youtube(url: &str) -> Result<(String, Vec<Track>), String> {
    let first = yt::open(url);
    if first.as_ref().is_ok_and(|(_, t)| !t.is_empty()) {
        return first;
    }
    let with_account = url.split("list=").nth(1).map(|l| l.split('&').next().unwrap_or(l)).and_then(|list| {
        let songs = account().ok()?.songs(list).ok()?;
        (!songs.is_empty()).then(|| (String::new(), songs.into_iter().map(|e| e.track).collect::<Vec<Track>>()))
    });
    match with_account {
        Some(found) => Ok(found),
        None => first.map_err(|_| crate::i18n::t("This playlist couldn't be opened")),
    }
}

fn shelf_name(key: &str) -> String {
    match key.split_once(':') {
        Some(("g", g)) => {
            let t = genre_words(&crate::i18n::genre(g));
            let mut c = t.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
        Some(("b", a)) => crate::i18n::tf("Because you like {}", &[a]),
        Some(("n", g)) => crate::i18n::tf("New in {}", &[&genre_words(&crate::i18n::genre(g))]),
        Some(("t", t)) => crate::i18n::t(t),
        _ => key.to_string(),
    }
}

/// a shelf's songs: one or two of each artist's ten best known (the usual search, several
/// side by side; which ones changes each day), two of yours and one of the others; no artist
/// or song already on the page; taken round so no artist comes twice in a row
fn shelf_songs(shelf: &nekozame_tunes_core::foryou::Shelf, used_artists: &mut HashSet<String>, used_songs: &mut HashSet<String>, day: u64) -> Vec<Track> {
    use nekozame_tunes_core::search::{self, Found, Kind};
    let artists: Vec<&String> = shelf.artists.iter().filter(|a| !used_artists.contains(&nekozame_tunes_core::foryou::same_name(a))).collect();
    let found: Vec<Vec<Track>> = std::thread::scope(|sc| {
        let jobs: Vec<_> = artists
            .iter()
            .map(|a| {
                let each = if shelf.yours.contains(a) { 2 } else { 1 };
                let a = a.to_string();
                sc.spawn(move || {
                    let name = a.to_lowercase();
                    let mut top: Vec<Track> = search::search(&a, Kind::Songs)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|f| match f {
                            Found::Song(t) if t.artist.to_lowercase().contains(&name) => Some(t),
                            _ => None,
                        })
                        .take(10)
                        .collect();
                    // a different few each day
                    let seed = name.bytes().fold(day.wrapping_mul(2_654_435_761), |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
                    let n = top.len();
                    if n > 1 {
                        top.rotate_left((seed % n as u64) as usize);
                    }
                    top.into_iter().take(each + 2).collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    });
    let mut out: Vec<Track> = Vec::new();
    for round in 0..2 {
        for (k, songs) in found.iter().enumerate() {
            let each = if shelf.yours.contains(artists[k]) { 2 } else { 1 };
            if round >= each {
                continue;
            }
            if let Some(t) = songs.iter().find(|t| !used_songs.contains(&t.key()) && !out.iter().any(|o| o.key() == t.key())) {
                used_songs.insert(t.key());
                out.push(t.clone());
            }
        }
    }
    for a in &artists {
        used_artists.insert(nekozame_tunes_core::foryou::same_name(a));
    }
    out.truncate(20);
    out
}

/// songs by artists like the ones played: ListenBrainz's similar artists (core's similar),
/// each one's best known songs found by the usual YouTube Music search, two each
fn more_like(played: &[(String, String)], names: &[String]) -> Vec<Track> {
    let artists: Vec<String> = nekozame_tunes_core::similar::like(played, names, 8).into_iter().map(|a| a.name).collect();
    songs_by(&artists, 2)
}

/// each artist's best known songs (the usual YouTube Music search), a few each
fn songs_by(artists: &[String], each: usize) -> Vec<Track> {
    use nekozame_tunes_core::search::{self, Found, Kind};
    let mut out: Vec<Track> = Vec::new();
    for a in artists {
        let Ok(found) = search::search(a, Kind::Songs) else { continue };
        let name = a.to_lowercase();
        let songs = found.into_iter().filter_map(|f| match f {
            Found::Song(t) if t.artist.to_lowercase().contains(&name) => Some(t),
            _ => None,
        });
        for t in songs.take(each) {
            if !out.iter().any(|o| o.key() == t.key()) {
                out.push(t);
            }
        }
    }
    out
}

/// the lists' pictures: for each list (results, an opened list, the queue, the playlists, a
/// playlist) its showing's number and each line's picture addresses (the best first: a
/// MusicBrainz cover, then the source's own), which lines asked already; and the pictures
/// made so far, in memory, so a list shown again has them at once
#[derive(Default)]
pub struct Arts {
    lists: [(u64, Vec<Vec<String>>, std::collections::HashSet<usize>); 8],
    memory: std::collections::HashMap<String, slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn run(tx: Sender<Msg>, rx: Receiver<Msg>) {
    let learner = Arc::new(std::sync::Mutex::new(learn::Learner::load()));
    let setup: Option<Setup> = setup_file().exists().then(|| store::load(&setup_file()));
    let first = setup.is_none();
    let setup = setup.unwrap_or_else(|| Setup { enabled: vec!["youtube".into(), "radio".into()], ..Default::default() });
    // the old "with login" ones mean the source itself
    let ticked = SOURCES.iter().map(|(id, _, ready)| *ready && (setup.on(id) || (*id == "youtube" && setup.on("account")) || (*id == "bandcamp" && setup.on("bcfan")))).collect();
    let mut s = State {
        tx,
        ui: None,
        first,
        ticked,
        kind: if setup.on("youtube") { 0 } else { 3 },
        want: 0,
        setup,
        query: String::new(),
        searches: 0,
        results: Vec::new(),
        queue: store::load(&store::state_dir().join("queue.json")),
        at: None,
        play: 0,
        playlists: store::playlists(),
        stations: Vec::new(),
        local: Vec::new(),
        scanning: false,
        lyrics: None,
        lyrics_done: false,
        lyric_at: -1,
        mb: mb::Cache::load(),
        arts: Arc::default(),
        tastes: nekozame_tunes_core::tastes::Tastes::load(),
        login_queue: Vec::new(),
        tastes_next: false,
        genres: Vec::new(),
        found_genres: Vec::new(),
        taste_query: Arc::default(),
        taste_matches: Vec::new(),
        faces_main: Vec::new(),
        faces_found: Vec::new(),
        faces_shown: Vec::new(),
        faces_showing: 0,
        home_showing: 0,
        home_arts: Vec::new(),
        for_you_busy: false,
        for_you: Vec::new(),
        message_until: None,
        last: java::State::default(),
        loading_since: None,
        spectrum: None,
        likes: Likes::load(),
        saved: nekozame_tunes_core::saved::Saved::load(),
        lib_artists: Vec::new(),
        home: Vec::new(),
        more_like: Vec::new(),
        yt_home: Vec::new(),
        look: Look::load(),
        extra: Vec::new(),
        form: None,
        sending: false,
        details: Vec::new(),
        showing: 0,
        detail_scroll: std::collections::HashMap::new(),
        detail_shown: 0,
        menu_showing: 0,
        artists_found: Vec::new(),
        played: Vec::new(),
        lib_filter: 0,
        lib_place: None,
        lib_places: Vec::new(),
        bought: Vec::new(),
        lib_album_list: Vec::new(),
        lib_query: String::new(),
        lib: Vec::new(),
        downloads: Vec::new(),
        menu: None,
        adding: Vec::new(),
        repeat: 0,
        unshuffled: None,
        sleep: None,
        speed: 1.0,
        stretch: 0.0,
        stretch_times: 1.0,
        url_on: None,
        seek_after: None,
        hifi_said: (false, 1, 0, String::new()),
        now_sound: (String::new(), String::new()),
        scrobbling: Scrobbling::default(),
        palette_slot: 0,
        palette_hsv: (0.0, 0.0, 0.0),
        local_paths: Vec::new(),
        folders: Vec::new(),
        typed: 0,
        live: false,
        scrobbling_read: false,
        tags_of: None,
        tags_found: Vec::new(),
        tags_picked: None,
        tags_waiting: None,
        headphone_index: Arc::new(Vec::new()),
        headphone_shown: Vec::new(),
        preloaded: None,
        preload_asked: None,
        preload_gain_sent: false,
        wave_blocks: 0,
        fails: 0,
        sounding: 0,
        retry_at: None,
        eq_tapped: None,
        on_air: String::new(),
        my_stations: store::load(&my_stations_file()),
        liked_songs: {
            // (the first time: the liked ones among those played)
            let mut v: Vec<Track> = store::load(&liked_file());
            if !liked_file().exists() {
                let likes = Likes::load();
                for p in store::history() {
                    if likes.mark(&p.track.key()) == Mark::Like && !v.iter().any(|t| t.key() == p.track.key()) {
                        v.push(p.track);
                    }
                }
                store::save(&liked_file(), &v);
            }
            v
        },
        shown_stations: Vec::new(),
        radio_kind: 0,
        pods: Vec::new(),
        pods_query: String::new(),
        learner: learner.clone(),
        learner_tx: learn_worker(learner),
        learned: true,
        started_at: 0,
        gain_sent: false,
        milk_again: None,
        milk_failed: false,
        skins: Vec::new(),
        museum_asked: 0,
        museum_query: String::new(),
        stats_period: 0,
        lyric_later: 0.0,
        lyric_others: Vec::new(),
        hidden: store::hidden_artists(),
        unknown: Default::default(),
        signs: Default::default(),
        ai_songs: Default::default(),
        now_genres: (String::new(), String::new()),
        presets_all: Vec::new(),
        preset_query: String::new(),
        preset_tab: 0,
        presets_shown: Vec::new(),
        museum: Vec::new(),
        museum_given: 0,
        museum_more: false,
        eq: Default::default(),
    };
    // the song that was on, back (paused) where the app was closed
    s.at = store::load::<Option<usize>>(&store::state_dir().join("queue-at.json")).filter(|i| *i < s.queue.len());
    if let Some(t) = s.at.and_then(|i| s.queue.get(i)).cloned() {
        // and its cover and lyrics
        s.fetch_meta(t, s.play);
    }
    s.build_sources();
    if own_picture().exists() {
        s.spawn(|| Msg::OwnPicture(read_picture(&own_picture()), false));
    }
    {
        let mut w = crate::milk::WISH.lock().unwrap();
        w.favs = s.look.milk_favs.clone();
        w.only = s.look.milk_only;
    }
    if s.look.scene == 1 && !crate::milk::ready() {
        s.spawn(|| Msg::MilkReady(crate::milk::fetch()));
    }
    s.load_stations();
    s.load_home();
    s.load_found();
    s.show_tastes();
    if s.setup.on("account") && account().is_ok() {
        s.read_likes();
    }
    // the Bandcamp wishlist albums an earlier version put in the library, taken out again (read
    // in, they have no time saved; ones you saved yourself do)
    let before = s.saved.albums.len();
    s.saved.albums.retain(|a| !(a.at == 0 && a.url.contains("bandcamp.com")));
    if s.saved.albums.len() != before {
        s.saved.save();
        s.show_playlists();
    }
    s.read_saved();
    // (your downloads known from the start: what's downloaded plays from its file)
    s.load_downloads();
    if !s.first && s.setup.on("files") {
        s.scan();
    }
    let mut tick = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(m) => s.handle(m),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if tick.elapsed() >= Duration::from_millis(250) {
            tick = Instant::now();
            s.tick();
            if s.milk_again.is_some_and(|t| Instant::now() >= t) {
                s.milk_again = None;
                if s.look.scene == 1 && !crate::milk::ready() {
                    s.spawn(|| Msg::MilkReady(crate::milk::fetch()));
                }
            }
        }
    }
}

impl State {
    fn ui(&self, f: impl FnOnce(AppWindow) + Send + 'static) {
        if let Some(w) = &self.ui {
            let _ = w.upgrade_in_event_loop(f);
        }
    }

    /// MilkDrop's favourites as they are now: saved, told to MilkDrop (its list made again when
    /// only they are shown, or were), and on the screens
    fn milk_favs_changed(&mut self) {
        if self.look.milk_favs.is_empty() {
            self.look.milk_only = false;
        }
        store::save(&look_file(), &self.look);
        {
            let mut w = crate::milk::WISH.lock().unwrap();
            w.again = w.only || self.look.milk_only;
            w.favs = self.look.milk_favs.clone();
            w.only = self.look.milk_only;
        }
        self.show_milk_favs();
    }

    /// the skins kept, read again (their pictures drawn from each)
    fn list_skins(&self) {
        self.spawn(|| Msg::SkinsKept(skin::kept().into_iter().map(|n| {
            let p = skin::load(&skin::dir().join(&n)).ok().map(|s| skin::preview(&s));
            (n, p)
        }).collect()));
    }

    /// the player as the skin picked says (read from its file), or the app's own
    fn wear_skin(&self) {
        match self.look.skin.clone() {
            Some(name) => {
                // (in Settings' colours: inverted, for colour blindness, high contrast)
                let (inverted, colours) = (self.look.inverted, self.look.colours);
                self.spawn(move || {
                    let r = skin::load(&skin::dir().join(&name)).map(|mut s| {
                        s.recolour(inverted, colours);
                        Box::new(s)
                    });
                    Msg::SkinLoaded(name, r)
                })
            }
            None => {
                self.ui(|ui| skin::set(&ui, None));
                // (the skin off: a theme kept comes back on)
                self.show_palettes();
            }
        }
    }

    fn show_skins(&self) {
        let on = self.look.skin.clone();
        // (a picture is made the screen's on the window's own thread)
        let kept: Vec<(String, Option<Pixels>, bool)> = self.skins.iter().map(|(n, p)| (n.clone(), p.clone(), on.as_deref() == Some(n.as_str()))).collect();
        let museum: Vec<(String, Option<Pixels>, bool)> = self.museum.iter().map(|(s, p)| (s.name.clone(), p.clone(), false)).collect();
        let more = self.museum_more;
        let name = on.map(|n| n.trim_end_matches(".wsz").to_string()).unwrap_or_default();
        self.ui(move |ui| {
            let item = |(name, p, on): (String, Option<Pixels>, bool)| crate::SkinItem { name: name.trim_end_matches(".wsz").into(), has_image: p.is_some(), image: p.map(slint::Image::from_rgba8).unwrap_or_default(), on };
            let app = ui.global::<App>();
            app.set_skins(model(kept.into_iter().map(item).collect::<Vec<_>>()));
            app.set_museum(model(museum.into_iter().map(item).collect::<Vec<_>>()));
            app.set_museum_more_there(more);
            app.set_skin_name(name.into());
        });
    }

    /// the hidden artists as they are now: kept, shown in Settings, taken out of what's on
    /// the screens (the search's results, Home)
    fn hidden_changed(&mut self) {
        store::save_hidden_artists(&self.hidden);
        let names: Vec<SharedString> = self.hidden.iter().map(|h| h.as_str().into()).collect();
        self.ui(move |ui| ui.global::<App>().set_hidden_artists(model(names)));
        let hidden = self.hidden.clone();
        self.results.retain(|f| !matches!(f, Found::Song(t) if store::is_hidden(&hidden, &t.artist)));
        self.show_results();
        self.show_home();
    }

    /// the first name of a line of artists, in small letters (what's asked of MusicBrainz)
    fn first_artist(artist: &str) -> String {
        artist.split([',', '&']).next().unwrap_or(artist).split(" feat").next().unwrap_or("").trim().to_lowercase()
    }

    fn is_unknown(&self, f: &Found) -> bool {
        matches!(f, Found::Song(t) if t.yt.as_ref().is_some_and(|id| self.look.ai.by_youtube && self.ai_songs.contains(id)) || (t.yt.is_some() && self.unknown.contains(&Self::first_artist(&t.artist))))
    }

    /// the artists found out about, judged by the rules as they're set now: those put down.
    /// One you picked, follow or like a song of is never among them
    fn judge(&mut self) {
        let mine = |name: &str| {
            self.tastes.picked.iter().any(|t| t.kind == "artist" && t.name.eq_ignore_ascii_case(name)) || self.lib_artists.iter().any(|a| a.eq_ignore_ascii_case(name))
        };
        let put_down: std::collections::HashSet<String> = self.signs.iter().filter(|(name, s)| nekozame_tunes_core::human::against(s, &self.look.ai).is_some() && !mine(name)).map(|(name, _)| name.clone()).collect();
        self.unknown = put_down;
    }

    /// the search's results by artists MusicBrainz doesn't know: after the others (each part in
    /// the order it came), or taken out, as Settings says
    fn sort_unknown(&mut self) {
        let how = self.look.ai.action as i32;
        if how == 0 || (self.unknown.is_empty() && self.ai_songs.is_empty()) {
            return;
        }
        let all = std::mem::take(&mut self.results);
        let (unknown, known): (Vec<Found>, Vec<Found>) = all.into_iter().partition(|f| self.is_unknown(f));
        self.results = known;
        if how == 1 {
            self.results.extend(unknown);
        }
    }

    /// MusicBrainz asked (off this thread, one question a second, eight artists at most a
    /// search: the first ones) whether it knows the artists of YouTube Music's results
    fn ask_unknown(&self) {
        if self.look.ai.action == 0 {
            return;
        }
        let mut ids: Vec<String> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for f in self.results.iter().take(30) {
            if let Found::Song(t) = f
                && t.yt.is_some()
            {
                let a = Self::first_artist(&t.artist);
                if !a.is_empty() && !names.contains(&a) && !self.signs.contains_key(&a) {
                    names.push(a);
                }
                if let Some(id) = t.yt.clone().filter(|_| self.look.ai.by_youtube && ids.len() < 12) {
                    ids.push(id);
                }
            }
        }
        names.truncate(8);
        if names.is_empty() && ids.is_empty() {
            return;
        }
        let (tx, n) = (self.tx.clone(), self.searches as u64);
        // YouTube's own labels first (quick, and the surest thing there is)
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            let labelled: Vec<String> = ids.into_iter().filter(|id| nekozame_tunes_core::human::youtube_says_ai(id) == Some(true)).collect();
            if !labelled.is_empty() {
                let _ = tx2.send(Msg::AiSongs(n, labelled));
            }
        });
        std::thread::spawn(move || {
            let found: Vec<(String, nekozame_tunes_core::human::Signs)> = names.into_iter().filter_map(|a| nekozame_tunes_core::human::signs(&a).map(|s| (a, s))).collect();
            if !found.is_empty() {
                let _ = tx.send(Msg::Unknown(n, found));
            }
        });
    }

    /// how much later (or sooner) the lyrics are set, said in the lyrics' own line
    fn show_lyric_later(&self) {
        let v = self.lyric_later;
        let text = if v == 0.0 { String::new() } else { format!("{}{:.1} s", if v > 0.0 { "+" } else { "−" }, v.abs()) };
        self.ui(move |ui| ui.global::<App>().set_lyric_later(text.into()));
    }

    /// a search that looks around MusicBrainz: "genre:trip hop", "year:1998", or both. The
    /// genre and the year asked for, when it's one
    fn explore_of(query: &str) -> Option<(Option<String>, Option<String>)> {
        let q = query.trim();
        let lower = q.to_lowercase();
        if !lower.contains("genre:") && !lower.contains("year:") {
            return None;
        }
        let year = lower.find("year:").map(|i| q[i + 5..].trim().chars().take_while(|c| c.is_ascii_digit()).collect::<String>()).filter(|y| y.len() == 4);
        let genre = lower.find("genre:").map(|i| {
            let rest = &q[i + 6..];
            let end = rest.to_lowercase().find("year:").unwrap_or(rest.len());
            rest[..end].trim().to_string()
        });
        let genre = genre.filter(|g| !g.is_empty());
        (genre.is_some() || year.is_some()).then_some((genre, year))
    }

    /// the presets' page: those its tab and its search leave, 300 at most
    fn show_presets(&mut self) {
        let q = self.preset_query.to_lowercase();
        let from: &[String] = if self.preset_tab == 1 { &self.look.milk_favs } else { &self.presets_all };
        let found: Vec<&String> = from.iter().filter(|p| q.is_empty() || p.to_lowercase().contains(&q)).collect();
        let count = found.len() as i32;
        let shown: Vec<String> = found.into_iter().take(300).cloned().collect();
        let now = crate::milk::now();
        let rows: Vec<crate::PresetItem> = shown.iter().map(|p| crate::PresetItem { name: crate::milk::name(p).into(), fav: self.look.milk_favs.contains(p), now: *p == now }).collect();
        self.presets_shown = shown;
        let tab = self.preset_tab;
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_preset_rows(model(rows));
            app.set_preset_count(count);
            app.set_preset_tab(tab);
        });
    }

    fn show_milk_favs(&self) {
        let names: Vec<SharedString> = self.look.milk_favs.iter().map(|f| crate::milk::name(f).into()).collect();
        let only = self.look.milk_only;
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_milk_favs(model(names));
            app.set_milk_only(only);
            motion::show_preset(&ui, true);
        });
    }

    fn spawn(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }

    fn say(&mut self, what: impl Into<String>) {
        let what: SharedString = plain(&what.into()).into();
        log::info!("said: {what}");
        self.message_until = Some(Instant::now() + Duration::from_secs(3));
        self.ui(move |ui| ui.global::<App>().set_message(what));
    }

    /// everything on the screens, for a new window
    fn show_all(&mut self) {
        let choices: Vec<Choice> = SOURCES.iter().zip(&self.ticked).map(|((_, label, ready), t)| Choice { label: crate::i18n::shared(label).into(), ticked: *t, ready: *ready }).collect();
        let (first, kind, files, youtube) = (self.first, self.kind, self.setup.on("files"), self.setup.on("youtube"));
        let logged = self.setup.on("account") && account().is_ok();
        let yt_in = account().is_ok();
        let bc_in = java::cookies("https://bandcamp.com").contains("identity=");
        let podcasts = self.setup.on("podcast");
        let radio = self.setup.on("radio");
        self.ui(|ui| ui.global::<App>().set_languages(LANGUAGES));
        // (the Radio tab's page shows what's switched on of the two; neither: no tab, and
        // whoever was on it is back on Home)
        if radio != podcasts && self.radio_kind != if radio { 0 } else { 1 } {
            let _ = self.tx.send(Msg::SetRadioKind(if radio { 0 } else { 1 }));
        }
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_radio_on(radio);
            app.set_podcast_on(podcasts);
        });
        let chips = self.chips();
        let places = self.places();
        let (language, bg, still, theme) = (self.look.language, self.look.scene, self.look.still, self.look.theme);
        let calm = self.look.calm;
        let unknown_artists = self.look.unknown_artists;
        let hidden_names: Vec<SharedString> = self.hidden.iter().map(|h| h.as_str().into()).collect();
        let yt_history = self.look.yt_history;
        crate::water::CALMED.store(calm, std::sync::atomic::Ordering::Relaxed);
        let (levelling, crossfade, lib_sort, lib_filter) = (self.look.levelling, self.look.crossfade, self.look.lib_sort, self.lib_filter);
        let spine = self.look.spine;
        let lib_albums = self.look.lib_albums;
        let (hifi, mono) = (self.look.hifi, self.look.mono);
        let transparency = self.look.transparency;
        let colours = self.look.colours;
        let behind = self.look.behind;
        let milk_favs: Vec<SharedString> = self.look.milk_favs.iter().map(|f| crate::milk::name(f).into()).collect();
        let milk_only = self.look.milk_only;
        let skin_name = self.look.skin.as_deref().map(|n| n.trim_end_matches(".wsz").to_string()).unwrap_or_default();
        // (a new window has no skin yet)
        if self.look.skin.is_some() {
            self.wear_skin();
        }
        let inverted = self.look.inverted;
        let material = self.look.material;
        let material_colors = java::material_colors();
        let (repeat, shuffle, speed) = (self.repeat, self.unshuffled.is_some(), self.speed);
        let icon = java::icon();
        let _ = (files, youtube, podcasts);
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_setup(first);
            app.set_choices(model(choices));
            app.set_kind(if is_place(kind) { 0 } else { kind });
            app.set_place(if is_place(kind) { kind } else { -1 });
            app.set_chips(model(chips));
            app.set_places(model(places));
            app.set_language(language);
            motion::set_background(&ui, bg, still);
            app.set_milk_calm(calm);
            app.set_unknown_artists(unknown_artists);
            app.set_hidden_artists(model(hidden_names));
            app.set_yt_history(yt_history);
            app.set_theme_mode(theme);
            app.set_icon_pick(icon);
            app.set_logged_in(logged);
            app.set_yt_in(yt_in);
            app.set_bc_in(bc_in);
            app.set_levelling(levelling);
            app.set_hifi(hifi);
            app.set_mono(mono);
            app.set_transparency(transparency);
            app.set_colours(colours);
            app.set_behind(behind);
            app.set_milk_favs(model(milk_favs));
            app.set_milk_only(milk_only);
            motion::show_preset(&ui, true);
            app.set_skin_name(skin_name.into());
            app.set_inverted(inverted);
            ui.global::<crate::Theme>().set_inverted(inverted);
            let m: Vec<slint::Color> = material_colors.iter().map(|c| slint::Color::from_argb_encoded(*c)).collect();
            app.set_material_available(m.len() >= 13);
            app.set_material(material);
            ui.global::<crate::Theme>().set_m(model(m));
            ui.global::<crate::Theme>().set_material(material);
            ui.global::<crate::Theme>().set_colours(colours);
            ui.global::<crate::Theme>().set_glass_alpha(glass_alpha(transparency));
            app.set_crossfade(crossfade);
            app.set_lib_sort(lib_sort);
            app.set_lib_albums(lib_albums);
            app.set_lib_filter(lib_filter);
            app.set_spine_on(spine);
            app.set_repeat_mode(repeat);
            app.set_shuffle(shuffle);
            app.set_speed(speed);
            app.set_version(env!("NZT_VERSION").into());
        });
        if yt_in || bc_in {
            self.spawn(move || {
                let yt = if yt_in { account().and_then(|a| a.name()).unwrap_or_default() } else { String::new() };
                let bc = if bc_in { sources::fan().map(|f| f.name.clone()).unwrap_or_default() } else { String::new() };
                Msg::Names(yt, bc)
            });
        }
        self.show_results();
        self.show_queue();
        self.show_now();
        self.show_playlists();
        self.show_stations();
        self.show_lyrics();
        self.show_library();
        self.show_played();
        self.show_eq();
        self.show_tastes();
    }

    /// Search's two rows as they are: the kind picked, and the place picked (or none)
    fn kind_ui(&self) {
        let (kind, place) = if is_place(self.kind) { (self.want, self.kind) } else { (self.kind, -1) };
        self.ui(move |ui| {
            ui.global::<App>().set_kind(kind);
            ui.global::<App>().set_place(place);
        });
    }

    /// the rows on show, their downloaded tick brought up to date
    fn retick(&self) {
        let got_found = |v: &[Found]| -> Vec<bool> { v.iter().map(|f| matches!(f, Found::Song(t) if downloaded(t).is_some())).collect() };
        let got_songs = |v: &[Track]| -> Vec<bool> { v.iter().map(|t| downloaded(t).is_some()).collect() };
        let list = match self.details.last().map(|d| &d.1) {
            Some(Detail::List { items, .. }) => got_found(items),
            _ => Vec::new(),
        };
        let results = if self.kind == 5 { Vec::new() } else { got_found(&self.results) };
        let queue = got_songs(&self.queue);
        let lib = if self.look.lib_albums && self.lib_filter != 4 && self.lib_filter != 5 { Vec::new() } else { got_songs(&self.lib) };
        self.ui(move |ui| {
            use slint::Model;
            let app = ui.global::<App>();
            let tick = |m: ModelRc<Row>, got: &[bool]| {
                if m.row_count() != got.len() {
                    return;
                }
                for (i, g) in got.iter().enumerate() {
                    if let Some(mut r) = m.row_data(i).filter(|r| r.got != *g) {
                        r.got = *g;
                        m.set_row_data(i, r);
                    }
                }
            };
            tick(app.get_list_rows(), &list);
            tick(app.get_results(), &results);
            tick(app.get_queue(), &queue);
            tick(app.get_lib_rows(), &lib);
        });
    }

    fn show_results(&self) {
        if self.kind == 5 {
            let lines: Vec<RowData> = self.artists_found.iter().map(|f| RowData { title: f.name.clone().into(), sub: crate::i18n::t("Artist").into(), right: "".into(), tag: "".into(), kind: 3, current: false, liked: false, src: "", ai: false, q: "".into(), got: false }).collect();
            self.set_arts(0, self.artists_found.iter().map(|f| f.picture.clone().into_iter().collect()).collect());
            self.ui(move |ui| ui.global::<App>().set_results(rows(lines)));
            return;
        }
        let mut found = if self.kind == 3 { self.local_found() } else { self.results.clone() };
        // a place's results kept to the kind picked: its songs, or its albums and playlists
        // (your files' albums: their songs gathered by album)
        // (not podcasts: they're shows, whatever kind is picked)
        if is_place(self.kind) && self.kind != 4 {
            match self.want {
                0 => found.retain(|f| matches!(f, Found::Song(_))),
                1 | 2 if self.kind == 3 => {
                    let mut albums: Vec<(String, String)> = Vec::new();
                    for f in &found {
                        if let Found::Song(t) = f
                            && !t.album.is_empty()
                            && !albums.iter().any(|a| a.0 == t.album)
                        {
                            albums.push((t.album.clone(), t.artist.clone()));
                        }
                    }
                    found = albums.into_iter().map(|(a, by)| Found::List { url: format!("local:album:{a}"), title: a, by }).collect();
                }
                1 | 2 => found.retain(|f| matches!(f, Found::List { .. })),
                _ => {}
            }
        }
        let current = self.current().map(|t| t.key());
        let lines: Vec<RowData> = found
            .iter()
            .map(|f| {
                let mut r = found_row(f, &self.likes);
                r.ai = matches!(f, Found::Song(t) if t.yt.as_ref().is_some_and(|id| self.ai_songs.contains(id)));
                r.current = matches!(f, Found::Song(t) if Some(t.key()) == current);
                // (pushed down for it: said, so nothing moves without a word)
                if self.kind != 3 && self.look.ai.action == 1 && self.is_unknown(f) {
                    // (YouTube's label has its icon; an artist's reason is said)
                    let why = match f {
                        Found::Song(t) => self.signs.get(&Self::first_artist(&t.artist)).and_then(|sg| nekozame_tunes_core::human::against(sg, &self.look.ai)),
                        _ => None,
                    };
                    if let Some(why) = why.filter(|_| !r.ai) {
                        r.sub = format!("{} · {}", r.sub, crate::i18n::t(why)).into();
                    }
                }
                r
            })
            .collect();
        self.set_arts(0, found.iter().map(|f| arts_of_found(f, &self.mb, &self.local)).collect());
        self.ui(move |ui| ui.global::<App>().set_results(rows(lines)));
    }

    /// a list's lines' pictures, for when each comes into view
    fn set_arts(&self, list: usize, urls: Vec<Vec<String>>) {
        let mut a = self.arts.lock().unwrap();
        let l = &mut a.lists[list];
        l.0 += 1;
        l.1 = urls;
        l.2.clear();
    }

    /// a line's picture, from memory, the disk or its address (off this thread)
    fn need_art(&self, list: usize, i: usize) {
        let (showing, urls) = {
            let mut a = self.arts.lock().unwrap();
            if !a.lists[list].2.insert(i) {
                return;
            }
            let showing = a.lists[list].0;
            let Some(urls) = a.lists[list].1.get(i).cloned() else { return };
            if let Some(p) = urls.iter().find_map(|u| a.memory.get(u).cloned()) {
                let _ = self.tx.send(Msg::Picture(Pic::Row(list, showing, i), p));
                return;
            }
            (showing, urls)
        };
        let (tx, arts) = (self.tx.clone(), self.arts.clone());
        std::thread::spawn(move || {
            for u in &urls {
                if let Some(p) = crate::home::picture(u) {
                    let mut a = arts.lock().unwrap();
                    if a.memory.len() > 400 {
                        a.memory.clear();
                    }
                    a.memory.insert(u.clone(), p.clone());
                    drop(a);
                    let _ = tx.send(Msg::Picture(Pic::Row(list, showing, i), p));
                    return;
                }
            }
        });
    }

    fn local_found(&self) -> Vec<Found> {
        let q = self.query.to_lowercase();
        self.local
            .iter()
            .filter(|t| q.is_empty() || [&t.title, &t.artist, &t.album].iter().any(|x| x.to_lowercase().contains(&q)))
            .cloned()
            .map(Found::Song)
            .collect()
    }

    fn show_queue(&self) {
        // (the artist alone in `tag`, for a Winamp skin's list)
        let lines: Vec<RowData> = self.queue.iter().enumerate().map(|(i, t)| RowData { tag: t.artist.clone().into(), ..song_row(t, Some(i) == self.at, &self.likes) }).collect();
        self.set_arts(2, self.queue.iter().map(|t| arts_of(t, &self.mb)).collect());
        store::save(&store::state_dir().join("queue.json"), &self.queue);
        // and which of it was on, for after the app's been closed
        store::save(&store::state_dir().join("queue-at.json"), &self.at);
        let at = self.at.map(|a| a as i32).unwrap_or(-1);
        let written: Vec<(String, String, bool)> = lines.iter().map(|r| (if r.tag.is_empty() { r.title.to_string() } else { format!("{} - {}", r.tag, r.title) }, r.right.to_string(), r.current)).collect();
        self.ui(move |ui| {
            crate::skin::list(&ui, written);
            ui.global::<App>().set_queue(rows(lines));
            ui.global::<App>().set_queue_at(at);
        });
    }

    fn current(&self) -> Option<&Track> {
        self.at.and_then(|i| self.queue.get(i))
    }

    fn show_now(&self) {
        let t = self.current().cloned();
        let mark = match t.as_ref().map(|t| self.likes.mark(&t.key())) {
            Some(Mark::Like) => 1,
            Some(Mark::Dislike) => 2,
            _ => 0,
        };
        // its sound: the source's own words, else what the engine read of this same song
        let q = match &t {
            // (playing from its download: the file's sound, not the stream's)
            Some(t) if downloaded_sound(t).is_some() => downloaded_sound(t).unwrap_or_default(),
            Some(t) if !t.sound.is_empty() => t.sound.clone(),
            Some(t) if self.now_sound.0 == t.key() => self.now_sound.1.clone(),
            _ => String::new(),
        };
        self.ui(move |ui| match t {
            Some(t) => {
                ui.global::<App>().set_active(true);
                ui.global::<App>().set_now_title(t.title.clone().into());
                ui.global::<App>().set_now_artist(t.artist.clone().into());
                let each = crate::artist::each_artist(&t.artist);
                ui.global::<App>().set_now_artists(model(each.iter().map(|p| SharedString::from(p.0.as_str())).collect::<Vec<_>>()));
                ui.global::<App>().set_now_artist_seps(model(each.iter().map(|p| SharedString::from(p.1.as_str())).collect::<Vec<_>>()));
                ui.global::<App>().set_now_src(src_icon(t.origin()).into());
                ui.global::<App>().set_now_origin(t.origin().into());
                ui.global::<App>().set_now_q(q.as_str().into());
                ui.global::<App>().set_now_album(t.album.clone().into());
                ui.global::<App>().set_now_year(t.year.clone().unwrap_or_default().into());
                ui.global::<App>().set_live(t.kind.as_deref() == Some("radio"));
                ui.global::<App>().set_mark(mark);
            }
            None => ui.global::<App>().set_active(false),
        });
        self.show_genres();
    }

    /// the genres of the song on, in the player's top line: its artist's on MusicBrainz, the
    /// two most given (asked once a song; MusicBrainz may only know the artist a little
    /// after the song starts, so it's asked again a few times)
    fn show_genres(&self) {
        let Some(t) = self.current().cloned().filter(|t| t.kind.is_none()) else {
            self.ui(|ui| ui.global::<App>().set_now_genres("".into()));
            return;
        };
        let key = t.key();
        if self.now_genres.0 == key {
            let g = self.now_genres.1.clone();
            self.ui(move |ui| {
                let list: Vec<SharedString> = g.split(", ").filter(|x| !x.is_empty()).map(|x| x.into()).collect();
                ui.global::<App>().set_now_genre_list(model(list));
                ui.global::<App>().set_now_genres(g.into());
            });
            return;
        }
        self.ui(|ui| {
            ui.global::<App>().set_now_genre_list(model(Vec::<SharedString>::new()));
            ui.global::<App>().set_now_genres("".into());
        });
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let top = |id: &str| -> Option<String> {
                let mut g = nekozame_tunes_core::tastes::artist_genres(id);
                g.sort_by(|a, b| b.1.cmp(&a.1));
                (!g.is_empty()).then(|| g.into_iter().take(2).map(|(n, _)| crate::i18n::genre(&n)).collect::<Vec<_>>().join(", "))
            };
            let by_name = t.artist.split([',', '&']).next().unwrap_or(&t.artist).split(" feat").next().unwrap_or("").trim().to_string();
            // the song's own artist on MusicBrainz when it's known (now or in a moment), else
            // the artist by name; asked before the questions in the background, and again a
            // little later when MusicBrainz didn't answer
            for wait in [0, 3, 10, 30, 90] {
                std::thread::sleep(Duration::from_secs(wait));
                let id = t.mb_artist.clone().or_else(|| mb::Cache::load().get(&t).and_then(|f| f.as_ref()).map(|f| f.artist_id.clone()).filter(|i| !i.is_empty()));
                let found = nekozame_tunes_core::mb::first(|| match id {
                    Some(id) => top(&id),
                    None if wait > 0 => nekozame_tunes_core::tastes::resolve(&by_name).and_then(|id| top(&id)),
                    None => None,
                });
                if let Some(g) = found {
                    let _ = tx.send(Msg::NowGenres(key, g));
                    return;
                }
            }
        });
    }

    /// the library's shelf: your playlists, then your files' albums
    fn shelf_lists(&self) -> Vec<(Found, Option<String>)> {
        let mut out: Vec<(Found, Option<String>)> = self
            .playlists
            .iter()
            .map(|p| {
                let n = p.tracks.len().to_string();
                (Found::List { url: format!("local:playlist:{}", p.name), title: p.name.clone(), by: crate::i18n::tf("{} songs", &[&n]) }, p.tracks.iter().find_map(|t| arts_of(t, &self.mb).into_iter().next()))
            })
            .collect();
        // the albums you saved
        for a in &self.saved.albums {
            out.push((Found::List { url: a.url.clone(), title: a.title.clone(), by: a.by.clone() }, a.art.clone().or_else(|| nekozame_tunes_core::search::list_art(&a.url))));
        }
        if self.setup.on("files") {
            let mut albums: Vec<(String, String)> = Vec::new();
            for t in &self.local {
                if !t.album.is_empty() && !albums.iter().any(|a| a.0 == t.album) {
                    albums.push((t.album.clone(), t.artist.clone()));
                }
            }
            albums.truncate(40);
            for (a, by) in albums {
                out.push((Found::List { url: format!("local:album:{a}"), title: a, by }, None));
            }
        }
        out
    }

    fn show_playlists(&self) {
        let lists = self.shelf_lists();
        let lines: Vec<RowData> = lists
            .iter()
            .map(|(f, _)| match f {
                Found::List { title, by, .. } => RowData { title: title.into(), sub: "".into(), right: by.into(), tag: "".into(), kind: 1, current: false, liked: false, src: "", ai: false, q: "".into(), got: false },
                Found::Song(t) => song_row(t, false, &self.likes),
            })
            .collect();
        self.set_arts(3, lists.iter().map(|(_, a)| a.clone().into_iter().collect()).collect());
        let names: Vec<SharedString> = self.playlists.iter().map(|p| p.name.clone().into()).collect();
        self.ui(move |ui| {
            ui.global::<App>().set_playlists(rows(lines));
            ui.global::<App>().set_pick_playlists(model(names));
        });
    }

    /// the stations: yours first, then the guide's (or what was searched)
    fn show_stations(&mut self) {
        let current = self.current().map(|t| t.key());
        let mut shown = self.my_stations.clone();
        for t in &self.stations {
            if !shown.iter().any(|m| m.url == t.url) {
                shown.push(t.clone());
            }
        }
        let mine = self.my_stations.len();
        let lines: Vec<RowData> = shown
            .iter()
            .enumerate()
            .map(|(i, t)| {
                // a guide's way: who broadcasts it in the box, what it plays beside
                let (tag, sub) = t.artist.split_once(" · ").unwrap_or((t.artist.as_str(), ""));
                RowData { title: t.title.clone().into(), sub: sub.into(), right: "".into(), tag: tag.into(), kind: 2, current: Some(t.key()) == current, liked: i < mine, src: "", ai: false, q: t.sound.as_str().into(), got: false }
            })
            .collect();
        let arts: Vec<Option<String>> = shown.iter().map(|t| t.art.clone()).collect();
        self.shown_stations = shown;
        let tx = self.tx.clone();
        let jobs: Vec<(usize, String)> = arts.into_iter().enumerate().filter_map(|(i, u)| Some((i, u?))).collect();
        crate::home::many(jobs, 4, move |i, _, p| {
            let _ = tx.send(Msg::Picture(Pic::Station(i), p));
        });
        self.ui(move |ui| ui.global::<App>().set_stations(rows(lines)));
    }

    /// podcasts: your subscriptions (nothing asked), else found by name or a feed's address
    fn find_pods(&mut self, q: String) {
        self.pods_query = q.clone();
        self.ui(|ui| ui.global::<App>().set_radio_busy(true));
        self.spawn(move || {
            use nekozame_tunes_core::source::Source;
            let r = nekozame_tunes_core::podcast::Podcasts.search(&q);
            Msg::PodsFound(q, r)
        });
    }

    fn show_lyrics(&self) {
        let (lines, status): (Vec<SharedString>, &str) = match &self.lyrics {
            Some(l) if !l.synced.is_empty() => (l.synced.iter().map(|(_, x)| x.into()).collect(), ""),
            Some(l) => (l.plain.iter().map(|x| x.into()).collect(), ""),
            None if self.current().is_some_and(|t| t.kind.is_none()) => (Vec::new(), if self.lyrics_done { "No lyrics" } else { "Loading…" }),
            None if self.current().is_some() => (Vec::new(), "No lyrics"),
            None => (Vec::new(), "Nothing playing"),
        };
        let status: SharedString = crate::i18n::t(status).into();
        self.ui(move |ui| {
            ui.global::<App>().set_lyrics(model(lines));
            ui.global::<App>().set_lyric_at(-1);
            ui.global::<App>().set_lyric_now("".into());
            ui.global::<App>().set_lyrics_status(status);
        });
    }

    fn load_stations(&self) {
        self.spawn(|| {
            let mut all = vec![radio::kexp()];
            all.extend(radio::somafm());
            Msg::Stations(all.into_iter().map(playable).collect())
        });
    }

    fn scan(&mut self) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        java::ask_audio();
        self.spawn(|| {
            // Android may still be asking: give it a moment
            let root = Path::new("/storage/emulated/0");
            for _ in 0..20 {
                if std::fs::read_dir(root.join("Music")).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            // every music file the phone's own list knows; that list not to be had (an old
            // Android, a phone that keeps none): the Music and Download folders, read through
            let paths = java::audio_files();
            if paths.is_empty() {
                return Msg::Local(media::scan(&[&root.join("Music"), &root.join("Download")]));
            }
            Msg::LocalPaths(paths)
        });
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Attach(w) => {
                self.ui = Some(w);
                self.show_all();
                self.show_home();
                self.show_detail();
                self.sound_at_start();
            }
            Msg::Choose(i) => {
                if let Some((id, label, _)) = SOURCES.get(i).filter(|s| (s.0 == "subsonic" || s.0 == "jellyfin") && !self.ticked[i]) {
                    self.form = Some(id);
                    let (label, jelly) = (label.to_string(), *id == "jellyfin");
                    self.ui(move |ui| {
                        ui.global::<App>().set_form_title(label.into());
                        ui.global::<App>().set_form_jellyfin(jelly);
                        ui.global::<App>().set_form_error("".into());
                        ui.global::<App>().set_form_open(true);
                    });
                    return;
                }
                if SOURCES.get(i).is_some_and(|s| s.2) {
                    self.ticked[i] = !self.ticked[i];
                    self.show_all();
                }
            }
            Msg::Like | Msg::Dislike => {
                let Some(t) = self.current().cloned() else { return };
                let want = if matches!(m, Msg::Like) { Mark::Like } else { Mark::Dislike };
                let mark = if self.likes.mark(&t.key()) == want { Mark::None } else { want };
                self.mark(&t, mark);
            }
            Msg::ReadYouTube => {
                self.say("Reading YouTube Music…");
                self.spawn(|| {
                    let r = (|| {
                        let a = account()?;
                        let mut lists = vec![nekozame_tunes_core::account::List { title: "Liked songs".into(), id: "LM".into() }];
                        lists.extend(a.playlists()?);
                        let mut out = Vec::new();
                        for l in lists {
                            let tracks = a.songs(&l.id)?.into_iter().map(|e| e.track).collect();
                            out.push(Playlist { name: l.title, tracks, source: Some(format!("ytm:{}", l.id)), ..Default::default() });
                        }
                        Ok::<_, String>(out)
                    })();
                    Msg::YouTubeLists(r)
                });
            }
            Msg::YouTubeLists(r) => match r {
                Ok(lists) => {
                    let n = lists.len();
                    for mut l in lists {
                        // a playlist of yours with that name, from elsewhere, is never replaced
                        if self.playlists.iter().any(|p| p.name == l.name && p.source != l.source) {
                            l.name += " (YouTube Music)";
                        }
                        store::save_playlist(&l);
                    }
                    self.playlists = store::playlists();
                    self.show_playlists();
                    self.say(crate::i18n::tf("Read {} playlists", &[&n.to_string()]));
                }
                Err(e) => self.say(e),
            },
            Msg::Liked(songs) => {
                // what's still to send from here wins; the rest is as YouTube Music says
                let ids: std::collections::HashSet<String> = songs.iter().filter_map(|t| t.yt.clone()).collect();
                self.likes.merge_remote(&ids);
                self.likes.save();
                // the songs themselves too, for the library's Liked list (it had only the ones
                // liked in the app, so an account's likes showed as hearts and nowhere else):
                // YouTube Music's order, then the ones liked here that it doesn't have
                let mut all: Vec<Track> = songs.into_iter().filter(|t| self.likes.mark(&t.key()) == Mark::Like).collect();
                for t in &self.liked_songs {
                    if !all.iter().any(|a| a.key() == t.key()) && self.likes.mark(&t.key()) == Mark::Like {
                        all.push(t.clone());
                    }
                }
                self.liked_songs = all;
                store::save(&liked_file(), &self.liked_songs);
                self.show_library();
                self.show_queue();
                self.show_now();
                self.send_likes();
            }
            Msg::LikeSent(key, mark) => {
                self.likes.sent(&key, mark);
                self.likes.save();
            }
            Msg::LikesDone(n) => {
                self.sending = false;
                if n > 1 {
                    self.say(crate::i18n::tf("Sent {} likes to YouTube Music", &[&n.to_string()]));
                }
            }
            Msg::Synced(name, r) => match r {
                Ok(id) => {
                    if let Some(p) = self.playlists.iter_mut().find(|p| p.name == name) {
                        p.source = Some(format!("ytm:{id}"));
                        p.dirty = false;
                        store::save_playlist(p);
                    }
                }
                Err(e) => self.say(crate::i18n::tf("{} not saved on YouTube Music: {}", &[&name, &e])),
            },
            Msg::Export => {
                let b = backup::export(now());
                match serde_json::to_string_pretty(&b) {
                    Ok(json) => java::export_to("nekozame-tunes.json", &json),
                    Err(e) => self.say(e.to_string()),
                }
            }
            Msg::Import => java::import_from(),
            Msg::AddServer(url, user, pass) => {
                let Some(id) = self.form else { return };
                self.ui(|ui| ui.global::<App>().set_form_error(crate::i18n::t("Checking…").into()));
                self.spawn(move || {
                    let r = if id == "subsonic" { sources::add_subsonic(&url, user.trim(), &pass) } else { sources::add_jellyfin(&url, user.trim(), &pass) };
                    Msg::ServerAdded(id, r)
                });
            }
            Msg::CancelServer => {
                self.form = None;
                self.ui(|ui| ui.global::<App>().set_form_open(false));
            }
            Msg::ServerAdded(id, r) => match r {
                Ok(server) => {
                    self.form = None;
                    self.setup.rest.insert(id.to_string(), serde_json::to_value(&server).unwrap_or_default());
                    if let Some(i) = SOURCES.iter().position(|s| s.0 == id) {
                        self.ticked[i] = true;
                    }
                    self.ui(|ui| ui.global::<App>().set_form_open(false));
                    self.show_all();
                }
                Err(e) => {
                    let l = e.to_lowercase();
                    let e = if ["refused", "lookup", "unreachable", "timed out", "timeout", "no route", "reset"].iter().any(|w| l.contains(w)) { crate::i18n::t("The server doesn't answer") } else { plain(&e) };
                    self.ui(move |ui| ui.global::<App>().set_form_error(e.into()))
                }
            },
            Msg::NeedArt(list, i) => {
                if list < 8 {
                    self.need_art(list, i);
                }
            }
            Msg::TasteSearch(q) => {
                *self.taste_query.lock().unwrap() = q.clone();
                if self.genres.is_empty() {
                    self.spawn(|| Msg::Genres(nekozame_tunes_core::tastes::genres()));
                }
                self.show_matches();
                if q.trim().is_empty() {
                    self.faces_found.clear();
                    self.show_faces();
                    return;
                }
                // a genre typed whole: the artists MusicBrainz has under it (not whoever on
                // YouTube Music has the word in their name). Anything else: YouTube Music's
                // artists by that name. Once the typing has paused a moment
                let genre = self.genres.iter().find(|g| g.eq_ignore_ascii_case(q.trim())).cloned();
                let current = self.taste_query.clone();
                self.ui(|ui| ui.global::<App>().set_faces_busy(true));
                self.spawn(move || {
                    std::thread::sleep(Duration::from_millis(250));
                    if *current.lock().unwrap() != q {
                        return Msg::FaceResults(String::new(), Vec::new());
                    }
                    let of_genre = genre.map(|g| nekozame_tunes_core::tastes::genre_artists(&g, 15)).unwrap_or_default();
                    let found = if of_genre.is_empty() { crate::faces::search(&q, 12) } else { crate::faces::many(&of_genre) };
                    Msg::FaceResults(q, found)
                });
            }
            Msg::Genres(g) => {
                self.genres = g;
                self.show_matches();
            }
            Msg::Faces(list) => {
                for f in list {
                    if !self.faces_main.iter().any(|m| m.id == f.id) {
                        self.faces_main.push(f);
                    }
                }
                self.ui(|ui| ui.global::<App>().set_faces_busy(false));
                self.show_faces();
            }
            Msg::FaceResults(q, list) => {
                if !q.is_empty() && *self.taste_query.lock().unwrap() == q {
                    self.faces_found = list;
                    self.ui(|ui| ui.global::<App>().set_faces_busy(false));
                    self.show_faces();
                }
            }
            Msg::FaceTap(i) => {
                let Some(f) = self.faces_shown.get(i).cloned() else { return };
                if self.tastes.picked.iter().any(|t| t.kind == "artist" && t.name.eq_ignore_ascii_case(&f.name)) {
                    self.tastes.drop_artist(&f.name);
                    self.tastes.save();
                    self.show_tastes();
                    self.show_faces();
                    return;
                }
                self.tastes.add(nekozame_tunes_core::tastes::Taste { kind: "artist".into(), name: f.name.clone(), mbid: None });
                self.tastes.save();
                if !self.faces_main.iter().any(|m| m.id == f.id) {
                    self.faces_main.insert(0, f.clone());
                }
                self.show_tastes();
                self.show_faces();
                // more like it: ListenBrainz's similar artists (by its MusicBrainz id, found
                // now), or YouTube Music's related ones when ListenBrainz has none
                let have: Vec<String> = self.faces_main.iter().map(|m| m.name.to_lowercase()).collect();
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let mbid = nekozame_tunes_core::tastes::artists_matching(&f.name, 3).ok().and_then(|found| {
                        let pick = found.iter().find(|(t, _)| t.name.eq_ignore_ascii_case(&f.name)).or(found.first())?;
                        pick.0.mbid.clone()
                    });
                    let mut names: Vec<String> = Vec::new();
                    if let Some(id) = &mbid {
                        let _ = tx.send(Msg::TasteMbid(f.name.clone(), id.clone()));
                        names = nekozame_tunes_core::similar::artists(id).unwrap_or_default().into_iter().map(|a| a.name).filter(|n| !have.contains(&n.to_lowercase())).take(6).collect();
                    }
                    let faces = if names.is_empty() { crate::faces::related(&f.id, 6).into_iter().filter(|r| !have.contains(&r.name.to_lowercase())).collect() } else { crate::faces::many(&names) };
                    let _ = tx.send(Msg::Suggest(f.name, faces));
                });
            }
            Msg::Suggest(after, list) => {
                let at = self.faces_main.iter().position(|m| m.name.eq_ignore_ascii_case(&after)).map(|p| p + 1).unwrap_or(self.faces_main.len());
                let new: Vec<crate::faces::Face> = list.into_iter().filter(|f| !self.faces_main.iter().any(|m| m.id == f.id)).collect();
                for (k, f) in new.into_iter().enumerate() {
                    self.faces_main.insert(at + k, f);
                }
                self.show_faces();
            }
            Msg::AccountArtists(list) => {
                if self.tastes.take_in(&list) {
                    self.tastes.save();
                    self.show_tastes();
                    self.load_for_you();
                }
                // their faces in the picker, when it has been opened (it starts with them otherwise)
                if self.faces_main.is_empty() {
                    return;
                }
                let have: Vec<String> = self.faces_main.iter().map(|m| m.name.to_lowercase()).collect();
                let names: Vec<String> = list.into_iter().map(|a| a.0).filter(|n| !have.contains(&n.to_lowercase())).take(12).collect();
                if !names.is_empty() {
                    self.spawn(move || Msg::Faces(crate::faces::many(&names)));
                }
            }
            Msg::TasteMbid(name, mbid) => {
                for t in self.tastes.picked.iter_mut().filter(|t| t.kind == "artist" && t.name.eq_ignore_ascii_case(&name)) {
                    t.mbid = Some(mbid.clone());
                }
                self.tastes.save();
            }
            Msg::TasteAdd(i) => {
                if let Some((t, _)) = self.taste_matches.get(i).cloned() {
                    let name = t.name.clone();
                    self.tastes.add(t);
                    self.tastes.save();
                    self.show_tastes();
                    // and that genre's artists under it, to pick from
                    *self.taste_query.lock().unwrap() = name.clone();
                    self.show_matches();
                    self.ui(|ui| ui.global::<App>().set_faces_busy(true));
                    self.spawn(move || {
                        let found = crate::faces::many(&nekozame_tunes_core::tastes::genre_artists(&name, 15));
                        Msg::FaceResults(name, found)
                    });
                }
            }
            Msg::TasteRemove(i) => {
                let (picked, found) = self.taste_list();
                if i < picked.len() {
                    let t = picked[i].clone();
                    if t.kind == "artist" {
                        self.tastes.drop_artist(&t.name);
                    } else {
                        self.tastes.picked.retain(|p| *p != t);
                    }
                } else if let Some(g) = found.get(i - picked.len()) {
                    self.tastes.hidden.push(g.clone());
                    self.found_genres.retain(|f| f != g);
                }
                self.tastes.save();
                self.show_tastes();
                self.show_faces();
            }
            Msg::TastesClose => {
                self.tastes.asked = true;
                self.tastes.save();
                *self.taste_query.lock().unwrap() = String::new();
                self.taste_matches.clear();
                self.ui(|ui| {
                    ui.global::<App>().set_tastes_open(false);
                    ui.global::<App>().set_taste_matches(model_of(Vec::new()));
                });
                self.load_for_you();
            }
            Msg::OpenTastes => {
                self.ui(|ui| ui.global::<App>().set_tastes_open(true));
                self.start_faces();
                if self.genres.is_empty() {
                    self.spawn(|| Msg::Genres(nekozame_tunes_core::tastes::genres()));
                }
            }
            Msg::FoundGenres(g) => {
                self.found_genres = g;
                self.show_tastes();
                self.load_for_you();
            }
            Msg::ForYouClear => {
                self.for_you.clear();
                self.show_home();
            }
            Msg::ForYouBusy(b) => {
                self.for_you_busy = b;
                self.ui(move |ui| ui.global::<App>().set_for_you_busy(b));
            }
            Msg::ForYouShelf(order, title, items, arts) => {
                self.for_you.retain(|s| s.1 != title);
                self.for_you.push((order, title, items, arts));
                self.for_you.sort_by_key(|s| s.0);
                self.show_home();
            }
            Msg::TasteIds(picked) => {
                for p in picked {
                    if let Some(t) = self.tastes.picked.iter_mut().find(|t| t.kind == p.kind && t.name == p.name) {
                        t.mbid = p.mbid;
                    }
                }
                self.tastes.save();
            }
            Msg::SetIcon(i) => {
                java::set_icon(i);
                self.ui(move |ui| ui.global::<App>().set_icon_pick(i));
            }
            Msg::LoginYes => {
                if let Some(site) = self.login_queue.first().cloned() {
                    java::login(&site);
                }
            }
            Msg::LoginNo => {
                if !self.login_queue.is_empty() {
                    self.login_queue.remove(0);
                }
                self.next_login();
            }
            Msg::SetTheme(i) => {
                self.look.theme = i;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| ui.global::<App>().set_theme_mode(i));
            }
            Msg::MilkReady(r) => {
                // not there (no network yet, say, on a first start): again in two minutes, and
                // every two after, while MilkDrop is the background
                if let Err(e) = r {
                    if !self.milk_failed {
                        self.say(e);
                    } else {
                        log::info!("MilkDrop: {e}");
                    }
                    self.milk_failed = true;
                    self.milk_again = Some(Instant::now() + Duration::from_secs(120));
                } else {
                    self.milk_failed = false;
                    self.milk_again = None;
                }
            }
            Msg::DownloadList => {
                // a Bandcamp purchase: its own files, as bought
                let url = match self.details.last().map(|d| &d.1) {
                    Some(Detail::List { url, .. }) => url.clone(),
                    _ => String::new(),
                };
                if let Some(key) = url.strip_prefix("bcfan:").map(str::to_string) {
                    // (Bandcamp has every purchase in these: asked which, each time)
                    let (title, by, cover) = match self.details.last().map(|d| &d.1) {
                        Some(Detail::List { title, by, cover, .. }) => (title.clone(), by.clone(), cover.clone()),
                        _ => Default::default(),
                    };
                    self.open_menu(Target::Formats(key, title, by, cover, Vec::new()));
                    return;
                }
                let tracks = self.detail_songs();
                // (an album bought on Bandcamp: its own files offered first)
                if let Some((key, title, by, cover)) = tracks.iter().find_map(|t| self.bought_copy(t)) {
                    self.open_menu(Target::Formats(key, title, by, cover, tracks));
                    return;
                }
                self.download_or_ask(tracks);
            }
            Msg::Downloaded(r) => match r {
                Ok(what) => {
                    self.load_downloads();
                    let short = what.strip_prefix("/storage/emulated/0/").unwrap_or(&what).to_string();
                    self.say(crate::i18n::tf("Saved: {}", &[&short]));
                }
                Err(e) => self.say(crate::i18n::tf("Not downloaded: {}", &[&crate::i18n::t(&e)])),
            },
            Msg::SetLanguage(i) => {
                self.look.language = i;
                store::save(&look_file(), &self.look);
                // the words changed at once: the pages' own, then all that was written from here
                crate::i18n::set(&language(i));
                self.ui(|_| crate::i18n::pages());
                self.show_all();
            }
            Msg::SetBg(i) => {
                self.look.scene = i;
                store::save(&look_file(), &self.look);
                let still = self.look.still;
                self.ui(move |ui| motion::set_background(&ui, i, still));
                // MilkDrop's presets, the first time
                if i == 1 && !crate::milk::ready() {
                    self.say("Getting MilkDrop's presets…");
                    self.spawn(|| Msg::MilkReady(crate::milk::fetch()));
                }
            }
            Msg::SetCalm(b) => {
                self.look.calm = b;
                store::save(&look_file(), &self.look);
                crate::water::CALMED.store(b, std::sync::atomic::Ordering::Relaxed);
                self.ui(move |ui| ui.global::<App>().set_milk_calm(b));
            }
            Msg::SetMotion(i) => {
                self.look.motion = i.clamp(0, 2);
                store::save(&look_file(), &self.look);
                self.show_motion();
            }
            Msg::SetSpine(on) => {
                self.look.spine = on;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| ui.global::<App>().set_spine_on(on));
            }
            Msg::SetStill(b) => {
                self.look.still = b;
                store::save(&look_file(), &self.look);
                let scene = self.look.scene;
                self.ui(move |ui| motion::set_background(&ui, scene, b));
            }
            Msg::Login(site) => java::login(&site),
            Msg::Logout(site) => {
                log_out(&site);
                let id = if site == "bandcamp" { "bcfan" } else { "account" };
                self.setup.enabled.retain(|e| e != id);
                store::save(&setup_file(), &self.setup);
                self.build_sources();
                self.say(if site == "bandcamp" { "Logged out of Bandcamp" } else { "Logged out of YouTube Music" });
                self.show_all();
            }
            Msg::Paste(site, text) => {
                let n = paste_cookies(&site, &text);
                if n == 0 {
                    self.say(if site == "bandcamp" { "No bandcamp.com cookies in that" } else { "No youtube.com cookies in that" });
                    return;
                }
                self.ui(|ui| ui.global::<App>().set_paste_open(false));
                // checked as if just logged in
                let _ = self.tx.send(Msg::LoginEvent(site));
            }
            Msg::LoginEvent(site) => {
                if site == "bandcamp" {
                    sources::forget_fan();
                    self.spawn(|| Msg::LoggedIn("bandcamp".into(), sources::fan().map(|f| f.name.clone()).map_err(|_| "Bandcamp didn't take that login. Log in again.".to_string())));
                } else {
                    self.spawn(|| Msg::LoggedIn("youtube".into(), account().and_then(|a| a.name()).map_err(|_| "YouTube Music didn't take that login. Log in again.".to_string())));
                }
            }
            Msg::LoggedIn(site, r) => match r {
                Ok(name) => {
                    let id = if site == "bandcamp" { "bcfan" } else { "account" };
                    if !self.setup.on(id) {
                        self.setup.enabled.push(id.into());
                        store::save(&setup_file(), &self.setup);
                    }
                    // the login page that asked: on to the next
                    if self.login_queue.first().is_some_and(|q| *q == site) {
                        self.login_queue.remove(0);
                        self.next_login();
                    }
                    self.build_sources();
                    self.say(if site == "bandcamp" { crate::i18n::tf("Logged in to Bandcamp as {}", &[&name]) } else { crate::i18n::tf("Logged in to YouTube Music as {}", &[&name]) });
                    if site != "bandcamp" {
                        self.read_likes();
                        // (and the account's own picks on Home, straight away)
                        self.load_home();
                    }
                    self.read_saved();
                    self.show_all();
                }
                Err(e) => self.say(e),
            },
            Msg::OpenSetup => {
                self.first = true;
                self.show_all();
            }
            Msg::SetupDone => {
                let mut enabled: Vec<String> = SOURCES.iter().zip(&self.ticked).filter(|(_, t)| **t).map(|(s, _)| s.0.to_string()).collect();
                // what's ticked in the TUI but can't be here yet stays ticked for the TUI
                enabled.extend(self.setup.enabled.iter().filter(|e| SOURCES.iter().any(|s| s.0 == e.as_str() && !s.2)).cloned());
                // logged in: the TUI's own word for it stays on (logging in is asked on its page)
                let yt_in = account().is_ok();
                let bc_in = java::cookies("https://bandcamp.com").contains("identity=");
                if enabled.iter().any(|e| e == "youtube") && yt_in {
                    enabled.push("account".into());
                }
                if enabled.iter().any(|e| e == "bandcamp") && bc_in {
                    enabled.push("bcfan".into());
                }
                self.setup.enabled = enabled;
                store::save(&setup_file(), &self.setup);
                // a service ticked and not logged in, not asked before: its page, once
                self.login_queue.clear();
                for (site, logged) in [("youtube", yt_in), ("bandcamp", bc_in)] {
                    if self.setup.on(site) && !logged && !self.look.asked_login.iter().any(|a| a == site) {
                        self.login_queue.push(site.to_string());
                        self.look.asked_login.push(site.to_string());
                    }
                }
                store::save(&look_file(), &self.look);
                self.tastes_next = self.first && !self.tastes.asked;
                self.next_login();
                self.first = false;
                self.kind = if self.setup.on("youtube") { 0 } else { 3 };
                self.want = 0;
                self.kind_ui();
                self.build_sources();
                self.load_home();
                if self.setup.on("files") {
                    self.scan();
                } else {
                    self.local.clear();
                }
                self.show_all();
            }
            // typed in Search: looked for once the typing has stopped for a moment
            Msg::Typed(q) => {
                self.typed += 1;
                let (serial, tx) = (self.typed, self.tx.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(450));
                    let _ = tx.send(Msg::TypedDue(serial, q));
                });
            }
            Msg::TypedDue(serial, q) => {
                let q = q.trim().to_string();
                if serial == self.typed && q.chars().count() >= 2 && q != self.query {
                    // (the words as they're being typed stay as they are in the field)
                    self.query = q;
                    self.live = true;
                    self.search();
                    self.live = false;
                }
            }
            Msg::Search(q) => {
                self.typed += 1;
                self.query = q.trim().to_string();
                let shown = self.query.clone();
                self.ui(move |ui| ui.global::<App>().set_query(shown.into()));
                if self.query.is_empty() && self.kind != 3 && self.kind != 4 {
                    self.results.clear();
                    self.show_results();
                    self.show_home();
                    return;
                }
                self.search();
            }
            Msg::Kind(k) => {
                if is_place(k) {
                    // a place: on (the kind picked stays, and keeps its results to it); the
                    // one on tapped again: off, back to the kind on YouTube Music
                    self.kind = if self.kind == k { self.want } else { k };
                } else {
                    self.want = k;
                    // (a place has no artists of its own: Artists is YouTube Music's)
                    if is_place(self.kind) && k != 5 {
                        self.kind_ui();
                        self.show_results();
                        return;
                    }
                    self.kind = k;
                }
                self.kind_ui();
                let k = self.kind;
                if k == 3 && self.local.is_empty() {
                    self.scan();
                }
                if k != 3 {
                    self.results.clear();
                    self.show_results();
                }
                self.search();
            }
            Msg::Found(n, r) => {
                if n != self.searches {
                    return;
                }
                let status = match r {
                    Ok(mut found) => {
                        // (not the artists you hid)
                        let hidden = &self.hidden;
                        found.retain(|f| match f {
                            Found::Song(t) => !store::is_hidden(hidden, &t.artist),
                            Found::List { by, .. } => !store::is_hidden(hidden, by),
                        });
                        let none = found.is_empty();
                        self.results = found;
                        self.sort_unknown();
                        self.ask_unknown();
                        if none { crate::i18n::t("Nothing found") } else { String::new() }
                    }
                    Err(e) => plain(&e),
                };
                self.show_results();
                self.ui(move |ui| {
                    ui.global::<App>().set_busy(false);
                    ui.global::<App>().set_status(status.into());
                });
            }
            Msg::PickResult(i) => {
                if self.kind == 5 {
                    if let Some(f) = self.artists_found.get(i).cloned() {
                        self.open_artist(&f.name);
                    }
                } else if let Some(f) = self.shown_result(i) {
                    if let Found::Song(t) = &f {
                        self.learn(t, Heard::Searched);
                    }
                    self.pick(f);
                }
            }
            Msg::ResultMenu(i) => {
                if self.kind != 5
                    && let Some(f) = self.shown_result(i)
                {
                    self.open_menu(match f {
                        Found::Song(t) => Target::Song(t, None, None),
                        l => Target::List(l),
                    });
                }
            }
            Msg::ArtistsFound(n, found) => {
                if n != self.searches {
                    return;
                }
                let none = found.is_empty();
                self.artists_found = found;
                self.show_results();
                let status = if none { crate::i18n::t("Nothing found") } else { String::new() };
                self.ui(move |ui| {
                    ui.global::<App>().set_busy(false);
                    ui.global::<App>().set_status(status.into());
                });
            }
            Msg::PickPlayed(i) => {
                if let Some(t) = self.played.get(i).cloned() {
                    self.play_now(t);
                }
            }
            Msg::PlayedMenu(i) => {
                if let Some(t) = self.played.get(i).cloned() {
                    self.open_menu(Target::Song(t, None, None));
                }
            }
            Msg::PickHome(sh, j) => {
                if let Some(f) = self.home.get(sh).and_then(|s| s.1.get(j)).cloned() {
                    self.pick(f);
                }
            }
            Msg::HomeMenu(sh, j) => {
                if let Some(f) = self.home.get(sh).and_then(|s| s.1.get(j)).cloned() {
                    self.open_menu(match f {
                        Found::Song(t) => Target::Song(t, None, None),
                        l => Target::List(l),
                    });
                }
            }
            Msg::HomePlay(sh) => {
                let songs: Vec<Track> = self.home.get(sh).map(|s| s.1.iter().filter_map(|f| if let Found::Song(t) = f { Some(t.clone()) } else { None }).collect()).unwrap_or_default();
                self.replace(songs, 0);
                self.ui(|ui| ui.global::<App>().set_sheet_open(true));
            }
            Msg::HomeAll(sh) => {
                if let Some((title, items)) = self.home.get(sh).cloned() {
                    let pics = self.home_arts.get(sh).cloned().unwrap_or_default();
                    let cover = pics.into_iter().flatten().next();
                    let n = items.len().to_string();
                    let songs = items.iter().all(|f| matches!(f, Found::Song(_)));
                    let sub = if songs { crate::i18n::tf("{} songs", &[&n]) } else { crate::i18n::tf("{} albums", &[&n]) };
                    self.push_detail(Detail::List { title, sub, url: String::new(), by: String::new(), items, cover, playlist: None, busy: false });
                }
            }
            Msg::Home(r) => {
                self.more_like = r;
                self.show_home();
            }
            Msg::YtHome(shelves) => {
                self.yt_home = shelves;
                self.show_home();
            }
            Msg::SetYtFeed(on) => {
                self.look.yt_feed = on;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| ui.global::<App>().set_yt_feed(on));
                if !on {
                    self.yt_home.clear();
                    self.show_home();
                } else {
                    self.load_home();
                }
            }
            Msg::Picture(Pic::Row(list, showing, _), _) if self.arts.lock().unwrap().lists.get(list).is_none_or(|l| l.0 != showing) => {}
            Msg::Picture(Pic::Face(showing, _), _) if showing != self.faces_showing => {}
            Msg::Picture(Pic::Home(showing, _, _), _) if showing != self.home_showing => {}
            Msg::Picture(Pic::ListCover(showing) | Pic::ArtistPhoto(showing) | Pic::ArtistTile(showing, _, _), _) if self.details.last().is_none_or(|d| d.0 != showing) => {}
            Msg::Picture(Pic::Menu(showing), _) if showing != self.menu_showing => {}
            Msg::Picture(to, pixels) => self.ui(move |ui| {
                use slint::Model;
                let app = ui.global::<App>();
                let img = slint::Image::from_rgba8(pixels);
                let set_row = |m: ModelRc<Row>, i: usize, img: slint::Image| {
                    if let Some(vm) = m.as_any().downcast_ref::<VecModel<Row>>()
                        && let Some(mut r) = vm.row_data(i)
                    {
                        r.image = img;
                        r.has_image = true;
                        vm.set_row_data(i, r);
                    }
                };
                let set_feature = |m: ModelRc<crate::Feature>, i: usize, img: slint::Image| {
                    if let Some(vm) = m.as_any().downcast_ref::<VecModel<crate::Feature>>()
                        && let Some(mut f) = vm.row_data(i)
                    {
                        f.image = img;
                        f.has_image = true;
                        vm.set_row_data(i, f);
                    }
                };
                match to {
                    Pic::Station(i) => set_row(app.get_stations(), i, img),
                    Pic::Face(_, i) => {
                        let m = app.get_faces();
                        if let Some(vm) = m.as_any().downcast_ref::<VecModel<crate::Face>>()
                            && let Some(mut f) = vm.row_data(i)
                        {
                            f.image = img;
                            f.has_image = true;
                            vm.set_row_data(i, f);
                        }
                    }
                    Pic::Row(list, _, i) => {
                        let m = match list {
                            0 => app.get_results(),
                            1 => app.get_list_rows(),
                            2 => app.get_queue(),
                            3 => app.get_playlists(),
                            5 => app.get_lib_rows(),
                            _ => app.get_artist_songs(),
                        };
                        set_row(m, i, img);
                    }
                    Pic::Home(_, sh, j) => {
                        if let Some(shelf) = app.get_home().row_data(sh) {
                            set_feature(shelf.items, j, img);
                        }
                    }
                    Pic::Played(i) => set_feature(app.get_played(), i, img),
                    Pic::Pod(i) => set_row(app.get_pods(), i, img),
                    Pic::ListCover(_) => {
                        app.set_list_image(img);
                        app.set_list_has_image(true);
                    }
                    Pic::ArtistPhoto(_) => {
                        app.set_artist_image(img);
                        app.set_artist_has_image(true);
                    }
                    Pic::ArtistTile(_, which, i) => set_feature(
                        match which {
                            0 => app.get_artist_albums(),
                            1 => app.get_artist_singles(),
                            _ => app.get_artist_similar(),
                        },
                        i,
                        img,
                    ),
                    Pic::Menu(_) => {
                        app.set_menu_image(img);
                        app.set_menu_has_image(true);
                    }
                }
            }),
            Msg::ListFound(n, real) => {
                if let Some((_, Detail::List { url, .. })) = self.details.iter_mut().find(|d| d.0 == n)
                    && url.starts_with("find:")
                {
                    *url = real;
                }
            }
            Msg::Opened(n, r) => {
                let Some(at) = self.details.iter().position(|d| d.0 == n) else { return };
                let top = at + 1 == self.details.len();
                match r {
                    Ok((title, tracks)) => {
                        if let Some(Detail::List { title: t, sub, items, busy, cover, .. }) = self.details.get_mut(at).map(|d| &mut d.1) {
                            if !title.is_empty() {
                                *t = title;
                            }
                            if sub.is_empty() || sub.chars().all(|c| !c.is_alphabetic()) {
                                let n = tracks.len().to_string();
                                let by = tracks.first().map(|t| t.artist.clone()).unwrap_or_default();
                                let songs = crate::i18n::tf("{} songs", &[&n]);
                                *sub = if by.is_empty() { songs } else { format!("{by} · {songs}") };
                            }
                            if cover.is_none() {
                                *cover = tracks.iter().find_map(art_of);
                            }
                            *items = tracks.into_iter().map(Found::Song).collect();
                            *busy = false;
                        }
                        if top {
                            self.show_detail();
                        }
                    }
                    Err(e) => {
                        self.details.remove(at);
                        if top {
                            self.show_detail();
                        }
                        self.say(e);
                    }
                }
            }
            Msg::CloseDetail => {
                if let Some((id, _)) = self.details.pop() {
                    self.detail_scroll.remove(&id);
                }
                self.show_detail();
            }
            // the page on top scrolled: where to, kept for coming back to it
            Msg::DetailScrolled(y) => {
                if let Some((id, _)) = self.details.last() {
                    self.detail_scroll.insert(*id, y);
                }
            }
            // the album or playlist shown: saved (it shows on the library's shelf) or not any
            // more, and the same in the account it belongs to
            // the album's artist tapped on its page: that artist's page
            Msg::Palette(what, v) => {
                match what {
                    // (the colours as they are on the screen: read there, kept when they're back)
                    0 => {
                        let tx = self.tx.clone();
                        self.ui(move |ui| {
                            let _ = tx.send(Msg::PaletteKept(skin::colours_now(&ui)));
                        });
                        return;
                    }
                    1 => self.look.palette_on = usize::try_from(v as i32).ok().filter(|i| *i < self.look.palettes.len()),
                    2 => {
                        let i = v as usize;
                        if i < self.look.palettes.len() {
                            self.look.palettes.remove(i);
                            self.look.palette_on = match self.look.palette_on {
                                Some(on) if on == i => None,
                                Some(on) if on > i => Some(on - 1),
                                on => on,
                            };
                        }
                    }
                    3 => self.palette_slot = (v as usize).min(3),
                    _ => {}
                }
                self.palette_place();
                store::save(&look_file(), &self.look);
                self.show_palettes();
            }
            Msg::PaletteKept(colours) => {
                // (named after the skin when it's one's colours)
                let name = self.look.skin.clone().map(|s| s.trim_end_matches(".wsz").to_string()).unwrap_or_else(|| format!("{} {}", crate::i18n::t("Theme"), self.look.palettes.len() + 1));
                self.look.palettes.push(Palette { name, colours });
                self.look.palette_on = Some(self.look.palettes.len() - 1);
                self.palette_place();
                store::save(&look_file(), &self.look);
                self.show_palettes();
            }
            Msg::PalettePick(h, sat, v) => {
                let hsv = (h.clamp(0.0, 1.0), sat.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
                let slot = self.palette_slot;
                if let Some(p) = self.look.palette_on.and_then(|i| self.look.palettes.get_mut(i)) {
                    p.colours[slot] = hsv_rgb(hsv);
                    self.palette_hsv = hsv;
                    store::save(&look_file(), &self.look);
                    self.show_palettes();
                }
            }
            Msg::PaletteName(name) => {
                if let Some(p) = self.look.palette_on.and_then(|i| self.look.palettes.get_mut(i)) {
                    p.name = name.trim().to_string();
                    store::save(&look_file(), &self.look);
                    let names: Vec<SharedString> = self.look.palettes.iter().map(|p| p.name.as_str().into()).collect();
                    self.ui(move |ui| ui.global::<App>().set_palettes(model(names)));
                }
            }
            Msg::ListArtist => {
                let Some(Detail::List { by, url, .. }) = self.details.last().map(|d| &d.1) else { return };
                let by = crate::artist::main_artist(by);
                if !by.is_empty() && !url.starts_with("podcast:") {
                    self.open_artist(&by);
                }
            }
            // the song on shared: its name, its own clean address, and for a YouTube song a
            // page that lists it on the other services too
            Msg::ShareNow => {
                if let Some(t) = self.current().cloned() {
                    // (a file on the phone: the file itself, with its name)
                    match t.path.as_deref().filter(|p| p.starts_with('/')) {
                        Some(path) if java::share_file(path, &share_words(&t)) => {}
                        _ => java::share(&share_words(&t)),
                    }
                }
            }
            // the album, playlist or podcast open: its name and its own address
            Msg::ShareList => {
                let Some(Detail::List { title, by, url, .. }) = self.details.last().map(|d| &d.1) else { return };
                if let Some(link) = list_link(url) {
                    java::share(&list_words(title, by, &link));
                }
            }
            Msg::SaveList => {
                let Some(Detail::List { title, by, url, cover, .. }) = self.details.last().map(|d| &d.1) else { return };
                if !can_save(url) {
                    return;
                }
                let yes = !self.saved.has_album(url);
                let album = nekozame_tunes_core::saved::Album { title: title.clone(), by: by.clone(), url: url.clone(), art: cover.clone(), at: now() };
                let url = url.clone();
                self.saved.set_album(album, yes);
                self.saved.save();
                self.ui(move |ui| ui.global::<App>().set_list_saved(yes));
                self.show_playlists();
                self.spawn(move || {
                    Msg::SavedSent((|| {
                        if url.contains("music.youtube.com") {
                            let Ok(a) = account() else { return Ok(()) };
                            let id = match url.split_once("/browse/") {
                                Some((_, browse)) => search::album_playlist(browse).ok_or("YouTube Music has no playlist for that album")?,
                                None => url.split_once("list=").map(|x| x.1.split('&').next().unwrap_or("").to_string()).filter(|i| !i.is_empty()).ok_or("not a playlist")?,
                            };
                            a.save(&id, yes)
                        } else if url.contains("bandcamp.com") {
                            let Ok(fan) = crate::sources::fan() else { return Ok(()) };
                            fan.wish(&url, yes)
                        } else {
                            Ok(())
                        }
                    })())
                });
            }
            // the artist shown: followed (the library's Artists) or not any more, and the same
            // among your YouTube Music subscriptions
            Msg::FollowArtist => {
                let Some(Detail::Artist(p)) = self.details.last().map(|d| &d.1) else { return };
                let name = p.name.clone();
                let yes = !self.saved.has_artist(&name);
                self.saved.set_artist(&name, yes, now());
                self.saved.save();
                // (followed: picked in what you like too; not followed any more: not picked)
                if yes {
                    self.tastes.add(nekozame_tunes_core::tastes::Taste { kind: "artist".into(), name: name.clone(), mbid: None });
                } else {
                    self.tastes.unpick_artist(&name);
                }
                self.tastes.save();
                self.show_tastes();
                self.ui(move |ui| ui.global::<App>().set_artist_followed(yes));
                if self.lib_filter == 5 {
                    self.show_library();
                }
                self.spawn(move || {
                    Msg::SavedSent((|| {
                        let Ok(a) = account() else { return Ok(()) };
                        let channel = search::artist_channel(&name).ok_or("YouTube Music doesn't have that artist")?;
                        a.subscribe(&channel, yes)
                    })())
                });
            }
            Msg::SavedSent(r) => {
                if let Err(e) = r {
                    self.say(crate::i18n::tf("Kept here, but the account didn't take it: {}", &[&e]));
                }
            }
            // what the accounts hold, added to what's here
            Msg::Say(w) => self.say(w),
            Msg::ServerLiked(id, songs) => {
                // the server's likes are its songs' likes: liked here as there (what was taken
                // away there, taken away here too)
                let prefix = format!("{id}:");
                let keys: std::collections::HashSet<String> = songs.iter().map(|t| t.key()).collect();
                self.likes.liked.retain(|k| !k.starts_with(&prefix) || keys.contains(k));
                for k in &keys {
                    if !self.likes.disliked.contains(k) {
                        self.likes.liked.insert(k.clone());
                    }
                }
                self.likes.save();
                self.liked_songs.retain(|t| !t.key().starts_with(&prefix) || keys.contains(&t.key()));
                for t in songs {
                    if !self.liked_songs.iter().any(|x| x.key() == t.key()) && self.likes.mark(&t.key()) == Mark::Like {
                        self.liked_songs.push(t);
                    }
                }
                store::save(&liked_file(), &self.liked_songs);
                self.show_library();
                self.show_queue();
                self.show_now();
            }
            Msg::SavedRead(albums, artists) => {
                let a = self.saved.add_albums(albums);
                let b = self.saved.add_artists(artists, now());
                self.tastes_from_follows();
                if a || b {
                    self.saved.save();
                    self.show_playlists();
                    if self.lib_filter == 5 {
                        self.show_library();
                    }
                }
            }
            Msg::Subscribe => {
                use nekozame_tunes_core::podcast::{self, Show};
                let Some(Detail::List { url, title, by, .. }) = self.details.last().map(|d| &d.1) else { return };
                let Some(feed) = url.strip_prefix("podcast:").map(str::to_string) else { return };
                let on = podcast::subscriptions().iter().any(|s| s.feed == feed);
                if on {
                    podcast::unsubscribe(&feed);
                } else {
                    podcast::subscribe(&Show { title: title.clone(), by: by.clone(), feed });
                }
                self.ui(move |ui| ui.global::<App>().set_list_subscribed(!on));
                if self.kind == 4 && self.query.is_empty() {
                    self.search();
                }
                if self.pods_query.is_empty() {
                    self.find_pods(String::new());
                }
            }
            Msg::PlayList => {
                let songs = self.detail_songs();
                self.replace(songs, 0);
            }
            Msg::ShuffleList => {
                let mut songs = self.detail_songs();
                shuffle(&mut songs);
                self.replace(songs, 0);
            }
            Msg::PickListRow(i) => {
                let Some(Detail::List { items, .. }) = self.details.last().map(|d| &d.1) else { return };
                match items.get(i).cloned() {
                    Some(Found::Song(_)) => {
                        // the songs from here on, the one tapped first
                        let songs: Vec<Track> = items.iter().filter_map(|f| if let Found::Song(t) = f { Some(t.clone()) } else { None }).collect();
                        let at = items[..i].iter().filter(|f| matches!(f, Found::Song(_))).count();
                        self.replace(songs, at);
                    }
                    Some(l) => self.pick(l),
                    None => {}
                }
            }
            Msg::ListMenu(i) => {
                let Some(Detail::List { items, playlist, .. }) = self.details.last().map(|d| &d.1) else { return };
                let place = playlist.clone().map(|p| (p, i));
                match items.get(i).cloned() {
                    Some(Found::Song(t)) => self.open_menu(Target::Song(t, None, place)),
                    Some(l) => self.open_menu(Target::List(l)),
                    None => {}
                }
            }
            Msg::PlayPause => {
                if self.at.is_some() && (self.last.playing || self.last.loading || self.last.position > 0.0) {
                    java::toggle();
                } else if !self.queue.is_empty() {
                    self.start(self.at.unwrap_or(0));
                }
            }
            Msg::Next => self.next(),
            Msg::Prev => self.prev(),
            Msg::Seek(f) => {
                let d = self.duration();
                if d > 0.0 {
                    java::seek(f as f64 * d);
                }
            }
            // a line of the lyrics held: the song to where it's sung
            Msg::LyricSeek(i) => {
                // (not a stretched song: it's made as it plays, there's no going to a place in it)
                if let Some(t) = self.lyrics.as_ref().and_then(|l| l.synced.get(i)).map(|x| x.0).filter(|_| self.stretch <= 0.0) {
                    java::seek((t as f64 + self.lyric_later).max(0.0));
                }
            }
            Msg::PickQueue(i) => self.start(i),
            Msg::QueueMenu(i) => {
                if let Some(t) = self.queue.get(i).cloned() {
                    self.open_menu(Target::Song(t, Some(i), None));
                }
            }
            Msg::RemoveQueue(i) => self.remove_queue(i),
            Msg::Names(yt, bc) => self.ui(move |ui| {
                ui.global::<App>().set_yt_name(yt.into());
                ui.global::<App>().set_bc_name(bc.into());
            }),
            Msg::ClearQueue => {
                java::stop();
                self.queue.clear();
                self.unshuffled = None;
                self.at = None;
                self.play += 1;
                self.lyrics = None;
                self.forget_next();
                self.show_queue();
                self.show_now();
                self.show_lyrics();
                self.set_spectrum(None);
                self.ui(|ui| {
                    let app = ui.global::<App>();
                    app.set_has_cover(false);
                    app.set_queue_open(false);
                    app.set_sheet_open(false);
                    app.set_shuffle(false);
                });
            }
            Msg::OpenPlaylist(i) => {
                if let Some((f, _)) = self.shelf_lists().get(i).cloned() {
                    self.pick(f);
                }
            }
            Msg::SaveQueue(name) => {
                let name = name.trim().to_string();
                if !name.is_empty() && !self.queue.is_empty() {
                    let tracks = self.queue.clone();
                    self.save_to_playlist(&name, tracks, true);
                    self.say(crate::i18n::tf("Saved as {}", &[&name]));
                }
            }
            Msg::NewPlaylist(name) => {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    self.save_to_playlist(&name, Vec::new(), true);
                }
            }
            Msg::DeletePlaylist => {
                let Some(Detail::List { playlist: Some(name), .. }) = self.details.last().map(|d| &d.1) else { return };
                store::delete_playlist(name);
                self.playlists = store::playlists();
                self.details.pop();
                self.show_detail();
                self.show_playlists();
            }
            Msg::PickStation(i) => {
                // the stations listed become the queue: next and previous go through them
                if i < self.shown_stations.len() {
                    let all = self.shown_stations.clone();
                    self.replace(all, i);
                }
            }
            Msg::StationKeep(i) => {
                if let Some(t) = self.shown_stations.get(i).cloned() {
                    if self.my_stations.iter().any(|m| m.url == t.url) {
                        self.my_stations.retain(|m| m.url != t.url);
                    } else {
                        self.my_stations.insert(0, t);
                    }
                    store::save(&my_stations_file(), &self.my_stations);
                    self.show_stations();
                }
            }
            Msg::StationMenu(i) => {
                if let Some(t) = self.shown_stations.get(i).cloned() {
                    self.open_menu(Target::Station(t));
                }
            }
            Msg::SetRadioKind(k) => {
                self.radio_kind = k;
                self.ui(move |ui| ui.global::<App>().set_radio_kind(k));
                if k == 1 {
                    self.find_pods(String::new());
                }
            }
            Msg::PickPod(i) => {
                if let Some(f) = self.pods.get(i).cloned() {
                    self.pick(f);
                }
            }
            Msg::PodMenu(i) => {
                if let Some(f) = self.pods.get(i).cloned() {
                    self.open_menu(Target::List(f));
                }
            }
            Msg::PodsFound(q, r) => {
                if q != self.pods_query {
                    return;
                }
                let status = match &r {
                    Ok(f) if f.is_empty() && q.is_empty() => crate::i18n::t("Search for a podcast by name, or paste its feed address."),
                    Ok(f) if f.is_empty() => crate::i18n::t("Nothing found"),
                    Ok(_) => String::new(),
                    Err(e) => plain(e),
                };
                self.pods = r.unwrap_or_default();
                // (what the list is, when nothing was searched for)
                let note = if !q.is_empty() || self.pods.is_empty() {
                    String::new()
                } else if nekozame_tunes_core::podcast::subscriptions().is_empty() {
                    crate::i18n::t("Music podcasts to start with. Tap one to see its episodes; Subscribe keeps it here.")
                } else {
                    crate::i18n::t("Your podcasts")
                };
                let lines: Vec<RowData> = self.pods.iter().map(|f| found_row(f, &self.likes)).collect();
                let arts: Vec<Option<String>> = self.pods.iter().map(|f| match f {
                    Found::List { url, .. } => nekozame_tunes_core::search::list_art(url),
                    _ => None,
                }).collect();
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_radio_busy(false);
                    app.set_pods(rows(lines));
                    app.set_pods_status(status.into());
                    app.set_pods_note(note.into());
                });
                let tx = self.tx.clone();
                let jobs: Vec<(usize, String)> = arts.into_iter().enumerate().filter_map(|(i, u)| Some((i, u?))).collect();
                crate::home::many(jobs, 4, move |i, _, p| {
                    let _ = tx.send(Msg::Picture(Pic::Pod(i), p));
                });
            }
            Msg::AddStation(name, url) => {
                let url = url.trim().to_string();
                if !nekozame_tunes_core::track::web_url(&url) {
                    let e = crate::i18n::t("That isn't a web address");
                    self.ui(move |ui| ui.global::<App>().set_add_error(e.into()));
                    return;
                }
                let name = name.trim().to_string();
                let name = if name.is_empty() { url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(&url).to_string() } else { name };
                if !self.my_stations.iter().any(|t| t.url.as_deref() == Some(url.as_str())) {
                    self.my_stations.insert(0, Track { title: name.clone(), artist: crate::i18n::t("Your station"), url: Some(url), kind: Some("radio".into()), ..Default::default() });
                    store::save(&my_stations_file(), &self.my_stations);
                }
                self.ui(|ui| {
                    ui.global::<App>().set_add_open(false);
                    ui.global::<App>().set_add_error("".into());
                });
                self.show_stations();
                self.say(crate::i18n::tf("Added {}", &[&name]));
            }
            Msg::AddPodcast(url) => {
                let url = url.trim().to_string();
                if !nekozame_tunes_core::track::web_url(&url) {
                    let e = crate::i18n::t("That isn't a web address");
                    self.ui(move |ui| ui.global::<App>().set_add_error(e.into()));
                    return;
                }
                self.ui(|ui| {
                    ui.global::<App>().set_add_open(false);
                    ui.global::<App>().set_add_error("".into());
                });
                // its page, with Subscribe
                self.pick(Found::List { url: format!("podcast:{url}"), title: url.clone(), by: String::new() });
            }
            Msg::SearchRadio(q) => {
                let q = q.trim().to_string();
                if self.radio_kind == 1 {
                    self.find_pods(q);
                    return;
                }
                if q.is_empty() {
                    self.load_stations();
                    return;
                }
                self.ui(|ui| ui.global::<App>().set_radio_busy(true));
                // KEXP and SomaFM's that fit, then radio-browser.info's, the most listened first
                self.spawn(move || {
                    use nekozame_tunes_core::source::Source;
                    Msg::RadioFound(radio::Radio.search(&q).map(|f| f.into_iter().filter_map(|f| match f {
                        Found::Song(t) => Some(playable(t)),
                        _ => None,
                    }).collect()))
                });
            }
            Msg::RadioFound(r) => {
                self.ui(|ui| ui.global::<App>().set_radio_busy(false));
                match r {
                    Ok(all) if all.is_empty() => self.say("No stations found"),
                    Ok(all) => {
                        self.stations = all;
                        self.show_stations();
                    }
                    Err(e) => self.say(e),
                }
            }
            Msg::Stations(all) => {
                // (the guide's, without the ones you hid)
                let hidden: Vec<String> = store::load(&hidden_stations_file());
                self.stations = all.into_iter().filter(|t| !t.url.as_ref().is_some_and(|u| hidden.contains(u))).collect();
                self.show_stations();
            }
            Msg::LocalPaths(paths) => {
                self.local_paths = paths;
                self.read_folders();
            }
            Msg::FolderToggle(i) => {
                if let Some((name, _)) = self.folders.get(i).cloned() {
                    if self.look.folders_off.contains(&name) {
                        self.look.folders_off.retain(|f| *f != name);
                    } else {
                        self.look.folders_off.push(name);
                    }
                    store::save(&look_file(), &self.look);
                    self.read_folders();
                }
            }
            Msg::Local(mut all) => {
                self.scanning = false;
                crate::tags::apply(&mut all);
                self.local = all;
                self.show_home();
                // (the library's list too: a folder switched on or off shows at once)
                self.show_library();
                if self.kind == 3 {
                    self.show_results();
                    let none = self.local.is_empty();
                    let why = if !none { String::new() } else if !java::audio_allowed() { crate::i18n::t("No permission for the music on the phone") } else { crate::i18n::t("No music found in Music or Download") };
                    self.ui(move |ui| ui.global::<App>().set_status(why.into()));
                }
            }
            Msg::Back => self.back(),
            Msg::SetTab(i) => {
                self.details.clear();
                self.show_detail();
                if i == 2 {
                    self.show_library();
                    self.load_downloads();
                }
                if i == 1 {
                    self.show_played();
                }
                self.ui(move |ui| ui.global::<App>().set_tab(i));
            }
            Msg::SetLibFilter(f) => {
                self.lib_filter = f;
                if f == 3 && self.local.is_empty() {
                    self.scan();
                }
                if f == 2 {
                    self.load_downloads();
                }
                self.show_library();
                self.ui(move |ui| ui.global::<App>().set_lib_filter(f));
            }
            Msg::Bought(songs) => {
                self.bought = songs;
                self.show_library();
            }
            Msg::SetLibAlbums(on) => {
                self.look.lib_albums = on;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| ui.global::<App>().set_lib_albums(on));
                self.show_library();
            }
            Msg::SetLibPlace(i) => {
                // (the one on again: all of them)
                let pick = self.lib_places.get(i.max(0) as usize).copied();
                self.lib_place = if i < 0 || pick == self.lib_place { None } else { pick };
                self.show_library();
            }
            Msg::SetLibSort(o) => {
                self.look.lib_sort = o;
                store::save(&look_file(), &self.look);
                self.show_library();
                self.ui(move |ui| ui.global::<App>().set_lib_sort(o));
            }
            Msg::LibSearch(q) => {
                self.lib_query = q.trim().to_lowercase();
                self.show_library();
            }
            Msg::LibShuffle => {
                let mut songs = self.lib.clone();
                shuffle(&mut songs);
                self.replace(songs, 0);
            }
            Msg::PickLib(i) => {
                if self.lib_filter == 5 {
                    if let Some(name) = self.lib_artists.get(i).cloned() {
                        self.open_artist(&name);
                    }
                } else if self.look.lib_albums && self.lib_filter != 4 {
                    // an album: its songs, as an album page
                    if let Some((album, artist, songs)) = self.lib_album_list.get(i).cloned() {
                        let n = songs.len().to_string();
                        let cover = songs.iter().find_map(|t| arts_of(t, &self.mb).into_iter().next());
                        let items = songs.into_iter().map(Found::Song).collect();
                        let sub = if artist.is_empty() { crate::i18n::tf("{} songs", &[&n]) } else { format!("{artist} · {}", crate::i18n::tf("{} songs", &[&n])) };
                        self.push_detail(Detail::List { title: album, sub, url: String::new(), by: artist, items, cover, playlist: None, busy: false });
                    }
                } else if i < self.lib.len() {
                    self.replace(self.lib.clone(), i);
                }
            }
            Msg::LibMenu(i) if self.look.lib_albums && self.lib_filter != 4 => {
                // (an album held: the same as tapped)
                let _ = self.tx.send(Msg::PickLib(i));
            }
            Msg::LibMenu(i) => {
                if let Some(t) = self.lib.get(i).cloned() {
                    self.open_menu(Target::Song(t, None, None));
                }
            }
            Msg::Downloads(mut all) => {
                crate::tags::apply(&mut all);
                // (whichever names each file has: its artist and title, its recording)
                let map: std::collections::HashMap<String, (String, String)> = all.iter().filter_map(|t| t.path.clone().map(|p| (t, (p, t.sound.clone())))).flat_map(|(t, d)| download_keys(t).into_iter().map(move |k| (k, d.clone()))).collect();
                if let Ok(mut d) = DOWNLOADED.lock() {
                    *d = map;
                }
                // (the rows shown now, ticked where they're downloaded: changed in place, so
                // nothing scrolls back to the top)
                self.retick();
                self.show_now();
                self.downloads = all;
                if self.lib_filter == 2 || self.lib_filter == 0 {
                    self.show_library();
                }
            }
            Msg::ArtistPart(n, part) => {
                let Some(at) = self.details.iter().position(|d| d.0 == n) else { return };
                if let Some(Detail::Artist(page)) = self.details.get_mut(at).map(|d| &mut d.1) {
                    page.take(part);
                }
                if at + 1 == self.details.len() {
                    self.show_detail();
                }
            }
            Msg::ArtistPlay => {
                if let Some(Detail::Artist(p)) = self.details.last().map(|d| &d.1) {
                    let songs = p.songs.clone();
                    self.replace(songs, 0);
                }
            }
            Msg::PickArtistSong(i) => {
                if let Some(Detail::Artist(p)) = self.details.last().map(|d| &d.1) {
                    let songs = p.songs.clone();
                    self.replace(songs, i);
                }
            }
            Msg::ArtistSongMenu(i) => {
                if let Some(Detail::Artist(p)) = self.details.last().map(|d| &d.1)
                    && let Some(t) = p.songs.get(i).cloned()
                {
                    self.open_menu(Target::Song(t, None, None));
                }
            }
            Msg::PickArtistAlbum(i) | Msg::PickArtistSingle(i) => {
                let single = matches!(m, Msg::PickArtistSingle(_));
                if let Some(Detail::Artist(p)) = self.details.last().map(|d| &d.1) {
                    let list = if single { &p.singles } else { &p.albums };
                    if let Some(r) = list.get(i) {
                        let f = Found::List { url: format!("find:{}\u{1f}{}", p.name, r.title), title: r.title.clone(), by: p.name.clone() };
                        let cover = r.cover.clone();
                        self.pick_with_cover(f, cover);
                    }
                }
            }
            Msg::PickSimilar(i) => {
                if let Some(Detail::Artist(p)) = self.details.last().map(|d| &d.1)
                    && let Some(f) = p.similar.get(i)
                {
                    let name = f.name.clone();
                    self.open_artist(&name);
                }
            }
            Msg::CycleRepeat => {
                self.repeat = (self.repeat + 1) % 3;
                let r = self.repeat;
                self.forget_next();
                self.ui(move |ui| ui.global::<App>().set_repeat_mode(r));
            }
            Msg::ToggleShuffle => self.toggle_shuffle(),
            Msg::PlayerMenu => {
                if self.current().is_some() {
                    self.open_menu(Target::Playing);
                }
            }
            Msg::GoArtist if self.current().is_some_and(|t| t.kind.as_deref() == Some("radio")) => {
                if !self.on_air.is_empty() {
                    self.search_on_air();
                }
            }
            Msg::GoArtistAt(i) => {
                if let Some(t) = self.current().cloned().filter(|t| t.kind.as_deref() != Some("radio")) {
                    let each = crate::artist::each_artist(&t.artist);
                    // (one name only, perhaps "A & B": the way it always went)
                    let name = if each.len() > 1 { each.get(i).map(|p| p.0.trim().to_string()) } else { Some(crate::artist::main_artist(&t.artist)) };
                    if let Some(name) = name.filter(|n| !n.is_empty()) {
                        self.ui(|ui| {
                            ui.global::<App>().set_sheet_open(false);
                            ui.global::<App>().set_queue_open(false);
                        });
                        self.open_artist(&name);
                    }
                }
            }
            Msg::GoArtist => {
                if let Some(t) = self.current().cloned()
                    && t.kind.as_deref() != Some("radio")
                    && !t.artist.is_empty()
                {
                    self.ui(|ui| {
                        ui.global::<App>().set_sheet_open(false);
                        ui.global::<App>().set_queue_open(false);
                    });
                    self.open_artist(&crate::artist::main_artist(&t.artist));
                }
            }
            Msg::SetSleep(m) => {
                self.sleep = match m {
                    0 => None,
                    -1 => Some(Sleep::EndOfSong),
                    m => Some(Sleep::At(Instant::now() + Duration::from_secs(m as u64 * 60))),
                };
                self.forget_next();
                if m != 0 {
                    self.say(if m < 0 { crate::i18n::t("It stops when this song ends") } else { crate::i18n::tf("It stops in {} minutes", &[&m.to_string()]) });
                }
            }
            // the song on from its start again, stretched out (stretch.rs), or (0) as it is
            Msg::SetStretch(v) => {
                if v <= 0.0 {
                    if self.stretch > 0.0 {
                        self.stretch = 0.0;
                        self.ui(|ui| ui.global::<App>().set_stretch(0.0));
                        if let Some(i) = self.at {
                            self.start(i);
                        }
                    }
                } else {
                    match (self.current().cloned().filter(|t| t.kind.is_none()), self.spectrum.clone()) {
                        (Some(t), Some(song)) => {
                            // (3600: as many times as make the song an hour long)
                            let seconds = t.duration.unwrap_or(240.0).max(30.0);
                            let times = if v >= 3600.0 { (3600.0 / seconds) as f32 } else { v };
                            // the time resolution: Audacity's own quarter of a second ("good
                            // for most music", its manual says); 0.75 s and 1.5 s (windows of
                            // 32768 and 65536 samples) for the ambient ones
                            let resolution = if v <= 10.0 { 0.25 } else if v <= 32.0 { 0.75 } else { 1.5 };
                            let made = crate::proxy::serve_made(Arc::new(move |out: &mut dyn std::io::Write| crate::stretch::stream(song.clone(), times, resolution, seconds, out)));
                            if let Some(url) = made {
                                self.stretch = v;
                                self.stretch_times = times.max(1.0) as f64;
                                self.speed = 1.0;
                                java::set_speed(1.0);
                                java::play(&url, &t.title, &t.artist, &t.album, true);
                                self.ui(move |ui| {
                                    ui.global::<App>().set_stretch(v);
                                    ui.global::<App>().set_speed(1.0);
                                });
                            }
                        }
                        _ => self.say("Only a song that's playing can be stretched"),
                    }
                }
            }
            Msg::SetSpeed(v) => {
                if self.stretch > 0.0 {
                    let _ = self.tx.send(Msg::SetStretch(0.0));
                }
                self.speed = v;
                java::set_speed(v);
                self.ui(move |ui| ui.global::<App>().set_speed(v));
            }
            Msg::MenuPick(code) => self.menu_pick(code),
            Msg::ZoomFull(which) => {
                let url = match (which, self.details.last().map(|d| &d.1)) {
                    (1, Some(Detail::List { cover, .. })) => cover.clone(),
                    (2, Some(Detail::Artist(p))) => p.photo.clone(),
                    (0, _) => self.current().and_then(|t| t.art.clone().or_else(|| t.mb_release.as_deref().map(mb::cover_url)).or_else(|| art_of(t))),
                    _ => None,
                };
                if let Some(u) = url {
                    let tx = self.tx.clone();
                    std::thread::spawn(move || {
                        if let Some(p) = media::full(&u) {
                            let _ = tx.send(Msg::ZoomGot(p));
                        }
                    });
                }
            }
            Msg::ZoomGot(p) => self.ui(move |ui| {
                let app = ui.global::<App>();
                if app.get_zoom_open() {
                    app.set_zoom_image(slint::Image::from_rgba8(p));
                }
            }),
            Msg::PickTo(i) => {
                if let Some(p) = self.playlists.get(i) {
                    let name = p.name.clone();
                    let tracks = std::mem::take(&mut self.adding);
                    let n = tracks.len();
                    self.save_to_playlist(&name, tracks, false);
                    self.ui(|ui| ui.global::<App>().set_pick_open(false));
                    if n > 0 {
                        self.say(crate::i18n::tf("Added to {}", &[&name]));
                    }
                }
            }
            Msg::PickNew(name) => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                let tracks = std::mem::take(&mut self.adding);
                let n = tracks.len();
                self.save_to_playlist(&name, tracks, true);
                self.ui(|ui| ui.global::<App>().set_pick_open(false));
                self.say(if n > 0 { crate::i18n::tf("Added to {}", &[&name]) } else { crate::i18n::tf("Made {}", &[&name]) });
            }
            Msg::SetEqOn(on) => {
                self.look.eq_on = on;
                self.apply_eq();
            }
            Msg::SetEqBand(i, v) => {
                // a tap twice on a band (the second soon after, at the same place): back to 0
                let twice = self.eq_tapped.take().is_some_and(|(band, at, when)| band == i && (at - v).abs() < 0.12 && when.elapsed() < Duration::from_millis(450));
                if twice {
                    return self.set_eq_millibels(i, 0);
                }
                self.eq_tapped = Some((i, v, Instant::now()));
                if self.look.eq_levels.len() != self.eq.freqs.len() {
                    self.look.eq_levels = self.eq.levels.clone();
                    self.look.eq_levels.resize(self.eq.freqs.len(), 0);
                }
                if let Some(l) = self.look.eq_levels.get_mut(i) {
                    *l = self.eq.level(v);
                }
                self.look.eq_preset = -1;
                self.apply_eq();
            }
            // a band at so many dB (0 from a tap twice; any from the number typed)
            Msg::SetEqDb(i, db) => self.set_eq_millibels(i, (db * 100.0).round() as i32),
            Msg::SetEqTyped(i, text) => match crate::sound::typed_db(&text) {
                Some(db) => self.set_eq_millibels(i, (db * 100.0).round() as i32),
                None => self.say("That isn't a number"),
            },
            Msg::SetEqPreset(p) => {
                if p < 0 && self.look.eq_levels.len() != self.eq.freqs.len() {
                    self.look.eq_levels = self.eq.levels.clone();
                }
                self.look.eq_preset = p;
                self.apply_eq();
            }
            Msg::SetPreamp(v) => {
                let v = v.clamp(-1.0, 1.0);
                self.look.preamp = if v.abs() < 0.04 { 0.0 } else { v };
                self.apply_eq();
            }
            Msg::SetBass(v) => {
                self.look.bass = (v.clamp(0.0, 1.0) * 1000.0) as i32;
                self.apply_eq();
            }
            Msg::SetVirt(v) => {
                self.look.virt = (v.clamp(0.0, 1.0) * 1000.0) as i32;
                self.apply_eq();
            }
            Msg::EqInfo(text) => {
                self.eq = crate::sound::Eq::parse(&text);
                if self.look.eq_preset < 0 && self.look.eq_levels.len() == self.eq.freqs.len() {
                    self.eq.levels = self.look.eq_levels.clone();
                }
                self.show_eq();
            }
            // the app's own engine, or Android's player;
            // the equalizer is the engine's own then: its bands and presets shown
            Msg::SetHifi(on) => {
                self.look.hifi = on;
                store::save(&look_file(), &self.look);
                crate::engine::set_on(on);
                self.sound_at_start();
                self.gain_sent = false;
                // the song playing moves to the other player at once, where it was
                let st = java::state();
                if let (Some(url), Some(t), true) = (self.url_on.clone(), self.current().cloned(), self.stretch == 0.0 && st.playing) {
                    if crate::engine::could(&url, false) != crate::engine::active() {
                        self.forget_next();
                        self.seek_after = Some(st.position);
                        java::play(&url, &t.title, &t.artist, &t.album, false);
                    }
                }
                self.ui(move |ui| ui.global::<App>().set_hifi(on));
            }
            Msg::OpenLink(url) => java::open_url(&url),
            Msg::LinkSong(r) => match r {
                Ok(t) => self.play_now(t),
                Err(e) => self.say(plain(&e)),
            },
            Msg::LinkArtist(r) => match r {
                Ok(name) => self.open_artist(&name),
                Err(e) => self.say(plain(&e)),
            },
            Msg::OpenDefaults => java::open_defaults(),
            Msg::OpenHeadphones => {
                self.headphone_shown.clear();
                let loading = self.headphone_index.is_empty();
                let status = if loading { crate::i18n::t("Getting the list…") } else { String::new() };
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_headphone_results(model(Vec::<SharedString>::new()));
                    app.set_headphone_status(status.into());
                });
                if loading {
                    self.spawn(|| Msg::HeadphoneIndex(nekozame_tunes_core::headphones::index()));
                }
            }
            Msg::HeadphoneIndex(r) => {
                let status = match r {
                    Ok(list) => {
                        self.headphone_index = Arc::new(list);
                        String::new()
                    }
                    Err(e) => format!("{}: {e}", crate::i18n::t("Couldn't get the list")),
                };
                self.ui(move |ui| ui.global::<App>().set_headphone_status(status.into()));
            }
            Msg::HeadphoneSearch(words) => {
                self.headphone_shown = nekozame_tunes_core::headphones::find(&self.headphone_index, &words, 60).into_iter().cloned().collect();
                let labels: Vec<SharedString> = self.headphone_shown.iter().map(|e| e.name.as_str().into()).collect();
                let by: Vec<SharedString> = self.headphone_shown.iter().map(|e| headphone_about(e.form(), &e.by).into()).collect();
                let status = if labels.is_empty() && words.trim().len() > 2 && !self.headphone_index.is_empty() { crate::i18n::t("Not in the list") } else { String::new() };
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_headphone_by_results(model(by));
                    app.set_headphone_results(model(labels));
                    app.set_headphone_status(status.into());
                });
            }
            Msg::HeadphonePick(i) => {
                if let Some(e) = self.headphone_shown.get(i).cloned() {
                    self.spawn(move || Msg::HeadphoneGot(nekozame_tunes_core::headphones::fetch(&e)));
                }
            }
            Msg::HeadphoneGot(r) => match r {
                Ok(c) => {
                    self.look.headphones_kept.retain(|k| k.name != c.name || k.by != c.by);
                    self.look.headphones_kept.insert(0, c.clone());
                    self.look.headphones = Some(c);
                    store::save(&look_file(), &self.look);
                    self.headphone_shown.clear();
                    self.ui(|ui| {
                        let app = ui.global::<App>();
                        app.set_headphone_results(model(Vec::<SharedString>::new()));
                        app.set_headphone_by_results(model(Vec::<SharedString>::new()));
                    });
                    self.show_headphones();
                }
                Err(e) => self.say(format!("{}: {e}", crate::i18n::t("Couldn't get it"))),
            },
            Msg::HeadphoneUse(i) => {
                self.look.headphones = usize::try_from(i).ok().and_then(|i| self.look.headphones_kept.get(i).cloned());
                store::save(&look_file(), &self.look);
                self.show_headphones();
            }
            Msg::HeadphoneForget(i) => {
                if i < self.look.headphones_kept.len() {
                    let gone = self.look.headphones_kept.remove(i);
                    if self.look.headphones.as_ref() == Some(&gone) {
                        self.look.headphones = None;
                    }
                    store::save(&look_file(), &self.look);
                    self.show_headphones();
                }
            }
            Msg::ScrobbleLogin(kind, a, b) => {
                use nekozame_tunes_core::scrobble;
                self.ui(|ui| ui.global::<App>().set_scrobble_error("".into()));
                self.spawn(move || {
                    let r = if kind == "listenbrainz" {
                        scrobble::lb_user(&a).map(|name| (name, a.trim().to_string()))
                    } else if kind == "lastfm" {
                        // (the password, the app's key and its secret, a line each)
                        let mut parts = b.split('\n');
                        let (password, key, secret) = (parts.next().unwrap_or(""), parts.next().unwrap_or("").trim(), parts.next().unwrap_or("").trim());
                        if key.is_empty() || secret.is_empty() {
                            Err("Last.fm needs your API key and secret".to_string())
                        } else {
                            scrobble::fm_login(&scrobble::Fm::last(key, secret), &a, password).map(|session| (a.trim().to_string(), format!("{session}\n{key}\n{secret}")))
                        }
                    } else {
                        scrobble::fm_login(&scrobble::Fm::libre(), &a, &b).map(|key| (a.trim().to_string(), key))
                    };
                    Msg::ScrobbleIn(kind, r)
                });
            }
            Msg::ScrobbleIn(kind, r) => match r {
                Ok((name, secret)) => {
                    if kind == "listenbrainz" {
                        self.scrobbling.lb_name = name;
                        self.scrobbling.lb_token = secret;
                    } else if kind == "lastfm" {
                        let mut parts = secret.split('\n').map(str::to_string);
                        self.scrobbling.last_user = name;
                        self.scrobbling.last_session = parts.next().unwrap_or_default();
                        self.scrobbling.last_key = parts.next().unwrap_or_default();
                        self.scrobbling.last_secret = parts.next().unwrap_or_default();
                    } else {
                        self.scrobbling.libre_user = name;
                        self.scrobbling.libre_key = secret;
                    }
                    self.scrobbling.keep();
                    self.show_scrobbling();
                    self.ui(|ui| ui.global::<App>().set_scrobble_form("".into()));
                }
                Err(e) => {
                    let e = plain(&e);
                    self.ui(move |ui| ui.global::<App>().set_scrobble_error(e.into()));
                }
            },
            Msg::ScrobbleLogout(kind) => {
                if kind == "listenbrainz" {
                    self.scrobbling.lb_name.clear();
                    self.scrobbling.lb_token.clear();
                } else if kind == "lastfm" {
                    self.scrobbling.last_user.clear();
                    self.scrobbling.last_session.clear();
                } else {
                    self.scrobbling.libre_user.clear();
                    self.scrobbling.libre_key.clear();
                }
                self.scrobbling.keep();
                self.show_scrobbling();
            }
            Msg::SpaceMoving(what, v) => {
                let mut sp = self.look.space.clone();
                match what {
                    2 => sp.amount = v.clamp(0.0, 1.0),
                    11 => sp.pre = v.clamp(0.0, 1.0),
                    12 => sp.post = v.clamp(0.0, 1.0),
                    _ => sp.distance = v.clamp(0.0, 1.0),
                }
                crate::engine::set_space(Some(sp));
            }
            Msg::SetSpace(what, v) => {
                let sp = &mut self.look.space;
                match what {
                    0 => {
                        sp.kind = v as u8;
                        sp.preset = 0;
                    }
                    1 => sp.preset = v as usize,
                    2 => sp.amount = v.clamp(0.0, 1.0),
                    // (the sliders go 0 to 1: the size 0.5 to 2 times, the decay 0.3 to 3)
                    3 => sp.size = 0.5 * 4f32.powf(v.clamp(0.0, 1.0)),
                    4 => sp.decay = 0.3 * 10f32.powf(v.clamp(0.0, 1.0)),
                    // (the PlayStation's four: the feedback and the damping go both ways)
                    6 => sp.fb = (v * 2.0 - 1.0).clamp(-1.0, 1.0),
                    7 => sp.damp = (v * 2.0 - 1.0).clamp(-1.0, 1.0),
                    8 => sp.cross = v.clamp(0.0, 1.0),
                    10 => sp.comb = v.clamp(0.0, 1.0),
                    11 => sp.pre = v.clamp(0.0, 1.0),
                    12 => sp.post = v.clamp(0.0, 1.0),
                    13 => sp.rate = [0, 44100, 32000, 22050, 11025][(v as usize).min(4)],
                    14 => sp.smooth = v != 0.0,
                    15 => sp.input = (v as u8).min(4),
                    // (every knob back where it started; the room picked stays)
                    9 => *sp = nekozame_tunes_core::space::Set { kind: sp.kind, preset: sp.preset, ..Default::default() },
                    _ => sp.distance = v.clamp(0.0, 1.0),
                }
                store::save(&look_file(), &self.look);
                self.show_space();
            }
            Msg::TagsFind(title, artist) => {
                let looking = crate::i18n::t("Asking MusicBrainz…");
                self.ui(move |ui| ui.global::<App>().set_tags_status(looking.into()));
                self.spawn(move || Msg::TagsFound(mb::candidates(&title, &artist)));
            }
            Msg::TagsFound(r) => {
                let (found, status) = match r {
                    Ok(f) if f.is_empty() => (f, crate::i18n::t("MusicBrainz doesn't know it")),
                    Ok(f) => (f, String::new()),
                    Err(e) => (Vec::new(), plain(&e)),
                };
                let names: Vec<SharedString> = found.iter().map(|f| format!("{} · {}", f.title, f.artist).into()).collect();
                let about: Vec<SharedString> = found.iter().map(|f| if f.year.is_empty() { f.album.clone() } else { format!("{} · {}", f.album, f.year) }.into()).collect();
                self.tags_found = found;
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_tags_found(model(names));
                    app.set_tags_found_about(model(about));
                    app.set_tags_status(status.into());
                });
            }
            Msg::TagsPick(i) => {
                if let Some(f) = self.tags_found.get(i).cloned() {
                    self.tags_picked = Some(f.clone());
                    self.tags_found.clear();
                    self.ui(move |ui| {
                        let app = ui.global::<App>();
                        app.set_tags_title(f.title.into());
                        app.set_tags_artist(f.artist.into());
                        app.set_tags_album(f.album.into());
                        app.set_tags_year(f.year.into());
                        app.set_tags_found(model(Vec::<SharedString>::new()));
                        app.set_tags_found_about(model(Vec::<SharedString>::new()));
                        // (the fields are filled anew)
                        app.set_tags_serial(app.get_tags_serial() + 1);
                    });
                }
            }
            Msg::TagsSave(into_file, all) => {
                let Some(t) = self.tags_of.clone() else { return };
                let Some(path) = t.path.clone() else { return };
                let mut parts = all.split('\u{1f}').map(|s| s.trim().to_string());
                let mut e = crate::tags::Edit { title: parts.next().unwrap_or_default(), artist: parts.next().unwrap_or_default(), album: parts.next().unwrap_or_default(), year: parts.next().unwrap_or_default(), ..Default::default() };
                if e.title.is_empty() {
                    e.title = t.title.clone();
                }
                // (MusicBrainz's ids go with what was picked there, while it's still that album)
                if let Some(f) = self.tags_picked.as_ref().filter(|f| f.album == e.album) {
                    e.recording = f.recording.clone();
                    e.release = f.release.clone();
                }
                if !into_file {
                    crate::tags::keep(&path, &e);
                    self.tags_done(&path, &e);
                    self.say("Kept in the app");
                    return;
                }
                let saving = crate::i18n::t("Writing into the file…");
                self.ui(move |ui| ui.global::<App>().set_tags_status(saving.into()));
                self.spawn(move || {
                    // the album's cover from the Cover Art Archive, when MusicBrainz gave the album
                    let cover = Some(e.release.clone()).filter(|r| !r.is_empty()).and_then(|r| ureq::get(&format!("https://coverartarchive.org/release/{r}/front-500")).call().ok()).and_then(|mut r| r.body_mut().with_config().limit(8 << 20).read_to_vec().ok());
                    let r = crate::tags::write(Path::new(&path), &e, cover.as_deref());
                    Msg::TagsWritten(e, r)
                });
            }
            Msg::TagsWritten(e, r) => {
                let Some(path) = self.tags_of.as_ref().and_then(|t| t.path.clone()) else { return };
                match r {
                    Ok(()) => {
                        crate::tags::forget(&path);
                        self.tags_done(&path, &e);
                        self.say("Written into the file");
                    }
                    // Android's own question, then once more
                    Err(why) if why == "denied" && self.tags_waiting.is_none() && java::ask_write(&path) => {
                        self.tags_waiting = Some(e);
                    }
                    Err(why) => {
                        self.tags_waiting = None;
                        if why == "denied" {
                            crate::tags::keep(&path, &e);
                            self.tags_done(&path, &e);
                            self.say("Android doesn't let the app change this file. It's kept in the app instead.");
                        } else {
                            let why = plain(&why);
                            self.ui(move |ui| ui.global::<App>().set_tags_status(why.into()));
                        }
                    }
                }
            }
            Msg::OpenStorage => {
                self.spawn(|| Msg::Storage(storage_parts()));
            }
            Msg::Storage(parts) => {
                // (the app itself isn't among them: Android's own page says that)
                let total: u64 = parts.iter().map(|p| p.1).sum();
                let names: Vec<SharedString> = parts.iter().map(|p| crate::i18n::t(p.0).into()).collect();
                let sizes: Vec<SharedString> = parts.iter().map(|p| size_words(p.1).into()).collect();
                let clearable: Vec<bool> = parts.iter().map(|p| p.2 && p.1 > 0).collect();
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_storage_total(size_words(total).into());
                    app.set_storage_names(model(names));
                    app.set_storage_sizes(model(sizes));
                    app.set_storage_clearable(model(clearable));
                });
            }
            Msg::ClearStorage(i) => {
                let state = store::state_dir();
                match i {
                    1 => {
                        let _ = std::fs::remove_dir_all(crate::milk::presets_dir());
                        let _ = std::fs::remove_file(crate::milk::pack_file());
                        let _ = std::fs::remove_dir_all(store::data_dir().join("milkdrop-textures"));
                    }
                    2 => {
                        let _ = std::fs::remove_dir_all(state.join("waves"));
                    }
                    3 => {
                        for f in LOOKED_UP {
                            let _ = std::fs::remove_file(state.join(f));
                        }
                    }
                    4 => java::trim_web(),
                    _ => {}
                }
                self.spawn(|| Msg::Storage(storage_parts()));
            }
            Msg::NowAi(n, id, yes) => {
                if yes {
                    self.ai_songs.insert(id);
                }
                if n == self.play {
                    self.ui(move |ui| ui.global::<App>().set_now_ai(yes));
                }
            }
            Msg::SetMulti(on) => {
                self.look.multi = on;
                store::save(&look_file(), &self.look);
                crate::engine::set_multi(on);
                self.ui(move |ui| ui.global::<App>().set_multi(on));
            }
            Msg::SetSurround(on) => {
                self.look.surround = on;
                store::save(&look_file(), &self.look);
                crate::engine::set_surround(if on { 1.0 } else { 0.0 });
                self.ui(move |ui| ui.global::<App>().set_surround(on));
            }
            Msg::BalanceMoving(v) => {
                let v = if v.abs() < 0.005 { 0.0 } else { v.clamp(-1.0, 1.0) };
                java::set_balance(v);
                self.ui(move |ui| ui.global::<App>().set_balance(v));
            }
            Msg::SetBalance(v) => {
                // (the slider itself holds on to its middle)
                let v = if v.abs() < 0.005 { 0.0 } else { v.clamp(-1.0, 1.0) };
                self.look.balance = v;
                store::save(&look_file(), &self.look);
                java::set_balance(v);
                self.ui(move |ui| ui.global::<App>().set_balance(v));
            }
            Msg::SetMono(on) => {
                self.look.mono = on;
                store::save(&look_file(), &self.look);
                crate::engine::set_mono(on);
                self.ui(move |ui| ui.global::<App>().set_mono(on));
            }
            Msg::SetPauseForOthers(on) => {
                self.look.over_others = !on;
                store::save(&look_file(), &self.look);
                java::set_pause_for_others(on);
                self.ui(move |ui| ui.global::<App>().set_pause_for_others(on));
            }
            // every downloaded song, gone from the phone (Storage; asked twice there)
            Msg::DeleteDownloads => {
                let files: Vec<String> = self.downloads.iter().filter_map(|t| t.path.clone()).collect();
                self.spawn(move || {
                    let gone = delete_downloads(&files);
                    Msg::DownloadsDeleted(gone, files.len() - gone)
                });
            }
            Msg::DownloadsDeleted(gone, kept) => {
                self.say(if kept == 0 && gone == 1 { crate::i18n::t("1 file deleted") } else if kept == 0 { crate::i18n::tf("{} files deleted", &[&gone.to_string()]) } else { crate::i18n::tf("{} files deleted, {} couldn't be", &[&gone.to_string(), &kept.to_string()]) });
                self.load_downloads();
                self.spawn(|| Msg::Storage(storage_parts()));
            }
            Msg::SetLevelling(on) => {
                self.look.levelling = on;
                store::save(&look_file(), &self.look);
                self.gain_sent = false;
                if !on {
                    java::set_gain(0.0);
                }
                self.ui(move |ui| ui.global::<App>().set_levelling(on));
            }
            Msg::SetMaterial(b) => {
                self.look.material = b;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| {
                    ui.global::<App>().set_material(b);
                    ui.global::<crate::Theme>().set_material(b);
                });
            }
            Msg::SetInverted(b) => {
                self.look.inverted = b;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| {
                    ui.global::<App>().set_inverted(b);
                    ui.global::<crate::Theme>().set_inverted(b);
                    ui.window().request_redraw();
                });
                if self.look.skin.is_some() {
                    self.wear_skin();
                }
            }
            Msg::SetColours(c) => {
                self.look.colours = c;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| {
                    ui.global::<App>().set_colours(c);
                    ui.global::<crate::Theme>().set_colours(c);
                });
                if self.look.skin.is_some() {
                    self.wear_skin();
                }
            }
            Msg::SetTransparency(v) => {
                self.look.transparency = v.clamp(0.0, 1.0);
                store::save(&look_file(), &self.look);
                let v = self.look.transparency;
                self.ui(move |ui| {
                    ui.global::<App>().set_transparency(v);
                    ui.global::<crate::Theme>().set_glass_alpha(glass_alpha(v));
                });
            }
            Msg::MilkFav => {
                let preset = crate::milk::now();
                if !preset.is_empty() {
                    let name = crate::milk::name(&preset);
                    if let Some(i) = self.look.milk_favs.iter().position(|f| *f == preset) {
                        self.look.milk_favs.remove(i);
                        self.say(crate::i18n::tf("Removed from favourite presets: {}", &[&name]));
                    } else {
                        self.look.milk_favs.push(preset);
                        self.say(crate::i18n::tf("Favourite preset: {}", &[&name]));
                    }
                    self.milk_favs_changed();
                }
            }
            Msg::MilkNext => crate::milk::WISH.lock().unwrap().next = true,
            // a Winamp skin's visualizer wanted: MilkDrop's presets, the first time
            Msg::SkinVis => {
                if !crate::milk::ready() {
                    self.say("Getting MilkDrop's presets…");
                    self.spawn(|| Msg::MilkReady(crate::milk::fetch()));
                }
            }
            // (as the song's menu does it)
            Msg::PlayingToPlaylist => {
                self.menu = Some(Target::Playing);
                self.menu_pick(3);
            }
            Msg::SetYtHistory(b) => {
                self.look.yt_history = b;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| ui.global::<App>().set_yt_history(b));
            }
            Msg::OpenStats => {
                self.ui(|ui| ui.global::<App>().set_stats_open(true));
                let _ = self.tx.send(Msg::StatsPeriod(self.stats_period));
            }
            // 0 the last 30 days, 1 the last 12 months, 2 all there is
            Msg::StatsPeriod(i) => {
                self.stats_period = i;
                let since = match i {
                    0 => now().saturating_sub(30 * 86400),
                    1 => now().saturating_sub(365 * 86400),
                    _ => 0,
                };
                self.spawn(move || Msg::StatsMade(i, crate::stats::make(since)));
            }
            Msg::StatsMade(i, st) => {
                if i == self.stats_period {
                    let line = |l: crate::stats::Line| crate::StatLine { name: l.name.into(), sub: l.sub.into(), value: l.value.into() };
                    let tile = |name: &str, n: String| crate::StatLine { name: crate::i18n::t(name).into(), sub: "".into(), value: n.into() };
                    let tiles = vec![tile("Minutes", st.minutes.to_string()), tile("Plays", st.plays.to_string()), tile("Songs", st.songs.to_string()), tile("Artists", st.artists_all.to_string())];
                    let (artists, songs, albums): (Vec<_>, Vec<_>, Vec<_>) = (st.artists.into_iter().map(line).collect(), st.top_songs.into_iter().map(line).collect(), st.albums.into_iter().map(line).collect());
                    let empty = st.plays == 0;
                    self.ui(move |ui| {
                        let app = ui.global::<App>();
                        app.set_stats_period(i);
                        app.set_stats_empty(empty);
                        app.set_stats_tiles(model(tiles));
                        app.set_stats_artists(model(artists));
                        app.set_stats_songs(model(songs));
                        app.set_stats_albums(model(albums));
                    });
                }
            }
            Msg::NowGenres(key, genres) => {
                if self.current().map(|t| t.key()) == Some(key.clone()) {
                    let g = genres.clone();
                    self.ui(move |ui| {
                        let list: Vec<SharedString> = g.split(", ").filter(|x| !x.is_empty()).map(|x| x.into()).collect();
                        ui.global::<App>().set_now_genre_list(model(list));
                        ui.global::<App>().set_now_genres(g.into());
                    });
                }
                self.now_genres = (key, genres);
            }
            Msg::Unhide(i) => {
                if i < self.hidden.len() {
                    self.hidden.remove(i);
                    self.hidden_changed();
                }
            }
            // the attempt at less AI music: which of its settings (0 what's done, 1 YouTube's
            // label, 2 made in bulk, 3 how many a year, 4 MusicBrainz's tag, 5 nothing known,
            // 6 on MusicBrainz, 7 own pages, 8 music before 2023), and its value
            Msg::SetUnknown(i) => {
                let (what, v) = (i / 1000, i % 1000);
                let r = &mut self.look.ai;
                match what {
                    0 => r.action = v.clamp(0, 2) as u8,
                    1 => r.by_youtube = v != 0,
                    2 => r.by_mass = v != 0,
                    3 => r.mass = v.max(1) as u32,
                    4 => r.by_tag = v != 0,
                    5 => r.by_nothing = v != 0,
                    6 => r.trust_musicbrainz = v != 0,
                    7 => r.trust_pages = v != 0,
                    _ => r.trust_before = v != 0,
                }
                self.look.unknown_artists = self.look.ai.action as i32;
                store::save(&look_file(), &self.look);
                self.show_ai();
                self.judge();
                self.ask_unknown();
                self.sort_unknown();
                self.show_results();
            }
            Msg::AiSongs(n, ids) => {
                self.ai_songs.extend(ids);
                if n == self.searches as u64 {
                    self.sort_unknown();
                    self.show_results();
                }
            }
            // the artists of this search MusicBrainz doesn't know: its results put in order
            Msg::Unknown(n, found) => {
                self.signs.extend(found);
                self.judge();
                if n == self.searches as u64 {
                    self.sort_unknown();
                    self.show_results();
                }
            }
            // the year so far, a page at a time
            Msg::OpenRewind => {
                let (year, since) = crate::stats::year(now());
                self.spawn(move || Msg::RewindMade(year, crate::stats::make(since)));
            }
            Msg::RewindMade(year, st) => {
                let line = |l: crate::stats::Line| crate::StatLine { name: l.name.into(), sub: l.sub.into(), value: l.value.into() };
                let hours = if st.minutes >= 120 { crate::i18n::tf("{} hours", &[&(st.minutes / 60).to_string()]) } else { crate::i18n::tf("{} minutes", &[&st.minutes.to_string()]) };
                let counts = crate::i18n::tf("{} plays, {} songs, {} artists", &[&st.plays.to_string(), &st.songs.to_string(), &st.artists_all.to_string()]);
                let (artists, songs, albums): (Vec<_>, Vec<_>, Vec<_>) = (st.artists.into_iter().take(5).map(line).collect(), st.top_songs.into_iter().take(5).map(line).collect(), st.albums.into_iter().take(5).map(line).collect());
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_rewind_year(year.to_string().into());
                    app.set_rewind_time(hours.into());
                    app.set_rewind_counts(counts.into());
                    app.set_rewind_artists(model(artists));
                    app.set_rewind_songs(model(songs));
                    app.set_rewind_albums(model(albums));
                    app.set_rewind_at(0);
                    app.set_rewind_open(true);
                });
            }
            // mono is Android's own to give (every app's sound at once): its settings opened
            Msg::OpenMono => java::open_accessibility(),
            // the lyrics a little later or sooner (0: as they say), kept for this song
            Msg::LyricNudge(by) => {
                if let Some(key) = self.current().map(|t| t.key()) {
                    self.lyric_later = if by == 0.0 { 0.0 } else { ((self.lyric_later + by as f64) * 10.0).round() / 10.0 };
                    let mut k = lyrics::kept(&key).unwrap_or_default();
                    k.later = self.lyric_later;
                    lyrics::keep(&key, &k);
                    self.show_lyric_later();
                }
            }
            // the other lyrics there are for this song, to choose from
            Msg::LyricOthers => {
                if let Some(t) = self.current().cloned().filter(|t| t.kind.is_none()) {
                    let n = self.play;
                    self.lyric_others.clear();
                    let looking = crate::i18n::t("Looking for other lyrics…");
                    self.ui(move |ui| {
                        let app = ui.global::<App>();
                        app.set_lyric_choices(model(Vec::<SharedString>::new()));
                        app.set_lyric_looking(looking.into());
                        app.set_lyric_choices_open(true);
                    });
                    self.spawn(move || Msg::LyricOthersFound(n, lyrics::others(&t)));
                }
            }
            Msg::LyricOthersFound(n, found) => {
                if n == self.play {
                    let labels: Vec<SharedString> = found.iter().map(|f| f.0.as_str().into()).collect();
                    let none = if found.is_empty() { crate::i18n::t("No other lyrics found") } else { String::new() };
                    self.lyric_others = found;
                    self.ui(move |ui| {
                        let app = ui.global::<App>();
                        app.set_lyric_choices(model(labels));
                        app.set_lyric_looking(none.into());
                    });
                }
            }
            // one of them chosen (kept for this song), or (less than nothing) the best match again
            Msg::LyricChoose(i) => {
                if let Some(t) = self.current().cloned() {
                    let key = t.key();
                    let mut k = lyrics::kept(&key).unwrap_or_default();
                    match usize::try_from(i).ok().and_then(|i| self.lyric_others.get(i)) {
                        Some((_, l)) => {
                            k.lyrics = Some(l.clone());
                            lyrics::keep(&key, &k);
                            self.lyrics = Some(l.clone());
                            self.lyric_at = -1;
                            self.show_lyrics();
                        }
                        None => {
                            k.lyrics = None;
                            lyrics::keep(&key, &k);
                            let (tx, n) = (self.tx.clone(), self.play);
                            std::thread::spawn(move || {
                                let _ = tx.send(Msg::Lyrics(n, lyrics::fetch(&t)));
                            });
                        }
                    }
                }
            }
            // looking around from the player's top line: "genre:shoegaze", "year:1991", or both
            Msg::Explore(q) => {
                if !(0..=2).contains(&self.kind) {
                    self.kind = 0;
                    self.want = 0;
                    self.kind_ui();
                }
                self.ui(|ui| {
                    ui.global::<App>().set_sheet_open(false);
                    ui.global::<App>().set_queue_open(false);
                });
                let _ = self.tx.send(Msg::SetTab(1));
                let _ = self.tx.send(Msg::Search(q));
            }
            Msg::PlayingAlbum => {
                self.menu = Some(Target::Playing);
                self.menu_pick(5);
            }
            Msg::OpenPresets => {
                self.ui(|ui| ui.global::<App>().set_presets_open(true));
                if self.presets_all.is_empty() {
                    self.spawn(|| Msg::PresetsListed(crate::milk::all()));
                }
                self.show_presets();
            }
            Msg::PresetsListed(all) => {
                self.presets_all = all;
                self.show_presets();
            }
            Msg::PresetSearch(q) => {
                self.preset_query = q;
                self.show_presets();
            }
            Msg::PresetTab(i) => {
                self.preset_tab = i;
                self.show_presets();
            }
            Msg::PresetPick(i) => {
                if let Some(p) = self.presets_shown.get(i) {
                    crate::milk::WISH.lock().unwrap().show = Some(p.clone());
                    // (shown as the one on at once: MilkDrop takes it at its next frame)
                    *crate::milk::NOW.lock().unwrap() = p.clone();
                    self.show_presets();
                }
            }
            Msg::PresetHeart(i) => {
                if let Some(p) = self.presets_shown.get(i).cloned() {
                    match self.look.milk_favs.iter().position(|f| *f == p) {
                        Some(at) => {
                            self.look.milk_favs.remove(at);
                        }
                        None => self.look.milk_favs.push(p),
                    }
                    self.milk_favs_changed();
                    self.show_presets();
                }
            }
            Msg::MilkOnly(b) => {
                self.look.milk_only = b;
                self.milk_favs_changed();
            }
            Msg::MilkShow(i) => {
                if let Some(f) = self.look.milk_favs.get(i) {
                    crate::milk::WISH.lock().unwrap().show = Some(f.clone());
                }
            }
            Msg::MilkUnfav(i) => {
                if i < self.look.milk_favs.len() {
                    self.look.milk_favs.remove(i);
                    self.milk_favs_changed();
                }
            }
            Msg::OpenSkins => {
                self.ui(|ui| ui.global::<App>().set_skins_open(true));
                self.list_skins();
                if self.museum.is_empty() {
                    let _ = self.tx.send(Msg::MuseumSearch(self.museum_query.clone()));
                }
            }
            Msg::SkinsKept(v) => {
                self.skins = v;
                self.show_skins();
            }
            // off: the app's own look again (the skin remembered); on: the one last worn, or any
            // kept, or the skins' page when there's none yet
            Msg::SkinToggle(on) => {
                if !on {
                    if self.look.skin.is_some() {
                        self.look.skin_last = self.look.skin.take();
                    }
                } else if self.look.skin.is_none() {
                    let kept = skin::kept();
                    self.look.skin = self.look.skin_last.clone().filter(|s| kept.contains(s)).or_else(|| kept.first().cloned());
                    if self.look.skin.is_none() {
                        let _ = self.tx.send(Msg::OpenSkins);
                    }
                }
                store::save(&look_file(), &self.look);
                self.wear_skin();
                self.show_skins();
            }
            Msg::SkinPick(i) => {
                if self.look.skin.is_some() {
                    self.look.skin_last = self.look.skin.clone();
                }
                self.look.skin = usize::try_from(i).ok().and_then(|i| self.skins.get(i)).map(|s| s.0.clone());
                store::save(&look_file(), &self.look);
                self.wear_skin();
                self.show_skins();
            }
            Msg::SkinDelete(i) => {
                if let Some((name, _)) = self.skins.get(i).cloned() {
                    let _ = std::fs::remove_file(skin::dir().join(&name));
                    self.skins.remove(i);
                    if self.look.skin.as_deref() == Some(name.as_str()) {
                        self.look.skin = None;
                        store::save(&look_file(), &self.look);
                        self.wear_skin();
                    }
                    self.show_skins();
                }
            }
            Msg::SkinFile => java::pick_skin(),
            Msg::SkinKept(r) => match r {
                Ok(name) => {
                    self.say(crate::i18n::tf("Skin on: {}", &[name.trim_end_matches(".wsz")]));
                    self.look.skin = Some(name);
                    store::save(&look_file(), &self.look);
                    self.wear_skin();
                    self.list_skins();
                }
                Err(e) => self.say(crate::i18n::t(&e)),
            },
            Msg::SkinLoaded(name, r) => {
                if self.look.skin.as_deref() == Some(name.as_str()) {
                    match r {
                        Ok(s) => self.ui(move |ui| skin::set(&ui, Some(*s))),
                        Err(e) => {
                            self.say(crate::i18n::t(&e));
                            self.look.skin = None;
                            store::save(&look_file(), &self.look);
                            self.wear_skin();
                            self.show_skins();
                        }
                    }
                }
            }
            Msg::MuseumSearch(q) => {
                self.museum_asked += 1;
                self.museum_query = q.clone();
                self.museum.clear();
                self.museum_given = 0;
                self.museum_more = false;
                self.show_skins();
                self.ui(|ui| ui.global::<App>().set_museum_busy(true));
                let asked = self.museum_asked;
                self.spawn(move || Msg::MuseumListed(asked, skin::museum(&q, 0)));
            }
            Msg::MuseumMore => {
                self.ui(|ui| ui.global::<App>().set_museum_busy(true));
                let (asked, q, from) = (self.museum_asked, self.museum_query.clone(), self.museum_given);
                self.spawn(move || Msg::MuseumListed(asked, skin::museum(&q, from)));
            }
            Msg::MuseumListed(asked, r) => {
                if asked == self.museum_asked {
                    self.ui(|ui| ui.global::<App>().set_museum_busy(false));
                    match r {
                        Ok((list, given)) => {
                            let from = self.museum.len();
                            self.museum_given += given;
                            self.museum_more = given >= 40;
                            // their pictures, four at a time
                            let wanted: Vec<(usize, String)> = list.iter().enumerate().map(|(i, s)| (from + i, s.shot.clone())).collect();
                            self.museum.extend(list.into_iter().map(|s| (s, None)));
                            for part in 0..4 {
                                let mine: Vec<(usize, String)> = wanted.iter().skip(part).step_by(4).cloned().collect();
                                let tx = self.tx.clone();
                                std::thread::spawn(move || {
                                    for (i, url) in mine {
                                        if let Some(p) = crate::home::picture(&url) {
                                            let _ = tx.send(Msg::MuseumPic(asked, i, p));
                                        }
                                    }
                                });
                            }
                        }
                        Err(e) => {
                            log::info!("skins: {e}");
                            self.say("The Winamp Skin Museum didn't answer");
                        }
                    }
                    self.show_skins();
                }
            }
            Msg::MuseumPic(asked, i, p) => {
                if asked == self.museum_asked
                    && let Some(m) = self.museum.get_mut(i)
                {
                    m.1 = Some(p.clone());
                    self.ui(move |ui| {
                        use slint::Model;
                        let m = ui.global::<App>().get_museum();
                        if let Some(mut row) = m.row_data(i) {
                            row.image = slint::Image::from_rgba8(p);
                            row.has_image = true;
                            m.set_row_data(i, row);
                        }
                    });
                }
            }
            Msg::MuseumGet(i) => {
                if let Some((s, _)) = self.museum.get(i).cloned() {
                    self.say(crate::i18n::tf("Downloading {}…", &[&s.name]));
                    self.spawn(move || Msg::SkinKept(skin::fetch(&s).map_err(|e| if e == "Not a Winamp skin" { e } else { "The skin couldn't be fetched".to_string() })));
                }
            }
            Msg::PickPicture => java::pick_picture(),
            Msg::PickIcon => java::pick_icon(),
            // the app's own picture again: the user's is let go
            Msg::DefaultPicture => {
                let _ = std::fs::remove_file(own_picture());
                self.look.behind = 0;
                store::save(&look_file(), &self.look);
                self.ui(|ui| {
                    let app = ui.global::<App>();
                    app.set_behind(0);
                    app.set_has_own_picture(false);
                    ui.window().request_redraw();
                });
            }
            Msg::OwnPicture(pixels, picked) => match pixels {
                Some(p) => {
                    if picked {
                        self.look.behind = 2;
                        store::save(&look_file(), &self.look);
                    }
                    let behind = self.look.behind;
                    self.ui(move |ui| {
                        let app = ui.global::<App>();
                        app.set_own_picture(slint::Image::from_rgba8(p));
                        app.set_has_own_picture(true);
                        app.set_behind(behind);
                        ui.window().request_redraw();
                    });
                }
                None if picked => self.say("That picture couldn't be read"),
                None => {}
            },
            // (the user's own picture, with none yet: Android's picker first)
            Msg::SetBehind(2) if !own_picture().exists() => java::pick_picture(),
            Msg::SetBehind(i) => {
                self.look.behind = i;
                store::save(&look_file(), &self.look);
                self.ui(move |ui| {
                    ui.global::<App>().set_behind(i);
                    ui.window().request_redraw();
                });
            }
            Msg::SetCrossfade(secs) => {
                self.look.crossfade = secs;
                store::save(&look_file(), &self.look);
                java::set_crossfade(secs * 1000);
                self.ui(move |ui| ui.global::<App>().set_crossfade(secs));
            }
            Msg::Preloaded(n, i, key, r) => {
                if n != self.play || self.preload_asked.as_ref() != Some(&(i, key.clone())) {
                    if let Ok((_, Some(s))) = r {
                        s.stop();
                    }
                    return;
                }
                match r {
                    Ok((url, spectrum)) => {
                        if let Some(t) = self.queue.get(i) {
                            let gain = if self.look.levelling { spectrum.as_ref().and_then(|s| s.loudness()).map(gain_for).unwrap_or(0.0) } else { 0.0 };
                            self.preload_gain_sent = gain != 0.0 || !self.look.levelling;
                            java::preload(&url, &t.title, &t.artist, &t.album, gain);
                            self.preloaded = Some((i, key, spectrum));
                        }
                    }
                    Err(e) => log::info!("not got ready ahead: {e}"),
                }
            }
            Msg::SkipFailed(n, skip, on) => {
                if n == self.play {
                    if !on {
                        self.say("No connection");
                    } else if skip {
                        self.next();
                    }
                }
            }
            Msg::HomeStatus(why) => self.ui(move |ui| ui.global::<App>().set_home_status(why.into())),
            Msg::RetryHome => {
                self.ui(|ui| ui.global::<App>().set_home_status("".into()));
                let _ = std::fs::remove_file(store::state_dir().join("for-you-2.json"));
                self.load_for_you();
                self.load_home();
            }
            Msg::ForgetLearned => {
                self.forget_learned();
            }
            Msg::QueueAll(r, next) => match r {
                Ok(songs) => self.queue_all(songs, next),
                Err(e) => self.say(e),
            },
            Msg::Stream(n, r) => {
                if n != self.play {
                    return;
                }
                match (r, self.current().cloned()) {
                    (Ok((url, spectrum)), Some(t)) => {
                        // (a new song: as it is, not stretched)
                        if self.stretch > 0.0 {
                            self.stretch = 0.0;
                            self.ui(|ui| ui.global::<App>().set_stretch(0.0));
                        }
                        self.set_spectrum(spectrum);
                        self.sounding = n;
                        self.seek_after = None;
                        self.url_on = Some(url.clone()).filter(|_| t.kind.is_none());
                        if t.kind.is_none() {
                            self.scrobble(&t, None);
                        }
                        java::play(&url, &t.title, &t.artist, &t.album, t.kind.as_deref() == Some("radio"));
                    }
                    (Err(e), _) => {
                        self.last.loading = false;
                        self.ui(|ui| ui.global::<App>().set_loading(false));
                        self.say(crate::i18n::tf("Couldn't play it: {}", &[&plain(&e)]));
                        // (said already when it's the connection)
                        self.failed(plain(&e) == crate::i18n::t("No connection"));
                    }
                    _ => {}
                }
            }
            Msg::Mended(own) => {
                let key = own.key();
                for q in self.queue.iter_mut().filter(|q| q.key() == key) {
                    q.title = own.title.clone();
                    q.artist = own.artist.clone();
                    q.album = own.album.clone();
                    q.art = own.art.clone().or(q.art.take());
                }
                if self.current().is_some_and(|t| t.key() == key) {
                    let t = self.current().cloned().unwrap();
                    java::describe(&t.title, &t.artist, &t.album);
                    store::add_history(&t, now());
                    self.show_now();
                    self.fetch_cover_again(t);
                }
                self.show_queue();
            }
            Msg::Known(n, found, fresh) => {
                if n != self.play {
                    return;
                }
                let Some(i) = self.at else { return };
                if fresh && let Some(t) = self.queue.get(i) {
                    self.mb.put(t, found.clone());
                    self.mb.save();
                }
                // a first artist MusicBrainz knows: Search's "more like it" can start
                if fresh && found.is_some() && self.more_like.is_empty() {
                    self.load_home();
                }
                if let Some(f) = found {
                    mb::apply(&mut self.queue[i], &f);
                    let t = self.queue[i].clone();
                    java::describe(&t.title, &t.artist, &t.album);
                    self.show_now();
                    self.show_queue();
                }
            }
            Msg::Cover(n, c) => {
                if n != self.play {
                    return;
                }
                match c {
                    Some(c) => {
                        java::art(&c.bytes);
                        let (pixels, accents, credit) = (c.pixels, c.accents, c.credit);
                        self.ui(move |ui| {
                            ui.global::<App>().set_cover(slint::Image::from_rgba8(pixels));
                            ui.global::<App>().set_has_cover(true);
                            ui.global::<App>().set_cover_credit(credit.into());
                            motion::accents(&ui, accents);
                        });
                    }
                    None => self.ui(|ui| {
                        ui.global::<App>().set_has_cover(false);
                        ui.global::<App>().set_cover_credit("".into());
                        motion::accents(&ui, media::PALETTE);
                    }),
                }
            }
            Msg::Lyrics(n, l) => {
                if n != self.play {
                    return;
                }
                // (what was set right by hand for this song: its own lyrics, their time)
                let kept = self.current().and_then(|t| lyrics::kept(&t.key())).unwrap_or_default();
                self.lyric_later = kept.later;
                self.show_lyric_later();
                let l = kept.lyrics.or(l);
                self.lyrics = l;
                self.lyrics_done = true;
                self.lyric_at = -1;
                self.show_lyrics();
            }
        }
    }

    /// a result as it's shown (the files' when Files is picked)
    fn shown_result(&self, i: usize) -> Option<Found> {
        if self.kind == 3 { self.local_found().get(i).cloned() } else { self.results.get(i).cloned() }
    }

    fn search(&mut self) {
        self.searches += 1;
        let n = self.searches;
        if self.kind == 3 {
            self.show_results();
            return;
        }
        // (looking around by genre or year: albums, from MusicBrainz, whatever is picked)
        if let Some((genre, year)) = Self::explore_of(&self.query) {
            self.ui(|ui| ui.global::<App>().set_busy(true));
            self.spawn(move || {
                Msg::Found(
                    n,
                    nekozame_tunes_core::tastes::albums(genre.as_deref(), year.as_deref())
                        .map(|a| a.into_iter().map(|(title, by)| Found::List { url: format!("find:{by}\u{1f}{title}"), title, by }).collect()),
                )
            });
            return;
        }
        // every source at once: YouTube Music's songs, each other source's, and the phone's
        // files, a song of each in turn (so none of them is buried under another's)
        if self.kind == 6 {
            if self.query.is_empty() {
                return;
            }
            if !self.live {
                store::add_search(&self.query);
            }
            let (q, extra) = (self.query.clone(), self.extra.clone());
            let words: Vec<String> = q.to_lowercase().split_whitespace().map(str::to_string).collect();
            let files: Vec<Found> = if self.setup.on("files") {
                self.local
                    .iter()
                    .filter(|t| {
                        let hay = format!("{} {} {}", t.title, t.artist, t.album).to_lowercase();
                        words.iter().all(|w| hay.contains(w))
                    })
                    .take(20)
                    .cloned()
                    .map(Found::Song)
                    .collect()
            } else {
                Vec::new()
            };
            self.ui(|ui| {
                ui.global::<App>().set_busy(true);
                ui.global::<App>().set_status("".into());
            });
            self.spawn(move || {
                let songs = |v: Vec<Found>| v.into_iter().filter(|f| matches!(f, Found::Song(_))).collect::<Vec<_>>();
                let mut lists: Vec<std::vec::IntoIter<Found>> = vec![files.into_iter(), songs(nekozame_tunes_core::search::search(&q, Kind::Songs).unwrap_or_default()).into_iter()];
                for src in &extra {
                    lists.push(songs(src.search(&q).unwrap_or_default()).into_iter());
                }
                // (plain YouTube's videos last in each round)
                lists.push(songs(nekozame_tunes_core::search::youtube(&q).unwrap_or_default()).into_iter());
                let mut out = Vec::new();
                loop {
                    let before = out.len();
                    for l in lists.iter_mut() {
                        out.extend(l.next());
                    }
                    if out.len() == before {
                        break;
                    }
                }
                Msg::Found(n, Ok(out))
            });
            return;
        }
        if self.kind == 7 {
            if self.query.is_empty() {
                return;
            }
            if !self.live {
                store::add_search(&self.query);
            }
            let q = self.query.clone();
            self.ui(|ui| {
                ui.global::<App>().set_busy(true);
                ui.global::<App>().set_status("".into());
            });
            self.spawn(move || Msg::Found(n, nekozame_tunes_core::search::youtube(&q)));
            return;
        }
        if self.kind >= 10 {
            let Some(src) = self.extra.get((self.kind - 10) as usize).cloned() else { return };
            let q = self.query.clone();
            self.ui(|ui| ui.global::<App>().set_busy(true));
            self.spawn(move || Msg::Found(n, src.search(&q)));
            return;
        }
        if self.kind == 5 {
            if self.query.is_empty() {
                return;
            }
            if !self.live {
            store::add_search(&self.query);
        }
            let q = self.query.clone();
            self.ui(|ui| {
                ui.global::<App>().set_busy(true);
                ui.global::<App>().set_status("".into());
            });
            self.spawn(move || Msg::ArtistsFound(n, crate::faces::search(&q, 20)));
            return;
        }
        if self.kind == 4 {
            // podcasts: nothing asked, your subscriptions; else Apple's search (or a feed's address)
            let q = self.query.clone();
            self.ui(|ui| ui.global::<App>().set_busy(true));
            self.spawn(move || {
                use nekozame_tunes_core::source::Source;
                Msg::Found(n, nekozame_tunes_core::podcast::Podcasts.search(&q))
            });
            return;
        }
        if self.query.is_empty() {
            return;
        }
        if !self.setup.on("youtube") {
            self.say("YouTube Music is off");
            return;
        }
        if !self.live {
            store::add_search(&self.query);
        }
        let (q, kind) = (self.query.clone(), self.kind);
        self.ui(|ui| {
            ui.global::<App>().set_busy(true);
            ui.global::<App>().set_status("".into());
        });
        self.spawn(move || {
            let kind = match kind {
                1 => Kind::Albums,
                2 => Kind::Playlists,
                _ => Kind::Songs,
            };
            Msg::Found(n, search::search(&q, kind))
        });
    }

    fn add(&mut self, t: Track) {
        self.learn(&t, Heard::Added);
        let title = t.title.clone();
        if let Some(u) = &mut self.unshuffled {
            u.push(t.clone());
        }
        self.queue.push(t);
        self.show_queue();
        self.say(crate::i18n::tf("Added {}", &[&title]));
    }

    /// right after the song that's on
    fn add_next(&mut self, t: Track) {
        self.learn(&t, Heard::Added);
        let title = t.title.clone();
        let i = self.at.map(|a| a + 1).unwrap_or(self.queue.len()).min(self.queue.len());
        self.queue.insert(i, t);
        self.show_queue();
        self.say(crate::i18n::tf("{} plays next", &[&title]));
    }

    /// right after the song that's on, and on now
    fn play_now(&mut self, t: Track) {
        let i = self.at.map(|a| a + 1).unwrap_or(self.queue.len()).min(self.queue.len());
        self.queue.insert(i, t);
        self.start(i);
    }

    fn replace(&mut self, tracks: Vec<Track>, i: usize) {
        if tracks.is_empty() {
            return;
        }
        self.queue = tracks;
        if self.unshuffled.is_some() {
            // shuffle stays on: the new songs shuffled, the one tapped first
            self.unshuffled = Some(self.queue.clone());
            let first = self.queue.remove(i.min(self.queue.len() - 1));
            shuffle(&mut self.queue);
            self.queue.insert(0, first);
            self.start(0);
            return;
        }
        self.start(i.min(self.queue.len() - 1));
    }

    fn remove_queue(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        let gone = self.queue.remove(i);
        if let Some(u) = &mut self.unshuffled
            && let Some(p) = u.iter().position(|t| t.key() == gone.key())
        {
            u.remove(p);
        }
        match self.at {
            Some(a) if a == i => {
                self.at = None;
                java::stop();
                if i < self.queue.len() {
                    self.start(i);
                } else {
                    self.show_now();
                }
            }
            Some(a) if a > i => self.at = Some(a - 1),
            _ => {}
        }
        self.show_queue();
    }

    /// shuffle on: the songs after the one on, in a new order; off: back as they were
    fn toggle_shuffle(&mut self) {
        match self.unshuffled.take() {
            Some(order) => {
                let now = self.current().map(|t| t.key());
                self.queue = order;
                self.at = now.and_then(|k| self.queue.iter().position(|t| t.key() == k));
            }
            None => {
                self.unshuffled = Some(self.queue.clone());
                let from = self.at.map(|a| a + 1).unwrap_or(0).min(self.queue.len());
                shuffle(&mut self.queue[from..]);
            }
        }
        let on = self.unshuffled.is_some();
        self.forget_next();
        self.show_queue();
        self.ui(move |ui| ui.global::<App>().set_shuffle(on));
    }

    fn duration(&self) -> f64 {
        // the player's own, unless it's much shorter than the source says (a joined HLS file
        // tells only its first piece's)
        let known = self.current().and_then(|t| t.duration);
        // (stretched: that many times the song's own length)
        if self.stretch > 0.0
            && let Some(k) = known
        {
            return k * self.stretch_times;
        }
        match known {
            Some(k) if self.last.duration < k * 0.9 => k,
            _ if self.last.duration > 0.0 => self.last.duration,
            _ => known.unwrap_or(0.0),
        }
    }

    /// the place after the one on: the next, or (repeating all) the first again
    fn next_place(&self) -> Option<usize> {
        let a = self.at?;
        if a + 1 < self.queue.len() {
            Some(a + 1)
        } else if self.repeat == 1 && !self.queue.is_empty() {
            Some(0)
        } else {
            None
        }
    }

    fn next(&mut self) {
        // a station: the next one in the list, round to the first
        if self.current().is_some_and(|t| t.kind.as_deref() == Some("radio")) && self.next_place().is_none() && self.queue.len() > 1 {
            self.start(0);
            return;
        }
        match self.next_place() {
            Some(i) => self.start(i),
            None => {
                java::stop();
                self.ui(|ui| ui.global::<App>().set_playing(false));
            }
        }
    }

    /// the song ended by itself: again (repeat one), the sleep timer's stop, or the next
    fn ended(&mut self) {
        self.learn_end(true);
        if matches!(self.sleep, Some(Sleep::EndOfSong)) {
            self.sleep = None;
            self.ui(|ui| ui.global::<App>().set_sleep_text("".into()));
            // stopped where it is; play starts this song again
            java::stop();
            self.last = java::State::default();
            self.ui(|ui| ui.global::<App>().set_playing(false));
            return;
        }
        if self.repeat == 2
            && let Some(a) = self.at
        {
            self.start(a);
            return;
        }
        self.next();
    }

    fn prev(&mut self) {
        // a station: the one before (it has no start to go back to)
        if self.current().is_some_and(|t| t.kind.as_deref() == Some("radio")) {
            match self.at {
                Some(a) if a > 0 => self.start(a - 1),
                _ if self.queue.len() > 1 => self.start(self.queue.len() - 1),
                _ => {}
            }
            return;
        }
        if self.last.position > 3.0 {
            java::seek(0.0);
        } else if let Some(a) = self.at.filter(|a| *a > 0) {
            self.start(a - 1);
        } else {
            java::seek(0.0);
        }
    }

    /// how a song's audio is got: its address for Android's player and its sound for the
    /// waveform and MilkDrop (a station's is its own way, in start)
    fn resolver(&self, t: &Track) -> Option<Box<dyn FnOnce() -> Result<(String, Option<Arc<Spectrum>>), String> + Send>> {
        // (downloaded: its file, not the stream, when it's still there)
        if let Some(path) = downloaded(t).filter(|p| Path::new(p).exists()) {
            return Some(Box::new(move || Ok((path.clone(), viz::from_file(&path)))));
        }
        let server = t.item.as_deref().and_then(|i| sources::owner(&self.extra, i)).cloned();
        if let Some(src) = server {
            let tt = t.clone();
            return Some(Box::new(move || src.stream(&tt).map(|u| with_spectrum(&u)).ok_or_else(|| "it has no audio Android can play".to_string())));
        }
        if let Some(id) = t.yt.clone() {
            return Some(Box::new(move || yt::stream(&id).map(|(url, audio)| (url, audio.map(viz::from_audio)))));
        }
        let src = t.source()?;
        if crate::pages::is_bandcamp_song(&src) {
            return Some(Box::new(move || crate::pages::bandcamp_stream(&src).map(|u| with_spectrum(&u))));
        }
        if src.starts_with("http") {
            return Some(Box::new(move || Ok(with_spectrum(&src))));
        }
        Some(Box::new(move || Ok((src.clone(), viz::from_file(&src)))))
    }

    /// the queue's song i, on: its audio found, its cover, what MusicBrainz knows, its lyrics
    fn start(&mut self, i: usize) {
        // (a song kept from before with YouTube Music's play count as its album: it has none)
        if let Some(q) = self.queue.get_mut(i).filter(|q| nekozame_tunes_core::track::is_play_count(&q.album)) {
            q.album.clear();
        }
        let Some(t) = self.queue.get(i).cloned() else { return };
        if self.at.is_some() && self.at != Some(i) {
            self.learn_end(false);
        }
        self.forget_next();
        self.begin(i);
        let n = self.play;
        let live = t.kind.as_deref() == Some("radio");
        if live {
            self.set_spectrum(None);
            let Some(src) = t.source() else { return };
            // the station through the proxy: the player and the visualizer hear the same bytes
            self.spawn(move || {
                let url = media::station(&src);
                // a station that doesn't answer: said at once, not after Android's player
                // has tried for a minute
                if !answers(&url) {
                    return Msg::Stream(n, Err(crate::i18n::t("the station doesn't answer")));
                }
                Msg::Stream(n, Ok(match crate::proxy::serve_live(&url) {
                    Some((local, l)) => (local, Some(viz::from_live(l))),
                    None => (url, None),
                }))
            });
            return;
        }
        match self.resolver(&t) {
            Some(get) => {
                self.set_spectrum(None);
                self.spawn(move || Msg::Stream(n, get()));
            }
            None => {
                self.say("Can't play this one here");
                self.ui(|ui| ui.global::<App>().set_loading(false));
            }
        }
    }

    /// a song on now (asked for, or come on by itself after the one before): what's shown, and
    /// what it really is, its cover and lyrics, fetched
    fn begin(&mut self, i: usize) {
        let Some(t) = self.queue.get(i).cloned() else { return };
        self.mend(&t);
        self.ui(|ui| ui.global::<App>().set_now_ai(false));
        if let Some(id) = t.yt.clone().filter(|_| self.look.ai.action != 0 && self.look.ai.by_youtube) {
            let (tx, n) = (self.tx.clone(), self.play + 1);
            std::thread::spawn(move || {
                if let Some(yes) = nekozame_tunes_core::human::youtube_says_ai(&id) {
                    let _ = tx.send(Msg::NowAi(n, id, yes));
                }
            });
        }
        self.at = Some(i);
        self.play += 1;
        let n = self.play;
        self.lyrics = None;
        self.lyrics_done = false;
        self.lyric_at = -1;
        self.wave_blocks = 0;
        self.gain_sent = false;
        self.learned = false;
        self.on_air = String::new();
        self.ui(|ui| ui.global::<App>().set_on_air(false));
        // played again soon after it was last on
        if store::history().iter().take(20).any(|p| p.track.key() == t.key() && now().saturating_sub(p.at) < 3600) {
            self.learn(&t, Heard::Replayed);
        }
        self.started_at = now();
        self.last = java::State { loading: true, ..Default::default() };
        self.loading_since = Some(Instant::now());
        store::add_history(&t, now());
        self.show_now();
        self.show_queue();
        self.show_lyrics();
        self.show_results();
        // (the station on marked, or none)
        self.show_stations();
        let cached_wave = wave_cache(&t);
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_loading(true);
            app.set_has_cover(false);
            app.set_position(0.0);
            app.set_pos_text("0:00".into());
            app.set_dur_text("".into());
            app.set_left_text("".into());
            app.set_wave(model(cached_wave));
        });
        self.fetch_meta(t, n);
    }

    /// what a song really is (MusicBrainz), then its cover and lyrics (a station's own picture,
    /// no lyrics), for the song started n
    fn fetch_meta(&self, t: Track, n: u64) {
        let cached = self.mb.get(&t).cloned();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut t = t;
            if t.kind.is_none() {
                // (a "doesn't know it" from before is asked again: it may have been a busy
                // moment, or someone added the song since)
                let (found, fresh) = match cached {
                    Some(Some(f)) => (Some(f), false),
                    // (asked before the background's questions; not kept when MusicBrainz
                    // couldn't answer, so it's asked again next time)
                    _ => match mb::first(|| mb::lookup(&t)) {
                        Ok(f) => (f, true),
                        Err(_) => (None, false),
                    },
                };
                if let Some(f) = &found {
                    mb::apply(&mut t, f);
                }
                let _ = tx.send(Msg::Known(n, found, fresh));
            }
            // the source's own cover first; MusicBrainz's when it has none; the video's still last
            let cover = t.art.as_deref().and_then(media::fetch).or_else(|| t.mb_release.as_deref().map(mb::cover_url).and_then(|u| media::fetch(&u))).or_else(|| art_of(&t).as_deref().and_then(media::fetch));
            let _ = tx.send(Msg::Cover(n, cover));
            if t.kind.is_none() {
                let _ = tx.send(Msg::Lyrics(n, lyrics::fetch(&t)));
            }
        });
    }

    /// a kept YouTube Music song whose title says it's a version ("instrumental", "remix",
    /// "live"): before, MusicBrainz's words replaced the song's own, and sometimes they were
    /// another version's. YouTube Music is asked for the song again; its own words go back
    fn mend(&self, t: &Track) {
        let Some(id) = t.yt.clone() else { return };
        let plain = t.title.split(['(', '[']).next().unwrap_or("").trim().to_string();
        if t.mb_recording.is_none() || plain.is_empty() || !mb::other_version(&plain, &t.title) {
            return;
        }
        let (artist, tx) = (t.artist.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let found = nekozame_tunes_core::search::search(&format!("{artist} {plain}"), nekozame_tunes_core::search::Kind::Songs).unwrap_or_default();
            let own = found.into_iter().find_map(|f| match f {
                Found::Song(s) if s.yt.as_deref() == Some(id.as_str()) => Some(s),
                _ => None,
            });
            if let Some(own) = own {
                let _ = tx.send(Msg::Mended(own));
            }
        });
    }

    /// the cover of the song on, fetched again (its words changed)
    fn fetch_cover_again(&self, t: Track) {
        let (tx, n) = (self.tx.clone(), self.play);
        std::thread::spawn(move || {
            let cover = t.art.as_deref().and_then(media::fetch).or_else(|| art_of(&t).as_deref().and_then(media::fetch));
            let _ = tx.send(Msg::Cover(n, cover));
        });
    }

    /// nothing got ready ahead any more (the queue or the order changed)
    fn forget_next(&mut self) {
        if self.preloaded.take().is_some() || self.preload_asked.is_some() {
            java::drop_next();
        }
        self.preload_asked = None;
    }

    /// the next song's audio, got ready while this one plays (not a station's; not when the
    /// sleep timer stops at this song's end, or it repeats)
    fn preload(&mut self) {
        if self.repeat == 2 || matches!(self.sleep, Some(Sleep::EndOfSong)) || self.current().is_none_or(|t| t.kind.as_deref() == Some("radio")) {
            return;
        }
        let Some(i) = self.next_place() else {
            if self.preload_asked.is_some() {
                self.forget_next();
            }
            return;
        };
        let Some(t) = self.queue.get(i).cloned() else { return };
        let want = (i, t.key());
        if self.preload_asked.as_ref() == Some(&want) {
            return;
        }
        self.forget_next();
        if t.kind.as_deref() == Some("radio") {
            return;
        }
        let Some(get) = self.resolver(&t) else { return };
        self.preload_asked = Some(want.clone());
        let n = self.play;
        self.spawn(move || Msg::Preloaded(n, want.0, want.1, get()));
    }

    /// the song got ready ahead came on (gapless, or after the crossfade)
    fn advanced(&mut self) {
        let Some((i, key, spectrum)) = self.preloaded.take() else { return };
        self.preload_asked = None;
        self.learn_end(true);
        if self.queue.get(i).is_none_or(|t| t.key() != key) {
            return;
        }
        self.begin(i);
        self.sounding = self.play;
        self.set_spectrum(spectrum);
        self.last = java::State { loading: false, playing: true, ..Default::default() };
        self.loading_since = None;
        if let Some(t) = self.current() {
            java::describe(&t.title, &t.artist, &t.album);
        }
        self.gain_sent = self.preload_gain_sent;
    }

    /// what's waiting to go to YouTube Music, sent one a second, when you're logged in
    fn send_likes(&mut self) {
        if self.sending || !self.setup.on("account") || self.likes.pending.is_empty() {
            return;
        }
        let Ok(a) = account() else { return };
        self.sending = true;
        let waiting: Vec<(String, Mark)> = self.likes.pending.iter().map(|(k, m)| (k.clone(), *m)).collect();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut sent = 0;
            for (i, (id, mark)) in waiting.into_iter().enumerate() {
                if i > 0 {
                    std::thread::sleep(Duration::from_secs(1));
                }
                let r = match mark {
                    Mark::Like => a.like(&id, true),
                    Mark::Dislike => a.dislike(&id, true),
                    // removelike takes away a like and a dislike alike
                    Mark::None => a.like(&id, false),
                };
                match r {
                    Ok(()) => {
                        sent += 1;
                        let _ = tx.send(Msg::LikeSent(id, mark));
                    }
                    // tried again next time
                    Err(_) => break,
                }
            }
            let _ = tx.send(Msg::LikesDone(sent));
        });
    }

    /// the albums and artists the accounts hold (YouTube Music's library and subscriptions,
    /// Bandcamp's wishlist), read (only read): added to what's here
    fn read_saved(&self) {
        use nekozame_tunes_core::saved::Album;
        let tx_bought = self.tx.clone();
        let servers: Vec<_> = self.extra.iter().filter(|s| matches!(s.id(), "subsonic" | "jellyfin")).cloned().collect();
        // (a playlist of yours sent there isn't brought back as another)
        let mine: Vec<String> = self.playlists.iter().map(|p| p.name.clone()).collect();
        self.spawn(move || {
            let (mut albums, mut artists) = (Vec::new(), Vec::new());
            // your servers' playlists, with the rest of the library's, and their likes
            for src in &servers {
                for f in src.playlists().unwrap_or_default() {
                    if let Found::List { title, url, .. } = f
                        && !mine.contains(&title)
                    {
                        albums.push(Album { title, url, ..Default::default() });
                    }
                }
                if let Ok(liked) = src.liked() {
                    let _ = tx_bought.send(Msg::ServerLiked(src.id().to_string(), liked));
                }
            }
            if let Ok(a) = account() {
                for l in a.albums().unwrap_or_default() {
                    let url = if l.id.starts_with("MPREb") { format!("https://music.youtube.com/browse/{}", l.id) } else { format!("https://music.youtube.com/playlist?list={}", l.id) };
                    albums.push(Album { title: l.title, url, ..Default::default() });
                }
                artists = a.artists().unwrap_or_default();
            }
            // what you bought on Bandcamp, for the library (off this thread's answer: it's its own)
            if let Ok(fan) = crate::sources::fan()
                && let Ok(songs) = fan.bought_songs()
            {
                let _ = tx_bought.send(Msg::Bought(songs));
            }
            // (Bandcamp's wishlist isn't read in: those albums aren't yours, so they'd look odd
            // in the library; it has its own place in Search)
            Msg::SavedRead(albums, artists)
        });
        // what the other accounts say you like most: Bandcamp's purchases (the artists bought
        // from most first), the scrobblers' most played of the last year
        let s = &self.scrobbling;
        let (lb, libre, last, last_key) = (s.lb_name.clone(), s.libre_user.clone(), s.last_user.clone(), s.last_key.clone());
        self.spawn(move || {
            use nekozame_tunes_core::scrobble::{self, Fm};
            let mut out: Vec<(String, Option<String>)> = Vec::new();
            let mut put = |name: String, mbid: Option<String>| {
                if !name.trim().is_empty() && !out.iter().any(|o| o.0.eq_ignore_ascii_case(name.trim())) {
                    out.push((name.trim().to_string(), mbid));
                }
            };
            if !lb.is_empty() {
                for (n, m) in nekozame_tunes_core::lb::top_artists(&lb, 15).unwrap_or_default() {
                    put(n, m);
                }
            }
            if !last.is_empty() && !last_key.is_empty() {
                for (n, m) in scrobble::fm_top_artists(&Fm::last(&last_key, ""), &last, 15).unwrap_or_default() {
                    put(n, m);
                }
            }
            if !libre.is_empty() {
                for (n, m) in scrobble::fm_top_artists(&Fm::libre(), &libre, 15).unwrap_or_default() {
                    put(n, m);
                }
            }
            if let Ok(fan) = crate::sources::fan() {
                let mut counts: Vec<(String, usize)> = Vec::new();
                for it in fan.collection().unwrap_or_default() {
                    match counts.iter_mut().find(|c| c.0.eq_ignore_ascii_case(&it.artist)) {
                        Some(c) => c.1 += 1,
                        None => counts.push((it.artist, 1)),
                    }
                }
                counts.sort_by(|a, b| b.1.cmp(&a.1));
                for (n, _) in counts.into_iter().take(20) {
                    put(n, None);
                }
            }
            Msg::AccountArtists(out)
        });
    }

    /// the artists you follow (here or on YouTube Music), picked in what you like: not the ones
    /// you took away from there yourself
    fn tastes_from_follows(&mut self) {
        let names: Vec<(String, Option<String>)> = self.saved.artists.iter().map(|a| (a.name.clone(), None)).collect();
        if self.tastes.take_in(&names) {
            self.tastes.save();
            self.show_tastes();
        }
    }

    /// YouTube Music's liked songs, read (only read): merged with what's here
    fn read_likes(&self) {
        self.spawn(|| match account().and_then(|a| a.songs("LM")) {
            Ok(songs) => Msg::Liked(songs.into_iter().map(|e| e.track).filter(|t| t.yt.is_some()).collect()),
            Err(_) => Msg::LikesDone(0),
        });
    }

    /// a playlist made while logged in: the same on YouTube Music (its YouTube songs, and the
    /// others YouTube Music surely has)
    fn sync_playlist(&self, p: Playlist) {
        self.spawn(move || {
            let r = (|| {
                let a = account()?;
                let ids: Vec<String> = p.tracks.iter().filter_map(|t| t.yt.clone().or_else(|| if t.kind.is_none() { search::confident_match(t) } else { None })).collect();
                a.sync(p.ytm(), &p.name, &ids)
            })();
            Msg::Synced(p.name.clone(), r)
        });
    }

    fn build_sources(&mut self) {
        let (extra, problems) = sources::build(|id| self.setup.on(id), &self.setup.rest);
        self.extra = extra;
        if let Some(p) = problems.first() {
            self.say(p.clone());
        }
    }

    /// the search's kinds, as chips: everything at once, and YouTube Music's kinds
    fn chips(&self) -> Vec<ChipItem> {
        let mut out = Vec::new();
        if self.setup.on("youtube") {
            for (code, label) in [(6, "All"), (0, "Songs"), (5, "Artists"), (1, "Albums"), (2, "Playlists")] {
                out.push(ChipItem { label: crate::i18n::shared(label).into(), code, icon: "".into() });
            }
        }
        out
    }

    /// the places a search can be kept to, on their own row: plain YouTube, your servers and
    /// shops, podcasts, your files
    fn places(&self) -> Vec<ChipItem> {
        let mut out = Vec::new();
        if self.setup.on("youtube") {
            // plain YouTube: the videos that aren't in YouTube Music's catalogue
            out.push(ChipItem { label: "YouTube".into(), code: 7, icon: "src-yt".into() });
        }
        for (i, s) in self.extra.iter().enumerate() {
            let (label, icon) = match s.id() {
                "subsonic" => ("Subsonic".to_string(), ""),
                "jellyfin" => ("Jellyfin".to_string(), "src-jellyfin"),
                "bandcamp" | "bcfan" | "bcwish" => (s.label(), "src-bandcamp"),
                "soundcloud" => (s.label(), "src-soundcloud"),
                _ => (s.label(), ""),
            };
            out.push(ChipItem { label: crate::i18n::t(&label).into(), code: 10 + i as i32, icon: icon.into() });
        }
        if self.setup.on("podcast") {
            out.push(ChipItem { label: crate::i18n::shared("Podcasts").into(), code: 4, icon: "podcast".into() });
        }
        if self.setup.on("files") {
            out.push(ChipItem { label: crate::i18n::shared("Files").into(), code: 3, icon: "folder".into() });
        }
        out
    }

    /// a song found: on now; an album, playlist or podcast: open
    fn pick(&mut self, f: Found) {
        let cover = match &f {
            Found::List { url, .. } => nekozame_tunes_core::search::list_art(url),
            _ => None,
        };
        self.pick_with_cover(f, cover);
    }

    fn pick_with_cover(&mut self, f: Found, cover: Option<String>) {
        match f {
            Found::Song(t) => self.play_now(t),
            Found::List { url, title, by } => {
                // one of your playlists: its songs, here already
                if let Some(name) = url.strip_prefix("local:playlist:") {
                    if let Some(p) = self.playlists.iter().find(|p| p.name == name) {
                        let n = p.tracks.len().to_string();
                        let items = p.tracks.iter().cloned().map(Found::Song).collect();
                        let cover = p.tracks.iter().find_map(|t| arts_of(t, &self.mb).into_iter().next());
                        self.push_detail(Detail::List { title: p.name.clone(), sub: crate::i18n::tf("{} songs", &[&n]), url: url.clone(), by: String::new(), items, cover, playlist: Some(p.name.clone()), busy: false });
                    }
                    return;
                }
                // your files' album
                if let Some(a) = url.strip_prefix("local:album:") {
                    let items: Vec<Found> = self.local.iter().filter(|t| t.album == a).cloned().map(Found::Song).collect();
                    let n = items.len().to_string();
                    self.push_detail(Detail::List { title, sub: format!("{by} · {}", crate::i18n::tf("{} songs", &[&n])), url, by, items, cover: None, playlist: None, busy: false });
                    return;
                }
                let feed = url.strip_prefix("podcast:").map(str::to_string);
                let subscribed = feed.as_ref().is_some_and(|f| nekozame_tunes_core::podcast::subscriptions().iter().any(|s| &s.feed == f));
                self.ui(move |ui| ui.global::<App>().set_list_subscribed(subscribed));
                let server = sources::owner(&self.extra, &url).cloned();
                self.push_detail(Detail::List { title: title.clone(), sub: by.clone(), url: url.clone(), by: by.clone(), items: Vec::new(), cover, playlist: None, busy: true });
                let n = self.showing;
                // a new release, an artist's album: found on YouTube Music by its artist and name
                if let Some(what) = url.strip_prefix("find:") {
                    // (its artist and name; from a song's "Go to album", the song too)
                    let (what, song_id, song) = find_parts(what);
                    let (extra, wanted) = (self.extra.clone(), title.to_lowercase());
                    let tx = self.tx.clone();
                    self.spawn(move || {
                        use nekozame_tunes_core::search::{self, Kind};
                        // the song's own album, as YouTube Music has it: a search by name
                        // could land on a single, or another album, called the same
                        if let Some(browse) = song_id.as_deref().and_then(search::album_of_song) {
                            let u = format!("https://music.youtube.com/browse/{browse}");
                            let opened = open_youtube(&u);
                            if opened.is_ok() {
                                let _ = tx.send(Msg::ListFound(n, u));
                                return Msg::Opened(n, opened);
                            }
                        }
                        let found: Vec<String> = search::search(&what, Kind::Albums).ok().into_iter().flatten().filter_map(|x| match x {
                            Found::List { url, .. } => Some(url),
                            _ => None,
                        }).collect();
                        // (from a song: of the first few found, the one that has the song)
                        if !song.is_empty() || song_id.is_some() {
                            for u in found.iter().take(4) {
                                if let Ok(opened) = open_youtube(u)
                                    && has_song(&opened.1, song_id.as_deref(), &song)
                                {
                                    let _ = tx.send(Msg::ListFound(n, u.clone()));
                                    return Msg::Opened(n, Ok(opened));
                                }
                            }
                        }
                        if let Some(u) = found.into_iter().next() {
                            // (its real address, now it's known: what saving it needs)
                            let _ = tx.send(Msg::ListFound(n, u.clone()));
                            return Msg::Opened(n, open_youtube(&u));
                        }
                        // not there: the other places switched on (Bandcamp, SoundCloud, a server
                        // of yours), an album of that very name
                        for src in &extra {
                            let found = src.search(&what).ok().into_iter().flatten().find_map(|x| match x {
                                Found::List { url, title, .. } if title.to_lowercase() == wanted => Some(url),
                                _ => None,
                            });
                            if let Some(u) = found
                                && let Ok(opened) = src.open(&u)
                            {
                                let _ = tx.send(Msg::ListFound(n, u.clone()));
                                return Msg::Opened(n, Ok(opened));
                            }
                        }
                        Msg::Opened(n, Err(crate::i18n::t("Not found on YouTube Music or your other sources")))
                    });
                    return;
                }
                self.spawn(move || {
                    Msg::Opened(n, match server {
                        Some(s) => s.open(&url),
                        None if url.starts_with("podcast:") => nekozame_tunes_core::podcast::Podcasts.open(&url),
                        None if url.starts_with("bandcamp:") => crate::pages::Bandcamp.open(&url),
                        None => open_youtube(&url),
                    })
                });
            }
        }
    }

    /// Home: today's For you (the genres, "because you like", moods), more like what you
    /// play, the new releases; their pictures fetched after
    fn show_home(&mut self) {
        let mut home: Vec<(String, Vec<Found>)> = Vec::new();
        let mut arts: Vec<Vec<Option<String>>> = Vec::new();
        // songs and new releases taken in turn (two song shelves, then one of releases), so the
        // new releases aren't all at the bottom
        let (songs, releases): (Vec<_>, Vec<_>) = self.for_you.iter().partition(|s| s.2.iter().all(|f| matches!(f, Found::Song(_))));
        // (never the artists you hid: each shelf without them, its pictures with it)
        let hidden = self.hidden.clone();
        let shown = move |items: &[Found], pics: &[Option<String>]| -> (Vec<Found>, Vec<Option<String>>) {
            items
                .iter()
                .zip(pics.iter().cloned().chain(std::iter::repeat(None)))
                .filter(|(f, _)| match f {
                    Found::Song(t) => !store::is_hidden(&hidden, &t.artist),
                    Found::List { by, .. } => !store::is_hidden(&hidden, by),
                })
                .map(|(f, p)| (f.clone(), p))
                .unzip()
        };
        let mut songs: Vec<(String, Vec<Found>, Vec<Option<String>>)> = songs
            .into_iter()
            .map(|s| {
                let (items, pics) = shown(&s.2, &s.3);
                (shelf_name(&s.1), items, pics)
            })
            .filter(|s| !s.1.is_empty())
            .collect();
        if !self.more_like.is_empty() {
            let at = songs.len().min(2);
            let more: Vec<&Track> = self.more_like.iter().filter(|t| !store::is_hidden(&self.hidden, &t.artist)).collect();
            if !more.is_empty() {
                songs.insert(at.min(songs.len()), (crate::i18n::t("More like what you play"), more.iter().map(|t| Found::Song((*t).clone())).collect(), more.iter().map(|t| art_of(t)).collect()));
            }
        }
        let mut releases = releases
            .into_iter()
            .map(|s| {
                let (items, pics) = shown(&s.2, &s.3);
                (shelf_name(&s.1), items, pics)
            })
            .filter(|s| !s.1.is_empty());
        for (k, shelf) in songs.into_iter().enumerate() {
            arts.push(shelf.2);
            home.push((shelf.0, shelf.1));
            if k % 2 == 1
                && let Some(r) = releases.next()
            {
                arts.push(r.2);
                home.push((r.0, r.1));
            }
        }
        for r in releases {
            arts.push(r.2);
            home.push((r.0, r.1));
        }
        let mut yt: Vec<(String, Vec<Found>)> = Vec::new();
        let mut yt_arts: Vec<Vec<Option<String>>> = Vec::new();
        // YouTube Music's own, before the app's (said whose they are)
        for (title, items) in &self.yt_home {
            let pics: Vec<Option<String>> = items
                .iter()
                .map(|f| match f {
                    Found::Song(t) => art_of(t),
                    Found::List { url, .. } => nekozame_tunes_core::search::list_art(url),
                })
                .collect();
            let (items, pics) = shown(items, &pics);
            if !items.is_empty() {
                yt_arts.push(pics);
                yt.push((format!("YouTube Music · {title}"), items));
            }
        }
        yt.append(&mut home);
        home = yt;
        yt_arts.append(&mut arts);
        arts = yt_arts;
        let shelves: Vec<(String, bool, Vec<(SharedString, SharedString)>)> = home
            .iter()
            .map(|(title, items)| {
                let songs = items.iter().all(|f| matches!(f, Found::Song(_)));
                let features = items
                    .iter()
                    .map(|f| match f {
                        Found::Song(t) => (t.title.clone().into(), with_origin(t).into()),
                        Found::List { title, by, .. } => (title.clone().into(), by.clone().into()),
                    })
                    .collect();
                (title.clone(), songs, features)
            })
            .collect();
        // each tile's picture by its own address: from memory at once, the rest fetched for this
        // showing only (a late one meant for an older showing is dropped)
        self.home_showing += 1;
        let showing = self.home_showing;
        let known: Vec<Vec<Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>>> = {
            let a = self.arts.lock().unwrap();
            arts.iter().map(|items| items.iter().map(|u| u.as_ref().and_then(|u| a.memory.get(u).cloned())).collect()).collect()
        };
        let busy = self.for_you_busy;
        self.ui(move |ui| {
            let model: Vec<crate::Shelf> = shelves
                .into_iter()
                .zip(known)
                .map(|((t, songs, f), pics)| crate::Shelf {
                    title: t.into(),
                    kind: if songs { 0 } else { 1 },
                    playable: songs,
                    items: ModelRc::new(VecModel::from(
                        f.into_iter()
                            .zip(pics)
                            .map(|((title, sub), pic)| {
                                let (src, sub) = origin_apart(&sub);
                                crate::Feature { title, sub, src, has_image: pic.is_some(), image: pic.map(slint::Image::from_rgba8).unwrap_or_default() }
                            })
                            .collect::<Vec<_>>(),
                    )),
                })
                .collect();
            ui.global::<App>().set_home(model_of(model));
            ui.global::<App>().set_for_you_busy(busy);
        });
        self.home = home;
        self.home_arts = arts.clone();
        let (tx, memory) = (self.tx.clone(), self.arts.clone());
        let jobs: Vec<((usize, usize), String)> = {
            let m = memory.lock().unwrap();
            arts.iter()
                .enumerate()
                .flat_map(|(s, items)| items.iter().enumerate().filter_map(move |(j, u)| Some(((s, j), u.clone()?))))
                .filter(|(_, u)| !m.memory.contains_key(u))
                .collect()
        };
        crate::home::many(jobs, 6, move |(s, j), u, p| {
            memory.lock().unwrap().memory.insert(u.to_string(), p.clone());
            let _ = tx.send(Msg::Picture(Pic::Home(showing, s, j), p));
        });
        self.show_played();
    }

    /// Search's page before you type: what you searched and played lately
    fn show_played(&mut self) {
        let mut played: Vec<Track> = Vec::new();
        for p in store::history() {
            if played.len() < 16 && !played.iter().any(|x| x.key() == p.track.key()) {
                played.push(p.track);
            }
        }
        let recent: Vec<SharedString> = store::searches().into_iter().take(10).map(Into::into).collect();
        let items: Vec<(SharedString, SharedString)> = played.iter().map(|t| (t.title.clone().into(), with_origin(t).into())).collect();
        let urls: Vec<Option<String>> = played.iter().map(|t| arts_of(t, &self.mb).into_iter().next()).collect();
        let known: Vec<Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>> = {
            let a = self.arts.lock().unwrap();
            urls.iter().map(|u| u.as_ref().and_then(|u| a.memory.get(u).cloned())).collect()
        };
        self.played = played;
        self.ui(move |ui| {
            let model: Vec<crate::Feature> = items
                .into_iter()
                .zip(known)
                .map(|((title, sub), pic)| {
                                let (src, sub) = origin_apart(&sub);
                                crate::Feature { title, sub, src, has_image: pic.is_some(), image: pic.map(slint::Image::from_rgba8).unwrap_or_default() }
                            })
                .collect();
            ui.global::<App>().set_played(model_of(model));
            ui.global::<App>().set_recent(model_of(recent));
        });
        let (tx, memory) = (self.tx.clone(), self.arts.clone());
        let jobs: Vec<(usize, String)> = {
            let m = memory.lock().unwrap();
            urls.into_iter().enumerate().filter_map(|(i, u)| Some((i, u?))).filter(|(_, u)| !m.memory.contains_key(u)).collect()
        };
        crate::home::many(jobs, 4, move |i, u, p| {
            memory.lock().unwrap().memory.insert(u.to_string(), p.clone());
            let _ = tx.send(Msg::Picture(Pic::Played(i), p));
        });
    }

    /// the next login page, or (none left) "what do you like?" when it's due
    fn next_login(&mut self) {
        match self.login_queue.first().cloned() {
            Some(site) => self.ui(move |ui| ui.global::<App>().set_login_ask(site.into())),
            None => {
                self.ui(|ui| ui.global::<App>().set_login_ask("".into()));
                if std::mem::take(&mut self.tastes_next) {
                    self.ui(|ui| ui.global::<App>().set_tastes_open(true));
                    self.start_faces();
                    self.spawn(|| Msg::Genres(nekozame_tunes_core::tastes::genres()));
                }
            }
        }
    }

    /// what you picked, then the genres found (not taken away)
    fn taste_list(&self) -> (Vec<nekozame_tunes_core::tastes::Taste>, Vec<String>) {
        let picked = self.tastes.picked.clone();
        let found = self.found_genres.iter().filter(|g| !picked.iter().any(|p| p.name.eq_ignore_ascii_case(g)) && !self.tastes.hidden.iter().any(|h| h.eq_ignore_ascii_case(g))).cloned().collect();
        (picked, found)
    }

    fn show_tastes(&self) {
        let (picked, found) = self.taste_list();
        let items: Vec<crate::TasteItem> = picked
            .iter()
            .map(|t| crate::TasteItem { name: t.name.clone().into(), about: "".into(), artist: t.kind == "artist", found: false })
            .chain(found.iter().map(|g| crate::TasteItem { name: g.clone().into(), about: "".into(), artist: false, found: true }))
            .collect();
        self.ui(move |ui| ui.global::<App>().set_tastes(model_of(items)));
    }

    /// genres starting with (or holding) what's typed, as tags
    fn show_matches(&mut self) {
        let q = self.taste_query.lock().unwrap().clone();
        // nothing typed: some genres to start from (the ones not picked yet)
        const START: [&str; 16] = ["rock", "pop", "hip hop", "electronic", "metal", "indie rock", "jazz", "punk", "r&b", "ambient", "shoegaze", "techno", "house", "folk", "classical", "reggaeton"];
        let genres = if q.trim().is_empty() {
            START.iter().map(|g| g.to_string()).filter(|g| !self.tastes.picked.iter().any(|t| t.kind == "genre" && t.name == *g)).collect()
        } else {
            nekozame_tunes_core::tastes::genres_matching(&self.genres, &q, 8)
        };
        self.taste_matches = genres.into_iter().map(|g| (nekozame_tunes_core::tastes::Taste { kind: "genre".into(), name: g, mbid: None }, String::new())).collect();
        let items: Vec<crate::TasteItem> = self.taste_matches.iter().map(|(t, _)| crate::TasteItem { name: t.name.clone().into(), about: "".into(), artist: false, found: false }).collect();
        self.ui(move |ui| ui.global::<App>().set_taste_matches(model_of(items)));
    }

    /// the faces to start with: the artists played and ones like them, or (with little
    /// played yet) the well known ones for the app's language
    fn start_faces(&mut self) {
        if self.genres.is_empty() {
            self.spawn(|| Msg::Genres(nekozame_tunes_core::tastes::genres()));
        }
        self.show_matches();
        if !self.faces_main.is_empty() {
            self.show_faces();
            return;
        }
        let history: Vec<Track> = store::history().into_iter().map(|p| p.track).collect();
        // the artists you follow first, then the ones you play
        let mut names: Vec<String> = self.saved.artists.iter().take(12).map(|a| a.name.clone()).collect();
        for t in history.iter().filter(|t| t.kind.is_none() && !t.artist.is_empty()) {
            let a = t.artist.split([',', '&']).next().unwrap_or("").trim().to_string();
            if !a.is_empty() && !names.iter().any(|n| n.eq_ignore_ascii_case(&a)) {
                names.push(a);
            }
            if names.len() >= 22 {
                break;
            }
        }
        let played = nekozame_tunes_core::similar::played(&history, &self.mb, 3);
        self.ui(|ui| ui.global::<App>().set_faces_busy(true));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // the well known ones first when little's been played (a quick start), then more
            let mut first = names.clone();
            if first.len() < 8 {
                first.extend(crate::faces::starters().into_iter().map(str::to_string));
            }
            let _ = tx.send(Msg::Faces(crate::faces::many(&first)));
            if !played.is_empty() {
                let like: Vec<String> = nekozame_tunes_core::similar::like(&played, &names, 12).into_iter().map(|a| a.name).collect();
                let _ = tx.send(Msg::Faces(crate::faces::many(&like)));
            }
        });
    }

    /// the faces showing: what's found for what's typed, or the ones to start with and the
    /// suggestions; their pictures from memory, else fetched (off this thread)
    fn show_faces(&mut self) {
        let typed = !self.taste_query.lock().unwrap().trim().is_empty();
        self.faces_shown = if typed { self.faces_found.clone() } else { self.faces_main.clone() };
        self.faces_showing += 1;
        let showing = self.faces_showing;
        let memory: Vec<Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>> = {
            let a = self.arts.lock().unwrap();
            self.faces_shown.iter().map(|f| f.picture.as_ref().and_then(|u| a.memory.get(u).cloned())).collect()
        };
        let picked: Vec<bool> = self.faces_shown.iter().map(|f| self.tastes.picked.iter().any(|t| t.kind == "artist" && t.name.eq_ignore_ascii_case(&f.name))).collect();
        let names: Vec<String> = self.faces_shown.iter().map(|f| f.name.clone()).collect();
        let missing: Vec<(usize, String)> = self.faces_shown.iter().enumerate().filter(|(i, _)| memory[*i].is_none()).filter_map(|(i, f)| f.picture.clone().map(|u| (i, u))).collect();
        self.ui(move |ui| {
            let items: Vec<crate::Face> = names
                .into_iter()
                .zip(memory)
                .zip(picked)
                .map(|((name, pic), picked)| crate::Face {
                    initial: name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into(),
                    name: name.into(),
                    has_image: pic.is_some(),
                    image: pic.map(slint::Image::from_rgba8).unwrap_or_default(),
                    picked,
                })
                .collect();
            ui.global::<App>().set_faces(model_of(items));
        });
        for (i, url) in missing {
            let (tx, arts) = (self.tx.clone(), self.arts.clone());
            std::thread::spawn(move || {
                if let Some(p) = crate::home::picture(&url) {
                    arts.lock().unwrap().memory.insert(url, p.clone());
                    let _ = tx.send(Msg::Picture(Pic::Face(showing, i), p));
                }
            });
        }
    }

    /// the genres you play (MusicBrainz, off this thread)
    fn load_found(&self) {
        let history: Vec<Track> = store::history().into_iter().map(|p| p.track).collect();
        let known = mb::Cache::load();
        let hidden = self.tastes.hidden.clone();
        self.spawn(move || Msg::FoundGenres(nekozame_tunes_core::tastes::found(&history, &known, &hidden, 6)));
    }

    /// For you, from your picks (or, without any, the artists you play; core's foryou and
    /// charts): shelves for the genres your artists share, "because you like" some of them,
    /// moods, then the new releases for you; no artist or song twice on the page, each shown
    /// as soon as it's made; kept for the day
    fn load_for_you(&self) {
        let learner = self.learner.clone();
        let mut picked = self.tastes.picked.clone();
        if !picked.iter().any(|t| t.kind == "artist") {
            // no picks: the artists played (that MusicBrainz knew) stand in for them
            let history: Vec<Track> = store::history().into_iter().map(|p| p.track).collect();
            picked = nekozame_tunes_core::similar::played(&history, &self.mb, 8).into_iter().map(|(id, name)| nekozame_tunes_core::tastes::Taste { kind: "artist".into(), name, mbid: Some(id) }).collect();
        }
        let found = self.found_genres.clone();
        let played: Vec<String> = store::history().into_iter().filter(|p| p.track.kind.is_none()).map(|p| p.track.artist.to_lowercase()).collect();
        if !self.setup.on("youtube") {
            let _ = self.tx.send(Msg::ForYouClear);
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            use nekozame_tunes_core::{charts, foryou};
            type Shelf = (u32, String, Vec<Found>, Vec<Option<String>>);
            let file = store::state_dir().join("for-you-2.json");
            let today = now() / 86_400;
            let kept: (u64, Vec<Shelf>) = store::load(&file);
            let _ = tx.send(Msg::ForYouClear);
            if kept.0 == today && kept.1.len() > 2 {
                for s in kept.1 {
                    let _ = tx.send(Msg::ForYouShelf(s.0, s.1, s.2, s.3));
                }
                return;
            }
            let _ = tx.send(Msg::ForYouBusy(true));
            let mut tastes = nekozame_tunes_core::tastes::Tastes { picked: picked.clone(), ..Default::default() };
            if nekozame_tunes_core::tastes::fill_ids(&mut tastes) {
                picked = tastes.picked.clone();
                let _ = tx.send(Msg::TasteIds(picked.clone()));
            }
            let mut made: Vec<Shelf> = Vec::new();
            let mut used_artists: HashSet<String> = HashSet::new();
            let mut used_songs: HashSet<String> = HashSet::new();
            let mut order = 0u32;
            let mut send = |title: String, items: Vec<Found>, pics: Vec<Option<String>>, made: &mut Vec<Shelf>| {
                if items.len() >= 4 {
                    order += 1;
                    let _ = tx.send(Msg::ForYouShelf(order, title.clone(), items.clone(), pics.clone()));
                    made.push((order, title, items, pics));
                }
            };
            let song_shelf = |shelf: &foryou::Shelf, ua: &mut HashSet<String>, us: &mut HashSet<String>| -> (Vec<Found>, Vec<Option<String>>) {
                let songs = shelf_songs(shelf, ua, us, today);
                let n = songs.len();
                let songs = ranked(&learner, songs, n);
                let pics = songs.iter().map(art_of).collect();
                (songs.into_iter().map(Found::Song).collect(), pics)
            };
            // "because you like" first (quick: ListenBrainz only), then the genres your artists
            // share, the most shared first (MusicBrainz, one artist a second), then moods
            for sh in foryou::because(&picked, 2) {
                let (items, pics) = song_shelf(&sh, &mut used_artists, &mut used_songs);
                send(shelf_title(&sh), items, pics, &mut made);
            }
            let mut moods = Vec::new();
            foryou::shelves_each(&picked, 10, |sh| {
                if sh.kind == foryou::Kind::Mood {
                    moods.push(sh);
                    return;
                }
                let (items, pics) = song_shelf(&sh, &mut used_artists, &mut used_songs);
                send(shelf_title(&sh), items, pics, &mut made);
            });
            for sh in moods {
                let (items, pics) = song_shelf(&sh, &mut used_artists, &mut used_songs);
                send(shelf_title(&sh), items, pics, &mut made);
            }
            // new releases, for your genres (the ones your artists share, else the ones found
            // from what you play), and by the artists you like and ones like them
            let mut genres = foryou::your_genres(&picked, 4);
            for g in found {
                if !genres.contains(&g) {
                    genres.push(g);
                }
            }
            let mut skip: HashSet<String> = HashSet::new();
            let as_items = |list: Vec<charts::Release>, skip: &mut HashSet<String>| -> (Vec<Found>, Vec<Option<String>>) {
                let pics = list.iter().map(|r| r.cover()).collect();
                let items = list
                    .into_iter()
                    .map(|r| {
                        skip.insert(r.artist.to_lowercase());
                        Found::List { url: format!("find:{}\u{1f}{}", r.artist, r.title), by: r.artist, title: r.title }
                    })
                    .collect();
                (items, pics)
            };
            let fresh90 = charts::fresh(90);
            let mut ids: HashSet<String> = picked.iter().filter_map(|t| t.mbid.clone()).collect();
            for t in picked.iter().take(20) {
                for a in nekozame_tunes_core::similar::artists(t.mbid.as_deref().unwrap_or("")).unwrap_or_default().into_iter().take(8) {
                    ids.insert(a.mbid);
                }
            }
            let (items, pics) = as_items(charts::by_artists(&fresh90, &ids, 16), &mut skip);
            send("t:New from artists you like".to_string(), items, pics, &mut made);
            for (days, title) in [(7, "New this week"), (30, "New this month"), (90, "New in the last 3 months")] {
                let list = if days == 90 { fresh90.clone() } else { charts::fresh(days) };
                let (items, pics) = as_items(charts::for_you(&list, &genres, &skip, 16), &mut skip);
                send(format!("t:{title}"), items, pics, &mut made);
            }
            for g in genres.iter().take(2) {
                let (items, pics) = as_items(charts::in_genre(&fresh90, g, &skip, 16), &mut skip);
                send(format!("n:{g}"), items, pics, &mut made);
            }
            let _ = played;
            let none = made.is_empty();
            // (kept for the day only when MusicBrainz answered: else it's made again next time)
            if made.len() > 2 && !mb::busy() {
                store::save(&file, &(today, made));
            }
            if none && !online() {
                let _ = tx.send(Msg::HomeStatus(crate::i18n::t("No connection")));
            }
            let _ = tx.send(Msg::ForYouBusy(false));
        });
    }

    fn load_home(&self) {
        // the last few artists played that MusicBrainz knew, and every artist name played
        let history: Vec<Track> = store::history().into_iter().map(|p| p.track).collect();
        let played = nekozame_tunes_core::similar::played(&history, &self.mb, 3);
        let names: Vec<String> = history.iter().filter(|t| t.kind.is_none()).map(|t| t.artist.clone()).collect();
        // logged in, and wanted: YouTube Music's own shelves for the account too
        if self.setup.on("account") && self.look.yt_feed {
            self.spawn(|| Msg::YtHome(account().and_then(|a| a.home()).unwrap_or_default()));
        }
        if self.setup.on("youtube") && !played.is_empty() {
            self.spawn(move || Msg::Home(more_like(&played, &names)));
        } else {
            let _ = self.tx.send(Msg::Home(Vec::new()));
        }
    }

    fn set_spectrum(&mut self, s: Option<Arc<Spectrum>>) {
        if let Some(old) = self.spectrum.take() {
            old.stop();
        }
        self.spectrum = s;
    }

    fn tick(&mut self) {
        if self.message_until.is_some_and(|u| Instant::now() > u) {
            self.message_until = None;
            self.ui(|ui| ui.global::<App>().set_message("".into()));
        }
        while let Some(e) = java::poll() {
            match e {
                // (the song before's end, while the one asked for is still being found: that
                // one comes, nothing to go on to)
                java::Event::Ended if self.sounding != self.play => {}
                java::Event::Ended => self.ended(),
                java::Event::Advanced => self.advanced(),
                java::Event::Back => self.back(),
                java::Event::Next => self.next(),
                java::Event::Prev => self.prev(),
                java::Event::LoggedIn => {
                    let _ = self.tx.send(Msg::LoginEvent("youtube".into()));
                }
                java::Event::Exported => self.say("Exported"),
                // a link opened with the app: looked for (Search opens what an address is); a
                // music file: played
                java::Event::WriteAllowed(yes) => {
                    if let (Some(e), Some(path)) = (self.tags_waiting.clone(), self.tags_of.as_ref().and_then(|t| t.path.clone())) {
                        if yes {
                            // (tags_waiting stays set: a second refusal isn't asked about again)
                            self.spawn(move || {
                                let cover = Some(e.release.clone()).filter(|r| !r.is_empty()).and_then(|r| ureq::get(&format!("https://coverartarchive.org/release/{r}/front-500")).call().ok()).and_then(|mut r| r.body_mut().with_config().limit(8 << 20).read_to_vec().ok());
                                let r = crate::tags::write(Path::new(&path), &e, cover.as_deref());
                                Msg::TagsWritten(e, r)
                            });
                        } else {
                            self.tags_waiting = None;
                            crate::tags::keep(&path, &e);
                            self.tags_done(&path, &e);
                            self.say("Kept in the app");
                        }
                    }
                }
                java::Event::Opened(what) => {
                    if what.starts_with('/') {
                        self.play_now(crate::media::song_of(Path::new(&what)));
                    } else if !what.is_empty() {
                        self.ui(|ui| {
                            ui.global::<App>().set_sheet_open(false);
                            ui.global::<App>().set_queue_open(false);
                        });
                        self.open_link(&what);
                    }
                }
                java::Event::SkinPicked(path, name) => self.spawn(move || {
                    let kept = skin::keep(Path::new(&path), &name);
                    let _ = std::fs::remove_file(&path);
                    Msg::SkinKept(kept)
                }),
                java::Event::PicturePicked(path) => self.spawn(move || Msg::OwnPicture(keep_picture(&path), true)),
                java::Event::MilkTap => {}
                java::Event::BandcampIn => {
                    let _ = self.tx.send(Msg::LoginEvent("bandcamp".into()));
                }
                java::Event::NotSaved => self.say("Couldn't"),
                java::Event::Imported(text) => self.imported(&text),
                // (the song before's player failing while the new one is being found)
                java::Event::Failed if self.sounding != self.play => {}
                java::Event::Failed => {
                    self.last.loading = false;
                    self.say("Couldn't play it");
                    self.ui(|ui| ui.global::<App>().set_loading(false));
                    self.failed(false);
                }
            }
        }
        // the sleep timer
        let sleep_text = match &self.sleep {
            Some(Sleep::At(t)) => {
                let left = t.saturating_duration_since(Instant::now()).as_secs_f64();
                if left <= 0.0 {
                    self.sleep = None;
                    if self.last.playing {
                        java::toggle();
                    }
                    String::new()
                } else {
                    clock(left)
                }
            }
            Some(Sleep::EndOfSong) => clock((self.duration() - self.last.position).max(0.0)),
            None => String::new(),
        };
        self.ui(move |ui| {
            if ui.global::<App>().get_sleep_text() != sleep_text.as_str() {
                ui.global::<App>().set_sleep_text(sleep_text.into());
            }
        });
        if self.at.is_none() {
            return;
        }
        let st = java::state();
        let said = (crate::engine::active(), crate::engine::rate_now(), crate::engine::channels_now(), crate::engine::sound_now());
        // (the engine has nothing to say yet: a new song starting. Its words are told then,
        // the same as the song before's or not)
        if said.3.is_empty() {
            self.hifi_said.3 = String::new();
        }
        if said != self.hifi_said {
            self.hifi_said = said.clone();
            if !said.3.is_empty()
                && let Some(t) = self.current()
            {
                self.now_sound = (t.key(), said.3.clone());
            }
            self.ui(move |ui| {
                ui.global::<App>().set_hifi_active(said.0);
                ui.global::<App>().set_hifi_rate(said.1 as i32);
                ui.global::<App>().set_hifi_six(said.2 == 6);
                // (the song's sound as the engine read it: a stream's too, not only a file's)
                if !said.3.is_empty() {
                    ui.global::<App>().set_now_q(said.3.as_str().into());
                }
            });
        }
        if st.playing {
            // (a song that had stopped by a failure, played again: on from where it stopped)
            let again = self.retry_at.take().filter(|(k, _)| self.current().is_some_and(|t| t.key() == *k)).map(|x| x.1);
            if let Some(to) = self.seek_after.take().or(again) {
                java::seek(to);
            }
            self.loading_since = None;
            self.fails = 0;
        } else if self.last.loading && self.loading_since.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) {
            self.loading_since = None;
            java::stop();
            self.last.loading = false;
            self.say("Couldn't play it");
            self.ui(|ui| ui.global::<App>().set_loading(false));
            return;
        }
        // between asking for a song and Android starting it, it's still loading
        let loading = st.loading || (self.last.loading && !st.playing && st.position == 0.0);
        self.last = java::State { loading, ..st };
        *motion::LIVE.lock().unwrap() = Some(motion::Live { position: st.position, at: Instant::now(), playing: st.playing, spectrum: self.spectrum.clone() });
        let d = self.duration();
        let pos = st.position;
        // (a stretched song: its lyrics go by the song's own time, that many times slower)
        let sung = if self.stretch > 0.0 { pos / self.stretch_times } else { pos };
        let at = self.lyrics.as_ref().filter(|l| !l.synced.is_empty()).map(|l| l.synced.iter().rposition(|(t, _)| *t <= sung + 0.3 - self.lyric_later).map(|i| i as i32).unwrap_or(0)).unwrap_or(-1);
        let lyric = (at != self.lyric_at).then_some(at);
        // a station's song now (its ICY title): shown as the title, the station under it
        if let Some(t) = self.current().filter(|t| t.kind.as_deref() == Some("radio")).cloned() {
            let on = crate::proxy::on_air();
            if on != self.on_air {
                self.on_air = on.clone();
                let (title, under) = if on.is_empty() { (t.title.clone(), t.artist.clone()) } else { (on.clone(), t.title.clone()) };
                java::describe(&title, &under, "");
                let known = !on.is_empty();
                self.ui(move |ui| {
                    ui.global::<App>().set_now_title(title.into());
                    ui.global::<App>().set_now_artist(under.into());
                    ui.global::<App>().set_on_air(known);
                });
            }
        }
        // the line sung now, for the player too
        let line: Option<SharedString> = lyric.map(|i| self.lyrics.as_ref().and_then(|l| l.synced.get(i.max(0) as usize)).map(|x| x.1.clone()).unwrap_or_default().into());
        self.lyric_at = at;
        // the waveform, as more of the song is read; kept once it's all read
        let mut wave = None;
        if let Some(s) = self.spectrum.clone() {
            let blocks = s.blocks();
            if blocks.len() != self.wave_blocks && d > 0.0 {
                self.wave_blocks = blocks.len();
                if s.done.load(std::sync::atomic::Ordering::Relaxed)
                    && let Some(t) = self.current()
                {
                    save_wave(t, &blocks, d);
                }
                wave = Some(viz::wave_of(&blocks, WAVE_BARS, d));
            }
        }
        // the levelling: this song's gain, once its loudness is known
        if self.look.levelling && !self.gain_sent
            && let Some(db) = self.spectrum.as_ref().and_then(|s| s.loudness())
        {
            self.gain_sent = true;
            java::set_gain(gain_for(db));
        }
        // the next song got ready ahead, a little after this one has started
        if st.playing && pos > 3.0 {
            self.preload();
        }
        let left = if d > 0.0 { format!("-{}", clock((d - pos).max(0.0))) } else { String::new() };
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_playing(st.playing);
            app.set_loading(loading);
            app.set_position(pos as f32);
            app.set_duration(d as f32);
            app.set_pos_text(clock(pos).into());
            app.set_dur_text(if d > 0.0 { clock(d).into() } else { "".into() });
            app.set_left_text(left.into());
            if let Some(w) = wave {
                app.set_wave(model(w));
            }
            if let Some(t) = line {
                app.set_lyric_now(t);
            }
            if let Some(l) = lyric {
                app.set_lyric_at(l);
            }
        });
    }

    /// a file picked to import: everything in it added to what's here
    fn imported(&mut self, text: &str) {
        match serde_json::from_str::<backup::Backup>(text).map_err(|_| "that isn't a nekozame-tunes file".to_string()).and_then(backup::import) {
            Ok(added) => {
                self.likes = Likes::load();
                self.playlists = store::playlists();
                self.tastes = nekozame_tunes_core::tastes::Tastes::load();
                self.show_playlists();
                self.show_queue();
                self.show_tastes();
                self.show_library();
                let line = added.to_string();
                self.say(line[..1].to_uppercase() + &line[1..]);
            }
            Err(e) => self.say(e),
        }
    }
}


/// the network answers (YouTube Music's address, reached in 5 seconds)
fn online() -> bool {
    use std::net::ToSocketAddrs;
    ("music.youtube.com", 443).to_socket_addrs().ok().and_then(|mut a| a.next()).is_some_and(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_secs(5)).is_ok())
}

/// the glass's alpha for a transparency: 0 → nearly solid, 1 → very see-through
fn glass_alpha(transparency: f32) -> f32 {
    0.9 - transparency.clamp(0.0, 1.0) * 0.7
}

/// a new order, Fisher-Yates with a little generator seeded from the clock
fn shuffle<T>(v: &mut [T]) {
    let mut x = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

/// the levelling's gain for a song this loud (dBFS): toward -14, a cut up to 12 dB, a boost up
/// to 6
fn gain_for(loudness: f32) -> f32 {
    (-14.0 - loudness).clamp(-12.0, 6.0)
}

/// the waveform's bars across the player
const WAVE_BARS: usize = 72;

fn wave_file(t: &Track) -> std::path::PathBuf {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in t.key().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    store::state_dir().join("waves").join(format!("{h:016x}.json"))
}

/// a song's waveform, kept from when it was played before (its length and blocks)
fn wave_cache(t: &Track) -> Vec<f32> {
    let (d, blocks): (f64, Vec<f32>) = store::load(&wave_file(t));
    if blocks.is_empty() { Vec::new() } else { viz::wave_of(&blocks, WAVE_BARS, d) }
}

/// kept, once the whole song was read (and only then)
fn save_wave(t: &Track, blocks: &[f32], d: f64) {
    if t.kind.is_some() || (blocks.len() as f64) * viz::BLOCK < d * 0.9 {
        return;
    }
    let f = wave_file(t);
    if !f.exists() {
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(Path::new(".")));
        store::save(&f, &(d, blocks.iter().map(|b| (b * 1e6).round() / 1e6).collect::<Vec<f32>>()));
    }
}

impl State {
    /// a page over the tab, opened
    fn push_detail(&mut self, d: Detail) {
        // the same artist twice in a row: not again
        if let (Detail::Artist(new), Some(Detail::Artist(top))) = (&d, self.details.last().map(|d| &d.1))
            && new.name.eq_ignore_ascii_case(&top.name)
        {
            return;
        }
        if self.details.len() >= 12 {
            self.details.remove(0);
        }
        self.showing += 1;
        self.details.push((self.showing, d));
        self.show_detail();
    }

    /// the page on top, shown (or none); its pictures are for its showing
    fn show_detail(&mut self) {
        let showing = self.details.last().map(|d| d.0).unwrap_or(0);
        // another page than the one shown: at its top when it's new, where it was left when
        // it's come back to
        if showing != self.detail_shown {
            self.detail_shown = showing;
            let y = self.detail_scroll.get(&showing).copied().unwrap_or(0.0);
            self.ui(move |ui| {
                let app = ui.global::<App>();
                app.set_detail_restore(y);
                app.set_detail_serial(app.get_detail_serial() + 1);
            });
        }
        match self.details.last().map(|d| &d.1) {
            None => self.ui(|ui| ui.global::<App>().set_detail(0)),
            Some(Detail::List { title, sub, url, items, cover, playlist, busy, .. }) => {
                let lines: Vec<RowData> = items.iter().map(|f| found_row(f, &self.likes)).collect();
                self.set_arts(1, items.iter().map(|f| arts_of_found(f, &self.mb, &self.local)).collect());
                let (title, sub, podcast, deletable, busy) = (title.clone(), sub.clone(), url.starts_with("podcast:"), playlist.is_some(), *busy);
                let (savable, saved) = (can_save(url) && playlist.is_none(), self.saved.has_album(url));
                let sharable = list_link(url).is_some();
                let known = cover.as_ref().and_then(|u| self.arts.lock().unwrap().memory.get(u).cloned());
                if known.is_none()
                    && let Some(u) = cover.clone()
                {
                    let (tx, arts) = (self.tx.clone(), self.arts.clone());
                    std::thread::spawn(move || {
                        if let Some(p) = crate::home::picture(&u) {
                            arts.lock().unwrap().memory.insert(u, p.clone());
                            let _ = tx.send(Msg::Picture(Pic::ListCover(showing), p));
                        }
                    });
                }
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    app.set_list_title(title.into());
                    app.set_list_sub(sub.into());
                    app.set_list_rows(rows(lines));
                    app.set_list_podcast(podcast);
                    app.set_list_deletable(deletable);
                    app.set_list_savable(savable);
                    app.set_list_sharable(sharable);
                    app.set_list_saved(saved);
                    app.set_list_busy(busy);
                    app.set_list_has_image(known.is_some());
                    if let Some(p) = known {
                        app.set_list_image(slint::Image::from_rgba8(p));
                    }
                    app.set_detail(1);
                });
            }
            Some(Detail::Artist(p)) => {
                let lines: Vec<RowData> = p.songs.iter().map(|t| song_row(t, false, &self.likes)).collect();
                self.set_arts(6, p.songs.iter().map(|t| arts_of(t, &self.mb)).collect());
                let tiles = |l: &[crate::artist::Release]| -> Vec<(SharedString, SharedString)> { l.iter().map(|r| (r.title.clone().into(), r.year.clone().into())).collect() };
                let (albums, singles) = (tiles(&p.albums), tiles(&p.singles));
                let similar: Vec<(SharedString, SharedString)> = p.similar.iter().map(|f| (f.name.clone().into(), "".into())).collect();
                let (name, about, wiki, busy) = (p.name.clone(), p.about.clone(), p.wiki.clone(), p.waiting > 0);
                let followed = self.saved.has_artist(&p.name);
                // the pictures: the photo, then the tiles' (from memory at once, the rest fetched)
                let mut wanted: Vec<(Pic, String)> = Vec::new();
                if let Some(u) = &p.photo {
                    wanted.push((Pic::ArtistPhoto(showing), u.clone()));
                }
                // (the faces first: few, and the covers can be slow)
                for (which, list) in [(2, p.similar.iter().map(|f| f.picture.clone()).collect::<Vec<_>>()), (0, p.albums.iter().map(|r| r.cover.clone()).collect()), (1, p.singles.iter().map(|r| r.cover.clone()).collect())] {
                    for (i, u) in list.into_iter().enumerate() {
                        if let Some(u) = u {
                            wanted.push((Pic::ArtistTile(showing, which, i), u));
                        }
                    }
                }
                self.ui(move |ui| {
                    let app = ui.global::<App>();
                    let feats = |v: Vec<(SharedString, SharedString)>| model_of(v.into_iter().map(|(title, sub)| crate::Feature { title, sub, src: "".into(), image: Default::default(), has_image: false }).collect::<Vec<_>>());
                    app.set_artist_name(name.into());
                    app.set_artist_about(about.into());
                    app.set_artist_wiki(wiki.into());
                    app.set_artist_busy(busy);
                    app.set_artist_followed(followed);
                    app.set_artist_has_image(false);
                    app.set_artist_songs(rows(lines));
                    app.set_artist_albums(feats(albums));
                    app.set_artist_singles(feats(singles));
                    app.set_artist_similar(feats(similar));
                    app.set_detail(2);
                });
                // four at a time, in order
                let queue = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(wanted)));
                for _ in 0..4 {
                    let (tx, arts, queue) = (self.tx.clone(), self.arts.clone(), queue.clone());
                    std::thread::spawn(move || {
                        loop {
                            let Some((pic, u)) = queue.lock().unwrap().pop_front() else { break };
                            let known = arts.lock().unwrap().memory.get(&u).cloned();
                            let p = known.or_else(|| {
                                let p = crate::home::picture(&u)?;
                                arts.lock().unwrap().memory.insert(u.clone(), p.clone());
                                Some(p)
                            });
                            if let Some(p) = p {
                                let _ = tx.send(Msg::Picture(pic, p));
                            }
                        }
                    });
                }
            }
        }
    }

    /// the open list's songs
    /// these songs downloaded, or (some downloaded before) a question first: the missing ones,
    /// or all again
    fn download_or_ask(&mut self, tracks: Vec<Track>) {
        if tracks.iter().any(|t| downloaded(t).is_some()) {
            self.open_menu(Target::Again(tracks));
        } else {
            self.download_songs(tracks);
        }
    }

    /// these songs downloaded (from YouTube Music, or wherever each one plays from)
    fn download_songs(&mut self, tracks: Vec<Track>) {
        let extra = self.extra.clone();
        self.say(crate::i18n::tf("Downloading {} songs…", &[&tracks.len().to_string()]));
        self.spawn(move || {
            let mut done = 0;
            let mut last_err = None;
            for t in tracks {
                match crate::download::song(t, &extra) {
                    Ok(_) => done += 1,
                    Err(e) => last_err = Some(e),
                }
            }
            Msg::Downloaded(if done > 0 { Ok(crate::i18n::tf("{} songs", &[&done.to_string()])) } else { Err(last_err.unwrap_or_else(|| "nothing to download".into())) })
        });
    }

    /// the Bandcamp purchase this song is in, if you bought it (the same artist and title,
    /// whatever YouTube adds to its titles): its key, name, artist and cover
    fn bought_copy(&self, t: &Track) -> Option<(String, String, String, Option<String>)> {
        // (one of the purchase's own songs: that purchase, asked which files)
        if let Some(key) = t.item.as_deref().and_then(|i| i.strip_prefix("bcfan:")).and_then(|r| r.split(':').next()) {
            let name = if t.album.is_empty() { t.title.clone() } else { t.album.clone() };
            return Some((key.to_string(), name, t.artist.clone(), t.art.clone()));
        }
        let same = |a: &str, b: &str| {
            let w = |x: &str| x.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            let (a, b) = (w(a), w(b));
            !a.is_empty() && a == b
        };
        let title = mb::plain_title(&t.title);
        let b = self.bought.iter().find(|b| same(&b.title, &title) && (same(&b.artist, &t.artist) || (!b.artist.is_empty() && t.artist.to_lowercase().contains(&b.artist.to_lowercase()))))?;
        let key = b.item.as_deref()?.strip_prefix("bcfan:")?.split(':').next()?.to_string();
        let name = if b.album.is_empty() { b.title.clone() } else { b.album.clone() };
        Some((key, name, b.artist.clone(), b.art.clone()))
    }

    fn detail_songs(&self) -> Vec<Track> {
        match self.details.last().map(|d| &d.1) {
            Some(Detail::List { items, .. }) => items.iter().filter_map(|f| if let Found::Song(t) = f { Some(t.clone()) } else { None }).collect(),
            Some(Detail::Artist(p)) => p.songs.clone(),
            None => Vec::new(),
        }
    }

    /// a link opened with the app (from a browser, or shared to it): a song plays, an album
    /// or playlist opens, an artist's page opens; anything else is searched for
    fn open_link(&mut self, link: &str) {
        let u = link.trim().to_string();
        let host = u.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("").to_lowercase();
        let query = |key: &str| u.split(['?', '&']).find_map(|p| p.strip_prefix(key)).map(|v| v.split('#').next().unwrap_or(v).to_string()).filter(|v| !v.is_empty());
        let after = |mark: &str| u.split(mark).nth(1).map(|r| r.split(['/', '?', '#', '&']).next().unwrap_or("").to_string()).filter(|v| !v.is_empty());
        let list = |url: String| Found::List { url, title: String::new(), by: String::new() };
        if host.ends_with("youtube.com") || host == "youtu.be" {
            let song = nekozame_tunes_core::search::id_in(&u).filter(|_| u.contains("v=") || host == "youtu.be" || u.contains("/shorts/"));
            if let Some(id) = song {
                self.spawn(move || Msg::LinkSong(yt::song(&id)));
            } else if let Some(l) = query("list=") {
                self.pick(list(format!("https://music.youtube.com/playlist?list={l}")));
            } else if let Some(b) = after("/browse/") {
                self.pick(list(format!("https://music.youtube.com/browse/{b}")));
            } else if let Some(c) = after("/channel/") {
                self.spawn(move || Msg::LinkArtist(yt::artist_name(&c)));
            } else {
                self.search_link(u);
            }
        } else if host.ends_with(".bandcamp.com") && u.contains("/album/") {
            self.pick(list(format!("bandcamp:{u}")));
        } else if host.ends_with(".bandcamp.com") && crate::pages::is_bandcamp_song(&u) {
            self.spawn(move || Msg::LinkSong(crate::pages::bandcamp_open(&u).and_then(|(_, t)| t.into_iter().next().ok_or_else(|| crate::i18n::t("Bandcamp only plays that one to buyers")))));
        } else if host.ends_with("soundcloud.com") {
            self.spawn(move || Msg::LinkSong(crate::pages::soundcloud_link(&u)));
        } else {
            self.search_link(u);
        }
    }

    /// a link the app doesn't open itself: in Search's box, searched for
    fn search_link(&mut self, u: String) {
        let _ = self.tx.send(Msg::SetTab(1));
        let _ = self.tx.send(Msg::Search(u));
    }

    fn open_artist(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let before = self.details.len();
        self.push_detail(Detail::Artist(crate::artist::Page::new(name)));
        if self.details.len() > before {
            crate::artist::load(name.to_string(), self.tx.clone(), self.showing);
        }
    }

    /// the long-press sheet, about a song or a list
    fn open_menu(&mut self, target: Target) {
        let liked = |t: &Track| self.likes.mark(&t.key()) == Mark::Like;
        let item = |icon: &str, label: &str, code: i32| crate::MenuItem { icon: icon.into(), label: crate::i18n::t(label).into(), code };
        let (title, sub, art, items): (String, String, Option<String>, Vec<crate::MenuItem>) = match &target {
            // (a song's menu, and the player's: in the order RiMusic has its own. What's played
            // from it first, then keeping it, then where it leads, then sharing, then removing
            // and hiding; the visualizer's two last)
            Target::Song(t, in_queue, in_playlist) => {
                let mut items = Vec::new();
                if t.kind.is_none() {
                    items.push(item("wave", "Start radio", 11));
                }
                if in_queue.is_none() {
                    items.push(item("play-next", "Play next", 1));
                    items.push(item("add-queue", "Add to queue", 2));
                }
                if t.kind.as_deref() != Some("radio") && t.path.is_none() && t.url.as_deref().is_none_or(|u| !u.starts_with('/')) {
                    items.push(item("download", "Download", 7));
                }
                items.push(if liked(t) { item("heart-fill", "Unlike", 6) } else { item("heart", "Like", 6) });
                items.push(item("playlist-add", "Add to playlist", 3));
                if !t.album.is_empty() {
                    items.push(item("album", "Go to album", 5));
                }
                if !t.artist.is_empty() && t.kind.as_deref() != Some("radio") {
                    items.push(item("person", "Go to artist", 4));
                }
                if share_link(t).is_some() {
                    items.push(item("share", "Share link", 8));
                }
                if t.path.is_some() {
                    items.push(item("share", "Share file", 38));
                    items.push(item("palette", "Edit details", 37));
                }
                if in_queue.is_some() {
                    items.push(item("close", "Remove from queue", 9));
                }
                if in_playlist.is_some() {
                    items.push(item("delete", "Remove from playlist", 10));
                }
                if !t.artist.is_empty() && t.kind.is_none() {
                    items.push(item("close", "Never show this artist", 32));
                }
                (t.title.clone(), t.artist.clone(), arts_of(t, &self.mb).into_iter().next(), items)
            }
            Target::Playing => {
                let Some(t) = self.current().cloned() else { return };
                let mut items = Vec::new();
                if t.kind.as_deref() == Some("radio") && !self.on_air.is_empty() {
                    items.push(item("search", "Search for this song", 22));
                }
                if t.kind.is_none() {
                    items.push(item("wave", "Start radio", 11));
                }
                if t.kind.as_deref() != Some("radio") && t.path.is_none() && t.url.as_deref().is_none_or(|u| !u.starts_with('/')) {
                    items.push(item("download", "Download", 7));
                }
                if self.eq.available {
                    items.push(item("eq", "Equalizer", 12));
                }
                // (a Winamp skin's windows have no buttons for these: the app's own player has)
                if self.look.skin.is_some() {
                    items.push(item("sleep", "Sleep timer", 35));
                    if t.kind.as_deref() != Some("radio") {
                        items.push(item("speed", "Speed and stretch", 34));
                    }
                }
                // lyrics that came out wrong: their timing, or other ones
                if t.kind.is_none() {
                    items.push(item("search", "Search lyrics", 36));
                }
                items.push(item("playlist-add", "Add to playlist", 3));
                if !t.album.is_empty() {
                    items.push(item("album", "Go to album", 5));
                }
                if !t.artist.is_empty() && t.kind.as_deref() != Some("radio") {
                    items.push(item("person", "Go to artist", 4));
                }
                if share_link(&t).is_some() {
                    items.push(item("share", "Share link", 8));
                }
                if t.path.is_some() {
                    items.push(item("share", "Share file", 38));
                    items.push(item("palette", "Edit details", 37));
                }
                let disliked = self.likes.mark(&t.key()) == Mark::Dislike;
                items.push(if disliked { item("broken-fill", "Undo don't like", 13) } else { item("broken", "Don't like", 13) });
                if !t.artist.is_empty() && t.kind.is_none() {
                    items.push(item("close", "Never show this artist", 32));
                }
                // MilkDrop behind the player: the one drawing now kept, or another
                let preset = crate::milk::now();
                if self.look.scene == 1 && self.look.colours != 3 && !preset.is_empty() {
                    let kept = self.look.milk_favs.contains(&preset);
                    items.push(if kept { item("heart-fill", "Unlike this visualizer", 30) } else { item("heart", "Like this visualizer", 30) });
                    items.push(item("next", "Next visualizer", 31));
                }
                (t.title.clone(), t.artist.clone(), arts_of(&t, &self.mb).into_iter().next(), items)
            }
            Target::Station(t) => {
                let mine = self.my_stations.iter().any(|m| m.url == t.url);
                let mut items = vec![item("play", "Play", 14)];
                items.push(if mine { item("heart-fill", "Remove from your stations", 21) } else { item("heart", "Save to your stations", 20) });
                if mine && self.my_stations.len() > 1 {
                    items.push(item("sort", "Move up", 50));
                    items.push(item("sort", "Move down", 51));
                }
                if !mine && self.stations.iter().any(|s| s.url == t.url) {
                    items.push(item("close", "Hide this station", 52));
                }
                if t.url.as_deref().is_some_and(|u| u.starts_with("http")) {
                    items.push(item("share", "Share link", 8));
                }
                (t.title.clone(), t.artist.clone(), t.art.clone(), items)
            }
            Target::Formats(_, title, _, cover, elsewhere) => {
                let mut items: Vec<_> = BOUGHT_FORMATS.iter().enumerate().map(|(i, (_, label))| item("download", label, 100 + i as i32)).collect();
                // (found in your purchases while downloading from YouTube: that way still there)
                let elsewhere = elsewhere.iter().any(|t| !t.item.as_deref().is_some_and(|i| i.starts_with("bcfan:")));
                if elsewhere {
                    items.push(item("download", "Download from YouTube anyway", 58));
                }
                let sub = if !elsewhere { crate::i18n::t("Download as") } else { crate::i18n::t("You bought this on Bandcamp. Download as") };
                (title.clone(), sub, cover.clone(), items)
            }
            Target::Again(tracks) => {
                let have = tracks.iter().filter(|t| downloaded(t).is_some()).count();
                let missing = tracks.len() - have;
                let mut items = Vec::new();
                if missing > 0 {
                    items.push(crate::MenuItem { icon: "download".into(), label: crate::i18n::tf("Download the {} missing", &[&missing.to_string()]).into(), code: 59 });
                }
                items.push(item("download", if tracks.len() == 1 { "Download again (replace it)" } else { "Download all again (replace them)" }, 60));
                if have > 0 {
                    items.push(item("delete", if tracks.len() == 1 { "Delete the download" } else { "Delete the downloads" }, 61));
                }
                let title = if tracks.len() == 1 { tracks[0].title.clone() } else { tracks.first().map(|t| t.album.clone()).unwrap_or_default() };
                let sub = if tracks.len() == 1 { crate::i18n::t("Already downloaded") } else { crate::i18n::tf("{} of {} already downloaded", &[&have.to_string(), &tracks.len().to_string()]) };
                (title, sub, tracks.first().and_then(|t| t.art.clone()), items)
            }
            Target::List(f) => {
                let Found::List { title, by, url } = f else { return };
                let mut items = vec![item("play", "Play", 14), item("play-next", "Play next", 1), item("add-queue", "Add to queue", 2)];
                if url.starts_with("local:playlist:") {
                    // (a copy on your server: only when you say so)
                    if self.extra.iter().any(|s| matches!(s.id(), "subsonic" | "jellyfin")) {
                        let on = self.playlists.iter().any(|p| Some(p.name.as_str()) == url.strip_prefix("local:playlist:") && p.server);
                        items.push(item(if on { "check" } else { "upload" }, if on { "Also on my server: on" } else { "Also on my server" }, 61));
                    }
                    items.push(item("delete", "Delete playlist", 15));
                }
                if list_link(url).is_some() {
                    items.push(item("share", "Share link", 8));
                }
                // a podcast: yours moved or let go; one of the starting ones hidden
                if let Some(feed) = url.strip_prefix("podcast:") {
                    use nekozame_tunes_core::podcast;
                    let subs = podcast::subscriptions();
                    if subs.iter().any(|s| s.feed == feed) {
                        if subs.len() > 1 {
                            items.push(item("sort", "Move up", 53));
                            items.push(item("sort", "Move down", 54));
                        }
                        items.push(item("delete", "Unsubscribe", 55));
                    } else {
                        items.push(item("podcast", "Subscribe", 57));
                        if subs.is_empty() && self.pods_query.is_empty() {
                            items.push(item("close", "Hide this podcast", 56));
                        }
                    }
                }
                (title.clone(), by.clone(), nekozame_tunes_core::search::list_art(url), items)
            }
        };
        self.menu = Some(target);
        self.menu_showing += 1;
        let showing = self.menu_showing;
        let known = art.as_ref().and_then(|u| self.arts.lock().unwrap().memory.get(u).cloned());
        if known.is_none()
            && let Some(u) = art
        {
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                if let Some(p) = crate::home::picture(&u) {
                    let _ = tx.send(Msg::Picture(Pic::Menu(showing), p));
                }
            });
        }
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_menu_title(title.into());
            app.set_menu_sub(sub.into());
            app.set_menu_has_image(known.is_some());
            if let Some(p) = known {
                app.set_menu_image(slint::Image::from_rgba8(p));
            }
            app.set_menu_items(model(items));
            app.set_menu_open(true);
        });
    }

    /// a line of the long-press sheet, tapped
    fn menu_pick(&mut self, code: i32) {
        let Some(target) = self.menu.take() else { return };
        if code == 22 {
            self.search_on_air();
            return;
        }
        if code == 30 || code == 31 {
            let _ = self.tx.send(if code == 30 { Msg::MilkFav } else { Msg::MilkNext });
            return;
        }
        if code == 36 {
            let _ = self.tx.send(Msg::LyricOthers);
            return;
        }
        if code == 34 || code == 35 {
            self.ui(move |ui| if code == 34 { ui.global::<App>().set_speed_open(true) } else { ui.global::<App>().set_sleep_open(true) });
            return;
        }
        let target = match target {
            Target::Playing => match self.current().cloned() {
                Some(t) => Target::Song(t, self.at, None),
                None => return,
            },
            t => t,
        };
        match (target, code) {
            (Target::Song(t, _, _), 1) => self.add_next(t),
            (Target::Song(t, _, _), 2) => self.add(t),
            (Target::Song(t, _, _), 3) => {
                self.adding = vec![t];
                self.ui(|ui| ui.global::<App>().set_pick_open(true));
            }
            (Target::Song(t, _, _), 4) => {
                self.ui(|ui| ui.global::<App>().set_sheet_open(false));
                self.open_artist(&crate::artist::main_artist(&t.artist));
            }
            (Target::Song(t, _, _), 5) => {
                self.ui(|ui| ui.global::<App>().set_sheet_open(false));
                let artist = crate::artist::main_artist(&t.artist);
                let url = if t.url.as_deref().is_some_and(|u| u.starts_with('/')) { format!("local:album:{}", t.album) } else { format!("find:{artist}\u{1f}{}\u{1f}{}\u{1f}{}", t.album, t.yt.as_deref().unwrap_or(""), t.title) };
                self.pick(Found::List { url, title: t.album.clone(), by: artist });
            }
            (Target::Song(t, _, _), 6) => {
                let mark = if self.likes.mark(&t.key()) == Mark::Like { Mark::None } else { Mark::Like };
                self.mark(&t, mark);
            }
            // the artist hidden from now on: the first name of a line of several
            (Target::Song(t, _, _), 32) => {
                let name = t.artist.split([',', '&']).next().unwrap_or(&t.artist).split(" feat").next().unwrap_or("").trim().to_string();
                if !name.is_empty() && !self.hidden.iter().any(|h| h.eq_ignore_ascii_case(&name)) {
                    self.say(crate::i18n::tf("{} won't be shown again (Settings, Hidden artists)", &[&name]));
                    self.hidden.push(name);
                    self.hidden_changed();
                }
            }
            (Target::Song(t, _, _), 13) => {
                let mark = if self.likes.mark(&t.key()) == Mark::Dislike { Mark::None } else { Mark::Dislike };
                self.mark(&t, mark);
            }
            (Target::Song(t, _, _), 7) => {
                // (bought on Bandcamp: its own files offered first, better than YouTube's)
                if let Some((key, title, by, cover)) = self.bought_copy(&t) {
                    self.open_menu(Target::Formats(key, title, by, cover, vec![t]));
                    return;
                }
                // (downloaded before: asked whether again)
                if downloaded(&t).is_some() {
                    self.open_menu(Target::Again(vec![t]));
                    return;
                }
                let extra = self.extra.clone();
                self.say(crate::i18n::tf("Downloading {}…", &[&t.title]));
                self.spawn(move || Msg::Downloaded(crate::download::song(t, &extra).map(|p| p.display().to_string())));
            }
            (Target::Song(t, _, _), 37) => self.tags_open(t),
            (Target::Song(t, _, _), 38) => {
                if !t.path.as_deref().is_some_and(|p| java::share_file(p, &share_words(&t))) {
                    java::share(&share_words(&t));
                }
            }
            (Target::Song(t, _, _), 8) => {
                if let Some(link) = share_link(&t) {
                    let _ = link;
                    java::share(&share_words(&t));
                }
            }
            (Target::Song(_, Some(i), _), 9) => self.remove_queue(i),
            (Target::Song(_, _, Some((name, i))), 10) => {
                if let Some(p) = self.playlists.iter_mut().find(|p| p.name == name)
                    && i < p.tracks.len()
                {
                    p.tracks.remove(i);
                    p.dirty = p.sync;
                    store::save_playlist(p);
                    let pl = p.clone();
                    self.to_servers(&pl);
                    if pl.sync && self.setup.on("account") {
                        self.sync_playlist(pl);
                    }
                    if let Some(Detail::List { items, .. }) = self.details.last_mut().map(|d| &mut d.1)
                        && i < items.len()
                    {
                        items.remove(i);
                    }
                    self.show_detail();
                    self.show_playlists();
                }
            }
            (Target::Song(t, _, _), 11) => self.start_radio(t),
            (_, 12) => {
                self.ui(|ui| {
                    let app = ui.global::<App>();
                    app.set_eq_open(true);
                });
            }
            (Target::Station(t), 14) => {
                let at = self.shown_stations.iter().position(|s| s.url == t.url);
                match at {
                    Some(i) => {
                        let all = self.shown_stations.clone();
                        self.replace(all, i);
                    }
                    None => self.replace(vec![t], 0),
                }
            }
            (Target::Station(t), 20) => {
                if !self.my_stations.iter().any(|m| m.url == t.url) {
                    let name = t.title.clone();
                    self.my_stations.insert(0, t);
                    store::save(&my_stations_file(), &self.my_stations);
                    self.show_stations();
                    self.say(crate::i18n::tf("Added {}", &[&name]));
                }
            }
            (Target::Station(t), c @ (50 | 51)) => {
                if let Some(i) = self.my_stations.iter().position(|m| m.url == t.url) {
                    let j = if c == 50 { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < self.my_stations.len()) };
                    if let Some(j) = j {
                        self.my_stations.swap(i, j);
                        store::save(&my_stations_file(), &self.my_stations);
                        self.show_stations();
                    }
                }
            }
            (Target::Station(t), 52) => {
                if let Some(u) = t.url.clone() {
                    let mut hidden: Vec<String> = store::load(&hidden_stations_file());
                    hidden.push(u);
                    store::save(&hidden_stations_file(), &hidden);
                    self.stations.retain(|s| s.url != t.url);
                    self.show_stations();
                }
            }
            (Target::List(Found::List { url, title, by }), c @ 53..=57) if url.starts_with("podcast:") => {
                use nekozame_tunes_core::podcast;
                let feed = &url["podcast:".len()..];
                match c {
                    57 => podcast::subscribe(&podcast::Show { title: title.clone(), by: by.clone(), feed: feed.to_string() }),
                    53 => podcast::move_subscription(feed, true),
                    54 => podcast::move_subscription(feed, false),
                    55 => podcast::unsubscribe(feed),
                    _ => podcast::hide(feed),
                }
                self.find_pods(self.pods_query.clone());
            }
            (Target::Station(t), 21) => {
                self.my_stations.retain(|m| m.url != t.url);
                store::save(&my_stations_file(), &self.my_stations);
                self.show_stations();
            }
            (Target::Station(t), 8) => {
                if let Some(u) = t.url {
                    java::share(&format!("{}\n{u}", t.title));
                }
            }
            (Target::List(Found::List { title, by, url }), 8) => {
                if let Some(link) = list_link(&url) {
                    java::share(&list_words(&title, &by, &link));
                }
            }
            (Target::Formats(.., elsewhere), 58) => self.download_or_ask(elsewhere),
            (Target::Again(tracks), 59) => self.download_songs(tracks.into_iter().filter(|t| downloaded(t).is_none()).collect()),
            (Target::Again(tracks), 61) => {
                let files: Vec<String> = tracks.iter().filter_map(downloaded).collect();
                self.spawn(move || {
                    let gone = delete_downloads(&files);
                    Msg::DownloadsDeleted(gone, files.len() - gone)
                });
            }
            (Target::Again(tracks), 60) => {
                // (the files there now go first: a new one may be another kind, .opus for .m4a)
                for t in &tracks {
                    if let Some(p) = downloaded(t) {
                        let _ = std::fs::remove_file(&p);
                    }
                }
                self.download_songs(tracks);
            }
            (Target::Formats(key, ..), c) if (100..100 + BOUGHT_FORMATS.len() as i32).contains(&c) => {
                let format = BOUGHT_FORMATS[(c - 100) as usize].0;
                self.say("Getting your purchase ready…");
                self.spawn(move || Msg::Downloaded(sources::fan().and_then(|f| crate::download::purchase(&f, &key, format)).map(|n| crate::i18n::tf("{} files", &[&n.to_string()]))));
            }
            (Target::List(f), 14) => {
                self.pick(f);
                let _ = self.tx.send(Msg::PlayList);
            }
            (Target::List(Found::List { url, .. }), 1 | 2) => {
                // its songs, got first, then into the queue
                let next = code == 1;
                if let Some(name) = url.strip_prefix("local:playlist:") {
                    let songs = self.playlists.iter().find(|p| p.name == name).map(|p| p.tracks.clone()).unwrap_or_default();
                    self.queue_all(songs, next);
                    return;
                }
                let server = sources::owner(&self.extra, &url).cloned();
                let local: Option<Vec<Track>> = url.strip_prefix("local:album:").map(|a| self.local.iter().filter(|t| t.album == a).cloned().collect());
                if let Some(l) = local {
                    self.queue_all(l, next);
                    return;
                }
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let r = match server {
                        Some(s) => s.open(&url),
                        None if url.starts_with("podcast:") => nekozame_tunes_core::podcast::Podcasts.open(&url),
                        None if url.starts_with("bandcamp:") => crate::pages::Bandcamp.open(&url),
                        None if url.starts_with("find:") => {
                            use nekozame_tunes_core::search::{self, Kind};
                            let what = find_parts(&url["find:".len()..]).0;
                            match search::search(&what, Kind::Albums).ok().and_then(|f| f.into_iter().find_map(|x| if let Found::List { url, .. } = x { Some(url) } else { None })) {
                                Some(u) => open_youtube(&u),
                                None => Err(crate::i18n::t("Not on YouTube Music")),
                            }
                        }
                        None => open_youtube(&url),
                    };
                    let _ = tx.send(Msg::QueueAll(r.map(|(_, t)| t), next));
                });
            }
            (Target::List(Found::List { url, .. }), 61) => {
                let Some(name) = url.strip_prefix("local:playlist:") else { return };
                if let Some(p) = self.playlists.iter_mut().find(|p| p.name == name) {
                    p.server = !p.server;
                    store::save_playlist(p);
                    let p = p.clone();
                    if p.server {
                        self.say(crate::i18n::tf("{} goes to your server too, with the songs it has", &[&p.name]));
                        self.to_servers(&p);
                    } else {
                        self.say(crate::i18n::tf("{} isn't sent to your server any more (the copy there stays)", &[&p.name]));
                    }
                }
            }
            (Target::List(Found::List { url, .. }), 15) => {
                if let Some(name) = url.strip_prefix("local:playlist:") {
                    store::delete_playlist(name);
                    self.playlists = store::playlists();
                    self.show_playlists();
                }
            }
            _ => {}
        }
    }

    /// songs into the queue: next, or at its end
    fn queue_all(&mut self, mut songs: Vec<Track>, next: bool) {
        // (a radio's songs, an album's: not the artists you hid)
        songs.retain(|t| !store::is_hidden(&self.hidden, &t.artist));
        if songs.is_empty() {
            return;
        }
        let n = songs.len().to_string();
        let at = if next { self.at.map(|a| a + 1).unwrap_or(self.queue.len()).min(self.queue.len()) } else { self.queue.len() };
        for (k, t) in songs.into_iter().enumerate() {
            self.queue.insert(at + k, t);
        }
        self.forget_next();
        self.show_queue();
        self.say(crate::i18n::tf("Added {} songs", &[&n]));
    }

    /// a song liked, disliked or neither, everywhere it shows
    fn mark(&mut self, t: &Track, mark: Mark) {
        self.likes.set(&t.key(), mark, now());
        self.likes.save();
        self.liked_songs.retain(|x| x.key() != t.key());
        if mark == Mark::Like {
            self.liked_songs.insert(0, t.clone());
        }
        store::save(&liked_file(), &self.liked_songs);
        self.learn_mark(t, mark);
        self.show_now();
        self.show_queue();
        self.show_library();
        self.send_likes();
        // (a song of your server's: liked or not there too, as a star or a favorite)
        if mark != Mark::Dislike
            && let Some(src) = t.item.as_deref().and_then(|i| sources::owner(&self.extra, i)).filter(|s| matches!(s.id(), "subsonic" | "jellyfin")).cloned()
        {
            let (t, tx) = (t.clone(), self.tx.clone());
            std::thread::spawn(move || {
                if let Err(e) = src.set_liked(&t, mark == Mark::Like) {
                    let _ = tx.send(Msg::Say(crate::i18n::tf("Your server didn't take the like: {}", &[&e])));
                }
            });
        }
    }

    /// a playlist of yours, the same on your servers (Subsonic, Jellyfin): their own songs in
    /// it, in a playlist of that name there (made, or its songs replaced)
    fn to_servers(&self, p: &Playlist) {
        if !p.server {
            return;
        }
        for src in self.extra.iter().filter(|s| matches!(s.id(), "subsonic" | "jellyfin")) {
            let prefix = format!("{}:", src.id());
            let (src, name, tx, all) = (src.clone(), p.name.clone(), self.tx.clone(), p.tracks.clone());
            std::thread::spawn(move || {
                // its own songs as they are; the others (YouTube's, SoundCloud's…) when the
                // server has that very song (the same artist and title), else left out there
                let w = |x: &str| x.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
                let songs: Vec<Track> = all
                    .iter()
                    .filter(|t| t.kind.is_none())
                    .filter_map(|t| {
                        if t.item.as_deref().is_some_and(|i| i.starts_with(&prefix)) {
                            return Some(t.clone());
                        }
                        let (artist, title) = (w(t.artist.split([',', '&']).next().unwrap_or(&t.artist)), w(&mb::plain_title(&t.title)));
                        if artist.is_empty() || title.is_empty() {
                            return None;
                        }
                        src.search(&format!("{} {}", t.artist, mb::plain_title(&t.title))).ok()?.into_iter().find_map(|f| match f {
                            Found::Song(x) if w(&x.title) == title && w(&x.artist).contains(&artist) => Some(x),
                            _ => None,
                        })
                    })
                    .collect();
                if songs.is_empty() {
                    return;
                }
                if let Err(e) = src.save_playlist(&name, &songs) {
                    let _ = tx.send(Msg::Say(crate::i18n::tf("{} not saved on your server: {}", &[&name, &e])));
                }
            });
        }
    }

    /// songs into a playlist (made when it's new)
    fn save_to_playlist(&mut self, name: &str, tracks: Vec<Track>, new: bool) {
        let logged = self.setup.on("account") && account().is_ok();
        let mut p = self.playlists.iter().find(|p| p.name == name).cloned().unwrap_or_else(|| Playlist { name: name.to_string(), sync: logged && new, ..Default::default() });
        for t in tracks {
            self.learn_added(&t);
            p.tracks.push(t);
        }
        p.dirty = p.sync;
        store::save_playlist(&p);
        self.to_servers(&p);
        if p.sync && logged && !p.tracks.is_empty() {
            self.sync_playlist(p);
        }
        self.playlists = store::playlists();
        self.show_playlists();
    }

    /// a radio from a song: songs by its artist and artists like it (ListenBrainz), mixed
    fn start_radio(&mut self, seed: Track) {
        let name = crate::artist::main_artist(&seed.artist);
        let learner = self.learner.clone();
        self.say(crate::i18n::tf("Radio from {}", &[&seed.title]));
        self.replace(vec![seed.clone()], 0);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mbid = nekozame_tunes_core::artist::find(&name).ok().flatten();
            let mut artists: Vec<String> = vec![name.clone()];
            if let Some(id) = mbid {
                artists.extend(nekozame_tunes_core::similar::artists(&id).unwrap_or_default().into_iter().take(10).map(|a| a.name));
            }
            let mut songs = songs_by(&artists, 3);
            songs.retain(|t| t.key() != seed.key());
            let songs = ranked(&learner, songs, 30);
            let _ = tx.send(Msg::QueueAll(Ok(songs), false));
        });
    }

    /// the library: what you played, liked, saved and downloaded, and your files; filtered,
    /// found, ordered
    fn show_library(&mut self) {
        // the artists you follow: their names, each opening its page
        if self.lib_filter == 5 {
            let q = self.lib_query.clone();
            let mut names: Vec<String> = self.saved.artists.iter().map(|a| a.name.clone()).filter(|n| q.is_empty() || n.to_lowercase().contains(&q)).collect();
            if self.look.lib_sort != 0 {
                names.sort_by_key(|n| n.to_lowercase());
            }
            let lines: Vec<RowData> = names.iter().map(|n| RowData { title: n.into(), sub: "".into(), right: "".into(), tag: "".into(), kind: 1, current: false, liked: false, src: "", ai: false, q: "".into(), got: false }).collect();
            self.set_arts(5, names.iter().map(|_| Vec::new()).collect());
            let empty: SharedString = crate::i18n::t(if q.is_empty() { "Artists you follow show up here." } else { "Nothing found" }).into();
            self.lib.clear();
            self.lib_artists = names;
            self.ui(move |ui| {
                ui.global::<App>().set_lib_empty(empty);
                ui.global::<App>().set_lib_rows(rows(lines));
            });
            return;
        }
        let mut all: Vec<Track> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut take = |t: &Track, all: &mut Vec<Track>| {
            if t.kind.as_deref() != Some("radio") && seen.insert(t.key()) {
                all.push(t.clone());
            }
        };
        match self.lib_filter {
            2 => self.downloads.iter().for_each(|t| take(t, &mut all)),
            3 => self.local.iter().for_each(|t| take(t, &mut all)),
            // what was played, the latest first (its own tab: not in the rest)
            4 => store::history().iter().for_each(|p| take(&p.track, &mut all)),
            _ => {
                for t in self.liked_songs.iter().chain(self.playlists.iter().flat_map(|p| &p.tracks)).chain(&self.downloads) {
                    take(t, &mut all);
                }
                // (all of it: your files and what you bought on Bandcamp too)
                if self.lib_filter == 0 {
                    for t in self.local.iter().chain(&self.bought) {
                        take(t, &mut all);
                    }
                }
            }
        }
        if self.lib_filter == 1 {
            all.retain(|t| self.likes.mark(&t.key()) == Mark::Like);
        }
        // the places these songs come from, as chips; then only the one picked
        let mut places: Vec<&'static str> = Vec::new();
        for t in &all {
            let p = lib_place(t);
            if !p.is_empty() && !places.contains(&p) {
                places.push(p);
            }
        }
        places.sort_by_key(|p| LIB_PLACES.iter().position(|x| x.0 == *p).unwrap_or(99));
        if self.lib_place.is_some_and(|p| !places.contains(&p)) {
            self.lib_place = None;
        }
        if let Some(p) = self.lib_place {
            all.retain(|t| lib_place(t) == p);
        }
        let chips: Vec<ChipItem> = places
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (_, label, icon) = LIB_PLACES.iter().find(|x| x.0 == *p).copied().unwrap_or((p, p, ""));
                ChipItem { label: crate::i18n::t(label).into(), code: i as i32, icon: icon.into() }
            })
            .collect();
        let on = self.lib_place.and_then(|p| places.iter().position(|x| *x == p)).map(|i| i as i32).unwrap_or(-1);
        self.lib_places = places;
        self.ui(move |ui| {
            ui.global::<App>().set_lib_places(model_of(chips));
            ui.global::<App>().set_lib_place(on);
        });
        if !self.lib_query.is_empty() {
            let q = &self.lib_query;
            all.retain(|t| [&t.title, &t.artist, &t.album].iter().any(|x| x.to_lowercase().contains(q)));
        }
        match if self.lib_filter == 4 { 0 } else { self.look.lib_sort } {
            1 => all.sort_by_key(|t| t.title.to_lowercase()),
            2 => all.sort_by(|a, b| (a.artist.to_lowercase(), a.album.to_lowercase()).cmp(&(b.artist.to_lowercase(), b.album.to_lowercase()))),
            _ => {}
        }
        let current = self.current().map(|t| t.key());
        // as albums (not History: that's an order of plays): the songs gathered by album and
        // artist, in the order their first song comes; songs without an album left out
        if self.look.lib_albums && self.lib_filter != 4 {
            let mut groups: Vec<(String, String, Vec<Track>)> = Vec::new();
            for t in all.iter().filter(|t| !t.album.trim().is_empty()) {
                let artist = t.artist.split([',', '&']).next().unwrap_or("").trim().to_string();
                match groups.iter_mut().find(|g| g.0.eq_ignore_ascii_case(&t.album) && g.1.eq_ignore_ascii_case(&artist)) {
                    Some(g) => g.2.push(t.clone()),
                    None => groups.push((t.album.clone(), artist, vec![t.clone()])),
                }
            }
            match self.look.lib_sort {
                1 => groups.sort_by_key(|g| g.0.to_lowercase()),
                2 => groups.sort_by(|a, b| (a.1.to_lowercase(), a.0.to_lowercase()).cmp(&(b.1.to_lowercase(), b.0.to_lowercase()))),
                _ => {}
            }
            // (an album's songs in its own order, when they say their number)
            for g in &mut groups {
                g.2.sort_by_key(|t| t.place_in_album());
            }
            let lines: Vec<RowData> = groups
                .iter()
                .map(|(album, artist, songs)| {
                    let n = songs.len();
                    let count = if n == 1 { crate::i18n::t("1 song") } else { crate::i18n::tf("{} songs", &[&n.to_string()]) };
                    let sub = if artist.is_empty() { count } else { format!("{artist} · {count}") };
                    let playing = songs.iter().any(|t| Some(t.key()) == current);
                    RowData { title: album.into(), sub: sub.into(), right: "".into(), tag: "".into(), kind: 2, current: playing, liked: false, src: "", ai: false, q: "".into(), got: false }
                })
                .collect();
            self.set_arts(5, groups.iter().map(|g| g.2.iter().find_map(|t| arts_of(t, &self.mb).into_iter().next()).into_iter().collect()).collect());
            let empty: SharedString = crate::i18n::t(if self.lib_query.is_empty() { "Albums of the songs here show up here." } else { "Nothing found" }).into();
            self.ui(move |ui| ui.global::<App>().set_lib_empty(empty));
            self.lib = all;
            self.lib_album_list = groups;
            self.ui(move |ui| ui.global::<App>().set_lib_rows(rows(lines)));
            return;
        }
        let lines: Vec<RowData> = all.iter().map(|t| song_row(t, Some(t.key()) == current, &self.likes)).collect();
        self.set_arts(5, all.iter().map(|t| arts_of(t, &self.mb)).collect());
        let empty = match self.lib_filter {
            _ if !self.lib_query.is_empty() => "Nothing found",
            1 => "Songs you like show up here.",
            2 => "Downloaded songs show up here.",
            3 if !java::audio_allowed() => "No permission for the music on the phone",
            3 => "No music found in Music or Download",
            4 => "Songs you play show up here.",
            _ => "Songs you like, save or download show up here.",
        };
        let empty: SharedString = crate::i18n::t(empty).into();
        self.ui(move |ui| ui.global::<App>().set_lib_empty(empty));
        self.lib = all;
        self.ui(move |ui| ui.global::<App>().set_lib_rows(rows(lines)));
    }

    /// your downloads (Music/nekozame-tunes): read without asking, they're the app's own
    fn load_downloads(&self) {
        self.spawn(|| Msg::Downloads(media::scan(&[&crate::download::music_dir()])));
    }

    /// the equalizer, as the phone offers it and as it's set
    fn show_eq(&self) {
        let eq = self.eq.clone();
        let look = self.look.clone();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_eq_available(eq.available);
            app.set_eq_on(look.eq_on);
            app.set_eq_preset(look.eq_preset);
            app.set_eq_presets(model(eq.presets.iter().map(|p| crate::i18n::t(p).into()).collect::<Vec<SharedString>>()));
            let bands: Vec<crate::EqBand> = eq.freqs.iter().enumerate().map(|(i, f)| crate::EqBand { label: crate::sound::label(*f).into(), level: eq.shown(eq.levels.get(i).copied().unwrap_or(0)), db: eq.levels.get(i).copied().unwrap_or(0) as f32 / 100.0 }).collect();
            app.set_eq_bands(model(bands));
            app.set_has_bass(eq.bass);
            app.set_has_virt(eq.virt);
            app.set_bass(look.bass as f32 / 1000.0);
            app.set_eq_preamp(look.preamp);
            app.set_virt(look.virt as f32 / 1000.0);
        });
    }

    /// one band at this level (held to what the equalizer takes), the others as they are
    fn set_eq_millibels(&mut self, i: usize, mb: i32) {
        if self.look.eq_levels.len() != self.eq.freqs.len() {
            self.look.eq_levels = self.eq.levels.clone();
            self.look.eq_levels.resize(self.eq.freqs.len(), 0);
        }
        let (lo, hi) = (self.eq.min.min(self.eq.max), self.eq.max.max(self.eq.min));
        if let Some(l) = self.look.eq_levels.get_mut(i) {
            *l = mb.clamp(lo, hi);
        }
        self.look.eq_preset = -1;
        self.apply_eq();
    }

    /// the equalizer as set, onto the player's sound; what it shows after
    fn apply_eq(&mut self) {
        store::save(&look_file(), &self.look);
        let l = &self.look;
        java::set_eq(l.eq_on, l.eq_preset, &l.eq_levels, l.bass, l.virt);
        java::set_preamp(l.preamp * 12.0);
        if l.eq_preset < 0 && l.eq_levels.len() == self.eq.freqs.len() {
            self.eq.levels = l.eq_levels.clone();
        }
        self.show_eq();
        // a preset's own levels, once Android has it on
        self.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            Msg::EqInfo(java::eq_info())
        });
    }

    /// the sound as set, at the start
    /// the headphone's correction as set: onto the engine; its name and those kept, shown
    fn show_headphones(&mut self) {
        // (one set before there was a list of them: kept too)
        if let Some(c) = self.look.headphones.clone() {
            if !self.look.headphones_kept.contains(&c) {
                self.look.headphones_kept.insert(0, c);
            }
        }
        crate::engine::set_correction(self.look.headphones.as_ref());
        let name = self.look.headphones.as_ref().map(|c| c.name.clone()).unwrap_or_default();
        let on = self.look.headphones.as_ref().and_then(|c| self.look.headphones_kept.iter().position(|k| k == c)).map(|i| i as i32).unwrap_or(-1);
        let names: Vec<SharedString> = self.look.headphones_kept.iter().map(|c| c.name.as_str().into()).collect();
        let about: Vec<SharedString> = self.look.headphones_kept.iter().map(|c| headphone_about(&c.form, &c.by).into()).collect();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_headphone_name(name.into());
            app.set_headphone_saved(model(names));
            app.set_headphone_saved_about(model(about));
            app.set_headphone_on(on);
        });
    }

    /// the song told to ListenBrainz and Libre.fm, where logged in: as playing now, or (with
    /// when it started) as listened to
    fn scrobble(&self, t: &Track, started: Option<u64>) {
        use nekozame_tunes_core::scrobble;
        let s = self.scrobbling.clone();
        if s.lb_token.is_empty() && s.libre_key.is_empty() && s.last_session.is_empty() {
            return;
        }
        let t = t.clone();
        std::thread::spawn(move || {
            if !s.lb_token.is_empty() {
                let r = match started {
                    Some(at) => scrobble::listened(&s.lb_token, &t, at),
                    None => scrobble::playing_now(&s.lb_token, &t),
                };
                if let Err(e) = r {
                    log::warn!("ListenBrainz: not told: {e}");
                }
            }
            if !s.libre_key.is_empty() {
                let r = match started {
                    Some(at) => scrobble::fm_scrobble(&scrobble::Fm::libre(), &s.libre_key, &t, at),
                    None => scrobble::fm_now(&scrobble::Fm::libre(), &s.libre_key, &t),
                };
                if let Err(e) = r {
                    log::warn!("Libre.fm: not told: {e}");
                }
            }
            if !s.last_session.is_empty() {
                let app = scrobble::Fm::last(&s.last_key, &s.last_secret);
                let r = match started {
                    Some(at) => scrobble::fm_scrobble(&app, &s.last_session, &t, at),
                    None => scrobble::fm_now(&app, &s.last_session, &t),
                };
                if let Err(e) = r {
                    log::warn!("Last.fm: not told: {e}");
                }
            }
        });
    }

    /// the reverb as set: onto the engine, and shown
    fn show_space(&self) {
        use nekozame_tunes_core::space;
        let sp = self.look.space.clone();
        crate::engine::set_space(Some(sp.clone()));
        let names: Vec<SharedString> = match sp.kind {
            1 => space::PS1.iter().map(|p| crate::i18n::t(p.0).into()).collect(),
            2 => space::PLACES.iter().map(|p| crate::i18n::t(p.0).into()).collect(),
            _ => Vec::new(),
        };
        let name: String = names.get(sp.preset).map(|n| n.to_string()).unwrap_or_default();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_space_kind(sp.kind as i32);
            app.set_space_preset(sp.preset as i32);
            app.set_space_presets(model(names));
            app.set_space_name(name.into());
            app.set_space_amount(sp.amount);
            app.set_space_size((sp.size / 0.5).ln() / 4f32.ln());
            app.set_space_decay((sp.decay / 0.3).ln() / 10f32.ln());
            app.set_space_distance(sp.distance);
            app.set_space_feedback((sp.fb + 1.0) / 2.0);
            app.set_space_damping((sp.damp + 1.0) / 2.0);
            app.set_space_width(sp.cross);
            app.set_space_comb(sp.comb);
            app.set_space_pre(sp.pre);
            app.set_space_post(sp.post);
            app.set_space_rate([0, 44100, 32000, 22050, 11025].iter().position(|r| *r == sp.rate).unwrap_or(0) as i32);
            app.set_space_smooth(sp.smooth);
            app.set_space_input(sp.input as i32);
        });
    }

    /// a file's details page, opened for this song
    fn tags_open(&mut self, t: Track) {
        self.tags_found.clear();
        self.tags_picked = None;
        self.tags_waiting = None;
        let (title, artist, album, year) = (t.title.clone(), t.artist.clone(), t.album.clone(), t.year.clone().unwrap_or_default());
        let file = t.path.clone().unwrap_or_default();
        self.tags_of = Some(t);
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_tags_title(title.into());
            app.set_tags_artist(artist.into());
            app.set_tags_album(album.into());
            app.set_tags_year(year.into());
            app.set_tags_file(file.rsplit('/').next().unwrap_or("").into());
            app.set_tags_found(model(Vec::<SharedString>::new()));
            app.set_tags_found_about(model(Vec::<SharedString>::new()));
            app.set_tags_status("".into());
            app.set_tags_serial(app.get_tags_serial() + 1);
            app.set_tags_open(true);
        });
    }

    /// the details are kept: every copy of the song the app holds says them now
    fn tags_done(&mut self, path: &str, e: &crate::tags::Edit) {
        self.tags_waiting = None;
        for list in [&mut self.local, &mut self.downloads, &mut self.queue] {
            for t in list.iter_mut().filter(|t| t.path.as_deref() == Some(path)) {
                crate::tags::onto(t, e);
            }
        }
        self.ui(|ui| ui.global::<App>().set_tags_open(false));
        if self.current().is_some_and(|t| t.path.as_deref() == Some(path)) {
            let t = self.current().cloned().unwrap();
            java::describe(&t.title, &t.artist, &t.album);
            self.show_now();
            self.fetch_cover_again(t);
        }
        self.show_queue();
        self.show_results();
        self.show_library();
    }

    fn show_ai(&self) {
        let r = self.look.ai.clone();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_unknown_artists(r.action as i32);
            app.set_ai_youtube(r.by_youtube);
            app.set_ai_mass(r.by_mass);
            app.set_ai_mass_limit(r.mass as i32);
            app.set_ai_tag(r.by_tag);
            app.set_ai_nothing(r.by_nothing);
            app.set_ai_trust_mb(r.trust_musicbrainz);
            app.set_ai_trust_pages(r.trust_pages);
            app.set_ai_trust_before(r.trust_before);
        });
    }

    /// the phone's music files by folder, shown in Settings; and those of the folders left on
    /// read, off this thread, into the library
    fn read_folders(&mut self) {
        let mut counts: std::collections::HashMap<String, usize> = Default::default();
        for p in &self.local_paths {
            *counts.entry(media::music_folder(p)).or_default() += 1;
        }
        let mut folders: Vec<(String, usize)> = counts.into_iter().collect();
        // (by name: a folder and the ones under it together)
        folders.sort_by_key(|a| a.0.to_lowercase());
        self.folders = folders;
        // a top folder switched off by an earlier version: each folder under it off instead
        let mut off = self.look.folders_off.clone();
        let mut moved = false;
        for o in self.look.folders_off.clone() {
            let under: Vec<String> = self.folders.iter().map(|f| f.0.clone()).filter(|n| n.starts_with(&format!("{o}/"))).collect();
            if !under.is_empty() {
                off.retain(|x| *x != o);
                off.extend(under);
                moved = true;
            }
        }
        if moved {
            self.look.folders_off = off.clone();
            store::save(&look_file(), &self.look);
        }
        let count = |n: usize| if n == 1 { crate::i18n::t("1 song") } else { crate::i18n::tf("{} songs", &[&n.to_string()]) };
        let names: Vec<SharedString> = self.folders.iter().map(|(name, n)| format!("{name} · {}", count(*n)).into()).collect();
        let on: Vec<bool> = self.folders.iter().map(|(name, _)| !off.contains(name)).collect();
        let total: usize = self.folders.iter().filter(|(name, _)| !off.contains(name)).map(|f| f.1).sum();
        let said = count(total);
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_folders(model(names));
            app.set_folders_on(model(on));
            app.set_folders_total(said.into());
        });
        let paths: Vec<String> = self.local_paths.iter().filter(|p| !off.contains(&media::music_folder(p))).cloned().collect();
        self.scanning = true;
        self.spawn(move || Msg::Local(media::songs_of(&paths)));
    }

    /// the themes kept, shown; and the one on worn (under a Winamp skin when one is on: the
    /// skin's colours win while it is)
    /// the picker put where the colour tuned is (a theme or one of its colours just chosen)
    fn palette_place(&mut self) {
        if let Some(p) = self.look.palette_on.and_then(|i| self.look.palettes.get(i)) {
            self.palette_hsv = rgb_hsv(p.colours[self.palette_slot]);
        }
    }

    fn show_palettes(&self) {
        let on = self.look.palette_on.filter(|i| *i < self.look.palettes.len());
        let names: Vec<SharedString> = self.look.palettes.iter().map(|p| p.name.as_str().into()).collect();
        let colours = on.map(|i| self.look.palettes[i].colours);
        let slot = self.palette_slot;
        let hsl = self.palette_hsv;
        let name = on.map(|i| self.look.palettes[i].name.clone()).unwrap_or_default();
        let skinned = self.look.skin.is_some();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_palettes(model(names));
            app.set_palette_on(on.map(|i| i as i32).unwrap_or(-1));
            app.set_palette_slot(slot as i32);
            let shown: Vec<slint::Color> = colours.map(|c| c.iter().map(|c| slint::Color::from_rgb_u8(c[0], c[1], c[2])).collect()).unwrap_or_default();
            app.set_palette_colours(model(shown));
            // (not while it's being typed: the same words set again would move the cursor)
            if app.get_palette_name().trim() != name {
                app.set_palette_name(name.into());
            }
            app.set_palette_hue(hsl.0);
            app.set_palette_sat(hsl.1);
            app.set_palette_light(hsl.2);
            if !skinned {
                skin::theme(&ui, colours);
            }
        });
    }

    /// the picture's motion as set: the tilt listened to or not, and shown
    fn show_motion(&self) {
        let m = self.look.motion;
        motion::TILT.store(m != 0, std::sync::atomic::Ordering::Relaxed);
        java::tilt(m != 0);
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_motion(m);
            if m == 0 {
                app.set_tilt_x(0.0);
                app.set_tilt_y(0.0);
            }
        });
    }

    fn show_scrobbling(&self) {
        let (lb, libre, last) = (self.scrobbling.lb_name.clone(), self.scrobbling.libre_user.clone(), self.scrobbling.last_user.clone());
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_lb_name(lb.into());
            app.set_libre_name(libre.into());
            app.set_last_name(last.into());
        });
    }

    fn sound_at_start(&mut self) {
        if !std::mem::replace(&mut self.scrobbling_read, true) {
            self.scrobbling = Scrobbling::read();
        }
        if let Some(t) = self.current().cloned() {
            self.mend(&t);
        }
        self.show_scrobbling();
        self.show_motion();
        self.show_palettes();
        self.show_ai();
        self.show_space();
        let yt_feed = self.look.yt_feed;
        self.ui(move |ui| ui.global::<App>().set_yt_feed(yt_feed));
        let (surround, multi) = (self.look.surround, self.look.multi);
        crate::engine::set_surround(if surround { 1.0 } else { 0.0 });
        crate::engine::set_multi(multi);
        self.ui(move |ui| {
            ui.global::<App>().set_surround(surround);
            ui.global::<App>().set_multi(multi);
        });
        self.show_headphones();
        let pause = !self.look.over_others;
        java::set_pause_for_others(pause);
        self.ui(move |ui| ui.global::<App>().set_pause_for_others(pause));
        let balance = self.look.balance;
        java::set_balance(balance);
        self.ui(move |ui| ui.global::<App>().set_balance(balance));
        let l = &self.look;
        crate::engine::set_on(l.hifi);
        crate::engine::set_mono(l.mono);
        if l.eq_on {
            java::set_eq(l.eq_on, l.eq_preset, &l.eq_levels, l.bass, l.virt);
            java::set_preamp(l.preamp * 12.0);
        }
        java::set_crossfade(l.crossfade * 1000);
        self.spawn(|| Msg::EqInfo(java::eq_info()));
    }

    /// Back: the top thing open closed (a sheet, the player, a page over the tab), then Home;
    /// on Home with nothing open, the app goes to the back
    fn back(&mut self) {
        let details = !self.details.is_empty();
        let tx = self.tx.clone();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            if app.get_zoom_open() {
                app.set_zoom_open(false);
            } else if app.get_menu_open() {
                app.set_menu_open(false);
            } else if app.get_pick_open() {
                app.set_pick_open(false);
            } else if app.get_sleep_open() {
                app.set_sleep_open(false);
            } else if app.get_lyric_choices_open() {
                app.set_lyric_choices_open(false);
            } else if app.get_speed_open() {
                app.set_speed_open(false);
            } else if app.get_paste_open() {
                app.set_paste_open(false);
            } else if app.get_form_open() {
                let _ = tx.send(Msg::CancelServer);
            } else if !app.get_scrobble_form().is_empty() {
                app.set_scrobble_form("".into());
            } else if app.get_palettes_open() {
                app.set_palettes_open(false);
            } else if app.get_folders_open() {
                app.set_folders_open(false);
            } else if app.get_storage_open() {
                app.set_storage_open(false);
            } else if app.get_ai_open() {
                app.set_ai_open(false);
            } else if app.get_tags_open() {
                app.set_tags_open(false);
            } else if app.get_space_open() {
                app.set_space_open(false);
            } else if app.get_headphones_open() {
                app.set_headphones_open(false);
            } else if app.get_eq_open() && app.get_eq_ask() >= 0 {
                app.set_eq_ask(-1);
            } else if app.get_eq_open() {
                app.set_eq_open(false);
            } else if app.get_rewind_open() {
                app.set_rewind_open(false);
            } else if app.get_stats_open() {
                app.set_stats_open(false);
            } else if app.get_hidden_open() {
                app.set_hidden_open(false);
            } else if app.get_presets_open() {
                app.set_presets_open(false);
            } else if app.get_skins_open() {
                app.set_skins_open(false);
            } else if app.get_queue_open() {
                app.set_queue_open(false);
            } else if app.get_lyrics_mode() && app.get_sheet_open() {
                app.set_lyrics_mode(false);
            } else if app.get_sheet_open() {
                app.set_sheet_open(false);
            } else if app.get_tastes_open() {
                let _ = tx.send(Msg::TastesClose);
            } else if app.get_login_ask() != "" {
                let _ = tx.send(Msg::LoginNo);
            } else if app.get_setup() {
                let _ = tx.send(Msg::SetupDone);
            } else if details {
                let _ = tx.send(Msg::CloseDetail);
            } else if app.get_tab() != 0 {
                let _ = tx.send(Msg::SetTab(0));
            } else {
                java::to_back();
            }
        });
    }

    /// a song that won't play. One that never started goes on to the next (not a station; and
    /// not when several in a row failed). One that was playing and stopped stays where it is,
    /// paused: Play goes on from there. Without network nothing is skipped: the songs are fine,
    /// it's the connection (a file of the phone's doesn't need it)
    fn failed(&mut self, offline: bool) {
        self.fails += 1;
        let Some(t) = self.current().cloned() else { return };
        let heard = t.kind.is_none() && self.last.position > 1.0;
        if heard {
            self.retry_at = Some((t.key(), self.last.position));
        }
        let skip = !heard && self.fails <= 3 && t.kind.as_deref() != Some("radio") && self.next_place().is_some();
        let file = t.path.is_some();
        let (tx, n) = (self.tx.clone(), self.play);
        std::thread::spawn(move || {
            let began = Instant::now();
            // (known and said already to be the connection: nothing to skip, nothing more to say)
            let on = file || offline || online();
            std::thread::sleep(Duration::from_millis(1500).saturating_sub(began.elapsed()));
            let _ = tx.send(Msg::SkipFailed(n, skip && !offline, on));
        });
    }

    /// the song a station plays now, looked for on Search
    fn search_on_air(&mut self) {
        let q = self.on_air.replace(" - ", " ");
        self.query = q.clone();
        self.kind = if self.setup.on("youtube") { 0 } else { self.kind };
        if !is_place(self.kind) {
            self.want = self.kind;
        }
        self.kind_ui();
        let k = self.kind;
        self.details.clear();
        self.show_detail();
        self.ui(move |ui| {
            let app = ui.global::<App>();
            app.set_sheet_open(false);
            app.set_queue_open(false);
            app.set_query(q.into());
            app.set_kind(k);
            app.set_tab(1);
        });
        self.search();
    }

    // ---- what it learns (core's learn, once it's there)

    /// the song on is over (to its end, or left for another): what happened to it, learned
    fn learn_end(&mut self, to_end: bool) {
        if std::mem::replace(&mut self.learned, true) {
            return;
        }
        let Some(t) = self.current().cloned() else { return };
        if t.kind.is_some() {
            return;
        }
        let (at, of) = (self.last.position, self.duration());
        let e = if to_end || (of > 0.0 && at >= of * 0.9) {
            Heard::Finished
        } else {
            Heard::Skipped { at, of }
        };
        // the log of what was listened to (a line a play, kept on the phone only): for counts and
        // a year's summary later. Half a minute at least, or to the end
        if to_end || at >= 30.0 {
            let line = serde_json::json!({ "at": self.started_at, "title": t.title, "artist": t.artist, "album": t.album, "key": t.key(), "secs": at.round() as i64, "of": of.round() as i64, "finished": matches!(e, Heard::Finished) });
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(store::state_dir().join("plays.jsonl")) {
                let _ = writeln!(f, "{line}");
            }
            if to_end || nekozame_tunes_core::scrobble::counts(at, Some(of).filter(|d| *d > 0.0)) {
                self.scrobble(&t, Some(self.started_at));
            }
            // and, when asked for in Settings, told to the YouTube Music account (its songs only)
            if self.look.yt_history
                && let Some(id) = t.yt.clone().filter(|id| nekozame_tunes_core::track::valid_id(id))
            {
                std::thread::spawn(move || match account().and_then(|a| a.played(&id)) {
                    Ok(()) => log::info!("YouTube Music: play told ({id})"),
                    Err(e) => log::warn!("YouTube Music: play not told ({id}): {e}"),
                });
            }
        }
        self.learn(&t, e);
    }

    fn learn_mark(&mut self, t: &Track, m: Mark) {
        match m {
            Mark::Like => self.learn(t, Heard::Liked),
            Mark::Dislike => self.learn(t, Heard::Disliked),
            Mark::None => {}
        }
    }

    fn learn_added(&mut self, t: &Track) {
        self.learn(t, Heard::Added);
    }

    fn learn(&self, t: &Track, e: Heard) {
        if t.kind.is_none() {
            let _ = self.learner_tx.send((t.clone(), e));
        }
    }

    fn forget_learned(&mut self) {
        learn::Learner::reset();
        *self.learner.lock().unwrap() = learn::Learner::default();
        let _ = std::fs::remove_file(store::state_dir().join("for-you-2.json"));
        self.say("Forgot what it learned");
    }
}

/// a link to a song for others: YouTube Music's, else its page on the web
/// a song's own address to share, clean: nothing after it that follows whoever opens it
/// (YouTube's "si", "feature" and the like; a "utm_…" on any other)
fn share_link(t: &Track) -> Option<String> {
    if let Some(id) = &t.yt {
        return Some(format!("https://music.youtube.com/watch?v={id}"));
    }
    let url = t.source().filter(|s| s.starts_with("https://") && !s.contains("127.0.0.1"))?;
    let (page, asked) = url.split_once('?').map(|(p, q)| (p, q.split('#').next().unwrap_or(""))).unwrap_or((url.split('#').next().unwrap_or(&url), ""));
    let kept: Vec<&str> = asked.split('&').filter(|kv| {
        let k = kv.split('=').next().unwrap_or("").to_lowercase();
        !k.is_empty() && !k.starts_with("utm_") && !["si", "feature", "fbclid", "gclid", "igshid", "ref", "ref_src", "from", "share", "share_id", "in", "pp"].contains(&k.as_str())
    }).collect();
    Some(if kept.is_empty() { page.to_string() } else { format!("{page}?{}", kept.join("&")) })
}

/// an album's, playlist's or podcast's address for others: YouTube Music's or Bandcamp's page,
/// a podcast's feed. Nothing for what only this phone or your own server can open
fn list_link(url: &str) -> Option<String> {
    let web = url.strip_prefix("bandcamp:").or_else(|| url.strip_prefix("podcast:")).unwrap_or(url);
    if !web.starts_with("https://") || web.contains("127.0.0.1") {
        return None;
    }
    // (clean, like a song's: nothing after it that follows whoever opens it)
    let (page, asked) = web.split_once('?').map(|(p, q)| (p, q.split('#').next().unwrap_or(""))).unwrap_or((web.split('#').next().unwrap_or(web), ""));
    let kept: Vec<&str> = asked.split('&').filter(|kv| {
        let k = kv.split('=').next().unwrap_or("").to_lowercase();
        !k.is_empty() && !k.starts_with("utm_") && !["si", "feature", "fbclid", "gclid", "igshid", "ref", "ref_src", "from", "share", "share_id", "in", "pp"].contains(&k.as_str())
    }).collect();
    Some(if kept.is_empty() { page.to_string() } else { format!("{page}?{}", kept.join("&")) })
}

/// what's shared of a list: its name, whose it is, its address
fn list_words(title: &str, by: &str, link: &str) -> String {
    if by.is_empty() { format!("{title}\n{link}") } else { format!("{title} — {by}\n{link}") }
}

/// what's shared of a song: its name, its clean address, and (a YouTube song) song.link's page
/// for it, where whoever gets it picks their own service. A file has no address: its name alone
fn share_words(t: &Track) -> String {
    let mut words = if t.artist.is_empty() { t.title.clone() } else { format!("{} — {}", t.title, t.artist) };
    if let Some(link) = share_link(t) {
        words.push('\n');
        words.push_str(&link);
    }
    if let Some(id) = t.yt.as_ref().filter(|id| nekozame_tunes_core::track::valid_id(id)) {
        words.push_str(&format!("\n{}: https://song.link/y/{id}", crate::i18n::t("On other services")));
    }
    words
}

/// the hour and weekday here (Monday 0), for what it learns about when you listen to what
fn context() -> learn::Context {
    let local = now() as i64 + java::utc_offset();
    let days = local.div_euclid(86_400);
    let hour = (local.rem_euclid(86_400) / 3600) as u8;
    // 1 January 1970 was a Thursday
    let weekday = ((days + 3).rem_euclid(7)) as u8;
    learn::Context { hour, weekday }
}

/// the learning, on its own thread: each song's genres (MusicBrainz, kept), then what happened
/// to it learned, and saved
fn learn_worker(learner: Arc<std::sync::Mutex<learn::Learner>>) -> Sender<(Track, Heard)> {
    let (tx, rx) = channel::<(Track, Heard)>();
    std::thread::spawn(move || {
        while let Ok((t, e)) = rx.recv() {
            let song = learn_song(&t, None);
            let mut l = learner.lock().unwrap();
            l.observe(&song, e, context(), now());
            l.save();
        }
    });
    tx
}

/// a song as the learner sees it: its artist's genres (when MusicBrainz knows the artist),
/// how like your artists (when known)
fn learn_song(t: &Track, likeness: Option<f64>) -> learn::Song {
    let id = t.mb_artist.clone().or_else(|| mb::Cache::load().get(t).and_then(|f| f.as_ref()).map(|f| f.artist_id.clone()).filter(|i| !i.is_empty()));
    let tags = id.map(|id| nekozame_tunes_core::tastes::artist_genres(&id).into_iter().map(|(g, n)| (g, n as f64)).collect()).unwrap_or_default();
    learn::Song { key: t.key(), artist: t.artist.clone(), tags, likeness, popularity: None, year: t.year.as_deref().and_then(|y| y.parse().ok()) }
}

/// songs in the order the learner would play them (at most how_many)
fn ranked(learner: &Arc<std::sync::Mutex<learn::Learner>>, songs: Vec<Track>, how_many: usize) -> Vec<Track> {
    if songs.is_empty() {
        return songs;
    }
    let cands: Vec<learn::Song> = songs.iter().map(|t| learn::Song { key: t.key(), artist: t.artist.clone(), year: t.year.as_deref().and_then(|y| y.parse().ok()), ..Default::default() }).collect();
    let mut l = learner.lock().unwrap();
    let order = l.pick(&cands, how_many, context(), now(), now());
    l.save();
    order.into_iter().map(|i| songs[i].clone()).collect()
}

/// under a headphone's name: its kind, and who measured it
fn headphone_about(form: &str, by: &str) -> String {
    let by = crate::i18n::t("Measured by {}").replace("{}", by);
    match form {
        "over-ear" => format!("{} · {by}", crate::i18n::t("Over-ear")),
        "in-ear" => format!("{} · {by}", crate::i18n::t("In-ear")),
        "earbud" => format!("{} · {by}", crate::i18n::t("Earbud")),
        _ => by,
    }
}


impl Scrobbling {
    /// sealed with Android's keystore, as the servers' passwords are
    fn keep(&self) {
        if let Ok(text) = serde_json::to_string(self) {
            java::keep_secret("scrobbling", &text);
        }
    }

    fn read() -> Scrobbling {
        // (the first builds with it kept a plain file: sealed now, the file gone)
        let old = store::state_dir().join("scrobbling.json");
        if old.exists() {
            let s: Scrobbling = store::load(&old);
            s.keep();
            let _ = std::fs::remove_file(&old);
            return s;
        }
        java::secret("scrobbling").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
}

/// the listening accounts logged in to (kept apart from the settings: never in a backup)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Scrobbling {
    #[serde(default)]
    lb_name: String,
    #[serde(default)]
    lb_token: String,
    #[serde(default)]
    libre_user: String,
    /// the session's key (the password isn't kept)
    #[serde(default)]
    libre_key: String,
    /// Last.fm: the user, the session's key, and the app key and secret the user registered
    #[serde(default)]
    last_user: String,
    #[serde(default)]
    last_session: String,
    #[serde(default)]
    last_key: String,
    #[serde(default)]
    last_secret: String,
}

/// a song's artist with where it comes from before it (U+001F between), for a tile's line
fn with_origin(t: &Track) -> String {
    format!("{}\u{1f}{}", src_icon(t.origin()), t.artist)
}

/// that line taken apart again: where it comes from, and the rest
fn origin_apart(sub: &str) -> (SharedString, SharedString) {
    match sub.split_once('\u{1f}') {
        Some((src, rest)) => (src.into(), rest.into()),
        None => ("".into(), sub.into()),
    }
}

/// the icon for where a song comes from (theme.slint's names): the service's own mark, a
/// folder for a file, the library's for a Subsonic server (it has no mark of its own)
/// a folder's size, everything in it counted
fn folder_size(p: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(p) else { return std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) };
    entries.flatten().map(|e| if e.path().is_dir() { folder_size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum()
}

fn size_words(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64) } else if bytes >= 1 << 20 { format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64) } else { format!("{} KB", bytes.div_ceil(1024)) }
}

/// the files of answers looked up (they're asked for again when needed)
const LOOKED_UP: [&str; 13] = ["musicbrainz.json", "known-artists.json", "artist-signs.json", "artist-signs-2.json", "youtube-ai.json", "artist-tags.json", "artist-genres.json", "artist-listeners.json", "similar-artists.json", "podcast-art.json", "somafm.json", "headphones-index.md", "for-you-2.json"];

/// a "find:" address's parts: what to search for (the artist and the album's name), and from
/// a song's "Go to album" the song's YouTube id and title
fn find_parts(what: &str) -> (String, Option<String>, String) {
    let mut p = what.split('\u{1f}');
    let query = [p.next().unwrap_or(""), p.next().unwrap_or("")].join(" ").trim().to_string();
    let id = p.next().filter(|i| !i.is_empty()).map(str::to_string);
    (query, id, p.next().unwrap_or("").to_string())
}

/// the song is among these (by its id, else by its title)
fn has_song(tracks: &[Track], id: Option<&str>, title: &str) -> bool {
    let plain = |s: &str| s.to_lowercase().split(['(', '[']).next().unwrap_or("").trim().to_string();
    tracks.iter().any(|t| (id.is_some() && t.yt.as_deref() == id) || (!title.is_empty() && plain(&t.title) == plain(title)))
}

/// these downloaded files deleted, with the folders they leave empty (never anything outside
/// the downloads' own folder); Android's music list told. How many went
fn delete_downloads(files: &[String]) -> usize {
    let root = crate::download::music_dir();
    let mut gone = 0;
    for f in files {
        let p = Path::new(f);
        if !p.starts_with(&root) || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            continue;
        }
        if std::fs::remove_file(p).is_ok() {
            gone += 1;
            java::scan(f);
            // (the album's folder, then the artist's, when nothing is left in them)
            let mut dir = p.parent();
            while let Some(d) = dir.filter(|d| *d != root && d.starts_with(&root)) {
                if std::fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
        }
    }
    gone
}

/// what the app keeps on the phone: each part, its size, and whether it can be cleared here
fn storage_parts() -> Vec<(&'static str, u64, bool)> {
    let state = store::state_dir();
    let looked: u64 = LOOKED_UP.iter().map(|f| std::fs::metadata(state.join(f)).map(|m| m.len()).unwrap_or(0)).sum();
    let waves = folder_size(&state.join("waves"));
    let milk = folder_size(&crate::milk::presets_dir()) + folder_size(&crate::milk::pack_file()) + folder_size(&store::data_dir().join("milkdrop-textures"));
    // (the login pages' own keeping, beside the app's folder: all of it but the cookies,
    // which are the logins themselves)
    let root = state.parent().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_default();
    let web = (folder_size(&root.join("app_webview")) + folder_size(&root.join("cache"))).saturating_sub(folder_size(&root.join("app_webview/Default/Cookies")));
    let skins = folder_size(&store::data_dir().join("skins")) + folder_size(&store::data_dir().join("skin-fetched"));
    let all = folder_size(state.parent().unwrap_or(&state));
    vec![
        ("Downloaded music", folder_size(&crate::download::music_dir()), true),
        ("Visualizer presets", milk, true),
        ("Waveforms", waves, true),
        ("Looked-up details", looked, true),
        ("Login pages' leftovers", web, true),
        ("Winamp skins", skins, false),
        ("Your settings, playlists, likes and history", all.saturating_sub(milk + waves + looked + skins), false),
    ]
}

/// whether a search mode is a place (files, podcasts, plain YouTube, another source), not a kind
fn is_place(kind: i32) -> bool {
    matches!(kind, 3 | 4 | 7) || kind >= 10
}

/// the library's places: its name, its chip's words, its icon (in the chips' order)
const LIB_PLACES: [(&str, &str, &str); 9] = [
    ("YouTube Music", "YouTube Music", "src-ytm"),
    ("YouTube", "YouTube", "src-yt"),
    ("Bought", "Bought", "src-bandcamp"),
    ("Bandcamp", "Bandcamp", "src-bandcamp"),
    ("SoundCloud", "SoundCloud", "src-soundcloud"),
    ("Jellyfin", "Jellyfin", "src-jellyfin"),
    ("Subsonic", "Subsonic", "library"),
    ("File", "Files", "folder"),
    ("Podcast", "Podcasts", "podcast"),
];

/// where a library song comes from: its origin, with what you bought on Bandcamp apart
fn lib_place(t: &Track) -> &'static str {
    if t.item.as_deref().is_some_and(|i| i.starts_with("bcfan:")) {
        return "Bought";
    }
    t.origin()
}

fn src_icon(origin: &str) -> &'static str {
    match origin {
        "YouTube Music" => "src-ytm",
        "YouTube" => "src-yt",
        "Bandcamp" => "src-bandcamp",
        "SoundCloud" => "src-soundcloud",
        "Jellyfin" => "src-jellyfin",
        "Subsonic" => "library",
        "File" => "folder",
        "Podcast" => "podcast",
        "Radio" => "radio",
        _ => "",
    }
}
