package org.lwjgl.opengl;

import java.nio.ByteBuffer;
import java.nio.IntBuffer;
import java.util.ArrayDeque;
import java.util.Arrays;
import org.lwjgl.input.Keyboard;
import org.lwjgl.input.Mouse;

import static org.lwjgl.input.Keyboard.*;

/** Converts GLFW input to the state and event formats consumed by LWJGL 2. */
final class BambooInput {
    static final int BUTTON_COUNT = 8;
    private static final int WHEEL_DELTA = 120;
    private static final int[] LETTERS = {
        KEY_A, KEY_B, KEY_C, KEY_D, KEY_E, KEY_F, KEY_G, KEY_H, KEY_I, KEY_J,
        KEY_K, KEY_L, KEY_M, KEY_N, KEY_O, KEY_P, KEY_Q, KEY_R, KEY_S, KEY_T,
        KEY_U, KEY_V, KEY_W, KEY_X, KEY_Y, KEY_Z
    };
    private static final int[] DIGITS = {
        KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8, KEY_9
    };
    private static final int[] FUNCTION_KEYS = {
        KEY_F1, KEY_F2, KEY_F3, KEY_F4, KEY_F5, KEY_F6, KEY_F7, KEY_F8, KEY_F9, KEY_F10,
        KEY_F11, KEY_F12, KEY_F13, KEY_F14, KEY_F15, KEY_F16, KEY_F17, KEY_F18, KEY_F19
    };
    private static final int[] KEYPAD_DIGITS = {
        KEY_NUMPAD0, KEY_NUMPAD1, KEY_NUMPAD2, KEY_NUMPAD3, KEY_NUMPAD4, KEY_NUMPAD5,
        KEY_NUMPAD6, KEY_NUMPAD7, KEY_NUMPAD8, KEY_NUMPAD9
    };

    private final EventQueue mouse = new EventQueue(Mouse.EVENT_SIZE);
    private final ArrayDeque<EventQueue> fullKeyPages = new ArrayDeque<>();
    private EventQueue keyboard = new EventQueue(Keyboard.EVENT_SIZE);
    private final ByteBuffer mouseEvent = ByteBuffer.allocate(Mouse.EVENT_SIZE);
    private final ByteBuffer keyEvent = ByteBuffer.allocate(Keyboard.EVENT_SIZE);
    private final byte[] buttons = new byte[BUTTON_COUNT];
    private final byte[] keys = new byte[Keyboard.KEYBOARD_SIZE];
    private int height;
    private boolean grabbed;
    private boolean hasCursor;
    private int cursorX;
    private int cursorY;
    private int movementX;
    private int movementY;
    private int wheelMovement;
    private double wheelRemainder;
    private int pendingKey;
    private long pendingTime;
    private boolean pendingRepeat;

    void setHeight(int height) {
        this.height = height;
    }

    void setGrabbed(boolean grabbed) {
        this.grabbed = grabbed;
        resetCursor();
        movementX = movementY = 0;
        mouse.clearEvents();
    }

    void resetCursor() {
        hasCursor = false;
    }

    void clearMouse() {
        mouse.clearEvents();
        Arrays.fill(buttons, (byte) 0);
        movementX = movementY = wheelMovement = 0;
        wheelRemainder = 0;
        resetCursor();
    }

    synchronized void clearKeyboard() {
        fullKeyPages.clear();
        keyboard.clearEvents();
        Arrays.fill(keys, (byte) 0);
        pendingKey = KEY_NONE;
    }

    void cursor(double x, double y, long nanos) {
        int nextX = (int) Math.round(x);
        int nextY = (int) Math.round(-y);
        int dx = hasCursor ? nextX - cursorX : 0;
        int dy = hasCursor ? nextY - cursorY : 0;
        hasCursor = true;
        cursorX = nextX;
        cursorY = nextY;
        if (grabbed) {
            movementX += dx;
            movementY += dy;
            if (dx != 0 || dy != 0) putMouse(-1, false, dx, dy, 0, nanos);
        } else {
            putMouse(-1, false, cursorX, absoluteY(), 0, nanos);
        }
    }

    void button(int button, boolean pressed, long nanos) {
        if (button < 0 || button >= BUTTON_COUNT) return;
        buttons[button] = (byte) (pressed ? 1 : 0);
        putMouse(button, pressed, grabbed ? 0 : cursorX, grabbed ? 0 : absoluteY(), 0, nanos);
    }

    void scroll(double steps, long nanos) {
        wheelRemainder += steps * WHEEL_DELTA;
        int move = (int) wheelRemainder;
        wheelRemainder -= move;
        if (move == 0) return;
        wheelMovement += move;
        putMouse(-1, false, grabbed ? 0 : cursorX, grabbed ? 0 : absoluteY(), move, nanos);
    }

    private int absoluteY() {
        return height - 1 + cursorY;
    }

    private void putMouse(int button, boolean pressed, int x, int y, int wheel, long nanos) {
        mouseEvent.clear();
        mouseEvent.put((byte) button).put((byte) (pressed ? 1 : 0));
        mouseEvent.putInt(x).putInt(y).putInt(wheel).putLong(nanos);
        mouseEvent.flip();
        mouse.putEvent(mouseEvent);
    }

