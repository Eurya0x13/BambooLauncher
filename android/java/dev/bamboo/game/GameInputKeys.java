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
    static boolean printable(int c) {
        return Character.isValidCodePoint(c) && !Character.isISOControl(c)
                && (c < Character.MIN_SURROGATE || c > Character.MAX_SURROGATE);
    }
    private GameInputKeys() {}
}
