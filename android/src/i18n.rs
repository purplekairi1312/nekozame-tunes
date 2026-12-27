//! The words in Spanish and Catalan: what the TUI says too comes from core's shared files
//! (core/i18n, nekozame_tunes_core::i18n), what only the phone app says from the table here;
//! the pages' words are in translations/ (Slint makes them into the app). The phone's
//! language picks, English otherwise.

use std::sync::atomic::{AtomicU8, Ordering};

static LANG: AtomicU8 = AtomicU8::new(0);

/// "es", "ca" (else English)
pub fn set(code: &str) {
    nekozame_tunes_core::i18n::set(code);
    LANG.store(
        match code {
            "es" => 1,
            "ca" => 2,
            _ => 0,
        },
        Ordering::Relaxed,
    );
}

/// the pages' words in the language set (Slint has them once the window's made; English is
/// what they're written in)
pub fn pages() {
    let r = match code() {
        "en" => slint::select_bundled_translation("").or_else(|_| slint::select_bundled_translation("en")),
        c => slint::select_bundled_translation(c),
    };
    if let Err(e) = r {
        log::warn!("translation {}: {e:?}", code());
    }
}

pub fn code() -> &'static str {
    ["en", "es", "ca"][LANG.load(Ordering::Relaxed) as usize]
}