    void pollMouse(IntBuffer coordinates, ByteBuffer destination) {
        coordinates.put(0, grabbed ? movementX : cursorX);
        coordinates.put(1, grabbed ? movementY : absoluteY());
        coordinates.put(2, wheelMovement);
        for (int i = 0; i < buttons.length; i++) destination.put(i, buttons[i]);
        movementX = movementY = wheelMovement = 0;
    }

    void readMouse(ByteBuffer destination) {
        mouse.copyEvents(destination);
    }

    synchronized void key(int glfwKey, boolean pressed, boolean repeat, long nanos) {
        flushKey();
        int key = toLwjglKey(glfwKey);
        if (key == KEY_NONE) return;
        keys[key] = (byte) (pressed ? 1 : 0);
        if (pressed) {
            // GLFW delivers the character immediately after the associated key event.
            pendingKey = key;
            pendingTime = nanos;
            pendingRepeat = repeat;
        } else {
            putKey(key, false, Keyboard.CHAR_NONE, nanos, false);
        }
    }

    synchronized void character(int codePoint, long nanos) {
        if (!Character.isValidCodePoint(codePoint)) return;
        char[] chars = Character.toChars(codePoint);
        putKey(pendingKey, true, chars[0], nanos, pendingKey != KEY_NONE && pendingRepeat);
        pendingKey = KEY_NONE;
        if (chars.length > 1) putKey(KEY_NONE, true, chars[1], nanos, false);
    }

    private void flushKey() {
        if (pendingKey != KEY_NONE) {
            putKey(pendingKey, true, Keyboard.CHAR_NONE, pendingTime, pendingRepeat);
            pendingKey = KEY_NONE;
        }
    }

    private void putKey(int key, boolean pressed, int character, long nanos, boolean repeat) {
        keyEvent.clear();
        keyEvent.putInt(key).put((byte) (pressed ? 1 : 0)).putInt(character);
        keyEvent.putLong(nanos).put((byte) (repeat ? 1 : 0));
        keyEvent.flip();
        // The upstream queue holds 200 events. A single IME commit can exceed it.
        if (!keyboard.putEvent(keyEvent)) {
            fullKeyPages.addLast(keyboard);
            keyboard = new EventQueue(Keyboard.EVENT_SIZE);
            keyboard.putEvent(keyEvent);
        }
    }

    synchronized void pollKeyboard(ByteBuffer destination) {
        flushKey();
        for (int i = 0; i < keys.length; i++) destination.put(i, keys[i]);
    }

    synchronized void readKeyboard(ByteBuffer destination) {
        flushKey();
        while (!fullKeyPages.isEmpty()) {
            fullKeyPages.getFirst().copyEvents(destination);
            if (!destination.hasRemaining()) return;
            fullKeyPages.removeFirst();
        }
        keyboard.copyEvents(destination);
    }

    private static int toLwjglKey(int key) {
        if (key >= 'A' && key <= 'Z') return LETTERS[key - 'A'];
        if (key >= '0' && key <= '9') return DIGITS[key - '0'];
        if (key >= 290 && key < 290 + FUNCTION_KEYS.length) return FUNCTION_KEYS[key - 290];
        if (key >= 320 && key <= 329) return KEYPAD_DIGITS[key - 320];

        // Numeric tokens match the GLFW 3.4 header used by the native host.
        switch (key) {
            case ' ': return KEY_SPACE;
            case '\'': return KEY_APOSTROPHE;
            case ',': return KEY_COMMA;
            case '-': return KEY_MINUS;
            case '.': return KEY_PERIOD;
            case '/': return KEY_SLASH;
            case ';': return KEY_SEMICOLON;
            case '=': return KEY_EQUALS;
            case '[': return KEY_LBRACKET;
            case '\\': return KEY_BACKSLASH;
            case ']': return KEY_RBRACKET;
            case '`': return KEY_GRAVE;
            case 256: return KEY_ESCAPE;
            case 257: return KEY_RETURN;
            case 258: return KEY_TAB;
            case 259: return KEY_BACK;
            case 260: return KEY_INSERT;
            case 261: return KEY_DELETE;
            case 262: return KEY_RIGHT;
            case 263: return KEY_LEFT;
            case 264: return KEY_DOWN;
            case 265: return KEY_UP;
            case 266: return KEY_PRIOR;
            case 267: return KEY_NEXT;
            case 268: return KEY_HOME;
            case 269: return KEY_END;
            case 280: return KEY_CAPITAL;
            case 281: return KEY_SCROLL;
            case 282: return KEY_NUMLOCK;
            case 283: return KEY_SYSRQ;
            case 284: return KEY_PAUSE;
            case 330: return KEY_DECIMAL;
            case 331: return KEY_DIVIDE;
            case 332: return KEY_MULTIPLY;
            case 333: return KEY_SUBTRACT;
            case 334: return KEY_ADD;
            case 335: return KEY_NUMPADENTER;
            case 336: return KEY_NUMPADEQUALS;
            case 340: return KEY_LSHIFT;
            case 341: return KEY_LCONTROL;
            case 342: return KEY_LMENU;
            case 343: return KEY_LMETA;
            case 344: return KEY_RSHIFT;
            case 345: return KEY_RCONTROL;
            case 346: return KEY_RMENU;
            case 347: return KEY_RMETA;
            case 348: return KEY_APPS;
            default: return KEY_NONE;
        }
    }
}
