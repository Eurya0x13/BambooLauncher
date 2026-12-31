package dev.bamboo.game;

import android.graphics.PixelFormat;
import android.os.Build;
import android.view.Display;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.util.concurrent.atomic.AtomicLong;

/** Owns the second Surface only. Never submit GPUI frames to Minecraft's native window. */
final class GamePanel extends SurfaceView implements SurfaceHolder.Callback {
    private static final AtomicLong NEXT = new AtomicLong();
    private static final long ATTACH_TIMEOUT_MS = 5000;
    private static final float[] NO_CONTROLS = new float[0];
    final long session = NEXT.incrementAndGet();
    private final ControlOverlayView controls;
    private final float[] contacts = new float[32 * 3];
    private boolean attached;
    private boolean closed;
    private long generation;
    private boolean presented;
    private boolean hudOnly;
    private int controlsEpoch;
    private boolean controlsDrawn;
    private boolean retryOnResume;
    private final Runnable attachTimeout = this::onAttachTimeout;
    private int count;
    final PanelKeyboard keyboard = new PanelKeyboard();

    private static native boolean nativeOpen(GameActivity owner, String privateDir,
            long session, String options);
    private static native boolean nativeSurface(Surface surface, float density, long generation);
    private static native void nativeDetach();
    private static native void nativeDisplay(long session, int epoch, float[] data);
    private static native void nativeTouch(int action, int index, long nanos,
            int count, float[] points);
    private static native void nativeStartup(long session, String snapshot);
    private static native void nativeInput(long session, int action);
    private static native void nativeKey(int code, int action, int meta);

    GamePanel(GameActivity owner, ControlProfile.Profile profile, FrameRateHud.Options hud,
            File file, boolean bound, boolean zh, boolean reduce, ControlOverlayView controls)
            throws JSONException {
        this(owner, controls, configuration(owner, profile, hud, file, bound, zh, reduce,
                controls));
    }

    private static JSONObject configuration(GameActivity owner, ControlProfile.Profile profile,
            FrameRateHud.Options hud, File file, boolean bound, boolean zh, boolean reduce,
            ControlOverlayView controls) throws JSONException {
        JSONObject config = new JSONObject()
                .put("live", controls != null)
                .put("zh", zh).put("reduce", reduce).put("bound", bound)
                .put("file", file.getAbsolutePath()).put("profile", profile.toJson());
        if (controls == null) appendSettings(owner, config, hud);
        return config;
    }

    GamePanel(GameActivity owner, ControlOverlayView controls, JSONObject config) {
        super(owner);
        this.controls = controls;
        setZOrderOnTop(true);
        getHolder().setFormat(PixelFormat.TRANSLUCENT);
        getHolder().addCallback(this);
        if (!nativeOpen(owner, owner.getFilesDir().getAbsolutePath(), session, config.toString())) {
            throw new IllegalStateException("Cannot open GPUI game panel");
        }
    }

    private static void appendSettings(GameActivity owner, JSONObject config,
            FrameRateHud.Options hud) throws JSONException {
        GameInputKeys.Settings input = owner.inputSettings();
        JSONArray buttons = new JSONArray();
        for (int i = 0; i < GameInputKeys.BUTTONS.length; i++) {
            int key = GameInputKeys.BUTTONS[i];
            String name = KeyEvent.keyCodeToString(key).replace("KEYCODE_", "")
                    .replace("BUTTON_", "");
            buttons.put(new JSONArray().put(key).put(name).put(input.binding(i)));
        }
        Display display = owner.getWindow().getDecorView().getDisplay();
        String screen = display == null ? "" : display.getMode().getPhysicalWidth() + " × "
                + display.getMode().getPhysicalHeight() + " · "
                + Math.round(display.getRefreshRate()) + " Hz";
        config.put("directory", owner.getIntent().getStringExtra(GameActivity.DIRECTORY))
                .put("gyro_available", owner.gyroAvailable())
                .put("gyro_enabled", owner.gyroEnabled())
                .put("gyro_sensitivity", owner.gyroSensitivity())
                .put("enabled", hud.enabled).put("metrics", hud.mask)
                .put("buttons", buttons)
                .put("deadzone", input.deadzone())
                .put("speed", input.speed())
                .put("device", Build.MODEL).put("screen", screen)
                .put("system", "Android " + Build.VERSION.RELEASE + " · " + Build.SUPPORTED_ABIS[0]);
    }