/// English, Spanish, Catalan; {} where something goes
const WORDS: &[(&str, &str, &str)] = &[
    ("Local files", "Archivos locales", "Fitxers locals"),
    ("Subsonic server", "Servidor Subsonic", "Servidor Subsonic"),
    ("Jellyfin server", "Servidor Jellyfin", "Servidor Jellyfin"),
    ("YouTube Music (no login)", "YouTube Music (sin sesión)", "YouTube Music (sense sessió)"),
    ("YouTube Music (with login)", "YouTube Music (con sesión)", "YouTube Music (amb sessió)"),
    ("Bandcamp (with login)", "Bandcamp (con sesión)", "Bandcamp (amb sessió)"),
    ("Internet radio", "Radio por internet", "Ràdio per internet"),
    ("Podcasts", "Podcasts", "Pòdcasts"),
    ("Songs", "Canciones", "Cançons"),
    ("Albums", "Álbumes", "Àlbums"),
    ("Playlists", "Listas", "Llistes"),
    ("Files", "Archivos", "Fitxers"),
    ("Bought", "Compras", "Compres"),
    ("From", "De", "De"),
    ("Wishlist", "Lista de deseos", "Llista de desitjos"),
    ("Played recently", "Escuchado recientemente", "Escoltat recentment"),
    ("Move up", "Subir", "Puja"),
    ("Move down", "Bajar", "Baixa"),
    ("Hide this station", "Ocultar esta emisora", "Amaga aquesta emissora"),
    ("Hide this podcast", "Ocultar este pódcast", "Amaga aquest pòdcast"),
    ("Unsubscribe", "Cancelar suscripción", "Cancel·la la subscripció"),
    ("Subscribe", "Suscribirse", "Subscriu-t'hi"),
    ("Music podcasts to start with. Tap one to see its episodes; Subscribe keeps it here.", "Pódcasts de música para empezar. Toca uno para ver sus episodios; Suscribirse lo guarda aquí.", "Pòdcasts de música per començar. Toca'n un per veure'n els episodis; Subscriu-t'hi el desa aquí."),
    ("Liked", "Canciones que te gustan", "Cançons que t'agraden"),
    ("Your albums", "Tus álbumes", "Els teus àlbums"),
    ("Nothing found", "No se ha encontrado nada", "No s'ha trobat res"),
    ("None found", "No hay", "No n'hi ha"),
    ("Nothing playing", "No se está reproduciendo nada", "No sona res"),
    ("No music found in Music or Download", "No hay música en las carpetas Music ni Download", "No hi ha música a les carpetes Music ni Download"),
    ("Reading YouTube Music…", "Cargando YouTube Music…", "Carregant YouTube Music…"),
    ("Read {} playlists", "Se han cargado {} listas", "S'han carregat {} llistes"),
    ("Sent {} likes to YouTube Music", "Se han enviado {} «Me gusta» a YouTube Music", "S'han enviat {} «M'agrada» a YouTube Music"),
    ("{} not saved on YouTube Music: {}", "{} no se ha guardado en YouTube Music: {}", "{} no s'ha desat a YouTube Music: {}"),
    ("Measured by {}", "Medido por {}", "Mesurat per {}"),
    ("Over-ear", "De diadema", "De diadema"),
    ("In-ear", "Intraurales", "Intraauriculars"),
    ("Earbud", "De botón", "De botó"),
    ("Room", "Habitación", "Habitació"),
    ("Studio Small", "Estudio pequeño", "Estudi petit"),
    ("Studio Medium", "Estudio mediano", "Estudi mitjà"),
    ("Studio Large", "Estudio grande", "Estudi gran"),
    ("Hall", "Sala", "Sala"),
    ("Half Echo", "Medio eco", "Mig eco"),
    ("Space Echo", "Eco espacial", "Eco espacial"),
    ("Echo", "Eco", "Eco"),
    ("Delay", "Retardo", "Retard"),
    ("Generic", "Genérico", "Genèric"),
    ("Padded cell", "Celda acolchada", "Cel·la encoixinada"),
    ("Bathroom", "Baño", "Bany"),
    ("Living room", "Salón", "Sala d'estar"),
    ("Stone room", "Sala de piedra", "Sala de pedra"),
    ("Auditorium", "Auditorio", "Auditori"),
    ("Concert hall", "Sala de conciertos", "Sala de concerts"),
    ("Cave", "Cueva", "Cova"),
    ("Arena", "Estadio", "Estadi"),
    ("Hangar", "Hangar", "Hangar"),
    ("Carpeted hallway", "Pasillo con moqueta", "Passadís amb moqueta"),
    ("Hallway", "Pasillo", "Passadís"),
    ("Stone corridor", "Corredor de piedra", "Corredor de pedra"),
    ("Alley", "Callejón", "Carreró"),
    ("Forest", "Bosque", "Bosc"),
    ("City", "Ciudad", "Ciutat"),
    ("Mountains", "Montañas", "Muntanyes"),
    ("Quarry", "Cantera", "Pedrera"),
    ("Plain", "Llanura", "Plana"),
    ("Parking lot", "Aparcamiento", "Aparcament"),
    ("Sewer pipe", "Alcantarilla", "Claveguera"),
    ("Underwater", "Bajo el agua", "Sota l'aigua"),
    ("Small room", "Habitación pequeña", "Habitació petita"),
    ("Medium room", "Habitación mediana", "Habitació mitjana"),
    ("Large room", "Habitación grande", "Habitació gran"),
    ("Medium hall", "Sala mediana", "Sala mitjana"),
    ("Large hall", "Sala grande", "Sala gran"),
    ("Plate", "Placa", "Placa"),
    ("File", "Archivo", "Fitxer"),
    ("Edit details", "Editar detalles", "Edita els detalls"),
    ("Asking MusicBrainz…", "Preguntando a MusicBrainz…", "Preguntant a MusicBrainz…"),
    ("MusicBrainz doesn't know it", "MusicBrainz no la conoce", "MusicBrainz no la coneix"),
    ("Kept in the app", "Guardado en la app", "Desat a l'app"),
    ("Written into the file", "Escrito en el archivo", "Escrit al fitxer"),
    ("Writing into the file…", "Escribiendo en el archivo…", "Escrivint al fitxer…"),
    ("Android doesn't let the app change this file. It's kept in the app instead.", "Android no deja que la app cambie este archivo. Se guarda en la app.", "Android no deixa que l'app canviï aquest fitxer. Es desa a l'app."),
    ("Downloaded music", "Música descargada", "Música baixada"),
    ("Visualizer presets", "Presets del visualizador", "Presets del visualitzador"),
    ("Waveforms", "Formas de onda", "Formes d'ona"),
    ("Looked-up details", "Detalles consultados", "Detalls consultats"),
    ("Winamp skins", "Skins de Winamp", "Skins de Winamp"),
    ("Your settings, playlists, likes and history", "Tus ajustes, listas, me gusta e historial", "Els teus ajustos, llistes, m'agrada i historial"),
    ("tagged AI-generated on MusicBrainz", "etiquetado como IA en MusicBrainz", "etiquetat com a IA a MusicBrainz"),
    ("a great many releases in a year, none before 2023", "muchísimos lanzamientos en un año, ninguno antes de 2023", "moltíssims llançaments en un any, cap abans del 2023"),
    ("no sign of a person found", "sin señales de una persona", "sense senyals d'una persona"),
    ("Login pages' leftovers", "Restos de las páginas de inicio de sesión", "Restes de les pàgines d'inici de sessió"),
    ("On other services", "En otros servicios", "En altres serveis"),
    ("Share file", "Compartir archivo", "Comparteix el fitxer"),
    ("All", "Todo", "Tot"),
    ("Theme", "Tema", "Tema"),
    ("Getting the list…", "Descargando la lista…", "Baixant la llista…"),
    ("Couldn't get the list", "No se pudo descargar la lista", "No s'ha pogut baixar la llista"),
    ("Not in the list", "No está en la lista", "No és a la llista"),
    ("Couldn't get it", "No se pudo descargar", "No s'ha pogut baixar"),
    ("Getting MilkDrop's presets…", "Descargando los presets de MilkDrop…", "Baixant els presets de MilkDrop…"),
    ("Downloading {}…", "Descargando {}…", "Baixant {}…"),
    ("Getting your purchase ready…", "Preparando la compra…", "Preparant la compra…"),
    ("Downloading {} songs…", "Descargando {} canciones…", "Baixant {} cançons…"),
    ("Saved: {}", "Guardado: {}", "Desat: {}"),
    ("Not downloaded: {}", "No se ha descargado: {}", "No s'ha baixat: {}"),
    ("Logged out of Bandcamp", "Sesión cerrada en Bandcamp", "Sessió tancada a Bandcamp"),
    ("Logged out of YouTube Music", "Sesión cerrada en YouTube Music", "Sessió tancada a YouTube Music"),
    ("No bandcamp.com cookies in that", "Ese archivo no tiene cookies de bandcamp.com", "Aquest fitxer no té galetes de bandcamp.com"),
    ("No youtube.com cookies in that", "Ese archivo no tiene cookies de youtube.com", "Aquest fitxer no té galetes de youtube.com"),
    ("Logged in to Bandcamp as {}", "Sesión iniciada en Bandcamp como {}", "Sessió iniciada a Bandcamp com a {}"),
    ("Logged in to YouTube Music as {}", "Sesión iniciada en YouTube Music como {}", "Sessió iniciada a YouTube Music com a {}"),
    ("YouTube Music didn't take that login. Log in again.", "YouTube Music no ha aceptado el inicio de sesión. Vuelve a intentarlo.", "YouTube Music no ha acceptat l'inici de sessió. Torna-ho a provar."),
    ("Bandcamp didn't take that login. Log in again.", "Bandcamp no ha aceptado el inicio de sesión. Vuelve a intentarlo.", "Bandcamp no ha acceptat l'inici de sessió. Torna-ho a provar."),
    ("Saved as {}", "Guardada como {}", "Desada com a {}"),
    ("No stations found", "No se han encontrado emisoras", "No s'han trobat emissores"),
    ("Couldn't play it: {}", "No se ha podido reproducir: {}", "No s'ha pogut reproduir: {}"),
    ("Couldn't play it", "No se ha podido reproducir", "No s'ha pogut reproduir"),
    ("1 file deleted", "1 archivo borrado", "1 fitxer esborrat"),
    ("{} files deleted", "{} archivos borrados", "{} fitxers esborrats"),
    ("{} files deleted, {} couldn't be", "{} archivos borrados, {} no se han podido borrar", "{} fitxers esborrats, {} no s'han pogut esborrar"),
    ("Delete the download", "Borrar la descarga", "Esborra la baixada"),
    ("Delete the downloads", "Borrar las descargas", "Esborra les baixades"),
    ("That isn't a number", "Eso no es un número", "Això no és un nombre"),
    ("the station doesn't answer", "la emisora no responde", "l'emissora no respon"),
    ("No connection", "Sin conexión", "Sense connexió"),
    ("Last.fm needs your API key and secret", "Last.fm necesita tu clave de API y tu secreto", "Last.fm necessita la teva clau d'API i el teu secret"),
    ("That token isn't valid", "Ese token no es válido", "Aquest testimoni no és vàlid"),
    ("Invalid authentication token supplied", "Usuario o contraseña incorrectos", "Usuari o contrasenya incorrectes"),
    ("The server doesn't answer", "El servidor no responde", "El servidor no respon"),
    ("No permission for the music on the phone", "Sin permiso para la música del móvil", "Sense permís per a la música del mòbil"),
    ("YouTube Music is off", "YouTube Music está desactivado", "YouTube Music està desactivat"),
    ("Added {}", "Se ha añadido {}", "S'ha afegit {}"),
    ("Can't play this one here", "No se puede reproducir aquí", "No es pot reproduir aquí"),
    ("Exported", "Exportado", "Exportat"),
    ("Couldn't", "No se ha podido", "No s'ha pogut"),
    ("that isn't a nekozame-tunes file", "ese archivo no es de nekozame Tunes", "aquest fitxer no és de nekozame Tunes"),
    ("Subsonic server: set it up again", "Servidor Subsonic: vuelve a configurarlo", "Servidor Subsonic: torna a configurar-lo"),
    ("Jellyfin: set it up again", "Servidor Jellyfin: vuelve a configurarlo", "Servidor Jellyfin: torna a configurar-lo"),
    ("it has no audio Android can play", "no tiene audio que Android pueda reproducir", "no té àudio que Android pugui reproduir"),
    ("a station can't be downloaded", "una emisora no se puede descargar", "una emissora no es pot baixar"),
    ("Checking…", "Comprobando…", "Comprovant…"),
    ("{} songs", "{} canciones", "{} cançons"),
    ("1 song", "1 canción", "1 cançó"),
    ("{} files", "{} archivos", "{} fitxers"),
    ("For you", "Para ti", "Per a tu"),
    ("New from artists you like", "Novedades de artistas que te gustan", "Novetats d'artistes que t'agraden"),
    ("New this week", "Novedades de la semana", "Novetats de la setmana"),
    ("New this month", "Novedades del mes", "Novetats del mes"),
    ("New in the last 3 months", "Novedades de los últimos 3 meses", "Novetats dels últims 3 mesos"),
    ("New in {}", "Novedades de {}", "Novetats de {}"),
    ("Not found on YouTube Music or your other sources", "No está en YouTube Music ni en tus otras fuentes", "No és a YouTube Music ni a les teves altres fonts"),
    ("Not on YouTube Music", "No está en YouTube Music", "No és a YouTube Music"),
    ("YouTube Music", "YouTube Music", "YouTube Music"),
    ("Because you like {}", "Porque te gusta {}", "Perquè t'agrada {}"),
    ("Your playlists", "Tus listas", "Les teves llistes"),
    ("More like what you play", "Parecido a lo que escuchas", "Semblant al que escoltes"),
    ("Nothing yet", "Nada en reproducción", "No sona res"),
    ("No youtube.com cookies", "No hay cookies de youtube.com", "No hi ha galetes de youtube.com"),
    ("Artist", "Artista", "Artista"),
    ("No lyrics", "Sin letra", "Sense lletra"),
    ("Search for this song", "Buscar esta canción", "Cerca aquesta cançó"),
    ("Podcasts you subscribe to show up here.", "Aquí salen los podcasts a los que te suscribes.", "Aquí surten els pòdcasts als quals et subscrius."),
    ("That isn't a web address", "Eso no es una dirección web", "Això no és una adreça web"),
    ("Your station", "Tu emisora", "La teva emissora"),
    ("Save to your stations", "Guardar en tus emisoras", "Desa a les teves emissores"),
    ("Remove from your stations", "Quitar de tus emisoras", "Treu de les teves emissores"),
    ("Songs you like show up here.", "Aquí salen las canciones que te gustan.", "Aquí surten les cançons que t'agraden."),
    ("Downloaded songs show up here.", "Aquí salen las canciones descargadas.", "Aquí surten les cançons baixades."),
    ("Songs you play show up here.", "Aquí salen las canciones que escuchas.", "Aquí surten les cançons que escoltes."),
    ("Songs you like, save or download show up here.", "Aquí salen las canciones que te gustan, guardas o descargas.", "Aquí surten les cançons que t'agraden, deses o baixes."),
    ("Loading…", "Cargando…", "Carregant…"),
    ("Artists", "Artistas", "Artistes"),
    ("{} albums", "{} álbumes", "{} àlbums"),
    ("{} plays next", "{} suena a continuación", "{} sona a continuació"),
    ("Added {} songs", "Se han añadido {} canciones", "S'han afegit {} cançons"),
    ("Added to {}", "Añadida a {}", "Afegida a {}"),
    ("Made {}", "Se ha creado {}", "S'ha creat {}"),
    ("It stops when this song ends", "Se parará al acabar esta canción", "S'aturarà en acabar aquesta cançó"),
    ("It stops in {} minutes", "Se parará dentro de {} minutos", "S'aturarà d'aquí a {} minuts"),
    ("Radio from {}", "Radio de {}", "Ràdio de {}"),
    ("Forgot what it learned", "Se ha olvidado lo aprendido", "S'ha oblidat el que havia après"),
    ("Play", "Reproducir", "Reprodueix"),
    ("Play next", "Reproducir a continuación", "Reprodueix a continuació"),
    ("Add to queue", "Añadir a la cola", "Afegeix a la cua"),
    ("Add to playlist", "Añadir a una lista", "Afegeix a una llista"),
    ("Start radio", "Iniciar radio", "Inicia una ràdio"),
    ("Go to artist", "Ir al artista", "Ves a l'artista"),
    ("Go to album", "Ir al álbum", "Ves a l'àlbum"),
    ("Artists you follow show up here.", "Aquí aparecen los artistas que sigues.", "Aquí apareixen els artistes que segueixes."),
    ("Kept here, but the account didn't take it: {}", "Guardado aquí, pero la cuenta no lo aceptó: {}", "Desat aquí, però el compte no ho ha acceptat: {}"),
    ("Search lyrics", "Buscar letra", "Cerca la lletra"),
    ("Like", "Me gusta", "M'agrada"),
    ("Unlike", "Ya no me gusta", "Ja no m'agrada"),
    ("Don't like", "No me gusta", "No m'agrada"),
    ("Like this visualizer", "Me gusta este visualizador", "M'agrada aquest visualitzador"),
    ("Unlike this visualizer", "Ya no me gusta este visualizador", "Ja no m'agrada aquest visualitzador"),
    ("That picture couldn't be read", "No se ha podido leer esa imagen", "No s'ha pogut llegir aquesta imatge"),
    ("Skin on: {}", "Skin activado: {}", "Skin activat: {}"),
    ("Not a Winamp skin", "No es un skin de Winamp", "No és un skin de Winamp"),
    ("The skin couldn't be fetched", "No se ha podido descargar el skin", "No s'ha pogut baixar el skin"),
    ("The Winamp Skin Museum didn't answer", "El Winamp Skin Museum no responde", "El Winamp Skin Museum no respon"),
    ("Next visualizer", "Siguiente visualizador", "Visualitzador següent"),
    ("Looking for other lyrics…", "Buscando más letras…", "Cercant més lletres…"),
    ("No other lyrics found", "No se han encontrado otras letras", "No s'han trobat altres lletres"),
    ("Sleep timer", "Temporizador", "Temporitzador"),
    ("Speed and stretch", "Velocidad y estirar", "Velocitat i estira"),
    ("{} hours", "{} horas", "{} hores"),
    ("{} minutes", "{} minutos", "{} minuts"),
    ("{} plays, {} songs, {} artists", "{} reproducciones, {} canciones, {} artistas", "{} reproduccions, {} cançons, {} artistes"),
    ("not on MusicBrainz", "no está en MusicBrainz", "no és a MusicBrainz"),
    ("Never show this artist", "No mostrar nunca a este artista", "No mostris mai aquest artista"),
    ("{} won't be shown again (Settings, Hidden artists)", "{} no se mostrará más (Ajustes, Artistas ocultos)", "{} no es mostrarà més (Configuració, Artistes amagats)"),
    ("Only a song that's playing can be stretched", "Solo se puede estirar una canción que está sonando", "Només es pot estirar una cançó que està sonant"),
    ("{} play", "{} reproducción", "{} reproducció"),
    ("{} plays", "{} reproducciones", "{} reproduccions"),
    ("Minutes", "Minutos", "Minuts"),
    ("Plays", "Reproducciones", "Reproduccions"),
    ("Artists", "Artistas", "Artistes"),
    ("Favourite preset: {}", "Preset favorito: {}", "Preset preferit: {}"),
    ("Removed from favourite presets: {}", "Quitado de los presets favoritos: {}", "Tret dels presets preferits: {}"),
    ("Undo don't like", "Quitar «No me gusta»", "Treu «No m'agrada»"),
    ("Download", "Descargar", "Baixa"),
    ("Share link", "Compartir enlace", "Comparteix l'enllaç"),
    ("Remove from queue", "Quitar de la cola", "Treu de la cua"),
    ("Remove from playlist", "Quitar de la lista", "Treu de la llista"),
    ("Delete playlist", "Eliminar lista", "Suprimeix la llista"),
    ("Equalizer", "Ecualizador", "Equalitzador"),
    // Android's equalizer presets
    ("Normal", "Normal", "Normal"),
    ("Classical", "Clásica", "Clàssica"),
    ("Dance", "Dance", "Dance"),
    ("Flat", "Plano", "Pla"),
    ("Folk", "Folk", "Folk"),
    ("Heavy Metal", "Heavy metal", "Heavy metal"),
    ("Hip Hop", "Hip hop", "Hip hop"),
    ("Jazz", "Jazz", "Jazz"),
    ("Pop", "Pop", "Pop"),
    ("Rock", "Rock", "Rock"),
];

