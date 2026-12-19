package com.eurya0x13.bamboo.launcher;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.net.wifi.WifiManager;
import android.os.IBinder;
import android.os.ParcelFileDescriptor;
import java.io.File;
import java.io.IOException;

/** Dedicated process. The launcher and Minecraft both remain independent of the room runtime. */
public final class RoomService extends Service {
    private static final String CHANNEL = "terracotta-room";
    private boolean roomStarted;
    private WifiManager.MulticastLock multicast;
    private final ITerracottaRoom.Stub control = new ITerracottaRoom.Stub() {
        public String command(String operation, String code, String player) {
            synchronized (RoomService.this) {
                switch (operation) {
                    case "host":
                    case "guest":
                        NativeRoom.initialize(RoomService.this);
                        roomStarted = true;
                        if (operation.equals("host")) {
                            WifiManager wifi = (WifiManager) getApplicationContext()
                                    .getSystemService(WIFI_SERVICE);

                            if (wifi != null && multicast == null) {
                                multicast = wifi.createMulticastLock("Bamboo:LAN");
                                multicast.acquire();
                            }

                            NativeRoom.setScanning0(null, player);
                        } else if (!NativeRoom.setGuesting0(code, player)) {
                            throw new IllegalArgumentException("Invalid Terracotta room code");
                        }
                        break;
                    case "state":
                        break;
                    case "stop":
                        closeRoom();
                        return "{\"state\":\"waiting\"}";
                    default: throw new IllegalArgumentException("Unknown room operation");
                }

                return NativeRoom.getState0();
            }
        }
    };

    @Override
    public IBinder onBind(Intent intent) {
        NotificationManager manager = getSystemService(NotificationManager.class);
        String title = getString(R.string.terracotta_room);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, title,
                NotificationManager.IMPORTANCE_LOW));
        startForeground(1, new Notification.Builder(this, CHANNEL).setContentTitle(title)
                .setSmallIcon(android.R.drawable.stat_notify_sync).setOngoing(true).build());

        return control;
    }

    private synchronized void closeRoom() {
        try {
            if (roomStarted) NativeRoom.setWaiting0();
        } finally {
            if (multicast != null && multicast.isHeld()) multicast.release();
            multicast = null;
            roomStarted = false;
        }
    }

    @Override
    public boolean onUnbind(Intent intent) {
        closeRoom();
        stopForeground(STOP_FOREGROUND_REMOVE);
        return false;
    }

    // Dynamic JNI registration uses these exact signatures in the pinned 0.4.2 release.
    static final class NativeRoom {
        static {
            System.setProperty("net.burningtnt.terracotta.native_location",
                    NativeRoom.class.getName().replace('.', '/'));
            System.loadLibrary("terracotta");
        }
        private static boolean initialized;

        static synchronized void initialize(Context context) {
            if (initialized) return;

            File dir = context.getDir("terracotta", Context.MODE_PRIVATE);
            try (ParcelFileDescriptor log = ParcelFileDescriptor.open(new File(dir, "room.log"),
                    ParcelFileDescriptor.MODE_CREATE | ParcelFileDescriptor.MODE_WRITE_ONLY |
                    ParcelFileDescriptor.MODE_TRUNCATE)) {
                if (start0(dir.getAbsolutePath(), log.detachFd()) != 0 ||
                        !getMetadata0().startsWith("0.4.2\0"))
                    throw new IllegalStateException("Unsupported Terracotta runtime");

                initialized = true;
            } catch (IOException e) { throw new IllegalStateException(e); }
        }

        // Port-forwarded rooms skip this callback. Decline any mode requiring a system VPN.
        private static int onVpnServiceStateChanged(byte a, byte b, byte c, byte d, short prefix,
                String routes) {
            throw new IllegalStateException("Room uses port forwarding");
        }

        private static native int start0(String root, int logFd);

        static native String getState0();

        static native void setScanning0(String room, String player);

        static native boolean setGuesting0(String room, String player);

        static native void setWaiting0();

        private static native int verifyRoomCode0(String room);

        private static native String getMetadata0();

        private static native long prepareExportLogs0();

        private static native void finishExportLogs0(long handle);

        private static native void panic0();
    }
}
