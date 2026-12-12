package dev.bamboo.game;

import static android.view.KeyEvent.*;

/** Translate Android editing gestures to GLFW. Selection is interpreted by the game. */
final class GameInputKeys {
    static final int ENTER = 257, BACKSPACE = 259, DELETE = 261;
    static int glfw(int key, boolean control) {
        if (control && key >= KEYCODE_A && key <= KEYCODE_Z) return 'A' + key - KEYCODE_A;
        switch (key) {
            case KEYCODE_ENTER: case KEYCODE_NUMPAD_ENTER: return ENTER;
            case KEYCODE_TAB: return 258;
            case KEYCODE_DEL: return BACKSPACE;
            case KEYCODE_FORWARD_DEL: return DELETE;
            case KEYCODE_DPAD_RIGHT: return 262;
            case KEYCODE_DPAD_LEFT: return 263;
            case KEYCODE_DPAD_DOWN: return 264;
            case KEYCODE_DPAD_UP: return 265;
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
            case KEYCODE_BUTTON_R1: case KEYCODE_BUTTON_R2: return -1;
            case KEYCODE_BUTTON_L1: case KEYCODE_BUTTON_L2: return -2;
            case KEYCODE_DPAD_UP: return 'W';
            case KEYCODE_DPAD_LEFT: return 'A';
            case KEYCODE_DPAD_DOWN: return 'S';
            case KEYCODE_DPAD_RIGHT: return 'D';
            default: return 0;
        }
    }

    static boolean printable(int c) {
        return Character.isValidCodePoint(c) && !Character.isISOControl(c)
                && (c < Character.MIN_SURROGATE || c > Character.MAX_SURROGATE);
    }
    private GameInputKeys() {}
}
