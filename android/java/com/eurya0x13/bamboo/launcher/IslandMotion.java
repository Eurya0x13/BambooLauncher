package com.eurya0x13.bamboo.launcher;

import android.app.Activity;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.view.Display;

// Owned by LauncherActivity. Registration and callbacks both run on Android's UI thread.
final class IslandMotion implements SensorEventListener {
    private final float[] quaternion = new float[4];
    private SensorManager manager;
    private Display display;

    private static native void nativePose(int rotation, float w, float x, float y, float z);

    void start(Activity owner) {
        if (manager != null) return;

        SensorManager sensors = owner.getSystemService(SensorManager.class);
        if (sensors == null) return;

        Sensor sensor = sensors.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR);
        if (sensor == null && sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE) != null) {
            sensor = sensors.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR);
        }
        if (sensor == null) return;

        Display screen = owner.getWindow().getDecorView().getDisplay();
        if (screen == null || screen.getState() != Display.STATE_ON) return;

        if (sensors.registerListener(this, sensor, SensorManager.SENSOR_DELAY_GAME)) {
            manager = sensors;
            display = screen;
        }
    }

    void stop() {
        if (manager == null) return;

        manager.unregisterListener(this);
        manager = null;
        display = null;
        nativePose(-1, 0, 0, 0, 0);
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (manager == null) return;

        SensorManager.getQuaternionFromVector(quaternion, event.values);
        nativePose(display.getRotation(), quaternion[0], quaternion[1],
                quaternion[2], quaternion[3]);
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}
}