    private void display(float[] snapshot) {
        // The overlay reuses its buffer. JNI copies it during this call.
        if (attached && !closed && !hudOnly) nativeDisplay(session, controlsEpoch, snapshot);
    }

    private boolean ready() {
        return attached && presented && (controls == null || hudOnly || controlsDrawn);
    }

    boolean acceptsControls() {
        return !closed && !hudOnly && controls != null && ready();
    }

    void controlsReady(int epoch) {
        if (closed || !attached || hudOnly || controls == null || epoch != controlsEpoch) return;
        controlsDrawn = true;
        enableControls();
    }

    void presented(long token) {
        if (closed || !attached || token != generation) return;
        presented = true;
        enableControls();
    }

    private void enableControls() {
        if (!ready()) return;
        retryOnResume = false;
        removeCallbacks(attachTimeout);
        if (acceptsControls()) controls.setVisibility(VISIBLE);
    }

    void startup(JSONObject snapshot) {
        if (!closed) nativeStartup(session, snapshot.toString());
    }

    void showHudOnly(boolean only) {
        if (closed || controls == null || hudOnly == only) return;
        hudOnly = only;
        if (attached) bindControls();
    }

    // Publishing a pose is not proof that its buttons have been rendered.
    // Epoch zero clears the board without waking the hidden input view.
    private void bindControls() {
        controls.setVisibility(INVISIBLE);
        controlsDrawn = false;
        removeCallbacks(attachTimeout);
        if (hudOnly) {
            controls.setDisplaySink(null);
            nativeDisplay(session, 0, NO_CONTROLS);
        } else {
            controlsEpoch = controlsEpoch == Integer.MAX_VALUE ? 1 : controlsEpoch + 1;
            controls.setDisplaySink(this::display);
        }
        if (!ready()) postDelayed(attachTimeout, ATTACH_TIMEOUT_MS);
    }

    void back() {
        if (closed || !ready() || !((GameActivity) getContext()).acceptsPanelInput(this)) return;
        cancel();
        nativeInput(session, 0);
    }

    // Android destroys and recreates the SurfaceView's surface when visibility changes.
    // Keep the GPUI session alive, but never carry touches or IME ownership across a pause.
    void suspendSettings() {
        if (closed || getVisibility() != VISIBLE) return;
        cancel();
        removeCallbacks(attachTimeout);
        keyboard.detach();
        setVisibility(INVISIBLE);
    }

    void resumeSettings() {
        if (closed || getVisibility() == VISIBLE) return;
        setVisibility(VISIBLE);
        if (attached) keyboard.attach();
        retryOnResume = !ready();
        removeCallbacks(attachTimeout);
        if (retryOnResume) postDelayed(attachTimeout, ATTACH_TIMEOUT_MS);
    }

    private void onAttachTimeout() {
        if (closed || getVisibility() != VISIBLE || ready()) return;
        // A slow first frame after backgrounding must not discard an open editor.
        // Rebind only the display once, keeping the session and undo stack intact.
        if (retryOnResume) {
            retryOnResume = false;
            SurfaceHolder holder = getHolder();
            if (holder.getSurface().isValid()) {
                surfaceDestroyed(holder);
                bindSurface(holder);
            } else {
                postDelayed(attachTimeout, ATTACH_TIMEOUT_MS);
            }
            return;
        }
        ((GameActivity) getContext()).panelFailed(this);
    }

    void close() {
        if (closed) return;
        closed = true;
        removeCallbacks(attachTimeout);
        getHolder().removeCallback(this);
        cancel();
        keyboard.detach();
        nativeInput(session, 3);
        surfaceDestroyed(getHolder());
    }

