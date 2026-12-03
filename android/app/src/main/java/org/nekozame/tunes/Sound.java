// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.content.Context;
import android.media.AudioManager;
import android.media.audiofx.BassBoost;
import android.media.audiofx.Equalizer;
import android.media.audiofx.LoudnessEnhancer;
import android.media.audiofx.Virtualizer;

/**
 * Android's own sound effects on the players' one audio session: the equalizer, bass, space
 * (virtualizer) and the loudness levelling's boost. Every player is made on this session, so
 * the effects carry over from song to song. What's set is told from Rust (src/java.rs); the
 * effects are made the first time they're needed, and kept.
 */
final class Sound {
    static int session;
    static Equalizer eq;
    static BassBoost bass;
    static Virtualizer virt;
    static LoudnessEnhancer loud;
    static boolean eqOn;
    static short[] bands;
    static short preset = -1;
    static short bassStrength, virtStrength;
    /** the levelling: this song's gain, in dB (negative: quieter) */
    static float gainDb;
    /** the equalizer's preamp, in dB: on top of the levelling while the equalizer is on */
    static float preDb;

    /** all the gain there is to give now, in dB */
    static float totalDb() {
        return gainDb + (eqOn ? preDb : 0f);
    }

    static synchronized int session(Context c) {
        if (session == 0) {
            AudioManager a = (AudioManager) c.getSystemService(Context.AUDIO_SERVICE);
            session = a.generateAudioSessionId();
        }
        return session;
    }

    static synchronized void make(Context c) {
        int s = session(c);
        if (eq == null) {
            try { eq = new Equalizer(0, s); } catch (Throwable e) { eq = null; }
        }
        if (bass == null) {
            try { bass = new BassBoost(0, s); if (!bass.getStrengthSupported()) { bass.release(); bass = null; } } catch (Throwable e) { bass = null; }
        }
        if (virt == null) {
            try { virt = new Virtualizer(0, s); if (!virt.getStrengthSupported()) { virt.release(); virt = null; } } catch (Throwable e) { virt = null; }
        }
        if (loud == null) {
            try { loud = new LoudnessEnhancer(s); } catch (Throwable e) { loud = null; }
        }
        apply();
    }

    /** everything as set, onto the effects */
    static synchronized void apply() {
        try {
            if (eq != null) {
                if (eqOn) {
                    if (preset >= 0 && preset < eq.getNumberOfPresets()) {
                        eq.usePreset(preset);
                    } else if (bands != null) {
                        for (short i = 0; i < Math.min(bands.length, eq.getNumberOfBands()); i++) eq.setBandLevel(i, bands[i]);
                    }
                }
                eq.setEnabled(eqOn);
            }
            if (bass != null) {
                bass.setStrength(bassStrength);
                bass.setEnabled(eqOn && bassStrength > 0);
            }
            if (virt != null) {
                virt.setStrength(virtStrength);
                virt.setEnabled(eqOn && virtStrength > 0);
            }
            if (loud != null) {
                int mb = totalDb() > 0 ? Math.round(totalDb() * 100) : 0;
                loud.setTargetGain(mb);
                loud.setEnabled(mb > 0);
            }
        } catch (Throwable e) {
            // an effect the phone took away: left as it is
        }
    }

    /** the balance: -1 all to the left, 1 all to the right */
    static float balance;

    /** a player's volume, with the balance: the side turned from made quieter */
    static void set(android.media.MediaPlayer p, float v) {
        p.setVolume(v * (balance > 0 ? 1f - balance : 1f), v * (balance < 0 ? 1f + balance : 1f));
    }

    /** the player's own volume for this song (the levelling's cut, the preamp's) */
    static float volume() {
        return totalDb() < 0 ? (float) Math.pow(10, totalDb() / 20.0) : 1f;
    }

    /**
     * what the equalizer offers, as lines: "bands min max", the bands' centres in Hz, the
     * presets' names (tab between), "bass virt" (1 when there), the level of each band now, the
     * preset in use
     */
    static synchronized String info(Context c) {
        make(c);
        if (eq == null) return "";
        StringBuilder b = new StringBuilder();
        short n = eq.getNumberOfBands();
        short[] r = eq.getBandLevelRange();
        b.append(n).append(' ').append(r[0]).append(' ').append(r[1]).append('\n');
        for (short i = 0; i < n; i++) b.append(i > 0 ? "," : "").append(eq.getCenterFreq(i) / 1000);
        b.append('\n');
        for (short i = 0; i < eq.getNumberOfPresets(); i++) b.append(i > 0 ? "\t" : "").append(eq.getPresetName(i));
        b.append('\n').append(bass != null ? 1 : 0).append(' ').append(virt != null ? 1 : 0).append('\n');
        for (short i = 0; i < n; i++) b.append(i > 0 ? "," : "").append(eq.getBandLevel(i));
        b.append('\n').append(preset);
        return b.toString();
    }
}
