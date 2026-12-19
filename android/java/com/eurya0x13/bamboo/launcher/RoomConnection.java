package com.eurya0x13.bamboo.launcher;

import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.os.IBinder;
import org.json.JSONObject;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Called only from the room worker. Android delivers binding callbacks on the main thread. */
final class RoomConnection {
    private static final class Binding implements ServiceConnection {
        final CountDownLatch ready = new CountDownLatch(1);
        volatile ITerracottaRoom service;

        public void onServiceConnected(ComponentName name, IBinder binder) {
            service = ITerracottaRoom.Stub.asInterface(binder);
            ready.countDown();
        }

        public void onServiceDisconnected(ComponentName name) {
            service = null;
            ready.countDown();
        }

        public void onBindingDied(ComponentName name) {
            onServiceDisconnected(name);
        }

        public void onNullBinding(ComponentName name) {
            onServiceDisconnected(name);
        }
    }
    private Binding binding;

    synchronized String execute(Context context, String operation, String code, String player) {
        boolean closing = operation.equals("stop");
        if (closing && binding == null) return "{\"state\":\"waiting\"}";
        try {
            if (operation.equals("host") || operation.equals("guest")) {
                if (binding != null) throw new IllegalStateException("Room already active");

                Binding next = new Binding();
                if (!context.bindService(new Intent(context, RoomService.class), next,
                        Context.BIND_AUTO_CREATE))
                    throw new IllegalStateException("Cannot bind room service");

                binding = next;

                if (!next.ready.await(8, TimeUnit.SECONDS))
                    throw new IllegalStateException("Room service timed out");
            }

            ITerracottaRoom service = binding == null ? null : binding.service;
            if (service == null) throw new IllegalStateException("Room service disconnected");

            return service.command(operation, code, player);
        } catch (Exception e) {
            closing = true;
            return "{\"error\":" + JSONObject.quote(e.toString()) + "}";
        } finally {
            if (closing && binding != null) {
                context.unbindService(binding);
                binding = null;
            }
        }
    }
}
