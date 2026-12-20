package com.eurya0x13.bamboo.launcher;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.util.Log;

/**
 * Keeps the existing launcher process alive while its Tokio queue is working.
 * The service never starts another downloader or reads a partial file.
 */
public final class DownloadService extends Service {
    private static final String CHANNEL = "downloads";
    private static final String PAUSE = "bamboo.download.pause";
    private static final String RESUME = "bamboo.download.resume";
    private static final int ID = 210;
    private static final int FLAGS =
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE;
    // Only accessed from the main looper, in the launcher process.
    private static DownloadService current;
    private static final DownloadLifecycle queue = new DownloadLifecycle();

    private static native void nativeAction(int action);

    // LauncherActivity is exported. Only notifications created by our own
    // service may resume the queue, including after a process restart.
    private static String resumeToken(Context context) {
        android.content.SharedPreferences prefs = context.getSharedPreferences(CHANNEL,
                MODE_PRIVATE);
        String token = prefs.getString(RESUME, null);

        if (token == null) {
            token = java.util.UUID.randomUUID().toString();
            prefs.edit().putString(RESUME, token).apply();
        }

        return token;
    }

    static void handleResume(Activity activity, Intent intent) {
        if (RESUME.equals(intent.getAction())) {
            intent.setAction(null);
            if (resumeToken(activity).equals(intent.getStringExtra(RESUME))) nativeAction(2);
        }
    }

    static void onVisible(Activity activity) {
        if (queue.active > 0) update(activity, queue.active, queue.paused, true);
    }

    static void update(Activity activity, int running, int pending, boolean visible) {
        NotificationManager manager = activity.getSystemService(NotificationManager.class);
        if (running + pending > 0) {
            manager.createNotificationChannel(new NotificationChannel(CHANNEL,
                    activity.getString(R.string.downloads_channel),
                    NotificationManager.IMPORTANCE_LOW));
        }

        if (running > 0 && visible && Build.VERSION.SDK_INT >= 33
                && activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        != PackageManager.PERMISSION_GRANTED
                && !activity.getPreferences(MODE_PRIVATE).getBoolean("askedDownloads", false)) {
            activity.getPreferences(MODE_PRIVATE).edit().putBoolean("askedDownloads", true).apply();
            activity.requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, ID);
        }

        switch (queue.update(running, pending, current != null)) {
            case REFRESH:
                current.refresh();
                break;
            case START:
                try {
                    if (activity.startForegroundService(new Intent(activity,
                            DownloadService.class)) == null)
                        queue.startCompleted();
                } catch (RuntimeException e) {
                    queue.startCompleted();
                    Log.w("BambooLauncher", "Cannot start downloads service until foreground", e);
                }
                break;
            case IDLE:
                idle(activity);
                break;
            case WAIT:
                break;
        }
    }

    private static PendingIntent open(Context context, String action) {
        Intent intent = new Intent(context, LauncherActivity.class).setAction(action)
                .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        if (RESUME.equals(action)) intent.putExtra(RESUME, resumeToken(context));

        return PendingIntent.getActivity(context, ID, intent, FLAGS);
    }

    private static Notification notification(Context context, boolean running) {
        Notification.Builder builder = new Notification.Builder(context, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_download).setOnlyAlertOnce(true)
                .setOngoing(running).setContentIntent(open(context, Intent.ACTION_MAIN))
                .setContentTitle(running
                    ? context.getString(R.string.downloads_running, queue.active, queue.paused)
                    : context.getString(R.string.downloads_paused, queue.paused));

        if (running) {
            PendingIntent pause = PendingIntent.getService(context, ID,
                    new Intent(context, DownloadService.class).setAction(PAUSE), FLAGS);
            builder.setProgress(0, 0, true).addAction(new Notification.Action.Builder(null,
                    context.getString(R.string.downloads_pause), pause).build());
        }

        if (queue.paused > 0) {
            builder.addAction(new Notification.Action.Builder(null,
                    context.getString(R.string.downloads_resume), open(context, RESUME)).build());
        }

        return builder.build();
    }

    private static void idle(Context context) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (queue.paused == 0) {
            manager.cancel(ID);
        } else {
            manager.notify(ID, notification(context, false));
        }
    }

    private void promoteForeground(Notification notification) {
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        } else {
            startForeground(ID, notification);
        }
    }

    private void refresh() {
        if (queue.active > 0) {
            NotificationManager manager = getSystemService(NotificationManager.class);
            if (manager != null) manager.notify(ID, notification(this, true));
        } else {
            current = null;
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            idle(this);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && PAUSE.equals(intent.getAction())) {
            if (queue.active > 0) nativeAction(1);
            if (current != this) stopSelf(startId);

            return START_NOT_STICKY;
        }

        queue.startCompleted();

        try {
            // A short transfer can finish between startForegroundService and this callback.
            promoteForeground(notification(this, true));
        } catch (RuntimeException error) {
            Log.w("BambooLauncher", "Cannot promote downloads service to foreground", error);
            stopSelf(startId);
            return START_NOT_STICKY;
        }

        current = this;
        if (queue.active == 0) refresh();

        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        if (current == this) current = null;
        if (current == null) queue.startCompleted();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
