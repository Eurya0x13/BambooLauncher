package dev.bamboo.game;

import static android.view.KeyEvent.*;
import static android.view.InputDevice.*;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

public final class GameInputKeysTest {
    private static void checkInputTimes() {
        GameInputKeys.InputTimes times = new GameInputKeys.InputTimes();
        times.start(100);
        times.added(7, 110);
        assert times.since(7) == 100;
        times.retire(7, 120);
        assert times.since(7) == 120;
        assert times.since(8) == 100;
        times.added(7, 140);
        assert times.since(7) == 140;
        assert times.since(8) == 100;
        times.start(150);
        assert times.since(7) == 150;
        assert times.since(8) == 150;
    }

    private static void checkRepeatOwnership() {
        List<String> events = new ArrayList<>();
        GameInputKeys.Held held = new GameInputKeys.Held((code, down, mods, cp) ->
                events.add(down ? "down" : "up"));
        held.bind(1, KEYCODE_W, 'W', true, 0, 'w', false);
        held.bind(1, KEYCODE_W, 'W', true, 0, 'w', true);
        held.clear();
        held.bind(1, KEYCODE_W, 'W', true, 0, 'w', true);
        held.bind(1, KEYCODE_W, 'W', false, 0, 0, false);
        assert events.equals(Arrays.asList("down", "down", "up")) : events;

        events.clear();
        held.bind(2, KEYCODE_W, 'W', true, 0, 'w', false);
        held.bind(1, KEYCODE_W, 'W', true, 0, 'w', true);
        held.releaseDevice(2);
        assert events.equals(Arrays.asList("down", "up")) : events;
    }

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

    private static void checkSourceChange() {
        List<Integer> events = new ArrayList<>();
        GameInputKeys.Held held = new GameInputKeys.Held((code, down, mods, cp) ->
                events.add(down ? code : -code));
        assert held.bind(1, KEYCODE_BUTTON_A, 32, true, 0, 0, false);
        assert !held.bind(2, KEYCODE_BUTTON_A, 0, false, 0, 0, false);
        assert held.bind(1, KEYCODE_BUTTON_A, 0, false, 0, 0, false);
        assert !held.bind(1, KEYCODE_BUTTON_A, 0, false, 0, 0, false);
        assert events.equals(Arrays.asList(32, -32)) : events;
    }

    private static void settings() {
        String a = Integer.toString(KEYCODE_BUTTON_A);
        String b = Integer.toString(KEYCODE_BUTTON_B);
        java.util.Map<String, Object> saved = new java.util.HashMap<>();
        saved.put("deadzone", "broken");
        saved.put("speed", 250);
        saved.put("button." + a, -42);
        saved.put("button." + b, 32);
        // The native bitmask rejects slot 2. Other slots must remain independent.
        GameInputKeys.Settings settings = new GameInputKeys.Settings(saved, values -> ~(1L << 2));
        assert settings.deadzone() == 18 && settings.speed() == 250;
        assert settings.binding(0) == ' ' && settings.binding(1) == 32;
        assert settings.update("binding", a, -42) == null;
        assert settings.update("binding", "0" + b, -2) == null;
        assert settings.update("binding", "speed", -2) == null;
        assert settings.update("button." + b, "", -2) == null;
        assert settings.update("binding", b, -2).equals("button." + b);
        assert settings.update("binding", b, -2) == null;
        assert settings.binding(1) == -2;
        assert settings.update("speed", "", 100).equals("speed");
        assert settings.speed() == 100;
        GameInputKeys.Settings probe = new GameInputKeys.Settings(saved, values -> 0);
        assert probe.deadzone() == 18 && probe.speed() == 100;
        for (int i = 0; i < GameInputKeys.BUTTONS.length; i++) {
            assert probe.binding(i) == GameInputKeys.pad(GameInputKeys.BUTTONS[i]);
        }
    }

    public static void main(String[] args) {
        checkInputTimes();
        checkRepeatOwnership();
        checkRelease();
        checkSourceChange();
        settings();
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
