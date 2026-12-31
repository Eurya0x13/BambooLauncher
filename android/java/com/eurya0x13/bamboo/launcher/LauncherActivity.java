package com.eurya0x13.bamboo.launcher;

import android.app.ActivityManager;
import android.content.BroadcastReceiver;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.util.AtomicFile;
import android.util.Log;
import android.view.DisplayCutout;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.SurfaceHolder;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import java.io.DataInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.OutputStream;

import dev.gpui.mobile.GpuiInputActivity;
import dev.bamboo.game.GameActivity;
import dev.bamboo.game.LayoutEditorActivity;

public final class LauncherActivity extends GpuiInputActivity {
    // Native completion can arrive after an Activity is recreated in the same process.
    private static long nextLauncherSurface;
    private long launcherSurface;
    private boolean waitingForLauncherFrame = true;
    private boolean hasShownLauncherFrame;
    private volatile boolean resumed;
    private final IslandMotion islandMotion = new IslandMotion();
    private boolean islandVisible;
    private boolean screenOff;
    private View launcherCover;
    private volatile long gameId;
    private final BroadcastReceiver screenPower = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            screenOff = Intent.ACTION_SCREEN_OFF.equals(intent.getAction());
            updateIslandMotion();
        }
    };
    private final BroadcastReceiver gameFinished = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            completeGame(intent.getLongExtra(GameActivity.GAME_ID, 0),
                    intent.getIntExtra(GameActivity.GAME_RESULT, RESULT_CANCELED));
        }
    };
    private int[] startupColors;
    private boolean reduceMotion;
    private float startupPadding;
    private float startupTrackHeight;
    private boolean lightNavigationBar;
    private boolean canHandleBack;
    private Runnable invalidateBack = () -> {};
    private Object backCallback;
    private boolean backCallbackRegistered;

    private static native void nativeDisplayCutout(int left, int top, int right, int bottom,
            int leftStart, int leftEnd, int rightStart, int rightEnd,
            int waterfallLeft, int waterfallRight, int imeBottom);

    private static native void nativeGameResult(long id, int result);

    private static native void nativeLauncherSurfaceCreated(long surface);

    private static native void nativeBack();

    private static native void nativeBackGesture(int phase, float x, float y, float progress,
            boolean fromRight);

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (state == null) handleAction(getIntent());

        configureSystemBars();

        if (state != null) {
            gameId = state.getLong("bambooGameId");
        }

        IntentFilter screen = new IntentFilter(Intent.ACTION_SCREEN_OFF);
        screen.addAction(Intent.ACTION_SCREEN_ON);
        registerReceiver(screenPower, screen);

        IntentFilter finished = new IntentFilter(GameActivity.GAME_FINISHED);
        String permission = "com.eurya0x13.bamboo.launcher.INTERNAL";
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(gameFinished, finished, permission, null,
                    Context.RECEIVER_NOT_EXPORTED);
        } else {
            registerReceiver(gameFinished, finished, permission, null);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedCallback callback = Build.VERSION.SDK_INT >= 34
                    ? Api34.create(this) : this::handleBack;
            backCallback = callback;
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
            backCallbackRegistered = true;
        }

        View decor = getWindow().getDecorView();
        decor.setOnApplyWindowInsetsListener((view, insets) -> {
            DisplayCutout cutout = insets.getDisplayCutout();
            int safeLeft = cutout == null ? 0 : cutout.getSafeInsetLeft();
            int safeTop = cutout == null ? 0 : cutout.getSafeInsetTop();
            int safeRight = cutout == null ? 0 : cutout.getSafeInsetRight();
            int safeBottom = cutout == null ? 0 : cutout.getSafeInsetBottom();
            int leftStart = 0, leftEnd = 0, rightStart = 0, rightEnd = 0;
            int waterfallLeft = 0, waterfallRight = 0;

            if (cutout != null) {
                Rect left = cutout.getBoundingRectLeft();
                Rect right = cutout.getBoundingRectRight();
                leftStart = left.top;
                leftEnd = left.bottom;
                rightStart = right.top;
                rightEnd = right.bottom;

                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    Insets waterfall = cutout.getWaterfallInsets();
                    waterfallLeft = waterfall.left;
                    waterfallRight = waterfall.right;
                }
            }

            int navLeft = 0, navRight = 0, navBottom = 0;
            int imeBottom = 0;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                imeBottom = insets.getInsets(WindowInsets.Type.ime()).bottom;
                Insets nav = insets.getInsets(WindowInsets.Type.navigationBars());
                navLeft = nav.left;
                navRight = nav.right;
                navBottom = nav.bottom;
            } else {
                @SuppressWarnings("deprecation")
                int sysLeft = insets.getSystemWindowInsetLeft();
                @SuppressWarnings("deprecation")
                int sysRight = insets.getSystemWindowInsetRight();
                @SuppressWarnings("deprecation")
                int sysBottom = insets.getSystemWindowInsetBottom();

                navLeft = sysLeft;
                navRight = sysRight;
                @SuppressWarnings("deprecation")
                int stableBottom = insets.getStableInsetBottom();
                navBottom = Math.min(sysBottom, stableBottom);
                if (sysBottom > stableBottom) imeBottom = sysBottom;
            }

            nativeDisplayCutout(
                    Math.max(safeLeft, navLeft), safeTop,
                    Math.max(safeRight, navRight), Math.max(safeBottom, navBottom),
                    leftStart, leftEnd, rightStart, rightEnd,
                    Math.max(waterfallLeft, navLeft), Math.max(waterfallRight, navRight),
                    imeBottom);

            return view.onApplyWindowInsets(insets);
        });
        decor.requestApplyInsets();

        ConnectivityManager connectivity = getSystemService(ConnectivityManager.class);
        Network active = connectivity == null ? null : connectivity.getActiveNetwork();
        NetworkCapabilities capabilities = active == null ? null
                : connectivity.getNetworkCapabilities(active);
        boolean validated = capabilities != null
                && capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);

        Log.i("BambooLauncher", "Android default network validated=" + validated);
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (!focused) invalidateBack.run();
        updateIslandMotion();

        if (focused) {
            configureSystemBars();
        }
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        handleBack();
    }

    private static final class Api34 {
        static OnBackInvokedCallback create(LauncherActivity owner) {
            PredictiveBack callback = owner.new PredictiveBack();
            owner.invalidateBack = callback::invalidate;
            return callback;
        }
    }

    // This class is loaded only after the Android 14 API check. Back events and
    // invalidation run on the Activity thread, never on GPUI's render thread.
    private final class PredictiveBack implements android.window.OnBackAnimationCallback {
        private static final int STARTED = 0;
        private static final int PROGRESSED = 1;
        private static final int COMMITTED = 2;
        private static final int CANCELLED = 3;

        private boolean started;
        private boolean preview;
        private boolean invalid;
        private float startX;
        private float startY;
        private boolean fromRight;

        @Override
        public void onBackStarted(android.window.BackEvent event) {
            invalidate();
            started = true;
            invalid = false;
            preview = canHandleBack;
            if (!preview) return;

            float density = getResources().getDisplayMetrics().density;
            startX = event.getTouchX() / density;
            startY = event.getTouchY() / density;
            fromRight = event.getSwipeEdge() == android.window.BackEvent.EDGE_RIGHT;
            nativeBackGesture(STARTED, startX, startY, event.getProgress(), fromRight);
        }

        @Override
        public void onBackProgressed(android.window.BackEvent event) {
            if (preview) {
                nativeBackGesture(PROGRESSED, startX, startY, event.getProgress(), fromRight);
            }
        }

        void invalidate() {
            if (!started) return;
            invalid = true;
            if (preview) {
                preview = false;
                nativeBackGesture(CANCELLED, startX, startY, 0f, fromRight);
            }
        }

        @Override
        public void onBackCancelled() {
            invalidate();
            started = false;
        }

        @Override
        public void onBackInvoked() {
            // Key and accessibility invocations need not have a preceding start.
            if (!started) {
                handleBack();
                return;
            }
            started = false;
            if (invalid) return;
            if (preview) {
                preview = false;
                nativeBackGesture(COMMITTED, startX, startY, 1f, fromRight);
            } else {
                handleBack();
            }
        }
    }

    // Values match bamboo_design::android::Haptic. Use performHapticFeedback
    // without override flags so both system and view preferences are respected.
    private static int hapticKind(int semantic) {
        switch (semantic) {
            case 0:
                return HapticFeedbackConstants.CLOCK_TICK;
            case 1:
                return Build.VERSION.SDK_INT >= 34 ? HapticFeedbackConstants.SEGMENT_TICK
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 2:
                return Build.VERSION.SDK_INT >= 34 ? HapticFeedbackConstants.TOGGLE_ON
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 3:
                return Build.VERSION.SDK_INT >= 34 ? HapticFeedbackConstants.TOGGLE_OFF
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 4:
                return HapticFeedbackConstants.LONG_PRESS;
            case 5:
                return Build.VERSION.SDK_INT >= 30 ? HapticFeedbackConstants.CONFIRM
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 6:
                return Build.VERSION.SDK_INT >= 30 ? HapticFeedbackConstants.REJECT
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 7:
                return Build.VERSION.SDK_INT >= 34
                        ? HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
                        : HapticFeedbackConstants.CLOCK_TICK;
            default:
                return -1;
        }
    }

    public void bambooHapticFeedback(int semantic) {
        int kind = hapticKind(semantic);
        if (kind < 0) return;
        runOnUiThread(() -> {
            if (resumed && hasWindowFocus() && !isFinishing() && !isDestroyed()) {
                getWindow().getDecorView().performHapticFeedback(kind);
            }
        });
    }

    @Override
    protected void onDestroy() {
        invalidateBack.run();
        resumed = false;
        islandMotion.stop();
        unregisterReceiver(screenPower);
        unregisterReceiver(gameFinished);
        hideLauncherCover();

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && backCallbackRegistered && backCallback != null) {
            getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(
                    (OnBackInvokedCallback) backCallback);
            backCallbackRegistered = false;
        }

        super.onDestroy();
    }

    public void bambooSetIslandVisible(boolean visible) {
        runOnUiThread(() -> {
            islandVisible = visible;
            updateIslandMotion();
        });
    }

    private void updateIslandMotion() {
        if (islandVisible && resumed && !screenOff && launcherSurface != 0
                && hasWindowFocus() && !isFinishing() && !isDestroyed()) {
            islandMotion.start(this);
        } else {
            islandMotion.stop();
        }
    }

    public void bambooSetCanHandleBack(boolean enabled) {
        runOnUiThread(() -> {
            if (canHandleBack == enabled) return;
            invalidateBack.run();
            canHandleBack = enabled;
        });
    }

    private void handleBack() {
        if (canHandleBack) {
            nativeBack();
            return;
        }

        // NativeActivity + GPUI runs one Application per process; always keep the task alive in
        // background rather than letting system Back finish() the Activity when launched from
        // another app or OEM task transitions.
        moveTaskToBack(true);
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
        updateIslandMotion();
        recoverGameResult();
        DownloadService.onVisible(this);
        showLauncherCover();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        handleAction(intent);
    }

    private static native void nativeShortcut(long token);

    private void handleAction(Intent intent) {
        DownloadService.handleResume(this, intent);

        if ("bamboo.launch.pinned".equals(intent.getAction())) {
            intent.setAction(null);
            long token = intent.getLongExtra("pin", 0);
            if (token != 0 && !bambooShortcutFolder(token).isEmpty()) nativeShortcut(token);
        }
    }

    public String bambooShortcutFolder(long token) {
        return getSharedPreferences("shortcuts", MODE_PRIVATE).getString(Long.toString(token), "");
    }

    public boolean bambooCanUpdate() {
        return (getApplicationInfo()
                .flags & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) == 0;
    }

    boolean canInstallNow() {
        return bambooCanUpdate() && resumed && gameId == 0 && !isFinishing() && !isDestroyed();
    }

    public int bambooInstallUpdate(String version, String hash) {
        return UpdateInstaller.install(this, version, hash);
    }

    public boolean bambooPin(String folder, String title) {
        android.content.pm.ShortcutManager manager =
                getSystemService(android.content.pm.ShortcutManager.class);
        if (manager == null || !manager.isRequestPinShortcutSupported()) return false;

        android.content.SharedPreferences prefs = getSharedPreferences("shortcuts", MODE_PRIVATE);
        long key = prefs.getLong("folder:" + folder, 0);

        if (key == 0) {
            key = java.util.UUID.randomUUID().getLeastSignificantBits();
            prefs.edit().putLong("folder:" + folder, key).putString(Long.toString(key), folder)
                    .apply();
        }

        Intent intent = new Intent(this, LauncherActivity.class).setAction("bamboo.launch.pinned")
                .putExtra("pin", key)
                .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        android.content.pm.ShortcutInfo shortcut = new android.content.pm.ShortcutInfo.Builder(this,
                "game-" + key).setIntent(intent).setShortLabel(title)
                .setIcon(android.graphics.drawable.Icon.createWithResource(this,
                    R.drawable.bamboo_launcher)).build();

        return manager.requestPinShortcut(shortcut, null);
    }

    public void bambooDownloads(int active, int paused) {
        runOnUiThread(() -> DownloadService.update(this, active, paused, resumed));
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        launcherSurface = ++nextLauncherSurface;
        waitingForLauncherFrame = true;

        // Set the generation before NativeActivity passes this surface to GPUI.
        nativeLauncherSurfaceCreated(launcherSurface);
        showLauncherCover();
        super.surfaceCreated(holder);
        updateIslandMotion();
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        launcherSurface = 0;
        islandMotion.stop();
        waitingForLauncherFrame = true;
        showLauncherCover();
        super.surfaceDestroyed(holder);
    }

    public void bambooLauncherFramePresented(long surface) {
        runOnUiThread(() -> {
            if (surface != launcherSurface || isDestroyed()) return;

            // Remove on the next display frame so the submitted buffer can be latched.
            getWindow().getDecorView().postOnAnimation(() -> {
                if (surface != launcherSurface || isDestroyed()) return;

                waitingForLauncherFrame = false;
                hasShownLauncherFrame = true;
                hideLauncherCover();
                Log.i("BambooLauncher", "Launcher first frame ready for surface " + surface);
            });
        });
    }

    // Called from the Rust export worker after the zip has been finalized.
    public String bambooPublishPackExport(String path) {
        ContentResolver resolver = getContentResolver();
        File source = new File(path);
        String folder = Environment.DIRECTORY_DOWNLOADS + "/BambooLauncher/";
        ContentValues values = new ContentValues();

        values.put(MediaStore.Downloads.DISPLAY_NAME, source.getName());
        boolean zip = source.getName().endsWith(".zip");
        String extension = zip ? ".zip" : ".mrpack";
        if (!source.getName().endsWith(extension)) return null;

        values.put(MediaStore.Downloads.MIME_TYPE,
                zip ? "application/zip" : "application/x-modrinth-modpack+zip");
        values.put(MediaStore.Downloads.RELATIVE_PATH, folder);
        values.put(MediaStore.Downloads.IS_PENDING, 1);
        Uri target = null;
        try {
            target = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values);
            if (target == null) throw new IOException("Cannot create download entry");

            try (FileInputStream input = new FileInputStream(source);
                 OutputStream output = resolver.openOutputStream(target, "w")) {
                if (output == null) throw new IOException("Cannot open download entry");

                byte[] buffer = new byte[64 * 1024];
                for (int read; (read = input.read(buffer)) != -1; ) {
                    output.write(buffer, 0, read);
                }
            }
            String filename;
            try (Cursor entry = resolver.query(target,
                    new String[]{MediaStore.Downloads.DISPLAY_NAME}, null, null, null)) {
                if (entry == null || !entry.moveToFirst())
                    throw new IOException("Cannot identify download entry");

                filename = entry.getString(0);

                if (filename == null || !filename.endsWith(extension)) {
                    throw new IOException("Download entry lost its extension");
                }
            }
            values.clear();
            values.put(MediaStore.Downloads.IS_PENDING, 0);

            if (resolver.update(target, values, null, null) != 1) {
                throw new IOException("Cannot publish download entry");
            }

            return folder + filename;
        } catch (IOException | RuntimeException error) {
            Log.w("BambooLauncher", "Publishing archive failed", error);

            if (target != null) {
                try {
                    resolver.delete(target, null, null);
                } catch (RuntimeException cleanup) {
                    Log.w("BambooLauncher", "Removing incomplete archive failed", cleanup);
                }
            }

            return null;
        }
    }

    private void showLauncherCover() {
        if (!resumed || !waitingForLauncherFrame || launcherCover != null || isFinishing()) return;

        // A cold launch shows the mark only once the native surface has been created.
        if (!hasShownLauncherFrame && launcherSurface == 0) return;

        View decor = getWindow().getDecorView();
        if (!decor.isAttachedToWindow() || decor.getWindowToken() == null) return;

        // NativeActivity owns the decor surface. Draw its cover in an attached window.
        View cover = new View(this);
        cover.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);

        if (hasShownLauncherFrame && startupColors != null) {
            cover.setBackgroundColor(startupColors[0]);
        } else {
            cover.setBackgroundResource(R.drawable.launcher_starting_content);
        }

        WindowManager.LayoutParams window = new WindowManager.LayoutParams(
                WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                        | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                        | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.OPAQUE);
        window.token = decor.getWindowToken();
        window.gravity = Gravity.FILL;
        window.setTitle("Bamboo Launcher Cover");
        window.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setFitInsetsTypes(0);
        }

        try {
            getWindowManager().addView(cover, window);
            launcherCover = cover;
        } catch (WindowManager.BadTokenException detached) {
            Log.d("BambooLauncher", "Launcher window detached before the cover could attach",
                    detached);
        }
    }

    private void hideLauncherCover() {
        if (launcherCover == null) return;

        View cover = launcherCover;
        launcherCover = null;
        try {
            getWindowManager().removeViewImmediate(cover);
        } catch (IllegalArgumentException ignored) {
        }
    }

    @SuppressWarnings("deprecation")
    private void configureSystemBars() {
        getWindow().setNavigationBarColor(Color.TRANSPARENT);

        getWindow().setNavigationBarContrastEnforced(false);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                controller.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                controller.hide(WindowInsets.Type.statusBars());
                controller.show(WindowInsets.Type.navigationBars());
                controller.setSystemBarsAppearance(
                        lightNavigationBar
                                ? WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS : 0,
                        WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
            }
        } else {
            View decor = getWindow().getDecorView();
            int flags = View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_FULLSCREEN;
            if (lightNavigationBar) flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;

            decor.setSystemUiVisibility(flags);
        }
    }

    private void updateNavigationBarLight(int backgroundColor) {
        boolean light = (Color.red(backgroundColor) * 299
                + Color.green(backgroundColor) * 587
                + Color.blue(backgroundColor) * 114) > 128000;

        if (lightNavigationBar != light) {
            lightNavigationBar = light;
            configureSystemBars();
        }
    }

    public void bambooSetStartupAppearance(int[] colors, float padding, float trackHeight,
            boolean reduced) {
        runOnUiThread(() -> {
            startupColors = colors;
            reduceMotion = reduced;
            startupPadding = padding;
            startupTrackHeight = trackHeight;

            if (colors != null && colors.length > 0) {
                updateNavigationBarLight(colors[0]);
            }
        });
    }

    private static final RoomConnection roomConnection = new RoomConnection();

    public String bambooRoomCommand(String operation, String code, String player) {
        return roomConnection.execute(getApplicationContext(), operation, code, player);
    }

    @SuppressWarnings("deprecation")
    public void bambooStartGame(long id, String request, String ready, String language,
            String layout, String controlsFile, String directory, int percent, boolean bound) {
        runOnUiThread(() -> {
            if (gameId != 0 || isFinishing() || isDestroyed()) {
                nativeGameResult(id, RESULT_FIRST_USER + 1);
                return;
            }

            ActivityManager.AppTask existing = gameTask();
            if (existing != null) {
                try {
                    existing.moveToFront();
                } catch (RuntimeException error) {
                    Log.w("BambooLauncher", "Cannot reopen the game task", error);
                }
                nativeGameResult(id, RESULT_FIRST_USER + 1);
                return;
            }

            gameId = id;

            try {
                Intent intent = new Intent(this, GameActivity.class);
                new AtomicFile(new File(getFilesDir(), GameActivity.RESULT_FILE)).delete();
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK);
                intent.putExtra(GameActivity.GAME_ID, id);
                intent.putExtra(GameActivity.LAUNCH_REQUEST, request);
                intent.putExtra(GameActivity.STARTUP_READY_FILE, ready);
                intent.putExtra(GameActivity.STARTUP_LANGUAGE, language);
                intent.putExtra(GameActivity.TOUCH_LAYOUT, layout);
                intent.putExtra(GameActivity.DIRECTORY, directory);
                intent.putExtra(GameActivity.RENDER_PERCENT, percent);
                intent.putExtra(GameActivity.PROFILE_BOUND, bound);
                intent.putExtra(GameActivity.REDUCE_MOTION, reduceMotion);

                if (controlsFile != null && !controlsFile.isEmpty()) {
                    intent.putExtra(GameActivity.TOUCH_CONTROLS_FILE, controlsFile);
                }

                if (startupColors != null) {
                    intent.putExtra(GameActivity.STARTUP_COLORS, startupColors);
                    intent.putExtra(GameActivity.STARTUP_PADDING, startupPadding);
                    intent.putExtra(GameActivity.STARTUP_TRACK_HEIGHT, startupTrackHeight);
                }

                startActivity(intent);
            } catch (RuntimeException error) {
                Log.e("BambooLauncher", "Unable to open the game activity", error);
                gameId = 0;
                nativeGameResult(id, RESULT_FIRST_USER + 1);
            }
        });
    }

    public void bambooOpenLayoutEditor(String controlsFile, String language) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) return;
            try {
                Intent intent = new Intent(this, LayoutEditorActivity.class);
                intent.putExtra(LayoutEditorActivity.EXTRA_CONTROLS_FILE, controlsFile);
                intent.putExtra(LayoutEditorActivity.EXTRA_LANGUAGE, language);
                intent.putExtra(GameActivity.STARTUP_COLORS, startupColors);
                startActivity(intent);
            } catch (RuntimeException error) {
                Log.e("BambooLauncher", "Unable to open the touch layout editor", error);
            }
        });
    }

    @Override
    protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putLong("bambooGameId", gameId);
    }

    private void completeGame(long id, int result) {
        if (id != 0 && id == gameId) {
            gameId = 0;
            new AtomicFile(new File(getFilesDir(), GameActivity.RESULT_FILE)).delete();
            nativeGameResult(id, result);
        }
    }

    private void recoverGameResult() {
        if (gameId == 0) return;

        AtomicFile file = new AtomicFile(new File(getFilesDir(), GameActivity.RESULT_FILE));
        try (DataInputStream input = new DataInputStream(file.openRead())) {
            long id = input.readLong();
            int result = input.readInt();
            if (id == gameId) {
                completeGame(id, result);
                return;
            }
        } catch (IOException ignored) {
        }

        if (gameTask() == null) completeGame(gameId, RESULT_CANCELED);
    }

    private ActivityManager.AppTask gameTask() {
        ActivityManager manager = getSystemService(ActivityManager.class);
        if (manager == null) return null;
        for (ActivityManager.AppTask task : manager.getAppTasks()) {
            ActivityManager.RecentTaskInfo info;
            try {
                info = task.getTaskInfo();
            } catch (IllegalArgumentException ignored) {
                continue;
            }
            if (info != null && info.numActivities > 0 && info.baseIntent != null
                    && info.baseIntent.getComponent() != null
                    && GameActivity.class.getName().equals(
                            info.baseIntent.getComponent().getClassName())) return task;
        }
        return null;
    }

    @Override
    protected void onPause() {
        invalidateBack.run();
        resumed = false;
        islandMotion.stop();
        hideLauncherCover();
        super.onPause();
    }
}