/// words both apps say (the sources, the kinds of things): core's, else the app's own
pub fn shared(en: &'static str) -> String {
    let c = nekozame_tunes_core::i18n::get(en);
    if c != en { c.to_string() } else { t(en) }
}

/// these words in the app's language
pub fn t(en: &str) -> String {
    let l = LANG.load(Ordering::Relaxed);
    if l == 0 {
        return en.to_string();
    }
    WORDS.iter().find(|w| w.0 == en).map(|w| if l == 1 { w.1 } else { w.2 }.to_string()).unwrap_or_else(|| en.to_string())
}

/// these words with things in them, in order, where the {} are
pub fn tf(en: &str, args: &[&str]) -> String {
    let mut out = t(en);
    for a in args {
        out = out.replacen("{}", a, 1);
    }
    out
}

/// genres and moods (MusicBrainz's names) as they're said here: the ones with a usual name
/// in Spanish or Catalan; the rest (shoegaze, post-punk...) stay as they are
const GENRES: &[(&str, &str, &str)] = &[
    ("dark", "oscuro", "fosc"),
    ("melancholic", "melancólico", "melangiós"),
    ("atmospheric", "atmosférico", "atmosfèric"),
    ("energetic", "con energía", "amb energia"),
    ("calm", "tranquilo", "tranquil"),
    ("gothic rock", "rock gótico", "rock gòtic"),
    ("progressive rock", "rock progresivo", "rock progressiu"),
    ("alternative rock", "rock alternativo", "rock alternatiu"),
    ("alternative metal", "metal alternativo", "metal alternatiu"),
    ("industrial rock", "rock industrial", "rock industrial"),
    ("industrial metal", "metal industrial", "metal industrial"),
    ("hard rock", "hard rock", "hard rock"),
    ("psychedelic rock", "rock psicodélico", "rock psicodèlic"),
    ("art rock", "art rock", "art rock"),
    ("electronic", "electrónica", "electrònica"),
    ("electronica", "electrónica", "electrònica"),
    ("ambient", "ambient", "ambient"),
    ("dark ambient", "dark ambient", "dark ambient"),
    ("classic rock", "rock clásico", "rock clàssic"),
    ("indie rock", "indie rock", "indie rock"),
    ("noise rock", "noise rock", "noise rock"),
    ("post-rock", "post-rock", "post-rock"),
    ("progressive metal", "metal progresivo", "metal progressiu"),
    ("heavy metal", "heavy metal", "heavy metal"),
    ("singer-songwriter", "cantautor", "cantautor"),
    ("new wave", "new wave", "new wave"),
    ("synth-pop", "synth-pop", "synth-pop"),
    ("folk", "folk", "folk"),
    ("jazz", "jazz", "jazz"),
    ("classical", "clásica", "clàssica"),
    ("soul", "soul", "soul"),
    ("hip hop", "hip hop", "hip hop"),
];

/// a genre or mood's name here
pub fn genre(name: &str) -> String {
    let lang = LANG.load(Ordering::Relaxed) as usize;
    GENRES.iter().find(|g| g.0 == name).map(|g| [g.0, g.1, g.2][lang].to_string()).unwrap_or_else(|| name.to_string())
}
