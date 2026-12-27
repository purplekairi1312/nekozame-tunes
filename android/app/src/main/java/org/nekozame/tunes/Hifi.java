// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioTrack;
import android.media.PlaybackParams;
import android.os.Build;
import android.os.PowerManager;

/**
 * Where the app's own sound engine (src/engine.rs) puts its sound: one AudioTrack at the song's
 * own rate, taking 32-bit float samples, so nothing is rounded to 16 bits or resampled on the
 * way here. Rust writes, starts, pauses and closes it; nothing is decided here. The phone is
 * kept awake while it plays (MediaPlayer did that for itself).
 */
final class Hifi {
    static AudioTrack track;
    static PowerManager.WakeLock wake;
    static int channels;
    // what the track was made with, whether it's playing and at what speed, and the frames
    // written to it: to make it again when Android takes it away
    static Context context;
    static int rate;
    static boolean playing;
    static float speed = 1f;
    static long wrote, before;

    static synchronized boolean open(Context c, int r, int ch) {
        close();
        context = c; rate = r; wrote = 0; before = 0; speed = 1f;
        return make(c, r, ch);
    }

    static boolean make(Context c, int rate, int ch) {
        try {
            int mask = ch == 1 ? AudioFormat.CHANNEL_OUT_MONO
                : ch == 6 ? AudioFormat.CHANNEL_OUT_5POINT1
                : ch == 8 ? AudioFormat.CHANNEL_OUT_7POINT1_SURROUND
                : AudioFormat.CHANNEL_OUT_STEREO;
            AudioFormat f = new AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setSampleRate(rate).setChannelMask(mask).build();
            int min = AudioTrack.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_FLOAT);
            // about a tenth of a second: room enough not to stutter, and what's changed (a
            // reverb, the balance) is heard soon
            int want = Math.max(min, rate / 10 * ch * 4);
            track = new AudioTrack.Builder()
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
                .setAudioFormat(f)
                .setBufferSizeInBytes(want)
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build();
            channels = ch;
            return track.getState() == AudioTrack.STATE_INITIALIZED;
        } catch (Throwable e) {
            track = null;
            return false;
        }
    }

    /** n samples (all channels counted) written, waiting for room: how many were taken */
    static int write(float[] data, int n) {
        AudioTrack t = track;
        if (t == null) return -1;
        int w = put(t, data, n);
        // Android took the track away (the sound went to another output, a notification's
        // sound on some phones): made again, the song goes on
        if (w < 0 && t == track && again()) w = put(track, data, n);
        if (w > 0 && channels > 0) wrote += w / channels;
        return w;
    }

    static int put(AudioTrack t, float[] data, int n) {
        if (t == null) return -1;
        try {
            return t.write(data, 0, n, AudioTrack.WRITE_BLOCKING);
        } catch (Throwable e) {
            return -1;
        }
    }

    /** the track made again as it was; what was written counts as played (head() goes on) */
    static synchronized boolean again() {
        if (track == null || context == null) return false;
        try { track.release(); } catch (Throwable e) { }
        track = null;
        if (!make(context, rate, channels)) { track = null; return false; }
        before = wrote;
        try {
            if (speed != 1f) speed(speed);
            if (playing) track.play();
        } catch (Throwable e) { }
        return true;
    }

    static synchronized void start(Context c) {
        if (track == null) return;
        try {
            if (wake == null) {
                wake = ((PowerManager) c.getSystemService(Context.POWER_SERVICE)).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nekozame:engine");
                wake.setReferenceCounted(false);
            }
            wake.acquire();
            playing = true;
            track.play();
        } catch (Throwable e) { }
    }

    static synchronized void pause() {
        playing = false;
        try {
            if (track != null) track.pause();
            if (wake != null) wake.release();
        } catch (Throwable e) { }
    }

    static synchronized void flush() {
        wrote = 0; before = 0;
        try { if (track != null) track.flush(); } catch (Throwable e) { }
    }

    /** how many frames have been played since the track was made or flushed */
    static long head() {
        AudioTrack t = track;
        if (t == null) return 0;
        try { return before + (t.getPlaybackHeadPosition() & 0xFFFFFFFFL); } catch (Throwable e) { return before; }
    }

    static synchronized void close() {
        playing = false;
        try {
            if (track != null) {
                AudioTrack t = track;
                track = null;
                t.pause();
                t.flush();
                t.release();
            }
            if (wake != null) wake.release();
        } catch (Throwable e) { }
    }

    static synchronized void speed(float s) {
        speed = s;
        if (track == null || Build.VERSION.SDK_INT < 23) return;
        try { track.setPlaybackParams(new PlaybackParams().setSpeed(s).setPitch(1f).setAudioFallbackMode(PlaybackParams.AUDIO_FALLBACK_MODE_DEFAULT)); } catch (Throwable e) { }
    }

    /** the most channels any output connected now takes (2 when none says more) */
    static int maxChannels(Context c) {
        int most = 2;
        try {
            AudioManager a = (AudioManager) c.getSystemService(Context.AUDIO_SERVICE);
            for (android.media.AudioDeviceInfo d : a.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
                int t = d.getType();
                // (the phone's own speaker and earpiece say many channels and mean two)
                if (t == android.media.AudioDeviceInfo.TYPE_BUILTIN_SPEAKER || t == android.media.AudioDeviceInfo.TYPE_BUILTIN_EARPIECE || t == android.media.AudioDeviceInfo.TYPE_TELEPHONY) continue;
                for (int n : d.getChannelCounts()) most = Math.max(most, n);
            }
        } catch (Throwable e) { }
        return most;
    }

    static int nativeRate(Context c) {
        try {
            String r = ((AudioManager) c.getSystemService(Context.AUDIO_SERVICE)).getProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE);
            return r == null ? 48000 : Integer.parseInt(r);
        } catch (Throwable e) {
            return 48000;
        }
    }
}
