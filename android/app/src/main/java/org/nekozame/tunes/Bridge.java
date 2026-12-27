// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.view.WindowInsets;
import java.util.concurrent.ConcurrentLinkedQueue;

/**
 * What the Rust side calls (src/java.rs). It only passes things on to the player service and
 * keeps what happened there till Rust asks (poll): every choice is made in Rust.
 */
public final class Bridge {
    static Context context;
    static volatile PlayerService service;
    static final Handler main = new Handler(Looper.getMainLooper());
    static final ConcurrentLinkedQueue<Integer> events = new ConcurrentLinkedQueue<>();

    // what's asked for, kept till the service is up
    static String url, title = "", artist = "", album = "";
    static boolean live;
    static Bitmap art;
    // the playback speed, the crossfade (0: gapless)
    static volatile float speed = 1f;
    static volatile int crossfadeMs;

    // the app's own sound engine (src/engine.rs) is the player now: Rust decodes and writes the
    // sound itself (Hifi), and says here what the lock screen and the notification need
    static volatile boolean engine, enginePlaying, engineLoading;
    static volatile long enginePos, engineDur, engineSeek;
    static final int ENGINE_TOGGLE = 15, ENGINE_PAUSE = 16, ENGINE_SEEK = 17, ENGINE_RESUME = 21;
    /**
     * Which song was asked for last: each play (and stop) counts one up. What was posted for an
     * older one is dropped when its turn comes, and so is what an older song's player says
     * (ended, failed): a song that had already given way could otherwise skip the new one, or
     * start beside it.
     */
    static volatile int asked;
    /** paused while another app has the sound for a moment (Settings, Sound) */
    static volatile boolean pauseForOthers = true;

    /** a player's own news (ended, failed, the next came on), only from the song asked for last */
    static void playerEvent(int gen, int code) {
        if (gen == asked) events.add(code);
    }

    /** a new song asked for: the one before's news, not heard yet, is no news any more */
    static void forgetPlayerEvents() {
        events.removeIf(e -> e == ENDED || e == FAILED || e == ADVANCED);
    }

    public static void setPauseForOthers(boolean on) { pauseForOthers = on; }
    static final int OPENED = 18;
    /** Android let the app write a music file (asked for with askWrite), or didn't */
    static final int WRITE_OK = 19, WRITE_NO = 20;
    static final int WRITE = 1006;

    /**
     * Asks Android to let the app change a music file it didn't make itself (from Android 11
     * on, its own question). False when it can't be asked for (older Android, or a file the
     * phone's music list doesn't know).
     */
    public static boolean askWrite(Activity a, String path) {
        if (android.os.Build.VERSION.SDK_INT < 30 || a == null) return false;
        try {
            android.net.Uri all = android.provider.MediaStore.Audio.Media.EXTERNAL_CONTENT_URI;
            android.database.Cursor c = a.getContentResolver().query(all, new String[] { android.provider.MediaStore.Audio.Media._ID }, android.provider.MediaStore.Audio.Media.DATA + "=?", new String[] { path }, null);
            if (c == null) return false;
            android.net.Uri uri = null;
            if (c.moveToFirst()) uri = android.content.ContentUris.withAppendedId(all, c.getLong(0));
            c.close();
            if (uri == null) return false;
            android.app.PendingIntent ask = android.provider.MediaStore.createWriteRequest(a.getContentResolver(), java.util.Collections.singletonList(uri));
            a.startIntentSenderForResult(ask.getIntentSender(), WRITE, null, 0, 0, 0);
            return true;
        } catch (Throwable e) {
            return false;
        }
    }
    /** a link, or a music file's copy, opened with the app (Android's "Open with") */
    static volatile String openedWith;

