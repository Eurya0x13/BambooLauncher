package dev.bamboo.game;

import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.input.InputManager;
import android.util.SparseArray;
import android.util.SparseIntArray;
import android.view.Choreographer;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;

/** Physical inputs share GLFW's event thread, but never own a touch button. */
final class ExternalInput implements InputManager.InputDeviceListener, Choreographer.FrameCallback {
    private static native void key(int binding, boolean down, int mods, int codepoint);
    private static native void wheel(double x, double y);
    private static native void motion(long session, double dx, double dy);
    static final String PREFS = "external-input";
    private final SharedPreferences options;
    private final InputManager devices;
    private final View surface;
    private final SparseArray<SparseIntArray> held = new SparseArray<>();
    private long session, lastFrame;
    private int stick = -1;
    private float lookX, lookY, deadZone, speed;
    private final SparseIntArray mapping = new SparseIntArray();
    private boolean pending;

    ExternalInput(View view) {
        surface = view;
        devices = view.getContext().getSystemService(InputManager.class);
        options = view.getContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        surface.setOnCapturedPointerListener((v, event) -> mouse(event));
    }

    void resume() {
        devices.registerInputDeviceListener(this, null);
    }

    void pause() {
        devices.unregisterInputDeviceListener(this);
        session(0);
    }

    void session(long next) {
        if (next == session) return;
        while (held.size() != 0) release(held.keyAt(0));
        resetStick();
        session = next;
        if (surface.hasPointerCapture()) surface.releasePointerCapture();
        if (next == 0) return;
        deadZone = options.getInt("deadzone", 18) / 100f;
        speed = options.getInt("speed", 100) * 9f;
        for (int code : GameInputKeys.BUTTONS)
            mapping.put(code, options.getInt("button." + code, GameInputKeys.pad(code)));
        if ((next & 1) != 0) {
            for (int id : devices.getInputDeviceIds()) capture(id);
        }
    }

    private void capture(int id) {
        InputDevice device = devices.getInputDevice(id);
        if ((session & 1) != 0 && device != null && device.supportsSource(InputDevice.SOURCE_MOUSE)
                && !surface.hasPointerCapture() && surface.requestFocus()) surface.requestPointerCapture();
    }

    @Override public void onInputDeviceAdded(int id) { capture(id); }
    @Override public void onInputDeviceChanged(int id) { release(id); capture(id); }
    @Override public void onInputDeviceRemoved(int id) {
        release(id);
        if (surface.hasPointerCapture()) surface.releasePointerCapture();
        for (int other : devices.getInputDeviceIds()) capture(other);
    }

    private void release(int device) {
        if (stick == device) resetStick();
        SparseIntArray keys = held.get(device);
        if (keys == null) return;
        held.remove(device);
        for (int i = 0; i < keys.size(); ++i) {
            int code = keys.valueAt(i);
            if (!owned(code)) key(code, false, 0, 0);
        }
    }

    private boolean owned(int code) {
        for (int i = 0; i < held.size(); i++)
            if (held.valueAt(i).indexOfValue(code) >= 0) return true;
        return false;
    }

    private void bind(int id, int physical, int code, boolean down, int mods, int character) {
        SparseIntArray keys = held.get(id);
        if (keys == null) {
            if (!down) return;
            keys = new SparseIntArray();
            held.put(id, keys);
        }
        if (down) {
            if (keys.get(physical) != 0 && character == 0) return;
            boolean send = !owned(code) || keys.get(physical) != 0;
            keys.put(physical, code);
            if (send) key(code, true, mods, character);
        } else {
            int old = keys.get(physical);
            keys.delete(physical);
            if (old != 0 && !owned(old)) key(old, false, mods, 0);
        }
    }

