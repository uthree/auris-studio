package org.auris.studio.gpui;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/** Keep the existing native session alive during user-requested model transfers.
 * Never replay a request after process death or start a second model worker. */
public final class GenerationService extends Service {
    private static final String CHANNEL = "auris-generation";
    private static final int ID = 1104;
    private static GenerationService current;

    // All callbacks and updates run on the Android UI thread.
    static void update(String status) {
        if (current != null) {
            current.getSystemService(NotificationManager.class).notify(ID, current.notification(status));
        }
    }

    private Notification notification(String status) {
        Intent open = new Intent(this, SketchActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        Notification.Builder builder = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setContentTitle("Auris Studio")
                .setContentText(status)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setCategory(Notification.CATEGORY_PROGRESS)
                .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE));
        if (Build.VERSION.SDK_INT >= 31) {
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        }
        return builder.build();
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, intent.getStringExtra("channel"), NotificationManager.IMPORTANCE_LOW));
        startForeground(ID, notification(intent.getStringExtra("status")),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        current = this;
        return START_NOT_STICKY;
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onDestroy() {
        current = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }
}
