package dev.bamboo.game;

import android.Manifest;
import android.app.GameManager;
import android.app.GameState;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.graphics.drawable.ColorDrawable;
import android.hardware.display.DisplayManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.AtomicFile;
import android.util.Log;
import android.view.Display;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.PopupWindow;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import com.eurya0x13.bamboo.launcher.R;

import java.io.DataOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.Arrays;

public final class GameActivity extends GameWindow implements DisplayManager.DisplayListener {
    public static final String LAUNCH_REQUEST = "dev.bamboo.game.LAUNCH_REQUEST";
    public static final String REDUCE_MOTION = "dev.bamboo.game.REDUCE_MOTION";
    public static final String DIRECTORY = "dev.bamboo.game.DIRECTORY";
    public static final String RENDER_PERCENT = "dev.bamboo.game.RENDER_PERCENT";
    public static final String PROFILE_BOUND = "dev.bamboo.game.PROFILE_BOUND";
    public static final String TOUCH_LAYOUT = "dev.bamboo.game.TOUCH_LAYOUT";
    public static final String TOUCH_CONTROLS_FILE = "dev.bamboo.game.TOUCH_CONTROLS_FILE";
    public static final String STARTUP_READY_FILE = "dev.bamboo.game.STARTUP_READY_FILE";
    public static final String STARTUP_LANGUAGE = "dev.bamboo.game.STARTUP_LANGUAGE";
    public static final String STARTUP_COLORS = "dev.bamboo.game.STARTUP_COLORS";
    public static final String STARTUP_PADDING = "dev.bamboo.game.STARTUP_PADDING";
    public static final String STARTUP_TRACK_HEIGHT = "dev.bamboo.game.STARTUP_TRACK_HEIGHT";
    public static final String GAME_ID = "dev.bamboo.game.GAME_ID";
    public static final String GAME_RESULT = "dev.bamboo.game.GAME_RESULT";
    public static final String GAME_FINISHED = "dev.bamboo.game.GAME_FINISHED";
    public static final String RESULT_FILE = "bamboo-game-result";
    private static final int MICROPHONE_REQUEST = 0xba7;
    private static volatile CapturePermission activeMicrophone;
    private static final long STARTUP_POLL_MS = 80;
    private static final long CONTROL_OVERLAY_POLL_MS = 100;
    private static final long CONTROL_RETRY_MS = 2000;
    private static final long FRAME_RATE_POLL_MS = 1000;
    private static final int[] NO_DISPLAY_MODES = new int[0];

    static {
        System.loadLibrary("bamboo_game");
    }

    private static native void nativeBindOpenAL();

    private static native void nativeQuickKey(int key);

    private static native void nativeGameBack();

    private static native void nativePanelActive(boolean active);

    private static native long nativePadSession();

    private static native void nativePadInput(long session, int binding, boolean pressed,
            boolean menuLayer);

    private static native void nativePadLook(long session, double dx, double dy);

    private static native void nativeViewport(int width, int height, int bufferWidth,
            int bufferHeight);

    private static native void nativeMenuTouch(long session, int phase, int id, float x, float y,
            long timeNs);

    private static native void nativeMenuMouse(long session, int kind, float x, float y,
            int buttons);

    private static native void nativeShowFrameRates(boolean visible);

    private static native long nativeFrameRates(boolean world);

    private static native int nativeDisplayVoteMilliHz();

    private static native void nativeSurfacePaused();

    private static native void nativeBackgroundState(boolean background);

    private static native void nativeTrimMemory(boolean force);

    private static native void nativeBeginStartup();

    private static native int nativeGameScene();

    private static native void nativeThermalStatus(int status);

    private static native int[] nativeStartupSnapshot();

    private static native boolean nativeCompleteStartup(int stage);

    private static native void nativeDisplayModes(
            int displayId, int rotation, int refreshMilliHz, int[] modes, int activeModeId);

    private PopupWindow debugButton;
    private PopupWindow controlOverlayWindow;
    private PopupWindow settingsWindow;
    private GamePanel livePanel;
    private long retryPanelAt;
    private volatile GamePanel gamePanel;
    private final java.util.HashMap<Long, Long> panelKeys = new java.util.HashMap<>();

