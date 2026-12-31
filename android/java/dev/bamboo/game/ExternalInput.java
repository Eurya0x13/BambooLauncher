package dev.bamboo.game;

import android.content.Context;
import android.content.SharedPreferences;
import android.hardware.input.InputManager;
import android.os.SystemClock;
import android.util.SparseIntArray;
import android.view.Choreographer;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;

/** Physical inputs share GLFW's event thread, but never own a touch button. */
final class ExternalInput implements InputManager.InputDeviceListener, Choreographer.FrameCallback {
    private static native void key(long session, int binding, boolean down, int mods, int cp);

    private static native void wheel(long session, double x, double y);

    private static native void motion(long session, double dx, double dy);

    private static final String PREFS = "external-input";
    private final SharedPreferences options;
    final GameInputKeys.Settings settings;
    private final InputManager devices;
    private final View surface;
    private long session, lastFrame;
    private final GameInputKeys.InputTimes inputTimes = new GameInputKeys.InputTimes();
    private final GameInputKeys.Held held = new GameInputKeys.Held(
            (code, down, mods, cp) -> key(session, code, down, mods, cp));
    private int stick = -1;
    private float lookX, lookY, deadZone, speed;
    private final SparseIntArray mapping = new SparseIntArray();
    private boolean pending;

    ExternalInput(View view) {
        surface = view;
        devices = view.getContext().getSystemService(InputManager.class);
        options = view.getContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
        settings = new GameInputKeys.Settings(options.getAll(), GameWindow::validInputSlots);
        surface.setOnCapturedPointerListener((v, event) -> mouse(event));
    }

    void save(String action, String data, int value) {
        String key = settings.update(action, data, value);
        if (key != null) options.edit().putInt(key, value).apply();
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

        held.clear();
        resetStick();
        session = next;
        if ((next & 1) == 0 && surface.hasPointerCapture()) surface.releasePointerCapture();
        if (next == 0) return;

        inputTimes.start(SystemClock.uptimeMillis());
        deadZone = settings.deadzone() / 100f;
        speed = settings.speed() * 9f;
        for (int i = 0; i < GameInputKeys.BUTTONS.length; i++) {
            mapping.put(GameInputKeys.BUTTONS[i], settings.binding(i));
        }

        updateCapture();
    }

    private void updateCapture() {
        if ((session & 1) == 0) return;
        for (int id : devices.getInputDeviceIds()) {
            InputDevice device = devices.getInputDevice(id);
            if (device != null &&
                    GameInputKeys.captureDevice(device.getSources(), device.isExternal(),
                        device.getMotionRange(MotionEvent.AXIS_TOUCH_MAJOR) != null)) {
                if (!surface.hasPointerCapture() && surface.requestFocus())
                    surface.requestPointerCapture();
                return;
            }
        }

        if (surface.hasPointerCapture()) surface.releasePointerCapture();
    }

    void captureLost() {
        held.releaseMouse();
    }

    @Override
    public void onInputDeviceAdded(int id) {
        inputTimes.added(id, SystemClock.uptimeMillis());
        updateCapture();
    }

    @Override
    public void onInputDeviceChanged(int id) {
        release(id);
        updateCapture();
    }

    @Override
    public void onInputDeviceRemoved(int id) {
        release(id);
        updateCapture();
    }

    private void release(int device) {
        inputTimes.retire(device, SystemClock.uptimeMillis());
        if (stick == device) resetStick();
        held.releaseDevice(device);
    }

    boolean button(KeyEvent event) {
        if (session == 0 || event.getDeviceId() < 0 ||
                event.getAction() == KeyEvent.ACTION_MULTIPLE)
            return false;

        int physical = event.getKeyCode();
        boolean pad = event.isFromSource(InputDevice.SOURCE_GAMEPAD) ||
                event.isFromSource(InputDevice.SOURCE_JOYSTICK);
        int code = pad ? mapping.get(physical) : GameInputKeys.hardware(physical);

        int id = event.getDeviceId();
        if (id > 0 && event.getDevice() == null) {
            release(id);
            return true;
        }
        if (event.getDownTime() < inputTimes.since(id)) return true;

        int mods = (event.isShiftPressed() ? 1 : 0) | (event.isCtrlPressed() ? 2 : 0)
                | (event.isAltPressed() ? 4 : 0) | (event.isMetaPressed() ? 8 : 0);
        int cp = pad || (mods & 10) != 0 ? 0 : event.getUnicodeChar();
        // Source flags may change between DOWN and UP. Release by original physical owner.
        boolean handled = held.bind(id, physical, code, event.getAction() == KeyEvent.ACTION_DOWN,
                mods, GameInputKeys.printable(cp) ? cp : 0, event.getRepeatCount() > 0);

        return handled || code != 0;
    }

