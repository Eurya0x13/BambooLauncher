package com.eurya0x13.bamboo.launcher;

import android.os.IBinder;

public interface ITerracottaRoom extends IBinder {
    String command(String operation, String code, String player);

    abstract class Stub {
        public static ITerracottaRoom asInterface(IBinder binder) {
            return (ITerracottaRoom) binder;
        }
    }
}
