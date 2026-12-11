package dev.bamboo.game;

import android.Manifest;
import android.app.NativeActivity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.Display;
import android.view.Gravity;
import android.view.SurfaceHolder;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.PopupWindow;

import com.eurya0x13.bamboo.launcher.R;

import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Arrays;

public final class GameActivity extends NativeActivity implements DisplayManager.DisplayListener {
    public static final String LAUNCH_REQUEST = "dev.bamboo.game.LAUNCH_REQUEST";
    public static final String TOUCH_LAYOUT = "dev.bamboo.game.TOUCH_LAYOUT";
    public static final String STARTUP_READY_FILE = "dev.bamboo.game.STARTUP_READY_FILE";
    public static final String STARTUP_LANGUAGE = "dev.bamboo.game.STARTUP_LANGUAGE";
    public static final String STARTUP_COLORS = "dev.bamboo.game.STARTUP_COLORS";
    public static final String STARTUP_PADDING = "dev.bamboo.game.STARTUP_PADDING";
    public static final String STARTUP_TRACK_HEIGHT = "dev.bamboo.game.STARTUP_TRACK_HEIGHT";
    private static final int MICROPHONE_REQUEST = 0xba7;
    private static volatile CapturePermission activeMicrophone;
    private static final long STARTUP_POLL_MS = 80;
    private static final long MOVEMENT_PAD_POLL_MS = 100;
    private static final long FRAME_RATE_POLL_MS = 1000;
    private static final int[] NO_DISPLAY_MODES = new int[0];

    static {
        System.loadLibrary("bamboo_game");
    }

    private static native void nativeBindOpenAL();
    private static native void requestDebugHud();
    private static native void nativeGameBack();
    private static native long nativePadSession();
    private static native void nativePadInput(long session, int binding, boolean pressed);
    private static native void nativeShowFrameRates(boolean visible);
    private static native long nativeFrameRates();
    private static native int nativeDisplayVoteMilliHz();
    private static native void nativeSurfacePaused();
    private static native void nativeBeginStartup();
    private static native int[] nativeStartupSnapshot();
    private static native boolean nativeCompleteStartup(int stage);
    private static native void nativeDisplayModes(
            int displayId, int rotation, int refreshMilliHz, int[] modes, int activeModeId);

    private PopupWindow debugButton;
    private MovementPad movementPad;
    private MovementPad.Spec[] controls;
    private GameTextInput textInput;
    private FrameRateHud frameRateHud;
    private Runnable removeBackCallback;
    private StartupPanel startupPanel;
    private boolean resumed, surfaceLive, startupFinished;
    private View fadingPanel;
    private final Handler uiHandler = new Handler(Looper.getMainLooper());
    private final CapturePermission microphone = new CapturePermission(
            () -> checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED,
            task -> uiHandler.post(task), this::requestMicrophone);
    private final Runnable pollStartup = this::refreshStartup;
    private final Runnable pollMovementPad = this::refreshMovementPad;
    private final Runnable pollFrameRates = this::refreshFrameRates;
    private DisplayManager displayManager;
    private int publishedDisplayId = Display.INVALID_DISPLAY;
    private int publishedRotation;
    private int publishedRefreshMilliHz;
    private int publishedActiveModeId;
    private int[] publishedModes = NO_DISPLAY_MODES;
    private int appliedPreferredModeId;
    private float appliedPreferredRefreshRate;

    public String bambooLaunchFile() {
        return getIntent().getStringExtra(LAUNCH_REQUEST);
    }

    public void bambooFinishGame(int result) {
        runOnUiThread(() -> {
            startupFinished = true;
            clearOverlays();
            setResult(result == 0 ? RESULT_OK : RESULT_FIRST_USER);
            finish();
        });
    }

    // Called by the bundled OpenAL Soft at alcCaptureOpenDevice, before its device lock.
    private static boolean allowMicrophoneCapture() {
        CapturePermission permission = activeMicrophone;
        return permission != null && permission.acquire(Looper.myLooper() != Looper.getMainLooper());
    }