    /** what the app was opened with: a web link as it is; a file copied to where Rust can read it */
    static void opened(Activity a, Intent i) {
        if (i == null) return;
        // a link shared to the app: the first address in what was shared
        if (Intent.ACTION_SEND.equals(i.getAction())) {
            String text = i.getStringExtra(Intent.EXTRA_TEXT);
            if (text == null) return;
            java.util.regex.Matcher m = java.util.regex.Pattern.compile("https?://\\S+").matcher(text);
            if (!m.find()) return;
            openedWith = m.group();
            events.add(OPENED);
            return;
        }
        if (!Intent.ACTION_VIEW.equals(i.getAction()) || i.getData() == null) return;
        final android.net.Uri u = i.getData();
        final Context c = a.getApplicationContext();
        String scheme = u.getScheme() == null ? "" : u.getScheme();
        if (scheme.startsWith("http")) {
            openedWith = u.toString();
            events.add(OPENED);
            return;
        }
        new Thread(() -> {
            try {
                String name = "song";
                if ("content".equals(scheme)) {
                    try (android.database.Cursor q = c.getContentResolver().query(u, new String[] {android.provider.OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                        if (q != null && q.moveToFirst() && q.getString(0) != null) name = q.getString(0);
                    }
                } else if (u.getLastPathSegment() != null) {
                    name = u.getLastPathSegment();
                }
                java.io.File dir = new java.io.File(c.getCacheDir(), "opened");
                dir.mkdirs();
                java.io.File[] old = dir.listFiles();
                if (old != null) for (java.io.File f : old) f.delete();
                java.io.File out = new java.io.File(dir, name.replace('/', '_'));
                try (java.io.InputStream in = c.getContentResolver().openInputStream(u); java.io.OutputStream o = new java.io.FileOutputStream(out)) {
                    byte[] b = new byte[65536];
                    int n;
                    while ((n = in.read(b)) > 0) o.write(b, 0, n);
                }
                openedWith = out.getPath();
                events.add(OPENED);
            } catch (Throwable e) {
                // a file that can't be read: nothing opened
            }
        }).start();
    }

    public static String takeOpened() {
        String o = openedWith;
        openedWith = null;
        return o == null ? "" : o;
    }

    /** a web page, in the browser */
    public static void openUrl(Activity a, String url) {
        try { a.startActivity(new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); } catch (Throwable e) { }
    }

    /** Android's page where the links this app opens are chosen */
    public static void openDefaults(Activity a) {
        try {
            android.net.Uri pkg = android.net.Uri.parse("package:" + a.getPackageName());
            Intent i = Build.VERSION.SDK_INT >= 31
                ? new Intent(android.provider.Settings.ACTION_APP_OPEN_BY_DEFAULT_SETTINGS, pkg)
                : new Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, pkg);
            a.startActivity(i);
        } catch (Throwable e) { }
    }


    static final int ENDED = 1, NEXT = 2, PREV = 3, FAILED = 4, LOGGED_IN = 5, EXPORTED = 6, IMPORTED = 7, NOT_SAVED = 8, BANDCAMP_IN = 9, MILK_TAP = 10, ADVANCED = 11, BACK = 12, PICTURE_PICKED = 13, SKIN_PICKED = 14;
    static final int EXPORT = 1001, IMPORT = 1002, PICTURE = 1003, SKIN = 1004, ICON = 1005;
    /** the picture picked for the background: where its copy is (the app's cache) */
    static volatile String pickedPicture;

    // the file to write once Android's picker says where, and the one read back
    static String exporting;
    static volatile String imported;

    public static void init(Activity a) {
        context = a.getApplicationContext();
    }

    public static void play(String u, String t, String ar, String al, boolean l) {
        final int g = ++asked;
        engine = false;
        forgetPlayerEvents();
        main.post(() -> {
            if (g != asked) return;
            engine = false;
            url = u; title = t; artist = ar; album = al; live = l; art = null;
            if (service != null) {
                service.load();
            } else {
                Intent i = new Intent(context, PlayerService.class);
                if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(i); else context.startService(i);
            }
        });
    }

    /** the engine plays this (Rust has its sound): the service only shows it and keeps going */
    public static void playEngine(String t, String ar, String al, boolean l) {
        final int g = ++asked;
        engine = true; enginePlaying = false; engineLoading = true; enginePos = 0; engineDur = 0;
        forgetPlayerEvents();
        main.post(() -> {
            if (g != asked) return;
            engine = true;
            url = "engine"; title = t; artist = ar; album = al; live = l; art = null;
            if (service != null) {
                service.load();
            } else {
                Intent i = new Intent(context, PlayerService.class);
                if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(i); else context.startService(i);
            }
        });
    }

    /** the engine's song now (the next one came on by itself): shown */
    public static void engineSong(String t, String ar, String al) {
        main.post(() -> {
            title = t; artist = ar; album = al; art = null;
            if (service != null) service.update();
        });
    }

    /** where the engine is: shown when playing, loading or the song's length changed */
    public static void engineState(boolean playing, boolean loading, long pos, long dur) {
        boolean changed = playing != enginePlaying || loading != engineLoading || dur != engineDur || Math.abs(pos - enginePos) > 1500;
        enginePlaying = playing; engineLoading = loading; enginePos = pos; engineDur = dur;
        if (changed) main.post(() -> { if (service != null) service.update(); });
    }

    public static boolean hifiOpen(int rate, int channels) { return Hifi.open(context, rate, channels); }
    public static int hifiWrite(float[] data, int n) { return Hifi.write(data, n); }
    public static int hifiMaxChannels() { return Hifi.maxChannels(context); }

    // ---- how the phone is tilted, for the picture behind the app moving with it (Settings,
    // Background, Motion): listened to only while that's on and the app is on the screen
    static volatile float tiltX, tiltY;
    static boolean tiltWanted, tiltOn;
    static float restX, restY;
    static boolean rested;
    static final android.hardware.SensorEventListener tiltListener = new android.hardware.SensorEventListener() {
        @Override public void onSensorChanged(android.hardware.SensorEvent e) {
            float x = e.values[0] / 9.81f, y = e.values[1] / 9.81f;
            // (against how the phone is usually held: that comes to be the middle, slowly)
            if (!rested) { restX = x; restY = y; rested = true; }
            restX += (x - restX) * 0.004f;
            restY += (y - restY) * 0.004f;
            tiltX = Math.max(-1f, Math.min(1f, (x - restX) * 2.2f));
            tiltY = Math.max(-1f, Math.min(1f, (y - restY) * 2.2f));
        }
        @Override public void onAccuracyChanged(android.hardware.Sensor s, int a) { }
    };

    /** the tilt wanted or not (Settings); it's listened to while the app is on the screen */
    public static void tilt(boolean on) {
        main.post(() -> { tiltWanted = on; tiltListen(on); });
    }

    /** the app on the screen or gone from it (MainActivity) */
    static void tiltShown(boolean shown) {
        tiltListen(shown && tiltWanted);
    }

    static void tiltListen(boolean on) {
        if (on == tiltOn) return;
        try {
            android.hardware.SensorManager m = (android.hardware.SensorManager) context.getSystemService(Context.SENSOR_SERVICE);
            if (on) {
                android.hardware.Sensor s = m.getDefaultSensor(android.hardware.Sensor.TYPE_GRAVITY);
                if (s == null) s = m.getDefaultSensor(android.hardware.Sensor.TYPE_ACCELEROMETER);
                if (s == null) return;
                rested = false;
                m.registerListener(tiltListener, s, android.hardware.SensorManager.SENSOR_DELAY_GAME);
            } else {
                m.unregisterListener(tiltListener);
                tiltX = 0; tiltY = 0;
            }
            tiltOn = on;
        } catch (Throwable e) { }
    }

    /** the tilt now: left-right in the high half, up-down in the low (each a float's bits) */
    public static long tiltNow() {
        return ((long) Float.floatToIntBits(tiltX) << 32) | (Float.floatToIntBits(tiltY) & 0xFFFFFFFFL);
    }

    /**
     * What the login pages (YouTube's, Bandcamp's) left on the phone, cleared: the web view's
     * cache and the sites' own storage. Not the cookies: they are the logins.
     */
    public static void trimWeb(Activity a) {
        if (a == null) return;
        a.runOnUiThread(() -> {
            try {
                android.webkit.WebStorage.getInstance().deleteAllData();
                android.webkit.WebView w = new android.webkit.WebView(a);
                w.clearCache(true);
                w.destroy();
            } catch (Throwable e) { }
        });
    }
    public static void hifiStart() {
        PlayerService s = service;
        if (s != null) s.askFocus();
        Hifi.start(context);
    }
    public static void hifiPause() { Hifi.pause(); }
    public static void hifiFlush() { Hifi.flush(); }
    public static long hifiHead() { return Hifi.head(); }
    public static void hifiClose() { Hifi.close(); }
    public static void hifiSpeed(float s) { Hifi.speed(s); }
    /** the rate the phone's own output runs at (what Android would resample to) */
    public static int hifiNativeRate() { return Hifi.nativeRate(context); }

    /** the next song, got ready to follow this one (gapless, or for the crossfade) */
    public static void preload(String u, String t, String ar, String al, float gainDb) {
        main.post(() -> { if (service != null) service.preload(u, t, ar, al, gainDb); });
    }

    /** no next song to get ready (the queue changed) */
    public static void dropNext() {
        main.post(() -> { if (service != null) service.dropNext(); });
    }

    public static void setSpeed(float s) {
        main.post(() -> {
            speed = s;
            if (service != null) {
                service.speed(service.mp);
                service.update();
            }
        });
    }

    public static void setCrossfade(int ms) {
        main.post(() -> {
            crossfadeMs = ms;
            // gapless again, or not: what's got ready is got ready again
            if (service != null && service.next != null) {
                String u = service.nextUrl;
                String t = service.nextTitle, ar = service.nextArtist, al = service.nextAlbum;
                float g = service.nextGainDb;
                service.dropNext();
                service.preload(u, t, ar, al, g);
            }
        });
    }

    /** the equalizer's preamp, in dB (12 down to 12 up) */
    public static void setPreamp(float db) {
        main.post(() -> {
            Sound.preDb = Math.max(-12f, Math.min(12f, db));
            Sound.apply();
            if (service != null) service.levels();
        });
    }

    /** Android's accessibility settings: its "Mono audio" is there */
    public static void openAccessibility(Activity a) {
        a.runOnUiThread(() -> {
            try {
                a.startActivity(new Intent(android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS));
            } catch (Throwable e) {
                // (a phone without that page: nothing to open)
            }
        });
    }

    /** the balance between left and right (-1 to 1) */
    public static void setBalance(float b) {
        main.post(() -> {
            Sound.balance = Math.max(-1f, Math.min(1f, b));
            if (service != null) service.levels();
        });
    }

    /** the phone's music volume, 0 to 1 */
    public static float volume() {
        try {
            android.media.AudioManager a = (android.media.AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
            int max = a.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC);
            return max > 0 ? a.getStreamVolume(android.media.AudioManager.STREAM_MUSIC) / (float) max : 1f;
        } catch (Throwable e) {
            return 1f;
        }
    }

    public static void setVolume(float v) {
        try {
            android.media.AudioManager a = (android.media.AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
            int max = a.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC);
            a.setStreamVolume(android.media.AudioManager.STREAM_MUSIC, Math.round(Math.max(0f, Math.min(1f, v)) * max), 0);
        } catch (Throwable e) {
            // (Do Not Disturb may forbid it: the phone's own buttons then)
        }
    }

    /** a picture of the phone's, for a shortcut to the app on the home screen with it as icon */
    public static void pickIcon(Activity a) {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("image/*");
        a.runOnUiThread(() -> a.startActivityForResult(i, ICON));
    }

    /** the levelling: this song's gain in dB */
    public static void setGain(float db) {
        main.post(() -> {
            Sound.gainDb = Math.max(-12f, Math.min(8f, db));
            Sound.apply();
            if (service != null) service.levels();
        });
    }

    /** the equalizer: on, a preset (or -1 and the bands' levels), bass and space (0 to 1000) */
    public static void setEq(boolean on, int preset, int[] levels, int bass, int virt) {
        main.post(() -> {
            Sound.eqOn = on;
            Sound.preset = (short) preset;
            short[] b = new short[levels.length];
            for (int i = 0; i < levels.length; i++) b[i] = (short) levels[i];
            Sound.bands = b;
            Sound.bassStrength = (short) bass;
            Sound.virtStrength = (short) virt;
            Sound.make(context);
        });
    }

    /** what the equalizer offers (Sound.info), "" when the phone has none */
    public static String eqInfo() {
        try {
            return Sound.info(context);
        } catch (Throwable e) {
            return "";
        }
    }

    /** nothing open to close: the app goes to the back, the music on */
    public static void toBack(Activity a) {
        a.runOnUiThread(() -> a.moveTaskToBack(true));
    }

    /** a link to send: Android's share sheet */
    public static void share(Activity a, String text) {
        Intent i = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text);
        a.runOnUiThread(() -> a.startActivity(Intent.createChooser(i, null)));
    }

