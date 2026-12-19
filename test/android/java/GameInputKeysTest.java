package dev.bamboo.game;

import static android.view.KeyEvent.*;
import static android.view.InputDevice.*;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

public final class GameInputKeysTest {
    private static void checkRelease() {
        List<String> events = new ArrayList<>();
        GameInputKeys.Held held = new GameInputKeys.Held((code, down, mods, cp) ->
                events.add((down ? "down " : "up ") + code));

        // Remapped button, D-pad and stick all own W. Unplug emits a single release.
        held.bind(1, KEYCODE_BUTTON_A, 'W', true, 0, 0);
        held.bind(1, KEYCODE_DPAD_UP, 'W', true, 0, 0);
        held.bind(1, -3, 'W', true, 0, 0);
        held.releaseDevice(1);
        assert events.equals(Arrays.asList("down 87", "up 87")) : events;
        events.clear();

        // Hand off the stick without releasing other buttons on the same controller.
        held.bind(2, KEYCODE_BUTTON_Y, 'E', true, 0, 0);
        held.bind(2, -3, 'W', true, 0, 0);
        held.releaseStick(2);
        assert events.equals(Arrays.asList("down 69", "down 87", "up 87")) : events;
        held.bind(3, KEYCODE_E, 'E', true, 0, 0);
        held.releaseDevice(2);
        held.bind(3, KEYCODE_E, 'E', false, 0, 0);
        assert events.equals(Arrays.asList("down 69", "down 87", "up 87", "up 69")) : events;
        events.clear();

        // Capture loss releases mouse slots only. A trigger can still own left click.
        held.bind(4, -5, -1, true, 0, 0);
        held.bind(5, GameInputKeys.Held.MOUSE_LEFT, -1, true, 0, 0);
        held.bind(5, GameInputKeys.Held.MOUSE_LEFT - 1, -2, true, 0, 0);
        held.releaseMouse();
        assert events.equals(Arrays.asList("down -1", "down -2", "up -2")) : events;
        held.clear();
        held.clear();
        assert events.equals(Arrays.asList("down -1", "down -2", "up -2", "up -1")) : events;
    }

    public static void main(String[] args) {
        checkRelease();
        assert GameInputKeys.captureDevice(SOURCE_MOUSE, true, false);
        assert GameInputKeys.captureDevice(SOURCE_MOUSE_RELATIVE | SOURCE_KEYBOARD, true, false);
        assert GameInputKeys.captureDevice(SOURCE_MOUSE, false, false);
        assert GameInputKeys.captureDevice(SOURCE_MOUSE, true, true);
        assert GameInputKeys.captureDevice(SOURCE_TOUCHPAD, true, true);
        assert !GameInputKeys.captureDevice(SOURCE_MOUSE | SOURCE_KEYBOARD, false, true);
        assert !GameInputKeys.captureDevice(SOURCE_TOUCHPAD | SOURCE_KEYBOARD, false, true);
        assert !GameInputKeys.captureDevice(SOURCE_TOUCHSCREEN | SOURCE_STYLUS, false, true);
        assert !GameInputKeys.captureDevice(SOURCE_JOYSTICK, true, false);
        assert GameInputKeys.hardware(KEYCODE_CTRL_LEFT) == 341;
        assert GameInputKeys.hardware(KEYCODE_SHIFT_RIGHT) == 344;
        assert GameInputKeys.hardware(KEYCODE_F2) == 291;
        assert GameInputKeys.hardware(KEYCODE_SLASH) == '/';
        assert GameInputKeys.hardware(KEYCODE_VOLUME_UP) == 0;
        for (int key : GameInputKeys.BUTTONS) assert GameInputKeys.pad(key) != 0;

        assert GameInputKeys.pad(KEYCODE_BUTTON_A) == ' ';
        assert GameInputKeys.pad(KEYCODE_BUTTON_B) == 340;
        assert GameInputKeys.pad(KEYCODE_BUTTON_L2) == -2;
        assert GameInputKeys.pad(KEYCODE_BUTTON_R1) == -1;
        assert GameInputKeys.pad(KEYCODE_DPAD_UP) == 'W';
        assert GameInputKeys.hardware(KEYCODE_DPAD_UP) == 265;
        assert GameInputKeys.axis(0.2f, 0.2f) == 0f;
        assert GameInputKeys.axis(Float.NaN, 0.2f) == 0f;
        assert GameInputKeys.axis(-1.1f, 0.2f) == -1f;
        assert GameInputKeys.axis(0.75f, 0.5f) == 0.5f;
        assert GameInputKeys.axis(0.9f, 1f) == 0f;
        System.out.println("Hardware keyboard and controller mappings passed");
    }
}