    private FrameRateHud.Options hudOptions;
    private ControlOverlayView controlOverlay;
    private ControlProfile.Profile controlProfile;
    private ExternalInput external;
    private GameGyroscope gyroscope;
    private long controlSession;
    private GameTextInput textInput;
    private FrameRateHud frameRateHud;
    private Runnable removeBackCallback;
    private StartupPanel startupPanel;
    private GamePerformanceManager performance;
    private ThermalMonitor thermal;
    private boolean surfaceLive, startupFinished;
    private boolean sessionServiceStarted;
    private boolean resultSent;
    private StartupPanel fadingPanel;
    private final Handler uiHandler = new Handler(Looper.getMainLooper());
    private final CapturePermission microphone = new CapturePermission(() -> checkSelfPermission(
            Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED,
            task -> uiHandler.post(task), this::requestMicrophone);
    private final Runnable pollStartup = this::refreshStartup;
    private final Runnable pollControlOverlay = this::refreshControlOverlay;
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
            if (thermal != null) thermal.stop();
            if (performance != null) performance.pause();
            if (sessionServiceStarted) {
                sessionServiceStarted = false;
                GameSessionService.stop(this);
            }

            clearOverlays();
            reportResult(result == 0 ? RESULT_OK : RESULT_FIRST_USER);
            finish();
        });
    }

    private void reportResult(int result) {
        if (resultSent) return;
        resultSent = true;
        long id = getIntent().getLongExtra(GAME_ID, 0);
        if (id == 0) return;

        AtomicFile file = new AtomicFile(new File(getFilesDir(), RESULT_FILE));
        FileOutputStream output = null;
        try {
            output = file.startWrite();
            DataOutputStream data = new DataOutputStream(output);
            data.writeLong(id);
            data.writeInt(result);
            data.flush();
            file.finishWrite(output);
        } catch (IOException error) {
            if (output != null) file.failWrite(output);
            Log.w("BambooGame", "Cannot save game result", error);
        }

        Intent finished = new Intent(GAME_FINISHED).setPackage(getPackageName());
        finished.putExtra(GAME_ID, id);
        finished.putExtra(GAME_RESULT, result);
        sendBroadcast(finished, "com.eurya0x13.bamboo.launcher.INTERNAL");
    }

    // Called by the bundled OpenAL Soft at alcCaptureOpenDevice, before its device lock.
    private static boolean allowMicrophoneCapture() {
        CapturePermission permission = activeMicrophone;
        return permission != null &&
                permission.acquire(Looper.myLooper() != Looper.getMainLooper());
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

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions,
            int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);

        if (request == MICROPHONE_REQUEST) {
            microphone.answer(results.length == 1 && permissions.length == 1 &&
                    Manifest.permission.RECORD_AUDIO.equals(permissions[0]) &&
                    results[0] == PackageManager.PERMISSION_GRANTED);
        }
    }

    @Override
    protected void onCreate(Bundle state) {
        if (getIntent().hasExtra(LAUNCH_REQUEST)) {
            try {
                File cache = new File(getCacheDir(), "mobilegl_program_cache");
                android.system.Os.setenv("MOBILEGL_PROGRAM_BINARY_CACHE_DIR",
                        cache.getAbsolutePath(), false);
            } catch (android.system.ErrnoException error) {
                Log.w("BambooGame", "Cannot select the program cache directory", error);
            }
            System.loadLibrary("openal");
            OpenALOutput.initialize(this);
            nativeBindOpenAL();
            activeMicrophone = microphone;
            nativeBeginStartup();
            performance = new GamePerformanceManager(Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                    ? new AndroidGameHints() : new NoGameHints());
            thermal = new ThermalMonitor();
        }

        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SPLIT_TOUCH);

        WindowManager.LayoutParams attributes = getWindow().getAttributes();
        attributes.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        getWindow().setAttributes(attributes);

        super.onCreate(state);
        ControlProfile.installPresets(getResources(), R.raw.control_presets);

        if (getIntent().hasExtra(LAUNCH_REQUEST)) {
            getWindow().takeSurface(null);
            getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING);
            String lang = getIntent().getStringExtra(STARTUP_LANGUAGE);
            boolean zh = lang == null || lang.startsWith("zh");
            controlProfile = ControlProfile.parseProfile(getIntent().getStringExtra(TOUCH_LAYOUT),
                    zh);
            hudOptions = new FrameRateHud.Options(this);
            textInput = new GameTextInput(this, zh);
            external = new ExternalInput(textInput);
            gyroscope = new GameGyroscope(this);
            int scale = getIntent().getIntExtra(RENDER_PERCENT, 100);
            if (scale >= 50 && scale < 100) {
                textInput.addOnLayoutChangeListener((view, l, t, r, b, ol, ot, or, ob) -> {
                    if (r <= l || b <= t || (r - l == or - ol && b - t == ob - ot)) return;

                    textInput.getHolder()
                            .setFixedSize(Math.max(1, Math.round((r - l) * scale / 100f)),
                                Math.max(1, Math.round((b - t) * scale / 100f)));
                });
            }

            textInput.setOnSessionEnded(this::hideSystemBars);
            textInput.getHolder().addCallback(this);
            addContentView(textInput, new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            addContentView(textInput.controls, new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
            OnBackInvokedCallback callback = this::onBackPressed;
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                    callback);
            removeBackCallback = () -> dispatcher.unregisterOnBackInvokedCallback(callback);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        }

        hideSystemBars();
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        if (!resumed || !hasWindowFocus() || isFinishing()) return;
        if (gamePanel != null) {
            gamePanel.back();
            return;
        }

        if (textInput == null || !textInput.cancel()) nativeGameBack();
    }

    @Override
    public void onAttachedToWindow() {
        super.onAttachedToWindow();
        displayManager = getSystemService(DisplayManager.class);

        if (displayManager != null) {
            displayManager.registerDisplayListener(this, null);
        }

        publishDisplayModes();
    }

    @Override
    public void onDetachedFromWindow() {
        clearOverlays();
        stopObservingDisplay();
        super.onDetachedFromWindow();
    }

    private static final class NoGameHints implements GamePerformanceManager.Platform {
        @Override
        public void readMode() {}

        @Override
        public boolean reportState(boolean loading, int scene) {
            return false;
        }
    }

    // Android 10 exposes status callbacks. Android 11 adds the normalized severe
    // threshold estimate. Neither signal changes the game cap or CPU policy.
    private final class ThermalMonitor implements PowerManager.OnThermalStatusChangedListener,
            Runnable {
        private final PowerManager power = getSystemService(PowerManager.class);
        private boolean registered;
        private int lastStatus = -1;
        private float lastHeadroom = Float.NaN;
        private boolean sampled;

        void start() {
            if (power == null) return;
            if (!registered) {
                try {
                    power.addThermalStatusListener(getMainExecutor(), this);
                    registered = true;
                } catch (RuntimeException error) {
                    Log.w("BambooGame", "Cannot observe thermal status", error);
                }
            }

            try {
                publish(power.getCurrentThermalStatus());
            } catch (RuntimeException error) {
                Log.w("BambooGame", "Cannot read thermal status", error);
            }

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) run();
        }

        void stop() {
            uiHandler.removeCallbacks(this);
            lastStatus = -1;
            nativeThermalStatus(0);
            if (!registered) return;
            try {
                power.removeThermalStatusListener(this);
                registered = false;
            } catch (RuntimeException error) {
                Log.w("BambooGame", "Cannot remove thermal listener", error);
            }
        }

        @Override
        public void onThermalStatusChanged(int status) {
            if (resumed && registered) publish(status);
        }

        private void publish(int status) {
            if (status == lastStatus) return;

            nativeThermalStatus(status);
            lastStatus = status;
            Log.i("BambooGame", "BAMBOO_THERMAL status=" + status);
        }

        @Override
        public void run() {
            uiHandler.removeCallbacks(this);
            long delay = performance.sampleDelayMs(SystemClock.elapsedRealtime());
            if (delay < 0) return;
            if (delay == 0) {
                float value;
                try {
                    value = power.getThermalHeadroom(0);
                } catch (RuntimeException error) {
                    value = Float.NaN;
                }

                if (!sampled || Float.compare(value, lastHeadroom) != 0) {
                    sampled = true;
                    lastHeadroom = value;
                    Log.i("BambooGame", "BAMBOO_THERMAL headroom=" +
                            (Float.isFinite(value) ? Float.toString(value) : "unavailable"));
                }

                delay = GamePerformanceManager.THERMAL_INTERVAL_MS;
            }

            uiHandler.postDelayed(this, delay);
        }
    }

    // Keep GameManager references out of the API 29/30 activity's fields. Reading
    // the user mode does not opt into replacing the OEM's Game Mode interventions.
    private final class AndroidGameHints implements GamePerformanceManager.Platform {
        private GameManager manager;

        @Override
        public void readMode() {
            try {
                manager = getSystemService(GameManager.class);

                if (manager != null) {
                    Log.i("BambooGame", "BAMBOO_GAME_MODE mode=" + manager.getGameMode());
                }
            } catch (RuntimeException error) {
                Log.w("BambooGame", "Cannot query Android game mode", error);
            }
        }

        @Override
        public boolean reportState(boolean loading, int scene) {
            if (manager == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU)
                return false;

            try {
                int mode = scene == GamePerformanceManager.WORLD
                        ? GameState.MODE_GAMEPLAY_UNINTERRUPTIBLE
                        : scene == GamePerformanceManager.MENU ? GameState.MODE_NONE
                        : GameState.MODE_UNKNOWN;
                manager.setGameState(new GameState(loading, mode));
                Log.i("BambooGame", "BAMBOO_GAME_STATE loading=" + loading + " mode=" + mode);
                return true;
            } catch (RuntimeException error) {
                Log.w("BambooGame", "Cannot report Android game state", error);
                return false;
            }
        }
    }

    @Override
    protected void onDestroy() {
        if (isFinishing()) reportResult(RESULT_CANCELED);
        if (sessionServiceStarted) {
            sessionServiceStarted = false;
            GameSessionService.stop(this);
        }
        if (thermal != null) thermal.stop();
        if (performance != null) performance.pause();
        if (activeMicrophone == microphone) activeMicrophone = null;

        microphone.close();
        clearOverlays();
        stopObservingDisplay();
        if (removeBackCallback != null) removeBackCallback.run();

        super.onDestroy();
    }

    @Override
    protected void onResume() {
        publishDisplayModes();
        super.onResume();
        resumed = true;
        if (getIntent().hasExtra(LAUNCH_REQUEST)) {
            nativeBackgroundState(false);
            if (!sessionServiceStarted) {
                sessionServiceStarted = true;
                GameSessionService.start(this);
            }
        }
        hideSystemBars();
        if (external != null) external.resume();
        if (performance != null) performance.resume(nativeGameScene());
        if (thermal != null) thermal.start();

        syncWindowRefreshRate();
        refreshStartup();
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        publishDisplayModes();
        super.surfaceCreated(holder);
        surfaceLive = true;
        syncWindowRefreshRate();
        refreshStartup();
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        surfaceLive = false;
        if (gamePanel != null) gamePanel.suspendSettings();
        syncWindowRefreshRate();
        if (textInput != null) textInput.cancel();

        stopControlOverlay();
        stopFrameRates();
        cancelFade();
        super.surfaceDestroyed(holder);
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        publishDisplayModes();

        if (textInput != null) {
            nativeViewport(textInput.getWidth(), textInput.getHeight(), width, height);
            android.util.Log.i("BambooGame", "Game viewport " + textInput.getWidth() + "x"
                    + textInput.getHeight() + " buffer " + width + "x" + height);
        }

        super.surfaceChanged(holder, format, width, height);
    }

    @Override
    public void onConfigurationChanged(Configuration configuration) {
        publishDisplayModes();
        super.onConfigurationChanged(configuration);
        if (gamePanel != null) gamePanel.cancel();
        if (textInput != null) textInput.cancel();

        dismissStartup();
        stopControlOverlay();
        stopFrameRates();
        refreshStartup();
    }

    @Override
    public void onPointerCaptureChanged(boolean captured) {
        super.onPointerCaptureChanged(captured);
        if (!captured && external != null) external.captureLost();
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        syncWindowRefreshRate();

        if (focused) {
            publishDisplayModes();
            hideSystemBars();
            refreshStartup();
        } else {
            if (gamePanel != null) gamePanel.cancel();
            uiHandler.removeCallbacks(pollStartup);
            cancelFade();
            stopControlOverlay();
            stopFrameRates();
        }
    }

    @Override
    protected void onPause() {
        resumed = false;
        if (external != null) external.pause();
        if (thermal != null) thermal.stop();
        if (performance != null) performance.pause();

        syncWindowRefreshRate();
        pauseOverlays();
        nativeSurfacePaused();
        super.onPause();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (!isChangingConfigurations() && getIntent().hasExtra(LAUNCH_REQUEST)) {
            nativeBackgroundState(true);
            nativeTrimMemory(false);
        }
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (!getIntent().hasExtra(LAUNCH_REQUEST)) return;
        if (level == TRIM_MEMORY_UI_HIDDEN || level == TRIM_MEMORY_BACKGROUND) {
            nativeBackgroundState(true);
            nativeTrimMemory(false);
        } else if (level >= TRIM_MEMORY_RUNNING_LOW) {
            nativeTrimMemory(true);
        }
    }

    @Override
    public void onDisplayAdded(int displayId) {
        onDisplayChanged(displayId);
    }

    @Override
    public void onDisplayRemoved(int displayId) {
        onDisplayChanged(displayId);
    }

    @Override
    public void onDisplayChanged(int displayId) {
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

        if (targetModeId != appliedPreferredModeId ||
                Math.abs(targetRate - appliedPreferredRefreshRate) >= 0.01f) {
            WindowManager.LayoutParams attributes = getWindow().getAttributes();
            attributes.preferredDisplayModeId = targetModeId;
            attributes.preferredRefreshRate = targetRate;
            getWindow().setAttributes(attributes);
            appliedPreferredModeId = targetModeId;
            appliedPreferredRefreshRate = targetRate;
        }

        syncOverlayRefreshRates(appliedPreferredModeId, appliedPreferredRefreshRate);
    }

    private void applyOverlayRefreshRate(View view, int modeId, float rate) {
        if (view == null) return;

        View root = view.getRootView();
        if (root == null || !(root.getLayoutParams() instanceof WindowManager.LayoutParams)) return;

        WindowManager.LayoutParams params = (WindowManager.LayoutParams) root.getLayoutParams();
        if (params.preferredDisplayModeId == modeId &&
                Math.abs(params.preferredRefreshRate - rate) < 0.01f) {
            return;
        }

        params.preferredDisplayModeId = modeId;
        params.preferredRefreshRate = rate;

        try {
            getWindowManager().updateViewLayout(root, params);
        } catch (IllegalArgumentException ignored) {
        }
    }

    private void syncOverlayRefreshRates(int modeId, float rate) {
        applyOverlayRefreshRate(startupPanel, modeId, rate);
        applyOverlayRefreshRate(controlOverlay, modeId, rate);

        if (settingsWindow != null) {
            applyOverlayRefreshRate(settingsWindow.getContentView(), modeId, rate);
        }
    }

    private void publishDisplayModes(
            int displayId, int rotation, int refreshMilliHz, int[] modes, int activeModeId) {
        if (displayId == publishedDisplayId && rotation == publishedRotation &&
                refreshMilliHz == publishedRefreshMilliHz &&
                activeModeId == publishedActiveModeId && Arrays.equals(publishedModes, modes)) {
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
        if (!resumed || !hasWindowFocus() || !decor.isAttachedToWindow() || isFinishing() ||
                isDestroyed())
            return;

        // Preserve the panel and its undo history until the user actually closes it.
        // A temporary game Surface loss can outlast onResume or window focus.
        if (gamePanel != null) {
            if (surfaceLive) gamePanel.resumeSettings();
            return;
        }

        if (startupFinished || !getIntent().hasExtra(LAUNCH_REQUEST)) {
            showProbeDebugButton();
            refreshControlOverlay();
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
                panel.fadeOut(() -> confirmGameFrame(panel, stage));
            }

            return;
        }

        if (startupPanel == null) showStartup(decor);
        if (startupPanel == null) return;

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
        window.preferredDisplayModeId = appliedPreferredModeId;
        window.preferredRefreshRate = appliedPreferredRefreshRate;

        // Sub-windows have their own cutout policy and insets.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            window.setFitInsetsTypes(0);
        } else {
            window.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }

        try {
            getWindowManager().addView(panel, window);
            startupPanel = panel;
        } catch (WindowManager.BadTokenException ignored) {
            panel.close();
            uiHandler.postDelayed(pollStartup, STARTUP_POLL_MS);
        }
    }

    private void cancelFade() {
        StartupPanel panel = fadingPanel;
        fadingPanel = null;
        if (panel != null) panel.cancelFade();
    }

    private void dismissStartup() {
        cancelFade();

        if (startupPanel != null) {
            StartupPanel panel = startupPanel;
            startupPanel = null;
            panel.close();
            try {
                getWindowManager().removeViewImmediate(panel);
            } catch (IllegalArgumentException ignored) {
            }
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
                    Log.w("BambooGame", "Unable to notify the launcher of the first game frame",
                            error);
                }
            }

            fadingPanel = null;
            finishStartup();
        } else {
            // A replacement Surface has to submit its own game frame.
            cancelFade();
            if (startupPanel == null) showStartup(getWindow().getDecorView());
            if (startupPanel == null) return;

            startupPanel.awaitSurface();
            uiHandler.postDelayed(pollStartup, STARTUP_POLL_MS);
        }
    }

    private void finishStartup() {
        startupFinished = true;
        if (performance != null) performance.startupFinished(nativeGameScene());

        dismissStartup();

        if (resumed && hasWindowFocus() && !isFinishing() && !isDestroyed()) {
            refreshControlOverlay();
            showProbeDebugButton();
            refreshFrameRates();
        }
    }

    private void clearOverlays() {
        pauseOverlays();
        if (settingsWindow != null) settingsWindow.dismiss();
    }

    private void pauseOverlays() {
        if (gamePanel != null) gamePanel.suspendSettings();
        if (textInput != null) textInput.cancel();

        uiHandler.removeCallbacks(pollStartup);
        dismissStartup();

        stopControlOverlay();
        stopFrameRates();

        if (debugButton != null) {
            debugButton.dismiss();
            debugButton = null;
        }
    }

    GameInputKeys.Settings inputSettings() {
        return external.settings;
    }

    boolean gyroAvailable() {
        return gyroscope != null && gyroscope.available();
    }

    boolean gyroEnabled() {
        return gyroscope != null && gyroscope.enabled();
    }

    int gyroSensitivity() {
        return gyroscope == null ? 100 : gyroscope.sensitivity();
    }

    void setGyroEnabled(boolean enabled) {
        if (gyroscope != null) gyroscope.setEnabled(enabled);
    }

    void setGyroSensitivity(int percent) {
        if (gyroscope != null) gyroscope.setSensitivity(percent);
    }

    long gyroSession() {
        boolean foreground = resumed && surfaceLive && startupFinished && hasWindowFocus()
                && !isFinishing() && !isDestroyed() && publishedDisplayId != Display.INVALID_DISPLAY;
        boolean blocked = settingsWindow != null || (textInput != null && textInput.blocksGyro());
        return GyroLook.session(controlSession, nativePadSession(),
                nativeGameScene() == GamePerformanceManager.WORLD, foreground, blocked);
    }

    int gyroRotation() {
        return publishedRotation;
    }

    void gyroLook(long session, double dx, double dy) {
        // The native queue also rejects a capture/session change racing this callback.
        nativePadLook(session, dx, dy);
    }

    private void refreshControlOverlay() {
        uiHandler.removeCallbacks(pollControlOverlay);
        View decor = getWindow().getDecorView();
        if (!getIntent().hasExtra(LAUNCH_REQUEST) || !startupFinished || !surfaceLive || !resumed ||
                !hasWindowFocus() || !decor.isAttachedToWindow() || isFinishing() ||
                isDestroyed()) {
            dismissControlOverlay();
            return;
        }

        // Reuse the existing UI tick. Reading the latest snapshot also covers
        // scene changes made while the Surface or the Activity was paused.
        if (performance != null) performance.sceneChanged(nativeGameScene());

        long session = nativePadSession();
        boolean captured = (session & 1L) != 0;
        if (session != 0 && settingsWindow == null && textInput != null) {
            textInput.cursorChanged(captured);
        }
        boolean inputs = session != 0 && (textInput == null || !textInput.isOpen());
        if (settingsWindow != null || (!inputs && !hudOptions.enabled)) {
            dismissControlOverlay();
            uiHandler.postDelayed(pollControlOverlay, CONTROL_OVERLAY_POLL_MS);
            return;
        }
        if (!inputs) session = 0;

        if (controlOverlay != null && controlSession != session) {
            controlOverlay.releaseAllInputs();
        }

        external.session(session);
        controlSession = session;
        ensureControlOverlay(decor);
        // Retain a read-only HUD above the game while chat owns the IME. The entire
        // popup must pass through touches, including on the old button locations.
        if (livePanel != null && controlOverlayWindow.isTouchable() != inputs) {
            livePanel.showHudOnly(!inputs);
            controlOverlayWindow.setTouchable(inputs);
            controlOverlayWindow.update();
        }
        if (gyroscope != null) gyroscope.sync();

        if (controlOverlay != null) {
            controlOverlay.setCaptured(captured);
        }

        syncWindowRefreshRate();
        uiHandler.postDelayed(pollControlOverlay, CONTROL_OVERLAY_POLL_MS);
    }

    private void ensureControlOverlay(View decor) {
        if (settingsWindow != null || controlOverlayWindow != null
                || SystemClock.uptimeMillis() < retryPanelAt) return;

        String lang = getIntent().getStringExtra(STARTUP_LANGUAGE);
        boolean zh = lang == null || lang.startsWith("zh");

        if (controlProfile == null) {
            controlProfile = ControlProfile.defaultProfile(zh);
        }

        ControlOverlayView view = new ControlOverlayView(this);
        view.setProfile(controlProfile);
        view.setSettingsAction(() -> {
            if (controlOverlay == view) openGameSettings();
        });
        view.setInputAction(() -> {
            if (controlOverlay != view || settingsWindow != null || textInput == null
                    || !resumed || !hasWindowFocus() || !surfaceLive) return;

            view.releaseAllInputs();
            textInput.open();
            refreshControlOverlay();
        });

        // Cursor capture can change between overlay polls. Hit-test each new finger
        // against the live layer, without reassigning an existing drag to a new screen.
        view.setOnTouchListener((v, event) -> {
            int action = event.getActionMasked();
            boolean down = action == MotionEvent.ACTION_DOWN
                    || action == MotionEvent.ACTION_POINTER_DOWN;
            if (down && controlOverlay == view && nativePadSession() != controlSession) {
                refreshControlOverlay();
            }

            // Rechecking capture above may have changed this same popup to HUD-only.
            // Still allow an existing gesture to receive UP/CANCEL across a resize.
            return controlOverlay != view || livePanel == null || controlSession == 0
                    || (down && !livePanel.acceptsControls());
        });
        view.setSink(new ControlOverlayView.Sink() {
            @Override
            public void onPadKey(int binding, boolean pressed, boolean menuLayer) {
                nativePadInput(controlSession, binding, pressed, menuLayer);
            }

            @Override
            public void onPadLook(double dx, double dy) {
                if (controlSession != 0) {
                    nativePadLook(controlSession, dx, dy);
                }
            }

            @Override
            public void onMenuTouch(int phase, int pointerId, float x, float y,
                    long timeNs) {
                nativeMenuTouch(controlSession, phase, pointerId, x, y, timeNs);
            }

            @Override
            public boolean onWheel(android.view.MotionEvent event) {
                return external.mouse(event);
            }

            @Override
            public void onMenuMouse(int kind, float x, float y, int buttons) {
                nativeMenuMouse(controlSession, kind, x, y, buttons);
            }
        });
        // GPUI draws behind a single native input layer. The SurfaceView never forwards
        // these contacts to GPUI, so Minecraft receives each pad movement exactly once.
        FrameLayout root = new FrameLayout(this);
        root.setMotionEventSplittingEnabled(false);
        GamePanel panel = createPanel(view);
        if (panel == null) {
            view.setSink(null);
            retryPanelAt = SystemClock.uptimeMillis() + CONTROL_RETRY_MS;
            return;
        }
        // Keep the view measured for the initial native geometry snapshot.
        // Only a presented GPUI frame may expose it to new touch streams.
        view.setVisibility(View.INVISIBLE);
        root.addView(panel);
        root.addView(view);
        PopupWindow window = new PopupWindow(root,
                WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.MATCH_PARENT,
                false);
        window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        window.setAnimationStyle(0);
        window.setClippingEnabled(false);
        window.setInputMethodMode(PopupWindow.INPUT_METHOD_NEEDED);
        window.setTouchModal(false);
        window.setSplitTouchEnabled(true);

        window.setOnDismissListener(() -> {
            if (controlOverlayWindow == window) dismissControlOverlay();
        });
        try {
            window.showAtLocation(decor, Gravity.TOP | Gravity.START, 0, 0);
            livePanel = panel;
            if (frameRateHud != null) frameRateHud.publish(panel);
            controlOverlay = view;
            controlOverlayWindow = window;
            applyOverlayRefreshRate(view, appliedPreferredModeId, appliedPreferredRefreshRate);
        } catch (WindowManager.BadTokenException ignored) {
            panel.close();
            view.setSink(null);
            controlOverlay = null;
            controlOverlayWindow = null;
        }
    }

    // Called from the render thread. A late frame cannot enable a replacement surface.
    public void bambooGameFramePresented(long generation) {
        runOnUiThread(() -> {
            if (startupPanel != null) startupPanel.presented(generation);
            if (livePanel != null) livePanel.presented(generation);
            if (gamePanel != null) gamePanel.presented(generation);
        });
    }

    void panelFailed(GamePanel panel) {
        if (livePanel == panel) {
            retryPanelAt = SystemClock.uptimeMillis() + CONTROL_RETRY_MS;
            dismissControlOverlay();
        } else if (gamePanel == panel && settingsWindow != null) {
            settingsWindow.dismiss();
        } else if (startupPanel != null) {
            startupPanel.failed(panel);
        }
    }

    // The rendering probe's GameWindow has no GPUI input bridge.
    GamePanel currentPanel() {
        return gamePanel;
    }

    boolean acceptsPanelInput(GamePanel panel) {
        return panel == gamePanel && resumed && surfaceLive && panel.isShown()
                && hasWindowFocus() && !isFinishing();
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        // The popup has its own window. Never route the uncovered edge to the game.
        return gamePanel != null || super.dispatchTouchEvent(event);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        int code = event.getKeyCode();
        GamePanel panel = gamePanel;
        if ((panel != null || !panelKeys.isEmpty())
                && (!event.isSystem() || code == KeyEvent.KEYCODE_BACK)) {
            // A held key may repeat after its popup closed, even into the next popup.
            long key = ((long) event.getDeviceId() << 32) | (code & 0xffffffffL);
            boolean initial = event.getAction() == KeyEvent.ACTION_DOWN
                    && event.getRepeatCount() == 0;
            boolean up = event.getAction() == KeyEvent.ACTION_UP;
            if (initial) {
                if (panel != null) panelKeys.put(key, panel.session);
                else panelKeys.remove(key);
            }
            Long owner = up ? panelKeys.remove(key) : panelKeys.get(key);
            if (panel != null) {
                if (owner == null || owner != panel.session || !acceptsPanelInput(panel)) {
                    return true;
                }
                if (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_ESCAPE) {
                    if (up && !event.isCanceled()) onBackPressed();
                } else {
                    panel.key(event);
                }
                return true;
            }
            if (owner != null) return true;
        }
        return (external != null && external.button(event)) || super.dispatchKeyEvent(event);
    }

    @Override
    public boolean dispatchGenericMotionEvent(android.view.MotionEvent event) {
        if (settingsWindow != null) return true;
        if (external != null && (external.joystick(event) ||
                (event.isFromSource(android.view.InputDevice.SOURCE_MOUSE) &&
                    event.getActionMasked() == android.view.MotionEvent.ACTION_SCROLL &&
                    external.mouse(event))))
            return true;

        return super.dispatchGenericMotionEvent(event);
    }

    private void stopControlOverlay() {
        uiHandler.removeCallbacks(pollControlOverlay);
        dismissControlOverlay();
    }

    private void dismissControlOverlay() {
        if (gyroscope != null) gyroscope.stop();
        if (controlOverlay != null) {
            controlOverlay.setDisplaySink(null);
            controlOverlay.setSink(null);
            controlOverlay = null;
        }

        if (external != null) external.session(0);

        controlSession = 0;

        if (livePanel != null) {
            livePanel.close();
            livePanel = null;
        }
        if (controlOverlayWindow != null) {
            PopupWindow window = controlOverlayWindow;
            controlOverlayWindow = null;
            window.dismiss();
        }
    }

    // Called from the GPUI thread. A stale callback must never operate a later popup.
    public void bambooGameAction(long session, String action, int value, String data) {
        runOnUiThread(() -> {
            if ("controls_ready".equals(action)) {
                if (livePanel != null && livePanel.session == session) {
                    livePanel.controlsReady(value);
                }
                return;
            }
            GamePanel panel = gamePanel;
            if (panel == null || panel.session != session || isFinishing()) return;
            Context strings = StartupPanel.localizedContext(this, getIntent());
            try {
                switch (action) {
                    case "close":
                        settingsWindow.dismiss();
                        break;
                    case "profile":
                        controlProfile = ControlProfile.Profile.fromJson(
                                new org.json.JSONObject(data));
                        break;
                    case "sensitivity_failed":
                        android.widget.Toast.makeText(strings, R.string.game_sensitivity_failed,
                                android.widget.Toast.LENGTH_SHORT).show();
                        break;
                    case "gyro_enabled":
                        setGyroEnabled(value != 0);
                        break;
                    case "gyro_sensitivity":
                        setGyroSensitivity(value);
                        break;
                    case "hud":
                        if ((value & 63) == 0) return;
                        hudOptions.mask = value & 63;
                        hudOptions.enabled = (value & 64) != 0;
                        hudOptions.save();
                        break;
                    case "deadzone":
                    case "speed":
                    case "binding":
                        external.save(action, data, value);
                        break;
                    case "copy":
                        getSystemService(android.content.ClipboardManager.class).setPrimaryClip(
                                android.content.ClipData.newPlainText(
                                        strings.getString(R.string.game_device_info), data));
                        if (Build.VERSION.SDK_INT < 33) {
                            android.widget.Toast.makeText(strings, R.string.game_copied,
                                    android.widget.Toast.LENGTH_SHORT).show();
                        }
                        break;
                    case "tool":
                        settingsWindow.dismiss();
                        if (!resumed || !surfaceLive || !hasWindowFocus()) return;
                        long pad = nativePadSession();
                        if (pad == 0) return;
                        if (value != 0) {
                            nativeQuickKey(value);
                        } else if ((pad & 1L) != 0 && textInput != null) {
                            textInput.command(data);
                        } else {
                            android.widget.Toast.makeText(strings, R.string.game_world_only,
                                    android.widget.Toast.LENGTH_SHORT).show();
                        }
                        break;
                    default:
                        Log.w("BambooGame", "Unknown panel action " + action);
                }
            } catch (org.json.JSONException error) {
                Log.e("BambooGame", "Invalid live profile", error);
            }
        });
    }

    private GamePanel createPanel(ControlOverlayView controls) {
        File file = controlsFile();
        if (file == null) return null;
        try {
            return new GamePanel(this, controlProfile, hudOptions, file,
                    getIntent().getBooleanExtra(PROFILE_BOUND, false), chinese(),
                    getIntent().getBooleanExtra(REDUCE_MOTION, false), controls);
        } catch (org.json.JSONException | RuntimeException | UnsatisfiedLinkError error) {
            Log.e("BambooGame", "Cannot open GPUI panel", error);
            return null;
        }
    }

    private void openGameSettings() {
        View decor = getWindow().getDecorView();
        if (settingsWindow != null || !resumed || !surfaceLive || !hasWindowFocus()
                || !decor.isAttachedToWindow() || isFinishing() || isDestroyed()) return;

        // The embedded host has a single primary window. Wait for the old surface to
        // detach before publishing another session, including a failed popup attempt.
        stopControlOverlay();
        GamePanel panel = createPanel(null);
        if (panel == null) {
            refreshControlOverlay();
            return;
        }

        // A focusable window makes GLFW pause Minecraft before a tool can run.
        PopupWindow popup = new PopupWindow(panel, ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT, false);
        // Keep game focus, but let the system IME draw and receive taps above the panel.
        popup.setInputMethodMode(PopupWindow.INPUT_METHOD_NEEDED);
        popup.setAnimationStyle(0);
        popup.setClippingEnabled(false);
        popup.setSplitTouchEnabled(false);
        popup.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        popup.setOnDismissListener(() -> {
            if (gamePanel != panel) return;
            settingsWindow = null;
            gamePanel = null;
            panel.close();
            nativePanelActive(false);
            hideSystemBars();
            refreshStartup();
        });
        try {
            if (textInput != null) textInput.cancel();
            popup.showAtLocation(decor, Gravity.TOP | Gravity.START, 0, 0);
            settingsWindow = popup;
            gamePanel = panel;
            nativePanelActive(true);
            applyOverlayRefreshRate(panel, appliedPreferredModeId, appliedPreferredRefreshRate);
            stopFrameRates();
        } catch (WindowManager.BadTokenException ignored) {
            panel.close();
            refreshControlOverlay();
        }
    }

    private boolean chinese() {
        String language = getIntent().getStringExtra(STARTUP_LANGUAGE);
        return language == null || language.startsWith("zh");
    }

    private File controlsFile() {
        String path = getIntent().getStringExtra(TOUCH_CONTROLS_FILE);
        return path == null || path.isEmpty() ? null : new File(path);
    }

    void publishHud(FrameRateHud source) {
        if (frameRateHud == source) source.publish(livePanel);
    }

    private void refreshFrameRates() {
        View decor = getWindow().getDecorView();
        if (hudOptions == null || !hudOptions.enabled || settingsWindow != null ||
                !startupFinished || !surfaceLive || !resumed || !hasWindowFocus() ||
                !decor.isAttachedToWindow() || isFinishing() || isDestroyed()) {
            stopFrameRates();
            return;
        }

        if (frameRateHud == null) {
            frameRateHud = new FrameRateHud(this, hudOptions);
            nativeShowFrameRates(hudOptions.needsFrames());
            frameRateHud.publish(livePanel);
        } else {
            frameRateHud.update(hudOptions.needsFrames()
                    ? nativeFrameRates(nativeGameScene() == GamePerformanceManager.WORLD) : -1L);
        }

        syncWindowRefreshRate();
        uiHandler.removeCallbacks(pollFrameRates);
        uiHandler.postDelayed(pollFrameRates, FRAME_RATE_POLL_MS);
    }

    private void stopFrameRates() {
        uiHandler.removeCallbacks(pollFrameRates);

        if (frameRateHud != null) {
            nativeShowFrameRates(false);
            frameRateHud = null;
        }
    }

    private void showProbeDebugButton() {
        if (getIntent().hasExtra(LAUNCH_REQUEST) || debugButton != null || isFinishing() ||
                getPackageName().equals("com.eurya0x13.bamboo.launcher.ballgame")) {
            return;
        }

        Context strings = StartupPanel.localizedContext(this, getIntent());
        int size = Math.round(48 * getResources().getDisplayMetrics().density);
        int inset = Math.round(12 * getResources().getDisplayMetrics().density);
        Button debug = gameButton(strings.getString(R.string.game_debug_key),
                strings.getString(R.string.game_debug_hud));

        debug.setOnClickListener(v -> nativeQuickKey(ControlProfile.KEY_F3));
        debugButton = new PopupWindow(debug, size, size, false);
        debugButton.setAnimationStyle(0);

        try {
            debugButton.showAtLocation(getWindow().getDecorView(), Gravity.TOP | Gravity.END, inset,
                    inset);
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
                controller.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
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
