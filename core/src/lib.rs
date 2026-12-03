//! nekozame-tunes' insides, without a screen, a player or yt-dlp: tracks, playlists, history
//! and settings, MusicBrainz, lyrics, YouTube Music search, scrobbling. The TUI uses it; an app
//! on a phone could too.

#[cfg(feature = "account")]
pub mod account;
pub mod artist;
pub mod backup;
pub mod bandcamp;
#[cfg(feature = "account")]
pub mod bandcamp_fan;
pub mod charts;
pub mod jellyfin;
pub mod headphones;
pub mod human;
pub mod i18n;
pub mod lb;
pub mod learn;
pub mod likes;
pub mod foryou;
pub mod lyrics;
pub mod mb;
pub mod podcast;
pub mod radio;
pub mod scrobble;
pub mod search;
pub mod similar;
pub mod tastes;
pub mod source;
pub mod space;
pub mod kemar;
pub mod surround;
pub mod subsonic;
pub mod store;
pub mod paulstretch;
pub mod saved;
pub mod track;