    private void requestMicrophone() {
        if (!resumed || isFinishing() || isDestroyed()) {
            microphone.unavailable();
            return;
        }
        try {
            requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, MICROPHONE_REQUEST);
        } catch (RuntimeException error) {
            Log.w("BambooGame", "Cannot request microphone permission", error);
            microphone.unavailable();
        }
    }

    @Override public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request == MICROPHONE_REQUEST) {
            microphone.answer(results.length == 1 && permissions.length == 1 &&
                    Manifest.permission.RECORD_AUDIO.equals(permissions[0]) &&
                    results[0] == PackageManager.PERMISSION_GRANTED);
        }
    }

    @Override protected void onCreate(Bundle state) {
        if (getIntent().hasExtra(LAUNCH_REQUEST)) {
            System.loadLibrary("openal");
            OpenALOutput.initialize(this);
            nativeBindOpenAL();
            activeMicrophone = microphone;
            nativeBeginStartup();
        }
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SPLIT_TOUCH);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            WindowManager.LayoutParams attributes = getWindow().getAttributes();
            attributes.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(attributes);
        }
        super.onCreate(state);
        if (getIntent().hasExtra(LAUNCH_REQUEST)) {
            getWindow().takeSurface(null);
            getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING);
            controls = MovementPad.parse(getIntent().getStringExtra(TOUCH_LAYOUT));
            textInput = new GameTextInput(this);
            textInput.getHolder().addCallback(this);
            addContentView(textInput, new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
            OnBackInvokedCallback callback = this::onBackPressed;
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
            removeBackCallback = () -> dispatcher.unregisterOnBackInvokedCallback(callback);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        }
        hideSystemBars();
    }

    @SuppressWarnings("deprecation")
    @Override public void onBackPressed() {
        if (textInput == null || !textInput.cancel()) nativeGameBack();
    }

    @Override public void onAttachedToWindow() {
        super.onAttachedToWindow();
        displayManager = getSystemService(DisplayManager.class);
        if (displayManager != null) {
            displayManager.registerDisplayListener(this, null);
        }
        publishDisplayModes();
    }

    @Override public void onDetachedFromWindow() {
        clearOverlays();
        stopObservingDisplay();
        super.onDetachedFromWindow();
    }

    @Override protected void onDestroy() {
        if (activeMicrophone == microphone) activeMicrophone = null;
        microphone.close();
        clearOverlays();
        stopObservingDisplay();
        if (removeBackCallback != null) removeBackCallback.run();
        super.onDestroy();
    }

    @Override protected void onResume() {
        publishDisplayModes();
        super.onResume();
        resumed = true;
        syncWindowRefreshRate();
        refreshStartup();
    }

    @Override public void surfaceCreated(SurfaceHolder holder) {
        publishDisplayModes();
        super.surfaceCreated(holder);
        surfaceLive = true;
        syncWindowRefreshRate();
        refreshStartup();
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        surfaceLive = false;
        syncWindowRefreshRate();
        if (textInput != null) textInput.cancel();
        stopMovementPad();
        stopFrameRates();
        cancelFade();
        super.surfaceDestroyed(holder);
    }

    @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        publishDisplayModes();
        super.surfaceChanged(holder, format, width, height);
    }

    @Override public void onConfigurationChanged(Configuration configuration) {
        publishDisplayModes();
        super.onConfigurationChanged(configuration);
        if (textInput != null) textInput.cancel();
        dismissStartup();
        stopMovementPad();
        stopFrameRates();
        refreshStartup();
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        syncWindowRefreshRate();
        if (focused) {
            publishDisplayModes();
            hideSystemBars();
            refreshStartup();
        } else {
            uiHandler.removeCallbacks(pollStartup);
            cancelFade();
            stopMovementPad();
            stopFrameRates();
        }
    }

    @Override protected void onPause() {
        resumed = false;
        syncWindowRefreshRate();
        clearOverlays();
        nativeSurfacePaused();
        super.onPause();
    }

    @Override public void onDisplayAdded(int displayId) {
        onDisplayChanged(displayId);
    }

    @Override public void onDisplayRemoved(int displayId) {
        onDisplayChanged(displayId);
    }

    @Override public void onDisplayChanged(int displayId) {
        if (displayManager != null) {
            publishDisplayModes();
        }
    }

    private void stopObservingDisplay() {
        if (displayManager != null) {
            displayManager.unregisterDisplayListener(this);
            displayManager = null;
        }
        publishDisplayModes(Display.INVALID_DISPLAY, 0, 0, NO_DISPLAY_MODES, 0);
    }

    @SuppressWarnings("deprecation")
    private Display gameDisplay() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try {
                return getDisplay();
            } catch (UnsupportedOperationException unavailable) {
                return null;
            }
        }
        return getWindowManager().getDefaultDisplay();
    }

    private static void packMode(int[] modes, int offset, Display.Mode mode) {
        modes[offset] = mode.getModeId();
        modes[offset + 1] = mode.getPhysicalWidth();
        modes[offset + 2] = mode.getPhysicalHeight();
        modes[offset + 3] = Math.round(mode.getRefreshRate() * 1000f);
    }

    private void publishDisplayModes() {
        Display display = gameDisplay();
        Display.Mode active = display != null && display.isValid() ? display.getMode() : null;
        if (active == null) {
            publishDisplayModes(Display.INVALID_DISPLAY, 0, 0, NO_DISPLAY_MODES, 0);
            return;
        }
        Display.Mode[] supported = display.getSupportedModes();
        int[] modes = new int[4 * (supported.length + 1)];
        // Preserve the active mode even if it is missing from the supported list.
        packMode(modes, 0, active);
        int count = 4;
        for (Display.Mode mode : supported) {
            if (mode.getModeId() != active.getModeId()) {
                packMode(modes, count, mode);
                count += 4;
            }
        }
        int[] packed = count == modes.length ? modes : Arrays.copyOf(modes, count);
        // Android may apply a different cadence to this Activity than the physical mode.
        publishDisplayModes(display.getDisplayId(), display.getRotation(),
                Math.round(display.getRefreshRate() * 1000f), packed, active.getModeId());
        syncWindowRefreshRate();
    }

    private void syncWindowRefreshRate() {
        if (!getIntent().hasExtra(LAUNCH_REQUEST)) return;
        int targetModeId = 0;
        float targetRate = 0f;
        if (resumed && surfaceLive && hasWindowFocus() && !isFinishing() && !isDestroyed()) {
            Display display = gameDisplay();
            Display.Mode active = display != null && display.isValid() ? display.getMode() : null;
            if (active != null) {
                int voteMilliHz = nativeDisplayVoteMilliHz();
                float wantedHz = voteMilliHz > 0 ? voteMilliHz / 1000f : 0f;
                Display.Mode best = active;
                Display.Mode highest = active;
                Display.Mode lowestAbove = null;
                Display.Mode exact = null;
                for (Display.Mode mode : display.getSupportedModes()) {
                    if (mode.getPhysicalWidth() != active.getPhysicalWidth() ||
                            mode.getPhysicalHeight() != active.getPhysicalHeight()) {
                        continue;
                    }
                    float rate = mode.getRefreshRate();
                    if (rate > highest.getRefreshRate()) highest = mode;
                    if (wantedHz > 0f) {
                        if (Math.abs(rate - wantedHz) <= 0.5f) {
                            exact = mode;
                        } else if (rate >= wantedHz &&
                                (lowestAbove == null || rate < lowestAbove.getRefreshRate())) {
                            lowestAbove = mode;
                        }
                    }
                }
                if (wantedHz > 0f) {
                    best = exact != null ? exact : (lowestAbove != null ? lowestAbove : highest);
                } else {
                    best = highest;
                }
                targetModeId = best.getModeId();
                targetRate = best.getRefreshRate();
            }
        }
        if (targetModeId == appliedPreferredModeId && Math.abs(targetRate - appliedPreferredRefreshRate) < 0.01f) {
            return;
        }
        WindowManager.LayoutParams attributes = getWindow().getAttributes();
        attributes.preferredDisplayModeId = targetModeId;
        attributes.preferredRefreshRate = targetRate;
        getWindow().setAttributes(attributes);
        appliedPreferredModeId = targetModeId;
        appliedPreferredRefreshRate = targetRate;
    }

    private void publishDisplayModes(
            int displayId, int rotation, int refreshMilliHz, int[] modes, int activeModeId) {
        if (displayId == publishedDisplayId && rotation == publishedRotation &&
                refreshMilliHz == publishedRefreshMilliHz && activeModeId == publishedActiveModeId &&
                Arrays.equals(publishedModes, modes)) {
            return;
        }
        nativeDisplayModes(displayId, rotation, refreshMilliHz, modes, activeModeId);
        publishedDisplayId = displayId;
        publishedRotation = rotation;
        publishedRefreshMilliHz = refreshMilliHz;
        publishedActiveModeId = activeModeId;
        publishedModes = modes;
    }

    private void refreshStartup() {
        uiHandler.removeCallbacks(pollStartup);
        View decor = getWindow().getDecorView();
        if (!resumed || !hasWindowFocus() || !decor.isAttachedToWindow() || isFinishing() || isDestroyed()) return;
        if (startupFinished || !getIntent().hasExtra(LAUNCH_REQUEST)) {
            showDebugButton();
            refreshMovementPad();
            if (frameRateHud == null) refreshFrameRates();
            return;
        }
        int[] snapshot = nativeStartupSnapshot();
        if (snapshot == null) {
            uiHandler.postDelayed(pollStartup, STARTUP_POLL_MS);
            return;
        }
        int stage = snapshot[0];
        if (stage == 0) {
            finishStartup();
            return;
        }
        if ((stage == StartupPanel.SPLASH || stage == StartupPanel.READY) && surfaceLive) {
            if (stage == StartupPanel.SPLASH || startupPanel == null) {
                confirmGameFrame(null, stage);
            } else if (fadingPanel == null) {
                StartupPanel panel = startupPanel;
                panel.update(stage, 100, 100, snapshot[3], snapshot[4]);
                fadingPanel = panel;
                panel.animate().alpha(0f).setDuration(180).withEndAction(() -> confirmGameFrame(panel, stage));
            }
            return;
        }
        if (startupPanel == null) showStartup(decor);
        if (stage == StartupPanel.SPLASH || stage == StartupPanel.READY) {
            startupPanel.awaitSurface();
        } else {
            startupPanel.update(stage, snapshot[1], snapshot[2], snapshot[3], snapshot[4]);
        }
        uiHandler.postDelayed(pollStartup, STARTUP_POLL_MS);
    }

    private void showStartup(View decor) {
        StartupPanel panel = new StartupPanel(this, getIntent());
        // The game keeps keyboard focus while the startup window absorbs pointer input.
        panel.setClickable(true);
        WindowManager.LayoutParams window = new WindowManager.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                        | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.TRANSLUCENT);
        window.token = decor.getWindowToken();
        window.gravity = Gravity.FILL;
        window.setTitle("Bamboo Startup");
        // Sub-windows have their own cutout policy and insets.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            window.setFitInsetsTypes(0);
        } else {
            window.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        try {
            getWindowManager().addView(panel, window);
            startupPanel = panel;
        } catch (WindowManager.BadTokenException ignored) {
        }
    }

    private void cancelFade() {
        View panel = fadingPanel;
        fadingPanel = null;
        if (panel != null) {
            panel.animate().withEndAction(null).cancel();
            panel.setAlpha(1f);
        }
    }

    private void dismissStartup() {
        cancelFade();
        if (startupPanel != null) {
            getWindowManager().removeViewImmediate(startupPanel);
            startupPanel = null;
        }
    }

    private void confirmGameFrame(View panel, int stage) {
        if (panel != null && (panel != fadingPanel || panel != startupPanel)) return;
        if (!resumed || !hasWindowFocus() || !surfaceLive || isFinishing() || isDestroyed()) {
            cancelFade();
            return;
        }
        if (nativeCompleteStartup(stage)) {
            String ready = getIntent().getStringExtra(STARTUP_READY_FILE);
            if (ready != null) {
                try (FileOutputStream output = new FileOutputStream(ready)) {
                    output.write(1);
                } catch (IOException error) {
                    Log.w("BambooGame", "Unable to notify the launcher of the first game frame", error);
                }
            }
            fadingPanel = null;
            finishStartup();
        } else {
            // A replacement Surface has to submit its own game frame.
            cancelFade();
            if (startupPanel == null) showStartup(getWindow().getDecorView());
            startupPanel.awaitSurface();
            uiHandler.postDelayed(pollStartup, STARTUP_POLL_MS);
        }
    }

    private void finishStartup() {
        startupFinished = true;
        dismissStartup();
        if (resumed && hasWindowFocus() && !isFinishing() && !isDestroyed()) {
            showDebugButton();
            refreshMovementPad();
            refreshFrameRates();
        }
    }

    private void clearOverlays() {
        if (textInput != null) textInput.cancel();
        uiHandler.removeCallbacks(pollStartup);
        dismissStartup();
        stopMovementPad();
        stopFrameRates();
        if (debugButton != null) {
            debugButton.dismiss();
            debugButton = null;
        }
    }

    private void refreshMovementPad() {
        uiHandler.removeCallbacks(pollMovementPad);
        View decor = getWindow().getDecorView();
        if (!getIntent().hasExtra(LAUNCH_REQUEST) || !startupFinished || !surfaceLive ||
                !resumed || !hasWindowFocus() || !decor.isAttachedToWindow() || isFinishing() || isDestroyed()) {
            dismissMovementPad();
            return;
        }
        long session = nativePadSession();
        boolean captured = session != 0;
        if (textInput != null) textInput.cursorChanged(captured);
        if (movementPad != null && movementPad.session != session) dismissMovementPad();
        if (captured) {
            if (movementPad == null) {
                movementPad = new MovementPad(this, decor, controls, session, GameActivity::nativePadInput);
            }
        } else {
            dismissMovementPad();
        }
        uiHandler.postDelayed(pollMovementPad, MOVEMENT_PAD_POLL_MS);
    }

    private void stopMovementPad() {
        uiHandler.removeCallbacks(pollMovementPad);
        dismissMovementPad();
    }

    private void dismissMovementPad() {
        if (movementPad != null) {
            movementPad.dismiss();
            movementPad = null;
        }
    }

    private void refreshFrameRates() {
        View decor = getWindow().getDecorView();
        if (!getIntent().hasExtra(LAUNCH_REQUEST) || !startupFinished || !surfaceLive ||
                !resumed || !hasWindowFocus() || !decor.isAttachedToWindow() || isFinishing() || isDestroyed()) {
            stopFrameRates();
            return;
        }
        if (frameRateHud == null) {
            frameRateHud = new FrameRateHud(this, decor);
            nativeShowFrameRates(true);
        } else {
            frameRateHud.update(nativeFrameRates());
        }
        syncWindowRefreshRate();
        uiHandler.removeCallbacks(pollFrameRates);
        uiHandler.postDelayed(pollFrameRates, FRAME_RATE_POLL_MS);
    }

    private void stopFrameRates() {
        uiHandler.removeCallbacks(pollFrameRates);
        if (frameRateHud != null) {
            nativeShowFrameRates(false);
            frameRateHud.dismiss();
            frameRateHud = null;
        }
    }

    private void showDebugButton() {
        if (debugButton != null || isFinishing() ||
                getPackageName().equals("com.eurya0x13.bamboo.launcher.ballgame")) {
            return;
        }
        Context strings = StartupPanel.localizedContext(this, getIntent());
        int size = Math.round(48 * getResources().getDisplayMetrics().density);
        int inset = Math.round(12 * getResources().getDisplayMetrics().density);
        LinearLayout controls = new LinearLayout(this);
        if (getIntent().hasExtra(LAUNCH_REQUEST)) {
            Button keyboard = gameButton(strings.getString(R.string.game_keyboard),
                    strings.getString(R.string.game_text_input));
            keyboard.setOnClickListener(v -> textInput.open());
            controls.addView(keyboard, size, size);
        }
        Button debug = gameButton(strings.getString(R.string.game_debug_key),
                strings.getString(R.string.game_debug_hud));
        debug.setOnClickListener(v -> requestDebugHud());
        controls.addView(debug, size, size);
        debugButton = new PopupWindow(controls, size * controls.getChildCount(), size, false);
        debugButton.setAnimationStyle(0);
        try {
            debugButton.showAtLocation(getWindow().getDecorView(), Gravity.TOP | Gravity.END, inset, inset);
        } catch (WindowManager.BadTokenException ignored) {
            debugButton = null;
        }
    }

    private Button gameButton(String label, String description) {
        Button button = new Button(this);
        button.setText(label);
        button.setContentDescription(description);
        button.setTextColor(0xffffffff);
        button.setBackgroundColor(0xcc245b46);
        button.setStateListAnimator(null);
        button.setPadding(0, 0, 0, 0);
        return button;
    }

    @SuppressWarnings("deprecation")
    private void hideSystemBars() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                controller.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                controller.hide(WindowInsets.Type.systemBars());
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN |
                    View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_FULLSCREEN |
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
        }
    }
}
