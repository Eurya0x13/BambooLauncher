package dev.bamboo.game;

import android.graphics.Insets;
import android.view.WindowInsets;

import com.eurya0x13.bamboo.launcher.BambooGpuiActivity;

/** NativeActivity still loads bamboo_game. The second library serves only the GPUI host. */
abstract class GameWindow extends BambooGpuiActivity {
    static {
        System.loadLibrary("bamboo_launcher");
    }

    static native long validInputSlots(int[] values);

    abstract GamePanel currentPanel();

    @Override
    protected Insets safeArea(WindowInsets insets, Insets defaults) {
        return StartupPanel.controlInsets(insets);
    }

    // GPUI posts from its own render thread. A late hide must not dismiss the
    // game's chat IME and a late show must not steal focus from a new session.
    @Override
    public void gpuiShowKeyboard(int type, long session, boolean multiline, boolean masked) {
        GamePanel panel = currentPanel();
        if (panel == null) return;
        runOnUiThread(() -> {
            if (panel != currentPanel() || !resumed || !hasWindowFocus()) return;
            panel.releaseKeyboard = () -> super.gpuiHideKeyboard(session);
            super.gpuiShowKeyboard(type, session, multiline, masked);
        });
    }

    @Override
    public void gpuiResetComposition(long session) {
        GamePanel panel = currentPanel();
        if (panel == null) return;
        runOnUiThread(() -> {
            if (panel != currentPanel() || panel.releaseKeyboard == null) return;
            panel.releaseKeyboard = () -> super.gpuiHideKeyboard(session);
            super.gpuiResetComposition(session);
        });
    }

    @Override
    public void gpuiHideKeyboard(long session) {
        GamePanel panel = currentPanel();
        if (panel == null) return;
        runOnUiThread(() -> {
            if (panel != currentPanel()) return;
            panel.releaseKeyboard = null;
            super.gpuiHideKeyboard(session);
        });
    }
}