    /**
     * A music file handed to another app through Android's own share list: by its address in
     * the phone's music list (no copy is made; the app picked may read that one file).
     */
    public static boolean shareFile(Activity a, String path, String text) {
        if (a == null) return false;
        try {
            android.net.Uri all = android.provider.MediaStore.Audio.Media.EXTERNAL_CONTENT_URI;
            android.database.Cursor c = a.getContentResolver().query(all, new String[] { android.provider.MediaStore.Audio.Media._ID, android.provider.MediaStore.Audio.Media.MIME_TYPE }, android.provider.MediaStore.Audio.Media.DATA + "=?", new String[] { path }, null);
            if (c == null) return false;
            android.net.Uri uri = null;
            String mime = "audio/*";
            if (c.moveToFirst()) {
                uri = android.content.ContentUris.withAppendedId(all, c.getLong(0));
                if (c.getString(1) != null) mime = c.getString(1);
            }
            c.close();
            if (uri == null) return false;
            Intent i = new Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uri).putExtra(Intent.EXTRA_TEXT, text).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            a.runOnUiThread(() -> a.startActivity(Intent.createChooser(i, null)));
            return true;
        } catch (Throwable e) {
            return false;
        }
    }

    public static void describe(String t, String ar, String al) {
        main.post(() -> {
            title = t; artist = ar; album = al;
            if (service != null) service.update();
        });
    }

    public static void art(byte[] bytes) {
        main.post(() -> {
            art = BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
            if (service != null) service.update();
        });
    }

    public static void toggle() {
        main.post(() -> { if (service != null) service.toggle(); });
    }

    public static void stop() {
        final int g = ++asked;
        engine = false;
        forgetPlayerEvents();
        main.post(() -> {
            if (g != asked) return;
            url = null;
            if (service != null) service.stopAll();
        });
    }

    public static void seek(long ms) {
        main.post(() -> { if (service != null) service.seek(ms); });
    }

    /** position and length in ms, playing, loading */
    public static double[] state() {
        PlayerService s = service;
        if (s == null) return new double[] {0, 0, 0, 0};
        return s.state();
    }

    public static int poll() {
        Integer e = events.poll();
        return e == null ? 0 : e;
    }

    // ---- the YouTube Music login (LoginActivity), its cookies in the WebView's store

    public static void login(Activity a, String site) {
        a.runOnUiThread(() -> a.startActivity(new android.content.Intent(a, LoginActivity.class).putExtra("site", site)));
    }

    /** the WebView's cookies for this address, as a Cookie header ("" for none) */
    public static String cookies(String url) {
        String c = android.webkit.CookieManager.getInstance().getCookie(url);
        return c == null ? "" : c;
    }

    static boolean loggedIn() {
        String c = cookies("https://music.youtube.com");
        return c.contains("SAPISID=") || c.contains("__Secure-3PAPISID=");
    }

    /** a cookie for this address, as a Set-Cookie line says it ("name=value; Domain=...") */
    public static void setCookie(String url, String line) {
        android.webkit.CookieManager.getInstance().setCookie(url, line);
    }

    public static void flushCookies() {
        android.webkit.CookieManager.getInstance().flush();
    }

    /** logged out of one site: each of its cookies, at each of these addresses, made to expire */
    public static void clearCookies(String[] urls, String domain) {
        android.webkit.CookieManager m = android.webkit.CookieManager.getInstance();
        for (String url : urls) {
            String all = m.getCookie(url);
            if (all == null) continue;
            for (String kv : all.split(";")) {
                String name = kv.split("=", 2)[0].trim();
                if (name.isEmpty()) continue;
                String gone = name + "=; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Path=/";
                m.setCookie(url, gone);
                m.setCookie(url, gone + "; Domain=" + domain);
                m.setCookie(url, gone + "; Domain=" + domain + "; Secure");
            }
        }
        m.flush();
    }

    // ---- everything of yours in one file (core's backup), where Android's picker says

    public static void exportTo(Activity a, String name, String json) {
        exporting = json;
        Intent i = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/json").putExtra(Intent.EXTRA_TITLE, name);
        a.runOnUiThread(() -> a.startActivityForResult(i, EXPORT));
    }

    public static void importFrom(Activity a) {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
        a.runOnUiThread(() -> a.startActivityForResult(i, IMPORT));
    }

    /** a picture of the phone's, for the background (Android's own picker: no permission asked) */
    public static void pickPicture(Activity a) {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("image/*");
        a.runOnUiThread(() -> a.startActivityForResult(i, PICTURE));
    }

    /** a Winamp skin file of the phone's */
    public static void pickSkin(Activity a) {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
        a.runOnUiThread(() -> a.startActivityForResult(i, SKIN));
    }

    public static String takePicked() {
        String s = pickedPicture;
        pickedPicture = null;
        return s == null ? "" : s;
    }

    /** the picker's answer (MainActivity hands it here) */
    static void picked(Activity a, int code, android.net.Uri uri) {
        if (uri == null) return;
        new Thread(() -> {
            try {
                if (code == EXPORT && exporting != null) {
                    try (java.io.OutputStream o = a.getContentResolver().openOutputStream(uri, "wt")) {
                        o.write(exporting.getBytes(java.nio.charset.StandardCharsets.UTF_8));
                    }
                    exporting = null;
                    events.add(EXPORTED);
                } else if (code == IMPORT) {
                    try (java.io.InputStream in = a.getContentResolver().openInputStream(uri)) {
                        java.io.ByteArrayOutputStream b = new java.io.ByteArrayOutputStream();
                        byte[] buf = new byte[65536];
                        for (int n; (n = in.read(buf)) > 0; ) b.write(buf, 0, n);
                        imported = b.toString("UTF-8");
                    }
                    events.add(IMPORTED);
                } else if (code == PICTURE) {
                    java.io.File f = new java.io.File(a.getCacheDir(), "picked-picture");
                    try (java.io.InputStream in = a.getContentResolver().openInputStream(uri); java.io.OutputStream o = new java.io.FileOutputStream(f)) {
                        byte[] buf = new byte[65536];
                        for (int n; (n = in.read(buf)) > 0; ) o.write(buf, 0, n);
                    }
                    pickedPicture = f.getAbsolutePath();
                    events.add(PICTURE_PICKED);
                } else if (code == SKIN) {
                    // (its copy's place, then the name it had)
                    String name = "skin";
                    try (android.database.Cursor c = a.getContentResolver().query(uri, new String[] { android.provider.OpenableColumns.DISPLAY_NAME }, null, null, null)) {
                        if (c != null && c.moveToFirst() && c.getString(0) != null) name = c.getString(0);
                    } catch (Exception e) { }
                    java.io.File f = new java.io.File(a.getCacheDir(), "picked-skin");
                    try (java.io.InputStream in = a.getContentResolver().openInputStream(uri); java.io.OutputStream o = new java.io.FileOutputStream(f)) {
                        byte[] buf = new byte[65536];
                        for (int n; (n = in.read(buf)) > 0; ) o.write(buf, 0, n);
                    }
                    pickedPicture = f.getAbsolutePath() + "\n" + name;
                    events.add(SKIN_PICKED);
                } else if (code == ICON) {
                    // the picture, its middle square, as the icon of a shortcut the launcher is
                    // asked to put on the home screen (the launcher asks the person first)
                    Bitmap src;
                    try (java.io.InputStream in = a.getContentResolver().openInputStream(uri)) {
                        src = BitmapFactory.decodeStream(in);
                    }
                    android.content.pm.ShortcutManager sm = a.getSystemService(android.content.pm.ShortcutManager.class);
                    if (src == null || sm == null || !sm.isRequestPinShortcutSupported()) {
                        events.add(NOT_SAVED);
                        return;
                    }
                    int side = Math.min(src.getWidth(), src.getHeight());
                    Bitmap square = Bitmap.createBitmap(src, (src.getWidth() - side) / 2, (src.getHeight() - side) / 2, side, side);
                    // (an icon the launcher cuts to its own shape: the picture a little smaller
                    // than the whole, so its edges aren't lost)
                    Bitmap icon = Bitmap.createBitmap(432, 432, Bitmap.Config.ARGB_8888);
                    android.graphics.Canvas cv = new android.graphics.Canvas(icon);
                    android.graphics.Paint paint = new android.graphics.Paint(android.graphics.Paint.FILTER_BITMAP_FLAG);
                    cv.drawBitmap(square, null, new android.graphics.Rect(0, 0, 432, 432), paint);
                    cv.drawBitmap(square, null, new android.graphics.Rect(54, 54, 378, 378), paint);
                    android.content.pm.ShortcutInfo info = new android.content.pm.ShortcutInfo.Builder(a, "own-icon-" + System.currentTimeMillis())
                        .setShortLabel("nekozame Tunes")
                        .setIcon(android.graphics.drawable.Icon.createWithAdaptiveBitmap(icon))
                        .setIntent(new Intent(a, MainActivity.class).setAction(Intent.ACTION_MAIN))
                        .build();
                    sm.requestPinShortcut(info, null);
                }
            } catch (Exception e) {
                events.add(NOT_SAVED);
            }
        }).start();
    }

    public static String takeImported() {
        String s = imported;
        imported = null;
        return s == null ? "" : s;
    }

    // ---- servers' passwords and tokens (Secrets: sealed with Android's keystore)

    public static boolean keepSecret(String name, String secret) {
        return Secrets.keep(context, name, secret);
    }

    public static String secret(String name) {
        return Secrets.get(context, name);
    }

    public static void forgetSecret(String name) {
        Secrets.forget(context, name);
    }

    /**
     * the phone's own colours (Android 12 and newer, from the wallpaper): accent and neutral
     * tones for light and dark, as ARGB; empty before Android 12
     */
    public static int[] materialColors() {
        if (Build.VERSION.SDK_INT < 31) return new int[0];
        int[] ids = {
            android.R.color.system_accent1_200, android.R.color.system_accent1_100,
            android.R.color.system_accent1_200, android.R.color.system_accent1_600,
            android.R.color.system_neutral1_900, android.R.color.system_neutral1_10,
            android.R.color.system_neutral1_50, android.R.color.system_neutral1_900,
            android.R.color.system_neutral2_200, android.R.color.system_neutral2_600,
            android.R.color.system_accent2_100, android.R.color.system_accent2_700,
            android.R.color.system_accent1_900,
        };
        int[] out = new int[ids.length];
        for (int i = 0; i < ids.length; i++) out[i] = context.getColor(ids[i]);
        return out;
    }

    /** how far the phone's clock is from UTC now, in seconds */
    public static int utcOffset() {
        return java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000;
    }

    /** the phone's language: "es", "ca", "en"... */
    public static String language() {
        return java.util.Locale.getDefault().getLanguage();
    }

    /** Android's battery saver is on */
    public static boolean powerSave() {
        android.os.PowerManager pm = (android.os.PowerManager) context.getSystemService(Context.POWER_SERVICE);
        return pm != null && pm.isPowerSaveMode();
    }

    // ---- MilkDrop (Milkdrop.java's GL thread calls these, Rust answers: milk.rs)

    static native void milkCreated();
    static native void milkSize(int w, int h);
    static native void milkFrame();
    static native void milkGone();
    static native void milkNext();

    /** a downloaded file, into Android's media library */
    public static void scan(String path) {
        android.media.MediaScannerConnection.scanFile(context, new String[] {path}, null, null);
    }

    /** the music on the phone may be read */
    public static boolean audioAllowed() {
        if (Build.VERSION.SDK_INT < 23) return true;
        String p = Build.VERSION.SDK_INT >= 33 ? Manifest.permission.READ_MEDIA_AUDIO : Manifest.permission.READ_EXTERNAL_STORAGE;
        return context.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED;
    }

    /**
     * Every music file the phone's own list knows (the SD card's too), a path a line: what
     * the local library is made from. "" before the listener has allowed it.
     */
    public static String audioFiles() {
        StringBuilder out = new StringBuilder();
        try {
            android.database.Cursor c = context.getContentResolver().query(
                android.provider.MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
                new String[] { android.provider.MediaStore.Audio.Media.DATA },
                android.provider.MediaStore.Audio.Media.IS_MUSIC + " != 0", null, null);
            if (c == null) return "";
            while (c.moveToNext()) {
                String p = c.getString(0);
                if (p != null) out.append(p).append('\n');
            }
            c.close();
        } catch (Throwable e) { }
        return out.toString();
    }

    public static void askAudio(Activity a) {
        if (Build.VERSION.SDK_INT < 23) return;
        String p = Build.VERSION.SDK_INT >= 33 ? Manifest.permission.READ_MEDIA_AUDIO : Manifest.permission.READ_EXTERNAL_STORAGE;
        if (a.checkSelfPermission(p) != PackageManager.PERMISSION_GRANTED) {
            a.runOnUiThread(() -> a.requestPermissions(new String[] {p}, 1));
        }
    }

    /** the launcher's icon: 0 the bubble with ♫, 1 with ♪ (the other one switched off) */
    public static void icon(int which) {
        android.content.pm.PackageManager pm = context.getPackageManager();
        String[] names = {"org.nekozame.tunes.IconBeamed", "org.nekozame.tunes.IconEighth"};
        for (int i = 0; i < names.length; i++) {
            pm.setComponentEnabledSetting(new android.content.ComponentName(context, names[i]),
                    i == which ? android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED
                               : android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    android.content.pm.PackageManager.DONT_KILL_APP);
        }
    }

    /** which icon the launcher shows now */
    public static int iconNow() {
        int s = context.getPackageManager().getComponentEnabledSetting(new android.content.ComponentName(context, "org.nekozame.tunes.IconEighth"));
        return s == android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_ENABLED ? 1 : 0;
    }

    /** the status bar's icons dark on the light theme, light on the dark one */
    public static void bars(Activity a, boolean dark) {
        a.runOnUiThread(() -> {
            if (Build.VERSION.SDK_INT >= 30) {
                android.view.WindowInsetsController c = a.getWindow().getInsetsController();
                if (c != null) c.setSystemBarsAppearance(dark ? 0 : android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS,
                        android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS);
            } else if (Build.VERSION.SDK_INT >= 23) {
                View v = a.getWindow().getDecorView();
                int f = v.getSystemUiVisibility();
                v.setSystemUiVisibility(dark ? f & ~View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR : f | View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR);
            }
        });
    }

    /** the room Android's status and navigation bars take, in pixels: top, bottom, left, right */
    public static int[] insets(Activity a) {
        View v = a.getWindow().getDecorView();
        WindowInsets w = v.getRootWindowInsets();
        if (w == null) return new int[] {0, 0, 0, 0};
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets i = w.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            return new int[] {i.top, i.bottom, i.left, i.right};
        }
        return new int[] {w.getSystemWindowInsetTop(), w.getSystemWindowInsetBottom(), w.getSystemWindowInsetLeft(), w.getSystemWindowInsetRight()};
    }
}