    @Override protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        // A failed Surface allocation may never produce surfaceChanged.
        if (!closed && !attached) postDelayed(attachTimeout, ATTACH_TIMEOUT_MS);
    }

    @Override public void surfaceCreated(SurfaceHolder holder) {
        // The first surfaceChanged supplies the configured size and format.
    }

    @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        if (closed || getVisibility() != VISIBLE || width <= 0 || height <= 0) return;
        bindSurface(holder);
    }

    private void bindSurface(SurfaceHolder holder) {
        if (!attached) generation = NEXT.incrementAndGet();
        boolean accepted;
        try {
            float density = getResources().getDisplayMetrics().density;
            accepted = nativeSurface(holder.getSurface(), density, generation);
        } catch (RuntimeException | UnsatisfiedLinkError failure) {
            android.util.Log.e("BambooGame", "GPUI surface failed", failure);
            accepted = false;
        }
        if (!accepted) {
            surfaceDestroyed(holder);
            post(attachTimeout);
            return;
        }
        if (!attached) {
            // GPU initialization runs asynchronously. A returned ANativeWindow
            // alone does not mean the controls are visible.
            attached = true;
            if (getVisibility() == VISIBLE) keyboard.attach();
            if (controls == null) {
                removeCallbacks(attachTimeout);
                postDelayed(attachTimeout, ATTACH_TIMEOUT_MS);
            }
        }
        if (controls != null) bindControls();
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        if (!attached) return;
        keyboard.detach();
        removeCallbacks(attachTimeout);
        if (controls != null) {
            controls.setVisibility(INVISIBLE);
            controls.setDisplaySink(null);
            controls.releaseAllInputs();
        }
        presented = false;
        controlsDrawn = false;
        cancel();
        attached = false;
        nativeDetach();
    }

    void cancel() {
        if (count > 0) nativeTouch(MotionEvent.ACTION_CANCEL, 0, 0, count, contacts);
        count = 0;
    }

    void key(KeyEvent event) {
        if (ready() && !closed && event.getAction() != KeyEvent.ACTION_MULTIPLE) {
            nativeKey(event.getKeyCode(), event.getAction(), event.getMetaState());
        }
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        // In live mode the sibling ControlOverlayView is the sole touch recognizer.
        if (controls != null || !ready() || closed) return true;
        GameActivity owner = (GameActivity) getContext();
        if (!owner.acceptsPanelInput(this)) {
            cancel();
            return true;
        }
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) cancel();
        boolean rejected = Build.VERSION.SDK_INT >= 33
                && (event.getFlags() & MotionEvent.FLAG_CANCELED) != 0;
        if (action == MotionEvent.ACTION_CANCEL || event.getPointerCount() > 32
                || (action == MotionEvent.ACTION_UP && rejected)) {
            cancel();
            return true;
        }
        if (count == 0 && action != MotionEvent.ACTION_DOWN) return true;
        count = event.getPointerCount();
        int index = event.getActionIndex();
        int history = action == MotionEvent.ACTION_MOVE ? event.getHistorySize() : 0;
        for (int h = 0; h <= history; h++) {
            boolean last = h == history;
            for (int i = 0; i < count; i++) {
                contacts[i * 3] = event.getPointerId(i);
                contacts[i * 3 + 1] = last ? event.getX(i) : event.getHistoricalX(i, h);
                contacts[i * 3 + 2] = last ? event.getY(i) : event.getHistoricalY(i, h);
            }
            long time = last ? event.getEventTime() : event.getHistoricalEventTime(h);
            int phase = action == MotionEvent.ACTION_POINTER_UP && rejected ? -1 : action;
            nativeTouch(phase, index, time * 1000000L, count, contacts);
        }
        if (action == MotionEvent.ACTION_UP) count = 0;
        if (action == MotionEvent.ACTION_POINTER_UP) {
            count--;
            System.arraycopy(contacts, (index + 1) * 3, contacts, index * 3, (count - index) * 3);
        }
        return true;
    }
}
