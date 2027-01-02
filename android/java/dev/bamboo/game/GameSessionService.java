package dev.bamboo.game;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.util.Log;

import com.eurya0x13.bamboo.launcher.R;

/**
 * Lightweight foreground service in the `:game` process.
 * Keeps the game's OOM priority elevated while the user briefly leaves the
 * foreground so Android's LMK does not kill the active Minecraft session.
 */
public final class GameSessionService extends Service {
    private static final String CHANNEL = "bamboo-game-session";
    private static final int NOTIFICATION_ID = 3;

    public static void start(Context context) {
        Intent intent = new Intent(context, GameSessionService.class);
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent);
            } else {
                context.startService(intent);
            }
        } catch (RuntimeException error) {
            Log.w("BambooGame", "Cannot start game session service", error);
        }
    }

    public static void stop(Context context) {
        try {
            context.stopService(new Intent(context, GameSessionService.class));
        } catch (RuntimeException error) {
            Log.w("BambooGame", "Cannot stop game session service", error);
        }
    }

    private Notification foregroundNotification() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        String channelName = getString(R.string.game_session_channel);
        if (manager != null) {
            manager.createNotificationChannel(new NotificationChannel(
                    CHANNEL, channelName, NotificationManager.IMPORTANCE_LOW));
        }

        Intent open = new Intent(this, GameActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent content = PendingIntent.getActivity(
                this, 0, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);

        return new Notification.Builder(this, CHANNEL)
                .setContentTitle(getString(R.string.game_session_running))
                .setContentText(getString(R.string.game_session_return))
                .setSmallIcon(R.drawable.bamboo_launcher)
                .setContentIntent(content)
                .setOngoing(true)
                .build();
    }

    private void promoteForeground() {
        Notification notification = foregroundNotification();
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION_ID, notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(NOTIFICATION_ID, notification);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        try {
            promoteForeground();
        } catch (RuntimeException error) {
            Log.w("BambooGame", "Cannot promote game session service to foreground", error);
            stopSelf(startId);
        }

        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
