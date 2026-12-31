package dev.bamboo.game;

import android.content.Context;
import android.content.SharedPreferences;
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
    final long session = NEXT.incrementAndGet();
    private final ControlOverlayView controls;
    private final float[] contacts = new float[32 * 3];
    private boolean attached;
    private boolean closed;
    private long generation;
    private boolean presented;
    private boolean published;
    private final Runnable attachTimeout = () -> {
        if (!closed && !ready()) ((GameActivity) getContext()).panelFailed(this);
    };
    private int count;
    Runnable releaseKeyboard;

    private static native boolean nativeOpen(GameActivity owner, String privateDir,
            long session, String options);
    private static native boolean nativeSurface(Surface surface, float density, long generation);
    private static native void nativeDetach();
    private static native void nativeDisplay(long session, float[] data);
    private static native void nativeTouch(int action, int index, long nanos,
            int count, float[] points);
    private static native void nativeInput(long session, int action, String data);
    private static native void nativeKey(int code, int action, int meta);

    GamePanel(GameActivity owner, ControlProfile.Profile profile, FrameRateHud.Options hud,
            File file, boolean bound, boolean zh, boolean reduce, ControlOverlayView controls)
            throws JSONException {
        super(owner);
        this.controls = controls;
        setZOrderOnTop(true);
        getHolder().setFormat(PixelFormat.TRANSLUCENT);
        getHolder().addCallback(this);
        JSONObject config = new JSONObject()
                .put("live", controls != null)
                .put("zh", zh).put("reduce", reduce).put("bound", bound)
                .put("file", file.getAbsolutePath()).put("profile", profile.toJson());
        if (controls == null) appendSettings(owner, config, zh, hud);
        if (!nativeOpen(owner, owner.getFilesDir().getAbsolutePath(), session, config.toString())) {
            throw new IllegalStateException("Cannot open GPUI game panel");
        }
    }

    private static void appendSettings(GameActivity owner, JSONObject config, boolean zh,
            FrameRateHud.Options hud) throws JSONException {
        SharedPreferences prefs = owner.getSharedPreferences(ExternalInput.PREFS,
                Context.MODE_PRIVATE);
        JSONArray buttons = new JSONArray();
        for (int key : GameInputKeys.BUTTONS) {
            String name = KeyEvent.keyCodeToString(key).replace("KEYCODE_", "")
                    .replace("BUTTON_", "");
            buttons.put(new JSONArray().put(key).put(name)
                    .put(prefs.getInt("button." + key, GameInputKeys.pad(key))));
        }
        JSONArray bindings = new JSONArray();
        for (ControlProfile.BindingChoice choice : ControlProfile.BINDING_CHOICES) {
            bindings.put(new JSONArray().put(choice.code).put(choice.display(zh)));
        }
        Display display = owner.getWindow().getDecorView().getDisplay();
        String screen = display == null ? "" : display.getMode().getPhysicalWidth() + " × "
                + display.getMode().getPhysicalHeight() + " · "
                + Math.round(display.getRefreshRate()) + " Hz";
        config.put("gyro_available", owner.gyroAvailable())
                .put("gyro_enabled", owner.gyroEnabled())
                .put("gyro_sensitivity", owner.gyroSensitivity())
                .put("enabled", hud.enabled).put("metrics", hud.mask)
                .put("buttons", buttons).put("bindings", bindings)
                .put("deadzone", prefs.getInt("deadzone", 18))
                .put("speed", prefs.getInt("speed", 100))
                .put("device", Build.MODEL).put("screen", screen)
                .put("system", "Android " + Build.VERSION.RELEASE + " · " + Build.SUPPORTED_ABIS[0]);
    }

    private void display(float[] snapshot) {
        // The overlay reuses its buffer. JNI copies it during this call.
        if (!attached || closed) return;
        nativeDisplay(session, snapshot);
        if (!published) {
            published = true;
            enableControls();
        }
    }

    private boolean ready() {
        return attached && presented && (controls == null || published);
    }

    void presented(long token) {
        if (closed || !attached || token != generation) return;
        presented = true;
        enableControls();
    }

    private void enableControls() {
        if (!ready()) return;
        removeCallbacks(attachTimeout);
        if (controls != null) controls.setVisibility(VISIBLE);
    }

    void back() {
        if (closed) return;
        cancel();
        nativeInput(session, 0, "");
    }

    void log(String content) {
        if (!closed) nativeInput(session, 1, content);
    }

    void close() {
        if (closed) return;
        closed = true;
        removeCallbacks(attachTimeout);
        getHolder().removeCallback(this);
        cancel();
        if (releaseKeyboard != null) releaseKeyboard.run();
        nativeInput(session, 3, "");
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
        if (closed || width <= 0 || height <= 0) return;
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
            removeCallbacks(attachTimeout);
            postDelayed(attachTimeout, ATTACH_TIMEOUT_MS);
        }
        if (controls != null) controls.setDisplaySink(this::display);
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        if (!attached) return;
        removeCallbacks(attachTimeout);
        if (controls != null) {
            controls.setVisibility(INVISIBLE);
            controls.setDisplaySink(null);
            controls.releaseAllInputs();
        }
        presented = false;
        published = false;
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
