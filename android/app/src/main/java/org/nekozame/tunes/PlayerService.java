// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.MediaPlayer;
import android.media.PlaybackParams;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import java.util.HashMap;

/**
 * Plays in the background: Android's MediaPlayer, kept going with the screen off by being a
 * foreground service, with a media session for the lock screen, the notification and
 * headphone buttons. The next song can be got ready ahead (Rust says which): then it follows
 * with no gap, or fades in over the end of this one (the crossfade). Next and previous are only
 * passed on to Rust.
 */
public class PlayerService extends Service {
    static final String CHANNEL = "playing";
    static final String TOGGLE = "toggle", NEXT = "next", PREV = "prev";

    MediaPlayer mp;
    MediaSession session;
    AudioManager audio;
    AudioFocusRequest focus;
    boolean prepared, loading;
    // which asking (Bridge.asked) the player here is for: its news counts only while that's the last
    int gen;
    // paused because another app took the sound for a moment: it goes on when that's over
    boolean pausedForFocus;
    // the next song, got ready ahead; fading: the crossfade under way
    MediaPlayer next;
    boolean nextPrepared, fading;
    String nextUrl, nextTitle = "", nextArtist = "", nextAlbum = "";
    float nextGainDb;
    final android.os.Handler handler = new android.os.Handler(android.os.Looper.getMainLooper());

    final BroadcastReceiver noisy = new BroadcastReceiver() {
        @Override
        public void onReceive(Context c, Intent i) {
            // headphones out: quiet
            pausedForFocus = false;
            if (Bridge.engine) { if (Bridge.enginePlaying) Bridge.events.add(Bridge.ENGINE_PAUSE); return; }
            if (mp != null && prepared && mp.isPlaying()) toggle();
        }
    };

