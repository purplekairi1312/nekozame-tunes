// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.app.Activity;
import android.os.Bundle;
import android.webkit.CookieManager;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

/**
 * Logging in to YouTube Music (on Google's own page) or Bandcamp, in a WebView: no password
 * reaches the app. Once the site has its login cookies, it closes; Rust reads them from the WebView's
 * cookie store when the account is needed (Bridge.cookies), the way the TUI reads a browser's.
 */
public class LoginActivity extends Activity {
    static final String START = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
    static final String BANDCAMP = "https://bandcamp.com/login";

    boolean bandcamp, done;
    final android.os.Handler ticks = new android.os.Handler(android.os.Looper.getMainLooper());

    /** logged in yet: YouTube Music's SAPISID cookie, or Bandcamp's identity one */
    void check() {
        if (done) return;
        boolean in = bandcamp ? Bridge.cookies("https://bandcamp.com").contains("identity=") : Bridge.loggedIn();
        if (!in) return;
        done = true;
        CookieManager.getInstance().flush();
        Bridge.events.add(bandcamp ? Bridge.BANDCAMP_IN : Bridge.LOGGED_IN);
        finish();
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        bandcamp = "bandcamp".equals(getIntent().getStringExtra("site"));
        WebView web = new WebView(this);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setJavaScriptCanOpenWindowsAutomatically(true);
        // Google turns away sign-ins in an app's web view by its marks ("; wv", "Version/4.0"):
        // the phone's own Chrome, as it names itself, without them
        s.setUserAgentString(s.getUserAgentString().replace("; wv", "").replaceAll("Version/\\S+ ", ""));
        CookieManager.getInstance().setAcceptCookie(true);
        CookieManager.getInstance().setAcceptThirdPartyCookies(web, true);
        web.setWebViewClient(new WebViewClient() {
            @Override public void onPageFinished(WebView v, String url) { check(); }
            @Override public void doUpdateVisitedHistory(WebView v, String url, boolean reload) { check(); }
        });
        // pages that change without loading a new one: asked once a second too
        ticks.post(new Runnable() {
            @Override public void run() {
                check();
                if (!done) ticks.postDelayed(this, 1000);
            }
        });
        // clear of Android's bars and the keyboard (the window is edge to edge)
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            web.setOnApplyWindowInsetsListener((v, ins) -> {
                android.graphics.Insets i = ins.getInsets(android.view.WindowInsets.Type.systemBars() | android.view.WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return ins;
            });
        }
        setContentView(web);
        web.loadUrl(bandcamp ? BANDCAMP : START);
    }

    @Override
    protected void onDestroy() {
        done = true;
        ticks.removeCallbacksAndMessages(null);
        // (what the pages kept for themselves isn't needed once logged in: only the cookies are)
        try { android.webkit.WebStorage.getInstance().deleteAllData(); } catch (Throwable e) { }
        super.onDestroy();
    }
}
