// SPDX-License-Identifier: GPL-3.0-or-later
package org.nekozame.tunes;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;

/**
 * The home screen's widget: the cover, the song, play or pause and next. The player service
 * redraws it as the song or its state changes; its buttons go to the service while there's a
 * song loaded, else they open the app.
 */
public class Widget extends AppWidgetProvider {
    @Override
    public void onUpdate(Context c, AppWidgetManager m, int[] ids) {
        update(c);
    }

    static void update(Context c) {
        AppWidgetManager m = AppWidgetManager.getInstance(c);
        int[] ids = m.getAppWidgetIds(new ComponentName(c, Widget.class));
        if (ids == null || ids.length == 0) return;
        PlayerService s = Bridge.service;
        boolean loaded = s != null && Bridge.url != null;
        boolean playing = s != null && s.isPlaying();
        RemoteViews v = new RemoteViews(c.getPackageName(), R.layout.widget);
        v.setTextViewText(R.id.title, loaded && Bridge.title != null && !Bridge.title.isEmpty() ? Bridge.title : c.getString(R.string.app_name));
        v.setTextViewText(R.id.artist, loaded && Bridge.artist != null ? Bridge.artist : "");
        if (loaded && Bridge.art != null) {
            v.setImageViewBitmap(R.id.cover, Bridge.art);
        } else {
            v.setImageViewResource(R.id.cover, R.mipmap.ic_launcher);
        }
        v.setImageViewResource(R.id.toggle, playing ? R.drawable.ic_pause : R.drawable.ic_play);
        v.setContentDescription(R.id.toggle, c.getString(playing ? R.string.pause : R.string.play));
        Intent open = new Intent(c, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent app = PendingIntent.getActivity(c, 10, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        v.setOnClickPendingIntent(R.id.widget, app);
        if (loaded) {
            v.setOnClickPendingIntent(R.id.toggle, service(c, PlayerService.TOGGLE, 11));
            v.setOnClickPendingIntent(R.id.next, service(c, PlayerService.NEXT, 12));
        } else {
            v.setOnClickPendingIntent(R.id.toggle, app);
            v.setOnClickPendingIntent(R.id.next, app);
        }
        m.updateAppWidget(ids, v);
    }

    static PendingIntent service(Context c, String action, int code) {
        Intent i = new Intent(c, PlayerService.class).setAction(action);
        return android.os.Build.VERSION.SDK_INT >= 26
            ? PendingIntent.getForegroundService(c, code, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT)
            : PendingIntent.getService(c, code, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }
}