    boolean button(KeyEvent event) {
        if (session == 0 || event.getDeviceId() < 0 || event.getAction() == KeyEvent.ACTION_MULTIPLE) return false;
        int physical = event.getKeyCode();
        boolean pad = event.isFromSource(InputDevice.SOURCE_GAMEPAD) || event.isFromSource(InputDevice.SOURCE_JOYSTICK);
        int code = pad ? mapping.get(physical) : GameInputKeys.hardware(physical);
        if (code == 0) return false;
        int mods = (event.isShiftPressed() ? 1 : 0) | (event.isCtrlPressed() ? 2 : 0)
                | (event.isAltPressed() ? 4 : 0) | (event.isMetaPressed() ? 8 : 0);
        int cp = pad || (mods & 10) != 0 ? 0 : event.getUnicodeChar();
        bind(event.getDeviceId(), physical, code, event.getAction() == KeyEvent.ACTION_DOWN,
                mods, GameInputKeys.printable(cp) ? cp : 0);
        return true;
    }

    boolean mouse(MotionEvent event) {
        if (session == 0) return false;
        if (event.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            wheel(event.getAxisValue(MotionEvent.AXIS_HSCROLL), event.getAxisValue(MotionEvent.AXIS_VSCROLL));
            return true;
        }
        if (!surface.hasPointerCapture() || (session & 1) == 0) return false;
        int buttons = event.getActionMasked() == MotionEvent.ACTION_CANCEL ? 0 : event.getButtonState();
        for (int i = 0; i < 3; i++) bind(event.getDeviceId(), -10-i, -1-i, (buttons & (1<<i)) != 0, 0, 0);
        if (event.getActionMasked() == MotionEvent.ACTION_MOVE) motion(session, event.getX(), event.getY());
        return true;
    }

    boolean joystick(MotionEvent event) {
        if ((session & 1) == 0 || !event.isFromSource(InputDevice.SOURCE_JOYSTICK)) return false;
        int id = event.getDeviceId();
        if (event.getActionMasked() == MotionEvent.ACTION_CANCEL) { release(id); return true; }
        if (stick != id && stick != -1) release(stick);
        stick = id;
        float x = axis(event, MotionEvent.AXIS_X), y = axis(event, MotionEvent.AXIS_Y);
        bind(id, -1, 'A', x < -0.25f, 0, 0);
        bind(id, -2, 'D', x > 0.25f, 0, 0);
        bind(id, -3, 'W', y < -0.25f, 0, 0);
        bind(id, -4, 'S', y > 0.25f, 0, 0);
        bind(id, -5, mapping.get(KeyEvent.KEYCODE_BUTTON_R2),
                event.getAxisValue(MotionEvent.AXIS_RTRIGGER) > 0.5f, 0, 0);
        bind(id, -6, mapping.get(KeyEvent.KEYCODE_BUTTON_L2),
                event.getAxisValue(MotionEvent.AXIS_LTRIGGER) > 0.5f, 0, 0);
        InputDevice device = event.getDevice();
        boolean z = device != null && device.getMotionRange(MotionEvent.AXIS_Z) != null;
        lookX = axis(event, z ? MotionEvent.AXIS_Z : MotionEvent.AXIS_RX);
        lookY = axis(event, z ? MotionEvent.AXIS_RZ : MotionEvent.AXIS_RY);
        if (!pending && (lookX != 0 || lookY != 0)) {
            pending = true;
            lastFrame = System.nanoTime();
            Choreographer.getInstance().postFrameCallback(this);
        }
        return true;
    }

    private float axis(MotionEvent event, int axis) {
        InputDevice device = event.getDevice();
        InputDevice.MotionRange range = device == null ? null : device.getMotionRange(axis);
        float flat = range == null ? 0 : range.getFlat();
        return GameInputKeys.axis(event.getAxisValue(axis), Math.max(flat, deadZone));
    }

    private void resetStick() {
        stick = -1;
        lookX = lookY = 0;
        if (pending) Choreographer.getInstance().removeFrameCallback(this);
        pending = false;
    }

    @Override public void doFrame(long now) {
        pending = false;
        if ((session & 1) == 0 || (lookX == 0 && lookY == 0)) return;
        double amount = speed * Math.min(0.05, Math.max(0, (now - lastFrame) / 1e9));
        motion(session, lookX * amount, lookY * amount);
        lastFrame = now;
        pending = true;
        Choreographer.getInstance().postFrameCallback(this);
    }
}
