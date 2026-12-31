package dev.bamboo.game;

import static android.view.KeyEvent.*;

import android.view.InputDevice;

import java.util.ArrayList;
import java.util.HashMap;

/** Translate Android editing gestures to GLFW. Selection is interpreted by the game. */
final class GameInputKeys {
    static boolean captureDevice(int sources, boolean external, boolean hasTouchArea) {
        // Some internal touch sensors alternate between MOUSE and TOUCHPAD
        // on capture. Requesting capture for them causes a focus loop.
        if (!external && hasTouchArea) return false;

        return (sources & InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE || (
                sources & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE ||
                (external &&
                    (sources & InputDevice.SOURCE_TOUCHPAD) == InputDevice.SOURCE_TOUCHPAD);
    }

    static final int ENTER = 257, TAB = 258, BACKSPACE = 259, DELETE = 261, DOWN = 264, UP = 265;

    static int glfw(int key, boolean control) {
        if (control && key >= KEYCODE_A && key <= KEYCODE_Z) return 'A' + key - KEYCODE_A;
        switch (key) {
            case KEYCODE_ENTER:
            case KEYCODE_NUMPAD_ENTER:
                return ENTER;
            case KEYCODE_TAB: return TAB;
            case KEYCODE_DEL: return BACKSPACE;
            case KEYCODE_FORWARD_DEL: return DELETE;
            case KEYCODE_DPAD_RIGHT: return 262;
            case KEYCODE_DPAD_LEFT: return 263;
            case KEYCODE_DPAD_DOWN: return DOWN;
            case KEYCODE_DPAD_UP: return UP;
            case KEYCODE_MOVE_HOME: return 268;
            case KEYCODE_MOVE_END: return 269;
            default: return 0;
        }
    }

    static float axis(float value, float flat) {
        if (!Float.isFinite(value) || flat >= 1 || Math.abs(value) <= flat) return 0;
        return Math.copySign(Math.min(1, (Math.abs(value) - flat) / (1 - flat)), value);
    }

    static int hardware(int code) {
        if (code >= KEYCODE_A && code <= KEYCODE_Z) return 'A' + code - KEYCODE_A;
        if (code >= KEYCODE_0 && code <= KEYCODE_9) return '0' + code - KEYCODE_0;
        if (code >= KEYCODE_F1 && code <= KEYCODE_F12) return 290 + code - KEYCODE_F1;
        switch (code) {
            case KEYCODE_SHIFT_LEFT: return 340;
            case KEYCODE_CTRL_LEFT: return 341;
            case KEYCODE_ALT_LEFT: return 342;
            case KEYCODE_META_LEFT: return 343;
            case KEYCODE_SHIFT_RIGHT: return 344;
            case KEYCODE_CTRL_RIGHT: return 345;
            case KEYCODE_ALT_RIGHT: return 346;
            case KEYCODE_META_RIGHT: return 347;
            case KEYCODE_SPACE: return ' ';
            case KEYCODE_SLASH: return '/';
            case KEYCODE_PERIOD: return '.';
            case KEYCODE_COMMA: return ',';
            case KEYCODE_MINUS: return '-';
            case KEYCODE_EQUALS: return '=';
            case KEYCODE_SEMICOLON: return ';';
            case KEYCODE_APOSTROPHE: return 39;
            case KEYCODE_GRAVE: return 96;
            case KEYCODE_LEFT_BRACKET: return '[';
            case KEYCODE_RIGHT_BRACKET: return ']';
            case KEYCODE_BACKSLASH: return 92;
            default: return glfw(code, false);
        }
    }

    static final int[] BUTTONS = {
        KEYCODE_BUTTON_A, KEYCODE_BUTTON_B, KEYCODE_BUTTON_X, KEYCODE_BUTTON_Y,
        KEYCODE_BUTTON_L1, KEYCODE_BUTTON_R1, KEYCODE_BUTTON_L2, KEYCODE_BUTTON_R2,
        KEYCODE_BUTTON_THUMBL, KEYCODE_BUTTON_THUMBR, KEYCODE_BUTTON_START, KEYCODE_BUTTON_SELECT,
        KEYCODE_DPAD_UP, KEYCODE_DPAD_LEFT, KEYCODE_DPAD_DOWN, KEYCODE_DPAD_RIGHT
    };

    static int pad(int code) {
        switch (code) {
            case KEYCODE_BUTTON_A: return 32;
            case KEYCODE_BUTTON_B: return 340;
            case KEYCODE_BUTTON_X: return 'Q';
            case KEYCODE_BUTTON_Y: return 'E';
            case KEYCODE_BUTTON_START: return 256;
            case KEYCODE_BUTTON_SELECT: return 294;
            case KEYCODE_BUTTON_THUMBL: return 341;
            case KEYCODE_BUTTON_THUMBR: return 'F';
            case KEYCODE_BUTTON_R1:
            case KEYCODE_BUTTON_R2:
                return -1;
            case KEYCODE_BUTTON_L1:
            case KEYCODE_BUTTON_L2:
                return -2;
            case KEYCODE_DPAD_UP: return 'W';
            case KEYCODE_DPAD_LEFT: return 'A';
            case KEYCODE_DPAD_DOWN: return 'S';
            case KEYCODE_DPAD_RIGHT: return 'D';
            default: return 0;
        }
    }

    /** Stable preference keys. JNI checks a snapshot only at load and on a user edit. */
    static final class Settings {
        private final java.util.function.ToLongFunction<int[]> validate;
        private final int[] values = new int[2 + BUTTONS.length];

        Settings(java.util.Map<String, ?> saved,
                java.util.function.ToLongFunction<int[]> validate) {
            this.validate = validate;
            for (int i = 0; i < values.length; i++) {
                Object value = saved.get(key(i));
                values[i] = value instanceof Integer ? (Integer) value : fallback(i);
            }
            long allowed = validate.applyAsLong(values);
            for (int i = 0; i < values.length; i++) {
                if ((allowed & (1L << i)) == 0) values[i] = fallback(i);
            }
        }

        private static int fallback(int slot) {
            if (slot == 0) return 18;
            if (slot == 1) return 100;
            return pad(BUTTONS[slot - 2]);
        }

        private static String key(int slot) {
            if (slot == 0) return "deadzone";
            if (slot == 1) return "speed";
            return "button." + BUTTONS[slot - 2];
        }

        private static int slot(String action, String data) {
            if ("deadzone".equals(action)) return 0;
            if ("speed".equals(action)) return 1;
            if ("binding".equals(action)) {
                for (int i = 0; i < BUTTONS.length; i++) {
                    if (Integer.toString(BUTTONS[i]).equals(data)) return i + 2;
                }
            }
            return -1;
        }

        int deadzone() { return values[0]; }

        int speed() { return values[1]; }

        int binding(int index) { return values[index + 2]; }

        // Return only a trusted preference key. Never write an arbitrary JNI string.
        String update(String action, String data, int value) {
            int slot = slot(action, data);
            if (slot < 0 || values[slot] == value) return null;
            int[] candidate = values.clone();
            candidate[slot] = value;
            if ((validate.applyAsLong(candidate) & (1L << slot)) == 0) return null;
            values[slot] = value;
            return key(slot);
        }
    }

    static boolean printable(int c) {
        return Character.isValidCodePoint(c) && !Character.isISOControl(c)
                && (c < Character.MIN_SURROGATE || c > Character.MAX_SURROGATE);
    }

    /** Event times and device notifications share Android's uptime clock. */
    static final class InputTimes {
        private long sessionStart;
        private final HashMap<Integer, Long> reset = new HashMap<>();

        void start(long now) {
            sessionStart = now;
            reset.clear();
        }

        void retire(int device, long now) {
            reset.put(device, now);
        }

        void added(int device, long now) {
            // A first attachment may already have queued its first key before the callback.
            // Only advance the cutoff for an ID retired in this session.
            reset.replace(device, now);
        }

        long since(int device) {
            Long time = reset.get(device);
            return time == null ? sessionStart : time;
        }
    }

    /** Physical key codes are positive. Stick and mouse slots belong to separate streams. */
    static final class Held {
        static final int MOUSE_LEFT = -10;

        interface Sink {
            void key(int code, boolean down, int mods, int character);
        }

        private static final class Press {
            final int device, physical, code;

            Press(int device, int physical, int code) {
                this.device = device;
                this.physical = physical;
                this.code = code;
            }
        }

        private final ArrayList<Press> presses = new ArrayList<>();
        private final Sink sink;

        Held(Sink sink) {
            this.sink = sink;
        }

        private boolean owned(int code) {
            for (int i = 0; i < presses.size(); i++)
                if (presses.get(i).code == code) return true;
            return false;
        }

        void bind(int device, int physical, int code, boolean down, int mods, int character) {
            bind(device, physical, code, down, mods, character, false);
        }

        boolean bind(int device, int physical, int code, boolean down, int mods, int character,
                boolean repeat) {
            for (int i = 0; i < presses.size(); i++) {
                Press press = presses.get(i);
                if (press.device != device || press.physical != physical) continue;
                if (!down) {
                    release(i, mods);
                } else if (character != 0) {
                    sink.key(press.code, true, mods, character);
                }

                return true;
            }

            // A repeat from a previous surface, device or editor cannot start a new press.
            if (!down || repeat || code == 0) return false;

            boolean first = !owned(code);
            presses.add(new Press(device, physical, code));
            if (first) sink.key(code, true, mods, character);
            return true;
        }

        private void release(int index, int mods) {
            int code = presses.remove(index).code;
            if (!owned(code)) sink.key(code, false, mods, 0);
        }

        void releaseDevice(int device) {
            for (int i = presses.size() - 1; i >= 0; i--)
                if (presses.get(i).device == device) release(i, 0);
        }

        void releaseStick(int device) {
            for (int i = presses.size() - 1; i >= 0; i--) {
                Press p = presses.get(i);
                if (p.device == device && p.physical < 0 && p.physical > MOUSE_LEFT)
                    release(i, 0);
            }
        }

        void releaseMouse() {
            for (int i = presses.size() - 1; i >= 0; i--)
                if (presses.get(i).physical <= MOUSE_LEFT) release(i, 0);
        }

        void clear() {
            while (!presses.isEmpty()) release(presses.size() - 1, 0);
        }
    }

    private GameInputKeys() {}
}