    boolean mouse(MotionEvent event) {
        if (session == 0) return false;
        int id = event.getDeviceId();
        if (id > 0 && event.getDevice() == null) {
            release(id);
            return true;
        }
        long since = inputTimes.since(id);
        if (event.getEventTime() < since) return true;

        if (event.getActionMasked() == MotionEvent.ACTION_SCROLL) {
            wheel(session, event.getAxisValue(MotionEvent.AXIS_HSCROLL),
                    event.getAxisValue(MotionEvent.AXIS_VSCROLL));
            return true;
        }

        if (!surface.hasPointerCapture() || (session & 1) == 0) return false;

        int action = event.getActionMasked();
        int buttons = (action == MotionEvent.ACTION_CANCEL || action == MotionEvent.ACTION_UP)
                ? 0 : event.getButtonState();

        for (int i = 0; i < 3; i++) {
            held.bind(id, GameInputKeys.Held.MOUSE_LEFT - i,
                    -1 - i, (buttons & (1 << i)) != 0, 0, 0);
        }

        if (action == MotionEvent.ACTION_MOVE) {
            double dx = 0;
            double dy = 0;
            int history = event.getHistorySize();

            for (int h = 0; h < history; h++) {
                if (event.getHistoricalEventTime(h) < since) continue;
                dx += event.getHistoricalX(0, h);
                dy += event.getHistoricalY(0, h);
            }

            dx += event.getX();
            dy += event.getY();

            if (dx != 0 || dy != 0) motion(session, dx, dy);
        }

        return true;
    }

    boolean joystick(MotionEvent event) {
        if ((session & 1) == 0 || !event.isFromSource(InputDevice.SOURCE_JOYSTICK)) return false;

        int id = event.getDeviceId();
        InputDevice device = event.getDevice();
        if (id > 0 && device == null) {
            release(id);
            return true;
        }
        if (event.getEventTime() < inputTimes.since(id)) return true;

        if (event.getActionMasked() == MotionEvent.ACTION_CANCEL) {
            held.releaseStick(id);
            if (stick == id) resetStick();
            return true;
        }

        float x = axis(event, device, MotionEvent.AXIS_X);
        float y = axis(event, device, MotionEvent.AXIS_Y);
        boolean z = device != null && device.getMotionRange(MotionEvent.AXIS_Z) != null;
        float rx = axis(event, device, z ? MotionEvent.AXIS_Z : MotionEvent.AXIS_RX);
        float ry = axis(event, device, z ? MotionEvent.AXIS_RZ : MotionEvent.AXIS_RY);
        boolean right = event.getAxisValue(MotionEvent.AXIS_RTRIGGER) > 0.5f;
        boolean left = event.getAxisValue(MotionEvent.AXIS_LTRIGGER) > 0.5f;

        if (stick != id && Math.abs(x) <= 0.25f && Math.abs(y) <= 0.25f &&
                rx == 0 && ry == 0 && !right && !left) return true;
        if (stick != id && stick != -1) {
            held.releaseStick(stick);
            resetStick();
        }

        stick = id;
        held.bind(id, -1, 'A', x < -0.25f, 0, 0);
        held.bind(id, -2, 'D', x > 0.25f, 0, 0);
        held.bind(id, -3, 'W', y < -0.25f, 0, 0);
        held.bind(id, -4, 'S', y > 0.25f, 0, 0);
        held.bind(id, -5, mapping.get(KeyEvent.KEYCODE_BUTTON_R2), right, 0, 0);
        held.bind(id, -6, mapping.get(KeyEvent.KEYCODE_BUTTON_L2), left, 0, 0);
        lookX = rx;
        lookY = ry;

        if (!pending && (lookX != 0 || lookY != 0)) {
            pending = true;
            lastFrame = System.nanoTime();
            Choreographer.getInstance().postFrameCallback(this);
        }

        return true;
    }

    private float axis(MotionEvent event, InputDevice device, int axis) {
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

    @Override
    public void doFrame(long now) {
        pending = false;
        if ((session & 1) == 0 || (lookX == 0 && lookY == 0)) return;

        double amount = speed * Math.min(0.05, Math.max(0, (now - lastFrame) / 1e9));
        motion(session, lookX * amount, lookY * amount);
        lastFrame = now;
        pending = true;
        Choreographer.getInstance().postFrameCallback(this);
    }
}
