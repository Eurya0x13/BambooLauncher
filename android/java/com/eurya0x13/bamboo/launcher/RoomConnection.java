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
        volatile CountDownLatch ready = new CountDownLatch(1);
        volatile ITerracottaRoom service;
        volatile boolean dead;

        public synchronized void onServiceConnected(ComponentName name, IBinder binder) {
            if (!dead) service = ITerracottaRoom.Stub.asInterface(binder);
            ready.countDown();
        }

        public synchronized void onServiceDisconnected(ComponentName name) {
            ready.countDown();
            ready = new CountDownLatch(1);
            service = null;
        }

        public synchronized void onBindingDied(ComponentName name) {
            dead = true;
            service = null;
            ready.countDown();
        }

        public void onNullBinding(ComponentName name) {
            onBindingDied(name);
        }
    }
    private Binding binding;

    synchronized String execute(Context context, String operation, String code, String player) {
        boolean closing = operation.equals("stop");
        boolean starting = operation.equals("host") || operation.equals("guest");
        boolean startedService = false;
        try {
            if (binding != null && binding.dead) {
                Binding old = binding;
                binding = null;
                try {
                    context.unbindService(old);
                } catch (IllegalArgumentException ignored) {
                }
            }

            if (starting && binding != null) {
                return "{\"error\":" + JSONObject.quote("java.lang.IllegalStateException: "
                        + "Room already active") + "}";
            }

            if (starting || binding == null) {
                Intent intent = new Intent(context, RoomService.class);
                if (starting) {
                    context.startForegroundService(intent);
                    startedService = true;
                }

                // Keep the connection for unbind even if Android rejects the binding.
                binding = new Binding();
                int flags = starting ? Context.BIND_AUTO_CREATE : 0;
                if (!context.bindService(intent, binding, flags)) {
                    closing = true;
                    if (!starting) return "{\"state\":\"waiting\"}";
                    throw new IllegalStateException("Cannot bind room service");
                }
            }

            long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(8);
            while (true) {
                CountDownLatch ready;
                synchronized (binding) {
                    if (binding.service != null || binding.dead) break;
                    ready = binding.ready;
                }

                long remaining = deadline - System.nanoTime();
                if (remaining <= 0 || !ready.await(remaining, TimeUnit.NANOSECONDS))
                    throw new IllegalStateException("Room service timed out");
            }

            ITerracottaRoom service = binding == null ? null : binding.service;
            if (service == null) throw new IllegalStateException("Room service disconnected");

            String result = service.command(operation, code, player);
            if (operation.equals("state") && result.equals("{\"state\":\"waiting\"}")) {
                closing = true;
            }
            return result;
        } catch (Exception e) {
            closing = true;
            return "{\"error\":" + JSONObject.quote(e.toString()) + "}";
        } finally {
            if (closing && binding != null) {
                Binding old = binding;
                binding = null;
                old.dead = true;
                try {
                    context.unbindService(old);
                } catch (IllegalArgumentException ignored) {
                }
            }
            if (closing && startedService) {
                context.stopService(new Intent(context, RoomService.class));
            }
        }
    }
}
