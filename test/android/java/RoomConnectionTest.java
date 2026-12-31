package com.eurya0x13.bamboo.launcher;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;

public final class RoomConnectionTest {
    private static final class FakeContext extends Context implements ITerracottaRoom {
        ServiceConnection connection;
        boolean running;
        boolean room;
        boolean disconnectBeforeConnect;
        boolean rejectBinding;
        int foregroundStarts;
        String waiting = "{\"state\":\"waiting\"}";

        public ComponentName startForegroundService(Intent intent) {
            foregroundStarts++;
            running = true;
            return null;
        }

        public boolean bindService(Intent intent, ServiceConnection next, int flags) {
            connection = next;
            if (rejectBinding) return false;

            // Android can accept a passive binding without ever starting the service.
            if (!running && (flags & BIND_AUTO_CREATE) == 0) return true;

            if (disconnectBeforeConnect) {
                new Thread(() -> {
                    try {
                        Thread.sleep(30);
                        next.onServiceDisconnected(null);
                        Thread.sleep(30);
                    } catch (InterruptedException error) {
                        throw new AssertionError(error);
                    }
                    next.onServiceConnected(null, this);
                }).start();
            } else {
                next.onServiceConnected(null, this);
            }
            return true;
        }

        public void unbindService(ServiceConnection old) {
            if (connection == old) connection = null;
        }

        public boolean stopService(Intent intent) {
            running = false;
            return true;
        }

        public String command(String operation, String code, String player) {
            if (operation.equals("host")) room = true;
            if (operation.equals("stop")) {
                room = false;
                running = false;
            }
            return room ? "{\"state\":\"host-scanning\"}" : waiting;
        }
    }

    public static void main(String[] args) throws Exception {
        FakeContext context = new FakeContext();
        RoomConnection first = new RoomConnection();
        assert first.execute(context, "state", "", "").contains("waiting");
        assert first.execute(context, "stop", "", "").contains("waiting");
        assert context.foregroundStarts == 0;
        assert context.connection == null && !context.running;

        context.rejectBinding = true;
        assert first.execute(context, "state", "", "").contains("waiting");
        assert context.connection == null;
        assert first.execute(context, "host", "", "player").contains("Cannot bind");
        assert context.connection == null && !context.running;
        context.rejectBinding = false;

        assert first.execute(context, "host", "", "player").contains("host-scanning");
        assert first.execute(context, "host", "", "player").contains("Room already active");
        assert context.running && context.room;
        ServiceConnection link = context.connection;
        link.onServiceDisconnected(null);
        Thread reconnect = new Thread(() -> {
            try {
                Thread.sleep(30);
            } catch (InterruptedException error) {
                throw new AssertionError(error);
            }
            link.onServiceConnected(null, context);
        });
        reconnect.start();
        assert first.execute(context, "state", "", "").contains("host-scanning");
        reconnect.join();

        // A new launcher process can attach to the independently running room.
        RoomConnection recovered = new RoomConnection();
        assert recovered.execute(context, "state", "", "").contains("host-scanning");
        assert recovered.execute(context, "stop", "", "").contains("waiting");
        assert !context.running && !context.room;
        assert recovered.execute(context, "state", "", "").contains("waiting");

        assert recovered.execute(context, "host", "", "player").contains("host-scanning");
        context.connection.onBindingDied(null);
        assert recovered.execute(context, "state", "", "").contains("host-scanning");
        assert recovered.execute(context, "stop", "", "").contains("waiting");

        assert recovered.execute(context, "host", "", "player").contains("host-scanning");
        RoomConnection restarted = new RoomConnection();
        assert restarted.execute(context, "stop", "", "").contains("waiting");
        assert !context.running && !context.room;

        context.running = true;
        assert restarted.execute(context, "state", "", "").contains("waiting");
        assert restarted.execute(context, "host", "", "player").contains("host-scanning");
        assert restarted.execute(context, "stop", "", "").contains("waiting");

        context.waiting = "{ \"generation\": 2, \"state\" : \"waiting\" }";
        context.running = true;
        assert restarted.execute(context, "state", "", "").equals(context.waiting);
        assert context.connection == null;
        assert restarted.execute(context, "host", "", "player").contains("host-scanning");
        assert restarted.execute(context, "state", "", "player").contains("host-scanning");
        assert context.connection != null;
        assert restarted.execute(context, "stop", "", "").equals(context.waiting);

        context.disconnectBeforeConnect = true;
        assert restarted.execute(context, "host", "", "player").contains("host-scanning");
        assert restarted.execute(context, "stop", "", "").contains("waiting");
        System.out.println("Room connection recovery passed");
    }
}
