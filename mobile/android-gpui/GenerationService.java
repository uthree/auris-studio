package org.auris.studio.gpui;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;

/** Keep the existing native session alive during user-requested model transfers.
 * Never replay a request after process death or start a second model worker. */
public final class GenerationService extends Service {
    private static final String CHANNEL = "auris-generation";
    private static final String FAILURE_CHANNEL = "auris-generation-failure";
    static final String OPEN_PROGRESS = "org.auris.studio.gpui.OPEN_PROGRESS";
    static final String OPEN_FAILURE = "org.auris.studio.gpui.OPEN_FAILURE";
    static final String FAILURE_TOKEN = "failure_token";
    static final String OPEN_APPROVAL = "org.auris.studio.gpui.OPEN_APPROVAL";
    private static final String APPROVAL_CHANNEL = "auris-generation-approval";
    private static final int APPROVAL_ID = 1107;
    private static final int ID = 1104;
    private static final int FAILURE_ID_AGENT = 1105;
    private static final int FAILURE_ID_WORKSHOP = 1106;
    private static GenerationService current;
    private static String requestedStatus;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Runnable refresh = () -> {
        if (requestedStatus != null) {
            getSystemService(NotificationManager.class).notify(ID, notification(requestedStatus));
        }
    };

    // All service callbacks and activity updates run on the Android UI thread.
    static void update(String status) {
        requestedStatus = status;
        // Coalesce streamed phase changes so the notification manager can display the latest one.
        if (current != null && status != null && !current.main.hasCallbacks(current.refresh)) {
            current.main.postDelayed(current.refresh, 250);
        }
    }

    private static PendingIntent openApp(Context context, int id) {
        return openApp(context, id, 0);
    }

    private static PendingIntent openApp(Context context, int id, long token) {
        Intent intent = new Intent(context, SketchActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        if (id == ID) intent.setAction(OPEN_PROGRESS);
        if (id == APPROVAL_ID) intent.setAction(OPEN_APPROVAL);
        if (token != 0) intent.setAction(OPEN_FAILURE).putExtra(FAILURE_TOKEN, token);
        return PendingIntent.getActivity(context, id, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }

    static void clearApproval(Context context) {
        context.getSystemService(NotificationManager.class).cancel(APPROVAL_ID);
    }

    // Neither the user's prompt nor any model-supplied tool fields cross this boundary.
    static void notifyApproval(Context context, String title, String details, String channel) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (!manager.areNotificationsEnabled()) return;
        try {
            manager.createNotificationChannel(new NotificationChannel(
                    APPROVAL_CHANNEL, channel, NotificationManager.IMPORTANCE_DEFAULT));
            manager.notify(APPROVAL_ID, new Notification.Builder(context, APPROVAL_CHANNEL)
                    .setSmallIcon(android.R.drawable.ic_dialog_info)
                    .setContentTitle(title)
                    .setContentText(details)
                    .setStyle(new Notification.BigTextStyle().bigText(details))
                    .setAutoCancel(true)
                    .setOnlyAlertOnce(true)
                    .setVisibility(Notification.VISIBILITY_PRIVATE)
                    .setCategory(Notification.CATEGORY_REMINDER)
                    .setContentIntent(openApp(context, APPROVAL_ID))
                    .build());
        } catch (SecurityException denied) {
            // Permission can change between checking it and posting the notification.
        }
    }

    static void notifyFailure(Context context, boolean workshop, long token, String title, String details, String channel) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (!manager.areNotificationsEnabled()) return;
        manager.createNotificationChannel(new NotificationChannel(
                FAILURE_CHANNEL, channel, NotificationManager.IMPORTANCE_DEFAULT));
        int id = workshop ? FAILURE_ID_WORKSHOP : FAILURE_ID_AGENT;
        try {
            manager.notify(id, new Notification.Builder(context, FAILURE_CHANNEL)
                    .setSmallIcon(android.R.drawable.stat_notify_error)
                    .setContentTitle(title)
                    .setContentText(details)
                    .setStyle(new Notification.BigTextStyle().bigText(details))
                    .setAutoCancel(true)
                    .setVisibility(Notification.VISIBILITY_PRIVATE)
                    .setCategory(Notification.CATEGORY_ERROR)
                    .setContentIntent(openApp(context, id, token))
                    .build());
        } catch (SecurityException denied) {
            // Permission can change between checking it and posting the notification.
        }
    }

    private Notification notification(String status) {
        Notification.Builder builder = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setContentTitle("Auris Studio")
                .setContentText(status)
                .setStyle(new Notification.BigTextStyle().bigText(status))
                .setProgress(0, 0, true)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setCategory(Notification.CATEGORY_PROGRESS)
                .setContentIntent(openApp(this, ID));
        if (Build.VERSION.SDK_INT >= 31) {
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        }
        return builder.build();
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null) {
            stopSelf(startId);
            return START_NOT_STICKY;
        }
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, intent.getStringExtra("channel"), NotificationManager.IMPORTANCE_LOW));
        // The first stage may have changed before Android delivered the start request.
        String status = requestedStatus;
        startForeground(ID, notification(status != null ? status : intent.getStringExtra("status")),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        current = this;
        if (status == null) stopSelf(startId);
        return START_NOT_STICKY;
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onDestroy() {
        if (current == this) current = null;
        main.removeCallbacks(refresh);
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }
}
