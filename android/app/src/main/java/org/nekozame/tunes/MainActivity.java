// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.app.NativeActivity;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsetsController;

/** The window, all of it drawn by the Rust side (Slint). Back with nothing open leaves the music playing. */
public class MainActivity extends NativeActivity {
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        Bridge.opened(this, getIntent());
        // the top of every page is paper: dark status bar icons on it
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController c = getWindow().getInsetsController();
            if (c != null) c.setSystemBarsAppearance(WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS, WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS);
        } else if (Build.VERSION.SDK_INT >= 23) {
            getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR);
        }
    }

    /** a link or a music file opened with the app while it's up */
    @Override
    protected void onNewIntent(android.content.Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        Bridge.opened(this, intent);
    }

    @Override
    protected void onResume() {
        super.onResume();
        Bridge.tiltShown(true);
    }

    @Override
    protected void onPause() {
        Bridge.tiltShown(false);
        super.onPause();
    }

    @Override
    protected void onActivityResult(int code, int result, android.content.Intent data) {
        super.onActivityResult(code, result, data);
        if (code == Bridge.WRITE) {
            Bridge.events.add(result == RESULT_OK ? Bridge.WRITE_OK : Bridge.WRITE_NO);
            return;
        }
        if (result == RESULT_OK && data != null) Bridge.picked(this, code, data.getData());
    }

    /**
     * Back, before Android 14 (from 14 on, Slint's helper gets it and passes it to the window as
     * the Back key): Rust closes what's open (a sheet, a page) or, with nothing open, sends the
     * app away
     */
    @Override
    public void onBackPressed() {
        Bridge.events.add(Bridge.BACK);
    }
}
