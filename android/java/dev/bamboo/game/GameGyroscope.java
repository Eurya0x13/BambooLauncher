package dev.bamboo.game;

import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.os.SystemClock;
import android.util.Log;

/** Activity-owned, main-thread gyroscope. Never subscribes while aiming is unavailable. */
final class GameGyroscope implements SensorEventListener {
    private static final int PERIOD_US = 10_000;
    private static final long MAX_AGE_NS = 100_000_000L;
    private final GameActivity host;
    private final SharedPreferences options;
    private final SensorManager sensors;
    private final Sensor sensor;
    private final GyroLook look = new GyroLook();
    private boolean enabled;
    private boolean failed;
    private int sensitivity;
    private long session;
    private long started;

    GameGyroscope(GameActivity host) {
        this.host = host;
        options = host.getSharedPreferences("game-gyroscope", Context.MODE_PRIVATE);
        sensors = host.getSystemService(SensorManager.class);
        sensor = sensors == null ? null : sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE);
        enabled = options.getBoolean("enabled", false);
        sensitivity = GyroLook.sensitivity(options.getInt("sensitivity", 100));
    }

    boolean available() {
        return sensor != null && !failed;
    }

    boolean enabled() {
        return enabled && available();
    }

    int sensitivity() {
        return sensitivity;
    }

    void setSensitivity(int percent) {
        int next = GyroLook.sensitivity(percent);
        if (next == sensitivity) return;

        sensitivity = next;
        options.edit().putInt("sensitivity", next).apply();
    }

    void setEnabled(boolean next) {
        if (next == enabled || (next && !available())) return;

        enabled = next;
        options.edit().putBoolean("enabled", next).apply();
        sync();
    }

    void sync() {
        long next = enabled() ? host.gyroSession() : 0L;
        if (next == session) return;

        stop();
        if (next == 0) return;

        started = SystemClock.elapsedRealtimeNanos();
        try {
            if (sensors.registerListener(this, sensor, PERIOD_US, 0)) {
                session = next;
                return;
            }
        } catch (SecurityException denied) {
            Log.w("BambooGame", "Gyroscope access denied", denied);
        }

        // Do not retry a rejected registration on each overlay poll.
        failed = true;
    }

    void stop() {
        look.reset();
        if (session == 0) return;

        session = 0;
        sensors.unregisterListener(this);
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (session == 0 || event.sensor != sensor) return;
        // Cursor capture can change between the Activity's 100 ms UI polls.
        // Recheck before every sample, even a stationary one.
        if (host.gyroSession() != session) {
            stop();
            return;
        }

        if (event.timestamp < started) return;
        if (SystemClock.elapsedRealtimeNanos() - event.timestamp > MAX_AGE_NS) {
            look.reset();
            return;
        }

        if (look.sample(event.timestamp, event.values[0], event.values[1],
                host.gyroRotation(), sensitivity)) {
            host.gyroLook(session, look.dx(), look.dy());
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {
        if (accuracy == SensorManager.SENSOR_STATUS_UNRELIABLE) look.reset();
    }
}