    @Override
    public void onCreate() {
        super.onCreate();
        audio = (AudioManager) getSystemService(AUDIO_SERVICE);
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel ch = new NotificationChannel(CHANNEL, getString(R.string.channel), NotificationManager.IMPORTANCE_LOW);
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
        }
        session = new MediaSession(this, "nekozame Tunes");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { if (Bridge.engine) { if (!Bridge.enginePlaying) toggle(); } else if (mp != null && prepared && !mp.isPlaying()) toggle(); }
            @Override public void onPause() { if (Bridge.engine) { if (Bridge.enginePlaying) toggle(); } else if (mp != null && prepared && mp.isPlaying()) toggle(); }
            @Override public void onStop() { onPause(); }
            @Override public void onSkipToNext() { Bridge.events.add(Bridge.NEXT); }
            @Override public void onSkipToPrevious() { Bridge.events.add(Bridge.PREV); }
            @Override public void onSeekTo(long pos) { seek(pos); }
        });
        session.setActive(true);
        registerReceiver(noisy, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
        Bridge.service = this;
        Sound.make(this);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        Bridge.service = this;
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        } else {
            startForeground(1, notification());
        }
        String a = intent == null ? null : intent.getAction();
        if (TOGGLE.equals(a)) toggle();
        else if (NEXT.equals(a)) Bridge.events.add(Bridge.NEXT);
        else if (PREV.equals(a)) Bridge.events.add(Bridge.PREV);
        else if (a == null && Bridge.url != null && mp == null) load();
        else if (Bridge.engine) update();
        return START_NOT_STICKY;
    }

    MediaPlayer player(String url) throws Exception {
        MediaPlayer p = new MediaPlayer();
        p.setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build());
        p.setAudioSessionId(Sound.session(this));
        p.setWakeMode(this, PowerManager.PARTIAL_WAKE_LOCK);
        if (url.startsWith("/")) {
            p.setDataSource(url);
        } else {
            HashMap<String, String> h = new HashMap<>();
            h.put("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)");
            p.setDataSource(this, Uri.parse(url), h);
        }
        return p;
    }

    void load() {
        release();
        dropNext();
        gen = Bridge.asked;
        pausedForFocus = false;
        if (Bridge.url == null) return;
        // the engine's song: its sound is Rust's, there's no player to make. (By what was asked
        // for here, not Bridge.engine: another thread asking for the next song changes that one
        // at once, and "engine" must never reach MediaPlayer as an address)
        if ("engine".equals(Bridge.url)) {
            prepared = false;
            loading = false;
            update();
            return;
        }
        prepared = false;
        loading = true;
        try {
            mp = player(Bridge.url);
        } catch (Exception e) {
            mp = null;
            loading = false;
            Bridge.playerEvent(gen, Bridge.FAILED);
            update();
            return;
        }
        listen(mp);
        mp.setOnPreparedListener(p -> {
            if (p != mp) return;
            prepared = true;
            loading = false;
            Sound.set(p, Sound.volume());
            if (askFocus()) {
                p.start();
                speed(p);
            }
            update();
            tick();
        });
        mp.prepareAsync();
        update();
    }

    /** a player's end and errors (the one on now) */
    void listen(MediaPlayer m) {
        m.setOnCompletionListener(p -> {
            if (p != mp) return;
            if (next != null && nextPrepared && !fading) {
                // gapless: Android started the next one itself (setNextMediaPlayer)
                advance();
            } else {
                Bridge.playerEvent(gen, Bridge.ENDED);
            }
        });
        m.setOnErrorListener((p, what, extra) -> {
            if (p == next) {
                dropNext();
                return true;
            }
            if (p != mp) return true;
            // asked nothing more of it: a player in error answers only with more errors
            prepared = false;
            loading = false;
            Bridge.playerEvent(gen, Bridge.FAILED);
            return true;
        });
    }

    /** the next song, got ready to follow this one */
    void preload(String url, String t, String ar, String al, float gainDb) {
        if (url == null || url.equals(nextUrl)) return;
        dropNext();
        nextUrl = url;
        nextTitle = t;
        nextArtist = ar;
        nextAlbum = al;
        nextGainDb = gainDb;
        try {
            next = player(url);
        } catch (Exception e) {
            next = null;
            nextUrl = null;
            return;
        }
        listen(next);
        final MediaPlayer me = next;
        next.setOnPreparedListener(p -> {
            if (p != next) return;
            nextPrepared = true;
            float nv = nextGainDb < 0 ? (float) Math.pow(10, nextGainDb / 20.0) : 1f;
            Sound.set(p, nv);
            // no crossfade: straight on with no gap, Android's own way
            if (Bridge.crossfadeMs == 0 && mp != null && prepared) {
                try { mp.setNextMediaPlayer(p); } catch (Exception e) { }
            }
        });
        next.prepareAsync();
    }

    void dropNext() {
        if (mp != null && prepared) {
            try { mp.setNextMediaPlayer(null); } catch (Exception e) { }
        }
        if (next != null) {
            MediaPlayer n = next;
            next = null;
            n.release();
        }
        nextPrepared = false;
        nextUrl = null;
        fading = false;
    }

    /** the next song is on: it becomes the player, Rust is told */
    void advance() {
        MediaPlayer old = mp;
        mp = next;
        next = null;
        nextPrepared = false;
        nextUrl = null;
        fading = false;
        prepared = true;
        loading = false;
        Bridge.url = "next";
        Bridge.title = nextTitle;
        Bridge.artist = nextArtist;
        Bridge.album = nextAlbum;
        Bridge.art = null;
        Sound.gainDb = nextGainDb;
        Sound.apply();
        if (old != null && old != mp) old.release();
        Sound.set(mp, Sound.volume());
        speed(mp);
        Bridge.playerEvent(gen, Bridge.ADVANCED);
        update();
    }

    /** the crossfade's clock: near the end, the next song fades in as this one fades out */
    void tick() {
        handler.removeCallbacksAndMessages(null);
        handler.postDelayed(new Runnable() {
            @Override
            public void run() {
                MediaPlayer p = mp;
                if (p == null || !prepared) return;
                try {
                    int xf = Bridge.crossfadeMs;
                    if (xf > 0 && !Bridge.live && p.isPlaying() && next != null && nextPrepared) {
                        int left = p.getDuration() - p.getCurrentPosition();
                        if (left <= xf && left > 0) {
                            if (!fading) {
                                fading = true;
                                Sound.set(next, 0);
                                next.start();
                                speed(next);
                            }
                            float f = Math.max(0f, Math.min(1f, left / (float) xf));
                            float v = Sound.volume();
                            float nv = nextGainDb < 0 ? (float) Math.pow(10, nextGainDb / 20.0) : 1f;
                            Sound.set(p, v * f);
                            Sound.set(next, nv * (1 - f));
                            if (left < 120) advance();
                        }
                    }
                } catch (IllegalStateException e) {
                    // a player let go meanwhile
                }
                handler.postDelayed(this, fading ? 50 : 250);
            }
        }, 250);
    }

    void speed(MediaPlayer p) {
        if (Build.VERSION.SDK_INT < 23 || p == null || Bridge.live) return;
        try {
            // (asked of a paused player, Android starts it: only while it plays)
            if (p.isPlaying()) {
                PlaybackParams pp = p.getPlaybackParams();
                if (Math.abs(pp.getSpeed() - Bridge.speed) > 0.001f) p.setPlaybackParams(pp.setSpeed(Bridge.speed));
            }
        } catch (Exception e) {
            // a player that can't: as it is
        }
    }

    void levels() {
        if (mp != null && prepared && !fading) Sound.set(mp, Sound.volume());
    }

    boolean askFocus() {
        if (Build.VERSION.SDK_INT < 26) return true;
        if (focus == null) {
            focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
                .setOnAudioFocusChangeListener(change -> {
                    if (change == AudioManager.AUDIOFOCUS_LOSS) {
                        // another app plays its music: pause, and stay so
                        pausedForFocus = false;
                        pauseNow();
                    } else if (change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
                        // another app's sound for a moment (a video, a call, a voice message):
                        // pause, and go on when it's over
                        // (a call, ringing or on, pauses it whatever is set)
                        if ((Bridge.pauseForOthers || audio.getMode() != AudioManager.MODE_NORMAL) && isPlaying()) {
                            pauseNow();
                            pausedForFocus = true;
                        }
                    } else if (change == AudioManager.AUDIOFOCUS_GAIN) {
                        if (pausedForFocus) {
                            pausedForFocus = false;
                            if (Bridge.engine) Bridge.events.add(Bridge.ENGINE_RESUME);
                            else if (mp != null && prepared && !mp.isPlaying()) toggle();
                        }
                    }
                    // (AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK, a notification's sound: Android
                    // lowers the music by itself and brings it back)
                })
                .build();
        }
        return audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
    }

    /** paused, if it plays (not by the listener: by Android, or the headphones) */
    void pauseNow() {
        if (Bridge.engine) {
            if (Bridge.enginePlaying) Bridge.events.add(Bridge.ENGINE_PAUSE);
        } else if (mp != null && prepared && mp.isPlaying()) {
            toggle();
        }
    }

    void toggle() {
        pausedForFocus = false;
        if (Bridge.engine) {
            Bridge.events.add(Bridge.ENGINE_TOGGLE);
            return;
        }
        if (mp == null) {
            if (Bridge.url != null && !"next".equals(Bridge.url)) load();
            return;
        }
        if (!prepared) return;
        if (mp.isPlaying()) {
            mp.pause();
            if (fading && next != null) {
                // paused in the middle of a crossfade: straight to the next one, paused
                next.pause();
                advance();
            }
        } else if (askFocus()) {
            mp.start();
            speed(mp);
            tick();
        }
        update();
    }

    void seek(long ms) {
        if (Bridge.engine) {
            Bridge.engineSeek = ms;
            Bridge.events.add(Bridge.ENGINE_SEEK);
            return;
        }
        if (mp != null && prepared && !Bridge.live) {
            if (fading && next != null) {
                // a crossfade let go: this song again, as it was
                fading = false;
                next.pause();
                next.seekTo(0);
                Sound.set(next, 0);
                levels();
            }
            mp.seekTo((int) ms);
            update();
        }
    }

    double[] state() {
        MediaPlayer p = mp;
        if (p == null || !prepared) return new double[] {0, 0, 0, loading ? 1 : 0};
        try {
            int d = p.getDuration();
            return new double[] {p.getCurrentPosition(), d > 0 ? d : 0, p.isPlaying() ? 1 : 0, 0};
        } catch (IllegalStateException e) {
            return new double[] {0, 0, 0, 0};
        }
    }

    void release() {
        handler.removeCallbacksAndMessages(null);
        if (mp != null) {
            MediaPlayer p = mp;
            mp = null;
            p.release();
        }
        prepared = false;
    }

    void stopAll() {
        Hifi.close();
        Bridge.service = null;
        release();
        dropNext();
        loading = false;
        if (focus != null && Build.VERSION.SDK_INT >= 26) audio.abandonAudioFocusRequest(focus);
        stopForeground(true);
        stopSelf();
        Widget.update(this);
    }

    boolean isPlaying() {
        if (Bridge.engine) return Bridge.enginePlaying;
        try {
            return mp != null && prepared && mp.isPlaying();
        } catch (IllegalStateException e) {
            return false;
        }
    }

    /** the session's song and state, the notification and the widget, as they are now */
    void update() {
        boolean playing = isPlaying();
        MediaMetadata.Builder m = new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, Bridge.title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, Bridge.artist)
            .putString(MediaMetadata.METADATA_KEY_ALBUM, Bridge.album);
        if (Bridge.engine) { if (!Bridge.live && Bridge.engineDur > 0) m.putLong(MediaMetadata.METADATA_KEY_DURATION, Bridge.engineDur); }
        else if (mp != null && prepared && !Bridge.live) m.putLong(MediaMetadata.METADATA_KEY_DURATION, Math.max(0, mp.getDuration()));
        if (Bridge.art != null) m.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, Bridge.art);
        session.setMetadata(m.build());
        long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
            | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS;
        if (!Bridge.live) actions |= PlaybackState.ACTION_SEEK_TO;
        long pos = Bridge.engine ? Bridge.enginePos : mp != null && prepared ? mp.getCurrentPosition() : 0;
        boolean loading = Bridge.engine ? Bridge.engineLoading : this.loading;
        int st = loading ? PlaybackState.STATE_BUFFERING : playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        session.setPlaybackState(new PlaybackState.Builder().setActions(actions).setState(st, pos, playing ? Bridge.speed : 0f).build());
        getSystemService(NotificationManager.class).notify(1, notification());
        Widget.update(this);
    }

    PendingIntent action(String a, int code) {
        Intent i = new Intent(this, PlayerService.class).setAction(a);
        return PendingIntent.getService(this, code, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    @SuppressWarnings("deprecation")
    Notification notification() {
        boolean playing = isPlaying();
        Notification.Builder b = Build.VERSION.SDK_INT >= 26 ? new Notification.Builder(this, CHANNEL) : new Notification.Builder(this);
        Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        b.setSmallIcon(R.drawable.ic_note)
            .setContentTitle(Bridge.title)
            .setContentText(Bridge.artist)
            .setLargeIcon(Bridge.art)
            .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(playing)
            .addAction(new Notification.Action.Builder(R.drawable.ic_prev, getString(R.string.previous), action(PREV, 1)).build())
            .addAction(new Notification.Action.Builder(playing ? R.drawable.ic_pause : R.drawable.ic_play, getString(playing ? R.string.pause : R.string.play), action(TOGGLE, 2)).build())
            .addAction(new Notification.Action.Builder(R.drawable.ic_next, getString(R.string.next), action(NEXT, 3)).build())
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()).setShowActionsInCompactView(0, 1, 2));
        return b.build();
    }

    @Override
    public void onDestroy() {
        Bridge.service = null;
        release();
        dropNext();
        unregisterReceiver(noisy);
        session.release();
        super.onDestroy();
        Widget.update(this);
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
