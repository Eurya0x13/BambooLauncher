package dev.bamboo.game;

import static android.view.KeyEvent.*;

public final class GameInputKeysTest {
    public static void main(String[] args) {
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
