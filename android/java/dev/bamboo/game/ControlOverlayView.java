package dev.bamboo.game;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.DashPathEffect;
import android.graphics.Insets;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.os.Build;
import android.util.SparseIntArray;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;

import java.util.ArrayList;
import java.util.List;

/**
 * Unified single-layer FPS multi-touch HUD, WYSIWYG layout editor canvas, and live test surface.
 * Replaces per-button PopupWindows with a zero-allocation per-pointer state machine.
 */
public final class ControlOverlayView extends View {
    public static final int MODE_PLAY = 0;
    public static final int MODE_EDIT = 1;
    public static final int MODE_TEST = 2;

    public static final int TOUCH_DOWN = 0;
    public static final int TOUCH_MOVE = 1;
    public static final int TOUCH_UP = 2;
    public static final int TOUCH_CANCEL = 3;

    public interface Sink {
        void onPadKey(int binding, boolean pressed, boolean menuLayer);

        void onPadLook(double dx, double dy);

        void onMenuTouch(int phase, int pointerId, float x, float y, long timeNs);

        boolean onWheel(MotionEvent event);

        void onMenuMouse(int kind, float x, float y, int buttons);
    }

    public interface EditorListener {
        void onWidgetSelected(int index);

        void onWidgetChanged(int index);

        void onDragging(boolean dragging);
    }

    private static final int MAX_POINTERS = 16;
    private static final int ROLE_NONE = 0;
    private static final int ROLE_JOYSTICK = 1;
    private static final int ROLE_BUTTON = 2;
    private static final int ROLE_BUTTON_LOOK = 3;
    private static final int ROLE_CAMERA = 4;
    private static final int ROLE_CAMERA_STANDBY = 5;
    private static final int ROLE_MENU_PASS = 6;
    private static final int ROLE_SWIPE_BUTTON = 7;

    // cos(67.5 deg) gives symmetric 45-degree cardinal and diagonal sectors.
    private static final float SECTOR_THRESHOLD = 0.38268343f;
    private static final float SNAP_DP = 4f;
    private static final float SPRINT_TARGET_RADII = 3f;
    private static final float SPRINT_TARGET_DP = 13f;
    private static final float SPRINT_HOLD_RADII = 1.30f;

    private ControlProfile.Profile profile;
    private Sink sink;
    private boolean mousePressed;
    private EditorListener editorListener;
    private Runnable settingsAction, inputAction;
    private final Path gear = new Path();

    void setInputAction(Runnable action) {
        inputAction = action;
    }

    void setSettingsAction(Runnable action) {
        settingsAction = action;
    }

    private boolean zh = true;
    private int mode = MODE_PLAY;
    private boolean captured = true;
    private boolean editMenuLayer = false;
    private boolean snapEnabled = true;
    private int editorAccent = 0xff8bd6b6;
    private int editorSurface = 0xff1c1c1c;
    private int editorText = 0xffe3e3e3;

    private float safeLeft, safeTop, safeRight, safeBottom;
    private float density;
    private final List<RectF> widgetRects = new ArrayList<>();
    private final int[] widgetPressed =
            new int[ControlProfile.MAX_WIDGETS + ControlProfile.Profile.HOST_BUTTONS];
    private final boolean[] widgetToggled =
            new boolean[ControlProfile.MAX_WIDGETS + ControlProfile.Profile.HOST_BUTTONS];
    private final SparseIntArray heldBindings = new SparseIntArray();

    // Per-pointer flat arrays (no allocation in onTouchEvent).
    private final int[] pId = new int[MAX_POINTERS];
    private final int[] pRole = new int[MAX_POINTERS];
    private final int[] pWidget = new int[MAX_POINTERS];
    private final float[] pDownX = new float[MAX_POINTERS];
    private final float[] pDownY = new float[MAX_POINTERS];
    private final float[] pLastX = new float[MAX_POINTERS];
    private final float[] pLastY = new float[MAX_POINTERS];
    private final long[] pDownTime = new long[MAX_POINTERS];
    private final long[] pLastTime = new long[MAX_POINTERS];
    private final boolean[] pDragged = new boolean[MAX_POINTERS];
    private final float[] pAccumDist = new float[MAX_POINTERS];

    // Joystick runtime state.
    private int joystickPointerSlot = -1;
    private int joystickWidgetIndex = -1;
    private float joyOriginX, joyOriginY, joyKnobX, joyKnobY, joyRadius;
    private boolean joyW, joyA, joyS, joyD;
    private float joyTargetY;
    private boolean joySprintHeld, joySprintArmed;
    private boolean walkPending;
    private final Runnable resumeWalk = () -> {
        if (!walkPending) return;

        walkPending = false;
        if (joystickPointerSlot < 0 || !isAttachedToWindow()) return;

        setJoystickKey('W', true, joyW);
        joyW = true;
    };

    // Test-mode live telemetry.
    private float testLookDx, testLookDy;
    private long testLookTimestamp;

    // Editor drag/resize state.
    private int selectedIndex = -1;
    private int editPointerId = MotionEvent.INVALID_POINTER_ID;
    private int editHandle = -1; // -1 none, 0 move, 1 TL, 2 TR, 3 BL, 4 BR
    private float editStartX, editStartY;
    private final RectF editStartRect = new RectF();
    private final RectF editWorkingRect = new RectF();
    private boolean editMoved;
    private float snapLineX = Float.NaN;
    private float snapLineY = Float.NaN;

    // Pre-allocated paints.
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint subTextPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private float[] gridPoints = new float[0];
    private final Paint gridPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint snapPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint hitboxPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint handlePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF tmpRect = new RectF();
    private final List<Rect> exclusionRects = new ArrayList<>();

    public ControlOverlayView(Context context) {
        super(context);
        density = context.getResources().getDisplayMetrics().density;

        for (int i = 0; i < MAX_POINTERS; i++) {
            pId[i] = MotionEvent.INVALID_POINTER_ID;
            pWidget[i] = -1;
        }

        setFocusable(false);
        setFocusableInTouchMode(false);

        strokePaint.setStyle(Paint.Style.STROKE);
        textPaint.setColor(0xffffffff);
        textPaint.setTextAlign(Paint.Align.CENTER);
        textPaint.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        subTextPaint.setColor(0xffd0e5d8);
        subTextPaint.setTextAlign(Paint.Align.CENTER);
        subTextPaint.setTextSize(10f * density);

        gridPaint.setColor(0x28ffffff);
        gridPaint.setStrokeWidth(Math.max(1f, density * 0.75f));
        gridPaint.setStyle(Paint.Style.STROKE);

        snapPaint.setColor(0xff5eead4);
        snapPaint.setStrokeWidth(Math.max(1.5f, density * 1.2f));
        snapPaint.setStyle(Paint.Style.STROKE);

        hitboxPaint.setColor(0xaa86efac);
        hitboxPaint.setStyle(Paint.Style.STROKE);
        hitboxPaint.setStrokeWidth(Math.max(1.2f, density));
        hitboxPaint.setPathEffect(new DashPathEffect(new float[]{6f * density, 4f * density}, 0));

        handlePaint.setColor(0xffffffff);
        handlePaint.setStyle(Paint.Style.FILL);

        for (int i = 0; i < 32; i++) {
            double angle = (i - 0.5) * Math.PI / 16;
            float radius = (i % 4 < 2 ? 11 : 8.5f) * density;
            float x = (float) Math.cos(angle) * radius, y = (float) Math.sin(angle) * radius;

            if (i == 0) {
                gear.moveTo(x, y);
            } else {
                gear.lineTo(x, y);
            }
        }

        gear.close();
        gear.addCircle(0, 0, 4f * density, Path.Direction.CCW);
    }

    public void setSink(Sink sink) {
        if (this.sink == sink) return;
        if (this.sink != null) {
            releaseAllInputs();
            if (mousePressed) this.sink.onMenuMouse(2, 0, 0, 0);
        }

        mousePressed = false;
        this.sink = sink;
    }

    public void setEditorListener(EditorListener listener) {
        this.editorListener = listener;
    }

    public void setLanguage(boolean zh) {
        this.zh = zh;
        invalidate();
    }

    public void setEditorColors(int accent, int border, int surface, int text) {
        editorSurface = surface;
        editorText = text;
        editorAccent = accent;
        snapPaint.setColor(accent);
        hitboxPaint.setColor(accent);
        hitboxPaint.setAlpha(170);
        handlePaint.setColor(accent);
        gridPaint.setColor(border);
        gridPaint.setAlpha(40);
    }

    public void setProfile(ControlProfile.Profile profile) {
        if (mode == MODE_EDIT) finishEditorDrag(false);

        releaseAllInputs();
        this.profile = profile;

        if (profile != null && selectedIndex >= profile.controlCount()) {
            selectedIndex = -1;
        }

        recomputeLayout();
        invalidate();
    }

    public ControlProfile.Profile getProfile() {
        return profile;
    }

    public void setMode(int newMode) {
        if (this.mode == newMode) return;
        if (mode == MODE_EDIT) finishEditorDrag(false);

        releaseAllInputs();
        this.mode = newMode;

        if (newMode != MODE_EDIT) {
            editPointerId = MotionEvent.INVALID_POINTER_ID;
            snapLineX = Float.NaN;
            snapLineY = Float.NaN;
        }

        recomputeLayout();
        invalidate();
    }

    public int getMode() {
        return mode;
    }

    public void setCaptured(boolean captured) {
        if (this.captured == captured) return;

        releaseAllInputs();
        this.captured = captured;
        recomputeLayout();
        invalidate();
    }

    public void setEditMenuLayer(boolean menuLayer) {
        if (this.editMenuLayer == menuLayer) return;
        if (mode == MODE_EDIT) finishEditorDrag(false);

        releaseAllInputs();
        this.editMenuLayer = menuLayer;
        setSelectedIndex(-1);
        recomputeLayout();
        invalidate();
    }

    public boolean isEditMenuLayer() {
        return editMenuLayer;
    }

    public void setSnapEnabled(boolean enabled) {
        this.snapEnabled = enabled;
        invalidate();
    }

    public int getSelectedIndex() {
        return selectedIndex;
    }

    public void setSelectedIndex(int index) {
        int next = (profile != null && index >= 0 && index < profile.controlCount()) ? index : -1;
        if (selectedIndex == next) return;
        if (mode == MODE_EDIT) finishEditorDrag(false);

        selectedIndex = next;
        updateSystemGestureExclusion();
        if (editorListener != null) editorListener.onWidgetSelected(selectedIndex);

        invalidate();
    }

    public void notifyWidgetsChanged() {
        recomputeLayout();
        invalidate();
    }

    boolean selectedOnRight() {
        return selectedIndex >= 0 && selectedIndex < widgetRects.size() &&
                widgetRects.get(selectedIndex)
                .centerX() >= (safeLeft + getWidth() - safeRight) * 0.5f;
    }

    boolean selectionUnderToolbar(float barHeight, int barWidth) {
        if (selectedIndex < 0 || selectedIndex >= widgetRects.size()) return false;

        RectF rect = widgetRects.get(selectedIndex);
        float margin = (getWidth() - barWidth) / 2f - 8f * density;

        return rect.top < safeTop + barHeight && rect.right >= margin &&
                rect.left <= getWidth() - margin;
    }

    // Scale about the visual center, preserving the opposite dimension for rectangular keys.
    void resizeSelected(float widthDp, float heightDp) {
        if (selectedIndex < 0 || selectedIndex >= widgetRects.size()) return;

        RectF rect = widgetRects.get(selectedIndex);
        float cx = rect.centerX(), cy = rect.centerY();
        float halfWidth = Math.min(widthDp * density, getWidth() - safeLeft - safeRight) / 2f;
        float halfHeight = Math.min(heightDp * density, getHeight() - safeTop - safeBottom) / 2f;

        rect.set(cx - halfWidth, cy - halfHeight, cx + halfWidth, cy + halfHeight);
        clampRectToSafeArea(rect);
        ControlProfile.updateFromRect(profile.controlAt(selectedIndex), rect, safeLeft, safeTop,
                safeRight, safeBottom, getWidth(), getHeight(), density);
        updateSystemGestureExclusion();
        invalidate();
    }

    public void nudgeSelected(float dxDp, float dyDp) {
        if (profile == null || selectedIndex < 0 || selectedIndex >= profile.controlCount()) return;

        ControlProfile.Widget w = profile.controlAt(selectedIndex);
        if (selectedIndex >= widgetRects.size()) return;

        RectF r = new RectF(widgetRects.get(selectedIndex));
        r.offset(dxDp * density, dyDp * density);
        clampRectToSafeArea(r);
        ControlProfile.updateFromRect(w, r, safeLeft, safeTop, safeRight, safeBottom,
                getWidth(), getHeight(), density);
        recomputeLayout();
        if (editorListener != null) editorListener.onWidgetChanged(selectedIndex);

        invalidate();
    }

    public void releaseAllInputs() {
        boolean menuLayer = !effectiveCaptured();
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pRole[i] == ROLE_MENU_PASS && sink != null && mode == MODE_PLAY) {
                sink.onMenuTouch(TOUCH_CANCEL, pId[i], pLastX[i], pLastY[i], pLastTime[i]);
            }

            pId[i] = MotionEvent.INVALID_POINTER_ID;
            pRole[i] = ROLE_NONE;
            pWidget[i] = -1;
            pDragged[i] = false;
            pAccumDist[i] = 0f;
        }

        joystickPointerSlot = -1;
        joystickWidgetIndex = -1;
        cancelWalkResume();
        joyW = joyA = joyS = joyD = false;
        joySprintArmed = false;
        joySprintHeld = false;

        for (int i = 0; i < widgetPressed.length; i++) {
            widgetPressed[i] = 0;
            widgetToggled[i] = false;
        }

        if (sink != null && mode == MODE_PLAY) {
            for (int i = 0; i < heldBindings.size(); i++) {
                int code = heldBindings.keyAt(i);
                if (heldBindings.valueAt(i) > 0) sink.onPadKey(code, false, menuLayer);
            }
        }

        heldBindings.clear();
        invalidate();
    }

    private boolean effectiveCaptured() {
        return mode == MODE_PLAY ? captured : !editMenuLayer;
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);

        if (mode == MODE_EDIT) {
            finishEditorDrag(false);
        } else {
            releaseAllInputs();
        }

        updateSafeInsets();
        recomputeLayout();
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        Insets safe = StartupPanel.controlInsets(insets);
        if (safeLeft != safe.left || safeTop != safe.top || safeRight != safe.right ||
                safeBottom != safe.bottom) {
            if (mode == MODE_EDIT) finishEditorDrag(false);

            // Transient system bars move the controls without ending the touch stream.
            // Keep each pointer's owner and the joystick origin until UP or CANCEL.
            updateSafeInsets(insets);
            recomputeLayout();
            invalidate();
        }

        return super.onApplyWindowInsets(insets);
    }

    private void updateSafeInsets() {
        updateSafeInsets(getRootWindowInsets());
    }

    private void updateSafeInsets(WindowInsets insets) {
        if (insets != null) {
            Insets safe = StartupPanel.controlInsets(insets);
            safeLeft = safe.left;
            safeTop = safe.top;
            safeRight = safe.right;
            safeBottom = safe.bottom;
        } else {
            safeLeft = safeTop = safeRight = safeBottom = 0f;
        }
    }

    private void recomputeLayout() {
        widgetRects.clear();
        if (profile == null || getWidth() <= 0 || getHeight() <= 0) return;
        for (int i = 0; i < profile.controlCount(); i++) {
            RectF r = new RectF();
            ControlProfile.computeRect(profile.controlAt(i),
                    safeLeft, safeTop, safeRight, safeBottom,
                    getWidth(), getHeight(), density, r);
            widgetRects.add(r);
        }

        updateSystemGestureExclusion();
    }

    private void updateSystemGestureExclusion() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || profile == null || getWidth() <= 0)
            return;

        exclusionRects.clear();
        boolean cap = effectiveCaptured();
        boolean active = (mode == MODE_EDIT && selectedIndex >= 0)
                || mode == MODE_TEST
                || (mode == MODE_PLAY && cap);

        if (active) {
            int edgeBand = Math.round(40f * density);
            int maxHeight = Math.round(200f * density);
            List<Rect> leftCandidates = new ArrayList<>();
            List<Rect> rightCandidates = new ArrayList<>();

            for (int i = 0; i < profile.controlCount() && i < widgetRects.size(); i++) {
                if (mode == MODE_EDIT && i != selectedIndex) continue;

                ControlProfile.Widget w = profile.controlAt(i);
                if (!w.visibleIn(cap, mode == MODE_EDIT || profile.look.menuAssistEnabled))
                    continue;

                RectF r = widgetRects.get(i);
                float pad = w.hitboxPad * density;
                int top = Math.max(0, Math.round(r.top - pad));
                int bottom = Math.min(getHeight(), Math.round(r.bottom + pad));

                if (bottom <= top) continue;
                if (r.left - pad <= safeLeft + edgeBand) {
                    leftCandidates.add(new Rect(0, top,
                            Math.min(getWidth(), Math.round(r.right + pad)), bottom));
                }

                if (r.right + pad >= getWidth() - safeRight - edgeBand) {
                    rightCandidates.add(new Rect(Math.max(0, Math.round(r.left - pad)), top,
                            getWidth(), bottom));
                }
            }

            addBudgetedEdgeExclusions(leftCandidates, maxHeight, exclusionRects);
            addBudgetedEdgeExclusions(rightCandidates, maxHeight, exclusionRects);
        }

        setSystemGestureExclusionRects(exclusionRects);
    }

    static void addBudgetedEdgeExclusions(List<Rect> candidates, int budgetPx, List<Rect> out) {
        if (candidates.isEmpty() || budgetPx <= 0) return;

        candidates.sort((a, b) -> Integer.compare(b.bottom, a.bottom));
        int remaining = budgetPx;
        for (Rect rect : candidates) {
            if (remaining <= 0) break;

            int height = rect.bottom - rect.top;
            if (height <= 0) continue;
            if (height <= remaining) {
                out.add(rect);
                remaining -= height;
            } else {
                out.add(new Rect(rect.left, rect.bottom - remaining, rect.right, rect.bottom));
                remaining = 0;
            }
        }
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if (mode == MODE_PLAY && sink != null && event.isFromSource(InputDevice.SOURCE_MOUSE)) {
            if (event.getActionMasked() == MotionEvent.ACTION_SCROLL) return sink.onWheel(event);
            if (event.getActionMasked() == MotionEvent.ACTION_HOVER_MOVE) {
                sink.onMenuMouse(0, event.getX(), event.getY(), event.getButtonState());
                return true;
            }
        }

        return super.onGenericMotionEvent(event);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (profile == null) return false;
        if (mode != MODE_PLAY && getParent() != null &&
                event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            getParent().requestDisallowInterceptTouchEvent(true);
        }

        if (mode == MODE_PLAY && sink != null && event.isFromSource(InputDevice.SOURCE_MOUSE)) {
            return handlePhysicalMouse(event);
        }

        if (mode == MODE_EDIT) {
            return handleEditorTouch(event);
        }

        return handlePlayTouch(event);
    }

    private boolean handlePhysicalMouse(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_CANCEL) {
            mousePressed = false;
            sink.onMenuMouse(2, event.getX(), event.getY(), 0);
            return true;
        }

        int buttons = event.getButtonState();
        if (action == MotionEvent.ACTION_UP) buttons = 0;
        if (buttons == 0 && action == MotionEvent.ACTION_DOWN) buttons = MotionEvent.BUTTON_PRIMARY;

        mousePressed = buttons != 0;
        sink.onMenuMouse(1, event.getX(), event.getY(), buttons);

        return true;
    }

    // Multi-touch input in play and test modes.

    private boolean handlePlayTouch(MotionEvent event) {
        int action = event.getActionMasked();
        long timeNs = event.getEventTime() * 1_000_000L;

        switch (action) {
            case MotionEvent.ACTION_DOWN:
                // A new stream can reuse an ID if the previous window lost
                // its final UP/CANCEL. Preserve deliberate toggles between taps.
                for (int id : pId) {
                    if (id != MotionEvent.INVALID_POINTER_ID) {
                        releaseAllInputs();
                        break;
                    }
                }
                // fall through
            case MotionEvent.ACTION_POINTER_DOWN: {
                int index = event.getActionIndex();
                handlePointerDown(event.getPointerId(index), event.getX(index), event.getY(index),
                        timeNs);
                break;
            }
            case MotionEvent.ACTION_MOVE: {
                int history = event.getHistorySize();
                int count = event.getPointerCount();

                for (int h = 0; h < history; h++) {
                    long hTime = event.getHistoricalEventTime(h) * 1_000_000L;
                    for (int i = 0; i < count; i++) {
                        handlePointerMove(event.getPointerId(i),
                                event.getHistoricalX(i, h), event.getHistoricalY(i, h), hTime);
                    }
                }

                for (int i = 0; i < count; i++) {
                    handlePointerMove(event.getPointerId(i), event.getX(i), event.getY(i), timeNs);
                }

                break;
            }
            case MotionEvent.ACTION_POINTER_UP:
            case MotionEvent.ACTION_UP: {
                int index = event.getActionIndex();
                boolean canceled = Build.VERSION.SDK_INT >= 33
                        && (event.getFlags() & MotionEvent.FLAG_CANCELED) != 0;
                int id = event.getPointerId(index);
                int slot = findSlot(id);

                if (!canceled && slot >= 0 && (pRole[slot] == ROLE_CAMERA
                        || pRole[slot] == ROLE_BUTTON_LOOK
                        || pRole[slot] == ROLE_SWIPE_BUTTON || pRole[slot] == ROLE_JOYSTICK)) {
                    handlePointerMove(id, event.getX(index), event.getY(index), timeNs);
                }

                handlePointerUp(id, event.getX(index), event.getY(index), timeNs, !canceled);
                break;
            }
            case MotionEvent.ACTION_CANCEL: {
                releaseAllInputs();
                break;
            }
        }

        if (mode == MODE_TEST) invalidate();

        return true;
    }

    private int findSlot(int pointerId) {
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pId[i] == pointerId) return i;
        }

        return -1;
    }

    private int allocateSlot(int pointerId) {
        int existing = findSlot(pointerId);
        if (existing >= 0) return existing;
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pId[i] == MotionEvent.INVALID_POINTER_ID) {
                pId[i] = pointerId;
                return i;
            }
        }

        return -1;
    }

    private void handlePointerDown(int pointerId, float x, float y, long timeNs) {
        int slot = allocateSlot(pointerId);
        if (slot < 0) return;

        pDownX[slot] = pLastX[slot] = x;
        pDownY[slot] = pLastY[slot] = y;
        pDownTime[slot] = pLastTime[slot] = timeNs;
        pDragged[slot] = false;
        pAccumDist[slot] = 0f;
        pWidget[slot] = -1;
        pRole[slot] = ROLE_NONE;

        boolean cap = effectiveCaptured();
        int hit = hitTestWidget(x, y, cap, false);

        if (hit >= 0) {
            ControlProfile.Widget w = profile.controlAt(hit);
            if (w.isJoystick()) {
                if (joystickPointerSlot < 0) {
                    assignJoystick(slot, hit, x, y);
                }

                return;
            }

            pWidget[slot] = hit;

            if (cap && w.dragLook) {
                assignCamera(slot, true);
            } else {
                pRole[slot] = swipeButton(w) ? ROLE_SWIPE_BUTTON : ROLE_BUTTON;
            }

            pressWidget(hit, !cap);

            return;
        }

        // Reject palm touches only on empty edges. Widgets there still receive input.
        float edgeGuard = profile.look.edgeGuardDp * density;
        if (cap && edgeGuard > 0f && (x < safeLeft + edgeGuard
                || x > getWidth() - safeRight - edgeGuard)) {
            return;
        }

        if (!cap) {
            for (int role : pRole) {
                if (role == ROLE_MENU_PASS) return;
            }

            pRole[slot] = ROLE_MENU_PASS;

            if (sink != null && mode == MODE_PLAY) {
                sink.onMenuTouch(TOUCH_DOWN, pointerId, x, y, timeNs);
            }

            return;
        }

        // The floating joystick owns unhandled touches on the left half so the left thumb
        // cannot take over the camera.
        int floatingJoy = findFloatingJoystickIndex();
        if (floatingJoy >= 0 && joystickPointerSlot < 0 && x < getWidth() * 0.48f) {
            assignJoystick(slot, floatingJoy, x, y);
            return;
        }

        // Prevent accidental left-half mis-taps from hijacking the camera.
        if (profile.look.leftZoneBlocksLook && x < getWidth() * 0.44f) {
            return;
        }

        assignCamera(slot, false);
    }

    private void assignCamera(int slot, boolean button) {
        if (findCameraSlot() < 0) {
            pRole[slot] = button ? ROLE_BUTTON_LOOK : ROLE_CAMERA;
        } else if (profile.look.cameraHandoff) {
            pRole[slot] = ROLE_CAMERA_STANDBY;
        } else if (button) {
            pRole[slot] = ROLE_BUTTON;
        }
    }

    private void handlePointerMove(int pointerId, float x, float y, long timeNs) {
        int slot = findSlot(pointerId);
        if (slot < 0) return;

        float dx = x - pLastX[slot];
        float dy = y - pLastY[slot];
        long dtNs = Math.max(1_000_000L, timeNs - pLastTime[slot]);

        pLastX[slot] = x;
        pLastY[slot] = y;
        pLastTime[slot] = timeNs;

        if (pRole[slot] == ROLE_BUTTON && pWidget[slot] >= profile.widgets.size()) {
            float mx = x - pDownX[slot], my = y - pDownY[slot];
            if (mx * mx + my * my > 64f * density * density) pDragged[slot] = true;
        }

        switch (pRole[slot]) {
            case ROLE_JOYSTICK:
                updateJoystick(x, y);
                break;
            case ROLE_CAMERA:
                emitLookDelta(slot, x, y, dx, dy, dtNs);
                break;
            case ROLE_CAMERA_STANDBY:
                // Keep tracking standby position so promotion on primary lift has zero jump.
                break;
            case ROLE_BUTTON_LOOK:
                emitLookDelta(slot, x, y, dx, dy, dtNs);
                break;
            case ROLE_SWIPE_BUTTON: {
                int current = pWidget[slot];
                int next = hitTestWidget(x, y, effectiveCaptured(), true);

                if (next != current) {
                    releaseWidget(current, false, !effectiveCaptured());
                    pWidget[slot] = next;
                    if (next >= 0) pressWidget(next, !effectiveCaptured());
                }

                break;
            }
            case ROLE_MENU_PASS:
                if (sink != null && mode == MODE_PLAY) {
                    sink.onMenuTouch(TOUCH_MOVE, pointerId, x, y, timeNs);
                }
                break;
        }
    }

    private void handlePointerUp(int pointerId, float x, float y, long timeNs, boolean completed) {
        int slot = findSlot(pointerId);
        if (slot < 0) return;

        int role = pRole[slot];
        int widgetIdx = pWidget[slot];
        boolean hostTap = role == ROLE_BUTTON && widgetIdx >= profile.widgets.size() && completed &&
                !pDragged[slot] && Math.hypot(x - pDownX[slot], y - pDownY[slot]) <= 8f * density;

        pId[slot] = MotionEvent.INVALID_POINTER_ID;
        pRole[slot] = ROLE_NONE;
        pWidget[slot] = -1;
        pDragged[slot] = false;
        pAccumDist[slot] = 0f;

        if (widgetIdx >= 0 && role != ROLE_JOYSTICK) {
            releaseWidget(widgetIdx, completed, !effectiveCaptured());

            if (hostTap && mode == MODE_PLAY && widgetPressed[widgetIdx] == 0) {
                Runnable action = profile.controlAt(widgetIdx) == profile.settings ? settingsAction
                        : inputAction;
                if (action != null) post(action);
            }
        }

        switch (role) {
            case ROLE_JOYSTICK:
                releaseJoystick(completed);
                break;
            case ROLE_CAMERA:
            case ROLE_BUTTON_LOOK:
                if (profile.look.cameraHandoff) {
                    int standby = findStandbyCameraSlot();
                    if (standby >= 0) {
                        pRole[standby] = pWidget[standby] >= 0 ? ROLE_BUTTON_LOOK : ROLE_CAMERA;
                        pDragged[standby] = true;
                    }
                }
                break;
            case ROLE_MENU_PASS:
                if (sink != null && mode == MODE_PLAY) {
                    sink.onMenuTouch(completed ? TOUCH_UP : TOUCH_CANCEL, pointerId, x, y, timeNs);
                }
                break;
        }
    }

    private void emitLookDelta(int slot, float x, float y, float dx, float dy, long dtNs) {
        if (!pDragged[slot]) {
            float totalDx = x - pDownX[slot];
            float totalDy = y - pDownY[slot];
            float slopPx = profile.look.slopDp * density;
            float distance = (float) Math.hypot(totalDx, totalDy);

            if (distance <= slopPx) return;

            pDragged[slot] = true;
            float remaining = (distance - slopPx) / distance;
            dx = totalDx * remaining;
            dy = totalDy * remaining;
        }

        if (dx == 0f && dy == 0f) return;

        float accel = 1.0f;
        if ("distance".equals(profile.look.accelMode)) {
            pAccumDist[slot] += (float) Math.hypot(dx, dy) / density;
            accel = 1.0f + Math.min(0.75f, pAccumDist[slot] / 260f);
        } else if ("speed".equals(profile.look.accelMode)) {
            float dtMs = Math.max(1f, dtNs / 1_000_000f);
            float speedDpMs = (float) Math.hypot(dx, dy) / (density * dtMs);
            accel = 1.0f + Math.min(1.0f, speedDpMs / 1.8f);
        }

        // Normalize to a 2.5-density baseline so sensitivity feels consistent across phones.
        float scale = (2.5f / Math.max(1f, density)) * accel;
        double outDx = dx * scale * profile.look.sensitivityX;
        double outDy = dy * scale * profile.look.sensitivityY * (profile.look.invertY ? -1.0 : 1.0);

        if (mode == MODE_TEST) {
            testLookDx = (float) outDx;
            testLookDy = (float) outDy;
            testLookTimestamp = System.currentTimeMillis();
            postInvalidateDelayed(250L);
        } else if (sink != null) {
            sink.onPadLook(outDx, outDy);
        }
    }

    private void assignJoystick(int slot, int widgetIndex, float x, float y) {
        ControlProfile.Widget w = profile.controlAt(widgetIndex);
        RectF r = widgetRects.get(widgetIndex);

        // A new touch takes over from auto-run, even on another joystick.
        if (joystickWidgetIndex >= 0) releaseJoystick(false);

        pRole[slot] = ROLE_JOYSTICK;
        pWidget[slot] = widgetIndex;
        joystickPointerSlot = slot;
        joystickWidgetIndex = widgetIndex;
        joyRadius = Math.min(r.width(), r.height()) * 0.5f;

        if (w.floating) {
            joyOriginX = Math.max(safeLeft + joyRadius,
                    Math.min(getWidth() - safeRight - joyRadius, x));
            joyOriginY = Math.max(safeTop + joyRadius,
                    Math.min(getHeight() - safeBottom - joyRadius, y));
        } else {
            joyOriginX = r.centerX();
            joyOriginY = r.centerY();
        }

        joyTargetY = w.sprintLock ? sprintTargetY(widgetIndex, joyOriginX, joyOriginY, joyRadius)
                : Float.NaN;
        widgetPressed[widgetIndex] = 1;
        updateJoystick(x, y);
    }

    // Solve once per gesture. The guide, highlight and release all use this same target.
    private float sprintTargetY(int index, float cx, float cy, float radius) {
        float targetRadius = SPRINT_TARGET_DP * density;
        float margin = targetRadius + 6f * density;
        float y = Math.max(cy - SPRINT_TARGET_RADII * radius, safeTop + margin);

        for (int i = 0; i < widgetRects.size(); i++) {
            if (i == index || !profile.controlAt(i).visibleIn(true, false)) continue;

            RectF other = widgetRects.get(i);
            if (other.top >= cy || other.right < cx - margin || other.left > cx + margin) continue;

            y = Math.max(y, other.bottom + margin);
        }

        // Never let a cramped floating origin turn ordinary forward movement into a lock.
        return cy - y >= 1.32f * radius + targetRadius ? y : Float.NaN;
    }

    private void updateJoystick(float x, float y) {
        if (joystickWidgetIndex < 0 || joystickWidgetIndex >= profile.controlCount()) return;

        ControlProfile.Widget w = profile.controlAt(joystickWidgetIndex);
        float dx = x - joyOriginX;
        float dy = y - joyOriginY;
        float mag = (float) Math.hypot(dx, dy);
        float maxKnob = joyRadius * 0.85f;

        if (mag > maxKnob && mag > 0f) {
            joyKnobX = joyOriginX + dx / mag * maxKnob;
            joyKnobY = joyOriginY + dy / mag * maxKnob;
        } else {
            joyKnobX = x;
            joyKnobY = y;
        }

        float norm = joyRadius > 0f ? mag / joyRadius : 0f;
        boolean nextW = false, nextA = false, nextS = false, nextD = false;

        if (norm >= w.deadzone && mag > 0f) {
            float nx = dx / mag;
            float ny = dy / mag;
            nextW = ny < -SECTOR_THRESHOLD;
            nextS = ny > SECTOR_THRESHOLD;
            nextA = nx < -SECTOR_THRESHOLD;
            nextD = nx > SECTOR_THRESHOLD;
        }

        // Leave room to walk at the rim. Sideways travel must not shorten the forward pull.
        boolean sprint = w.sprintLock && nextW && -dy >= joyRadius * SPRINT_HOLD_RADII;
        if (!nextW || sprint) {
            cancelWalkResume();
        } else if (joySprintHeld) {
            // Vanilla can keep sprinting after Ctrl is released. Let a 50 ms game tick
            // observe forward released before restoring only the joystick's W binding.
            walkPending = postDelayed(resumeWalk, 65L);
        }

        boolean forward = nextW && !walkPending;
        setJoystickKey('W', forward, joyW);
        joyW = forward;
        setJoystickKey('A', nextA, joyA);
        joyA = nextA;
        setJoystickKey('S', nextS, joyS);
        joyS = nextS;
        setJoystickKey('D', nextD, joyD);
        joyD = nextD;

        joySprintArmed = sprint && !Float.isNaN(joyTargetY) &&
                y <= joyTargetY + SPRINT_TARGET_DP * density && Math.abs(dx) <= joyRadius * 0.65f;

        if (joySprintHeld != sprint) {
            joySprintHeld = sprint;
            changeBinding(w.sprintBinding, sprint, false);
        }

        invalidate();
    }

    private void cancelWalkResume() {
        if (!walkPending) return;
        removeCallbacks(resumeWalk);
        walkPending = false;
    }

    private void releaseJoystick(boolean completed) {
        cancelWalkResume();
        int index = joystickWidgetIndex;
        joystickPointerSlot = -1;
        if (index < 0 || index >= profile.controlCount()) return;

        widgetPressed[index] = 0;
        boolean keepLock = completed && joySprintArmed;
        joySprintArmed = false;
        setJoystickKey('A', false, joyA);
        setJoystickKey('S', false, joyS);
        setJoystickKey('D', false, joyD);
        joyA = joyS = joyD = false;

        if (!keepLock) {
            setJoystickKey('W', false, joyW);
            joyW = false;
            if (joySprintHeld) changeBinding(profile.controlAt(index).sprintBinding, false, false);

            joySprintHeld = false;
            joystickWidgetIndex = -1;
        }

        invalidate();
    }

    private void setJoystickKey(int key, boolean next, boolean prev) {
        if (next != prev) changeBinding(key, next, false);
    }

    private void pressWidget(int index, boolean menuLayer) {
        if (index < 0 || index >= profile.controlCount()) return;

        ControlProfile.Widget w = profile.controlAt(index);
        int owners = ++widgetPressed[index];
        if (owners == 1) invalidate();
        if ("toggle".equals(w.trigger) && owners == 1) {
            widgetToggled[index] = !widgetToggled[index];
            changeBinding(w.binding, widgetToggled[index], menuLayer);
        } else if ("down".equals(w.trigger)) {
            changeBinding(w.binding, true, menuLayer);
            changeBinding(w.binding, false, menuLayer);
        } else if ("hold".equals(w.trigger)) {
            changeBinding(w.binding, true, menuLayer);
        }
    }

    private void releaseWidget(int index, boolean completed, boolean menuLayer) {
        if (index < 0 || index >= profile.controlCount()) return;

        ControlProfile.Widget w = profile.controlAt(index);
        if (widgetPressed[index] > 0) widgetPressed[index]--;
        if (widgetPressed[index] == 0) invalidate();
        if ("hold".equals(w.trigger)) {
            changeBinding(w.binding, false, menuLayer);
        } else if (completed && "up".equals(w.trigger)) {
            changeBinding(w.binding, true, menuLayer);
            changeBinding(w.binding, false, menuLayer);
        }
    }

    private void changeBinding(int code, boolean down, boolean menuLayer) {
        if (code == ControlProfile.BINDING_NONE) return;

        int prev = heldBindings.get(code, 0);
        if (down) {
            heldBindings.put(code, prev + 1);
            if (prev == 0 && sink != null && mode == MODE_PLAY)
                sink.onPadKey(code, true, menuLayer);
        } else if (prev > 1) {
            heldBindings.put(code, prev - 1);
        } else if (prev == 1) {
            heldBindings.delete(code);
            if (sink != null && mode == MODE_PLAY) sink.onPadKey(code, false, menuLayer);
        }
    }

    private static boolean swipeButton(ControlProfile.Widget widget) {
        return !widget.isJoystick() && widget.swipeThrough && "hold".equals(widget.trigger);
    }

    private int hitTestWidget(float x, float y, boolean captured, boolean swipeOnly) {
        int best = -1;
        boolean bestInside = false;
        float bestDistance = Float.POSITIVE_INFINITY;

        for (int i = widgetRects.size() - 1; i >= 0; i--) {
            ControlProfile.Widget widget = profile.controlAt(i);
            if (!widget.visibleIn(captured, profile.look.menuAssistEnabled)
                    || (swipeOnly && !swipeButton(widget))) continue;

            RectF rect = widgetRects.get(i);
            float pad = widget.hitboxPad * density;
            float dx = x - rect.centerX();
            float dy = y - rect.centerY();
            float distance = dx * dx + dy * dy;
            boolean inside;

            if (widget.isCircle()) {
                float radius = Math.min(rect.width(), rect.height()) * 0.5f;
                if (distance > (radius + pad) * (radius + pad)) continue;
                inside = distance <= radius * radius;
            } else {
                if (x < rect.left - pad || x > rect.right + pad
                        || y < rect.top - pad || y > rect.bottom + pad) continue;
                inside = rect.contains(x, y);
            }

            if (inside && profile.isHostButton(widget)) return i;
            if (best < 0 || (inside && !bestInside) || (inside == bestInside &&
                    distance < bestDistance)) {
                best = i;
                bestInside = inside;
                bestDistance = distance;
            }
        }

        return best;
    }

    private int findFloatingJoystickIndex() {
        for (int i = 0; i < profile.controlCount(); i++) {
            ControlProfile.Widget w = profile.controlAt(i);
            if (w.isJoystick() && w.floating && w.visibleIn(true, profile.look.menuAssistEnabled)) {
                return i;
            }
        }

        return -1;
    }

    private int findCameraSlot() {
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pRole[i] == ROLE_CAMERA || pRole[i] == ROLE_BUTTON_LOOK) return i;
        }

        return -1;
    }

    private int findStandbyCameraSlot() {
        int oldest = -1;
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pRole[i] == ROLE_CAMERA_STANDBY && (oldest < 0 ||
                    pDownTime[i] < pDownTime[oldest])) {
                oldest = i;
            }
        }

        return oldest;
    }

    // Layout editor gestures.

    private boolean handleEditorTouch(MotionEvent event) {
        int action = event.getActionMasked();
        boolean cap = !editMenuLayer;

        switch (action) {
            case MotionEvent.ACTION_DOWN: {
                finishEditorDrag(false);
                float x = event.getX();
                float y = event.getY();
                editStartX = x;
                editStartY = y;
                editMoved = false;
                snapLineX = Float.NaN;
                snapLineY = Float.NaN;

                if (selectedIndex >= 0 && selectedIndex < widgetRects.size()
                        && !profile.isHostButton(profile.controlAt(selectedIndex))) {
                    int handle = hitResizeHandle(widgetRects.get(selectedIndex), x, y);
                    if (handle > 0) {
                        editPointerId = event.getPointerId(0);
                        editHandle = handle;
                        editStartRect.set(widgetRects.get(selectedIndex));
                        editWorkingRect.set(editStartRect);

                        return true;
                    }
                }

                int hit = hitTestEditorWidget(x, y, cap);

                // Defer opening tools until release so a direct drag never flashes a panel.
                selectedIndex = hit;
                invalidate();

                if (hit >= 0) {
                    editPointerId = event.getPointerId(0);
                    editHandle = 0;
                    editStartRect.set(widgetRects.get(hit));
                    editWorkingRect.set(editStartRect);
                } else {
                    editHandle = -1;
                    updateSystemGestureExclusion();
                    if (editorListener != null) editorListener.onWidgetSelected(-1);
                }

                return true;
            }
            case MotionEvent.ACTION_MOVE: {
                int index = event.findPointerIndex(editPointerId);
                if (index >= 0) moveEditor(event.getX(index), event.getY(index), cap);
                return true;
            }
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP: {
                int index = event.getActionIndex();
                if (event.getPointerId(index) != editPointerId) return true;

                boolean canceled = Build.VERSION.SDK_INT >= 33
                        && (event.getFlags() & MotionEvent.FLAG_CANCELED) != 0;
                if (!canceled) moveEditor(event.getX(index), event.getY(index), cap);

                finishEditorDrag(!canceled);

                return true;
            }
            case MotionEvent.ACTION_CANCEL:
                finishEditorDrag(false);
                return true;
        }

        return true;
    }

    private void moveEditor(float x, float y, boolean captured) {
        if (selectedIndex < 0 || editHandle < 0) return;

        float dx = x - editStartX;
        float dy = y - editStartY;
        if (!editMoved && dx * dx + dy * dy < 9f * density * density) return;
        if (!editMoved && editorListener != null) editorListener.onDragging(true);

        editMoved = true;
        editWorkingRect.set(editStartRect);

        if (editHandle == 0) {
            editWorkingRect.offset(dx, dy);
            clampRectToSafeArea(editWorkingRect);
            applySnap(editWorkingRect, selectedIndex, captured);
        } else {
            resizeRect(editWorkingRect, editHandle, dx, dy,
                    profile.controlAt(selectedIndex).isCircle());
        }

        widgetRects.get(selectedIndex).set(editWorkingRect);
        invalidate();
    }

    private void finishEditorDrag(boolean commit) {
        if (editPointerId == MotionEvent.INVALID_POINTER_ID) return;

        int index = selectedIndex;
        boolean changed = editMoved && index >= 0 && index < widgetRects.size();

        if (changed && commit) {
            ControlProfile.Widget widget = profile.controlAt(index);
            float width = widget.width, height = widget.height;
            ControlProfile.updateFromRect(widget, editWorkingRect,
                    safeLeft, safeTop, safeRight, safeBottom, getWidth(), getHeight(), density);

            if (editHandle == 0) {
                widget.width = width;
                widget.height = height;
            }
        }

        editPointerId = MotionEvent.INVALID_POINTER_ID;
        editHandle = -1;
        editMoved = false;
        snapLineX = snapLineY = Float.NaN;

        if (changed) {
            recomputeLayout();
        } else {
            updateSystemGestureExclusion();
        }

        if (editorListener != null) {
            if (changed) editorListener.onDragging(false);
            if (changed && commit) editorListener.onWidgetChanged(index);
            editorListener.onWidgetSelected(index);
        }

        invalidate();
    }

    private int hitTestEditorWidget(float x, float y, boolean cap) {
        int best = -1;
        float bestDistSq = Float.MAX_VALUE;
        float pad = 8f * density;

        for (int i = 0; i < profile.controlCount() && i < widgetRects.size(); i++) {
            ControlProfile.Widget w = profile.controlAt(i);
            if (!w.visibleIn(cap, true)) continue;

            RectF r = widgetRects.get(i);
            if (x < r.left - pad || x > r.right + pad || y < r.top - pad || y > r.bottom + pad)
                continue;

            float dx = x - r.centerX();
            float dy = y - r.centerY();
            float distSq = dx * dx + dy * dy;

            if (distSq <= bestDistSq) {
                bestDistSq = distSq;
                best = i;
            }
        }

        return best;
    }

    private int hitResizeHandle(RectF r, float x, float y) {
        float rad = Math.min(12f * density, Math.min(r.width(), r.height()) * 0.28f);
        for (int i = 0; i < 4; i++) {
            float dx = x - ((i & 1) == 0 ? r.left : r.right);
            float dy = y - (i < 2 ? r.top : r.bottom);
            if (dx * dx + dy * dy <= rad * rad) return i + 1;
        }

        return 0;
    }

    private void resizeRect(RectF rect, int handle, float dx, float dy, boolean square) {
        boolean fromLeft = handle == 1 || handle == 3;
        boolean fromTop = handle == 1 || handle == 2;
        float fixedX = fromLeft ? rect.right : rect.left;
        float fixedY = fromTop ? rect.bottom : rect.top;
        boolean joystick = profile.controlAt(selectedIndex).isJoystick();
        float min = (joystick ? 84f : 32f) * density;
        float max = (joystick ? 220f : 160f) * density;
        float maxWidth = Math.min(max,
                fromLeft ? fixedX - safeLeft : getWidth() - safeRight - fixedX);
        float maxHeight = Math.min(max,
                fromTop ? fixedY - safeTop : getHeight() - safeBottom - fixedY);
        float width = rect.width() + (fromLeft ? -dx : dx);
        float height = rect.height() + (fromTop ? -dy : dy);

        if (square) {
            width = height = (width + height) * 0.5f;
            maxWidth = maxHeight = Math.min(maxWidth, maxHeight);
        }

        width = Math.min(maxWidth, Math.max(min, width));
        height = Math.min(maxHeight, Math.max(min, height));
        rect.set(fromLeft ? fixedX - width : fixedX, fromTop ? fixedY - height : fixedY,
                fromLeft ? fixedX : fixedX + width, fromTop ? fixedY : fixedY + height);
    }

    private void applySnap(RectF rect, int skipIndex, boolean captured) {
        snapLineX = snapLineY = Float.NaN;
        if (!snapEnabled) return;

        float threshold = SNAP_DP * density;
        float maxX = getWidth() - safeRight - rect.right;
        float maxY = getHeight() - safeBottom - rect.bottom;
        float minX = safeLeft - rect.left;
        float minY = safeTop - rect.top;
        float bestX = Float.POSITIVE_INFINITY;
        float bestY = Float.POSITIVE_INFINITY;

        for (int index = -1; index < widgetRects.size(); index++) {
            if (index == skipIndex || (index >= 0
                    && !profile.controlAt(index).visibleIn(captured, true))) continue;

            RectF target = index >= 0 ? widgetRects.get(index) : null;
            int guides = target == null ? 1 : 3;

            for (int guide = 0; guide < guides; guide++) {
                float x = target == null ? getWidth() * 0.5f
                        : axisGuide(target.left, target.right, guide);
                float y = target == null ? getHeight() * 0.5f
                        : axisGuide(target.top, target.bottom, guide);

                for (int edge = 0; edge < 3; edge++) {
                    if (target == null && edge != 1) continue;

                    float dx = x - axisGuide(rect.left, rect.right, edge);
                    float dy = y - axisGuide(rect.top, rect.bottom, edge);

                    if (dx >= minX && dx <= maxX && Math.abs(dx) <= threshold
                            && Math.abs(dx) < Math.abs(bestX)) {
                        bestX = dx;
                        snapLineX = x;
                    }

                    if (dy >= minY && dy <= maxY && Math.abs(dy) <= threshold
                            && Math.abs(dy) < Math.abs(bestY)) {
                        bestY = dy;
                        snapLineY = y;
                    }
                }
            }
        }

        rect.offset(Float.isFinite(bestX) ? bestX : 0, Float.isFinite(bestY) ? bestY : 0);
    }

    private static float axisGuide(float start, float end, int position) {
        return position == 0 ? start : position == 2 ? end : (start + end) * 0.5f;
    }

    private void clampRectToSafeArea(RectF r) {
        if (r.left < safeLeft) r.offset(safeLeft - r.left, 0);
        if (r.top < safeTop) r.offset(0, safeTop - r.top);
        if (r.right > getWidth() - safeRight) r.offset((getWidth() - safeRight) - r.right, 0);
        if (r.bottom > getHeight() - safeBottom) r.offset(0, (getHeight() - safeBottom) - r.bottom);
    }

    // Rendering.

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (profile == null) return;
        if (widgetRects.size() != profile.controlCount()) recomputeLayout();

        if (mode == MODE_EDIT) {
            drawEditorGuides(canvas);
        }

        boolean cap = effectiveCaptured();
        boolean menuAssist = mode == MODE_EDIT || profile.look.menuAssistEnabled;

        for (int i = 0; i < profile.controlCount() && i < widgetRects.size(); i++) {
            ControlProfile.Widget w = profile.controlAt(i);
            if (!w.visibleIn(cap, menuAssist)) continue;

            RectF r = widgetRects.get(i);
            if (w == profile.settings) {
                drawSettings(canvas, r, widgetPressed[i] > 0);
            } else if (w == profile.input) {
                drawKeyboard(canvas, w, r, widgetPressed[i] > 0);
            } else if (w.isJoystick()) {
                drawJoystick(canvas, i, w, r);
            } else {
                drawButton(canvas, i, w, r);
            }
        }

        if (mode == MODE_EDIT && selectedIndex >= 0 && selectedIndex < widgetRects.size()) {
            drawSelectionChrome(canvas, profile.controlAt(selectedIndex),
                    widgetRects.get(selectedIndex));
        } else if (mode == MODE_TEST) {
            drawTestOverlay(canvas);
        }
    }

    private void drawEditorGuides(Canvas canvas) {
        float step = 24f * density;
        float cx = getWidth() / 2f;
        float cy = getHeight() / 2f;

        if (editMoved) {
            for (float x = cx - (float) Math.floor((cx - safeLeft) / step) * step;
                    x < getWidth() - safeRight; x += step) {
                canvas.drawLine(x, safeTop, x, getHeight() - safeBottom, gridPaint);
            }

            for (float y = cy - (float) Math.floor((cy - safeTop) / step) * step;
                    y < getHeight() - safeBottom; y += step) {
                canvas.drawLine(safeLeft, y, getWidth() - safeRight, y, gridPaint);
            }
        } else {
            gridPaint.setStrokeWidth(Math.max(1f, density * 1.3f));
            int capacity = 2 * ((int) (getWidth() / step) + 1) * ((int) (getHeight() / step) + 1);
            if (gridPoints.length < capacity) gridPoints = new float[capacity];

            int count = 0;
            for (float x = cx % step; x < getWidth() - safeRight; x += step) {
                if (x < safeLeft) continue;
                for (float y = cy % step; y < getHeight() - safeBottom; y += step) {
                    if (y < safeTop) continue;
                    gridPoints[count++] = x;
                    gridPoints[count++] = y;
                }
            }

            canvas.drawPoints(gridPoints, 0, count, gridPaint);
            gridPaint.setStrokeWidth(Math.max(1f, density * 0.75f));
            canvas.drawLine(cx, safeTop, cx, getHeight() - safeBottom, gridPaint);
            canvas.drawLine(safeLeft, cy, getWidth() - safeRight, cy, gridPaint);
        }

        // Safe area boundary.
        strokePaint.setColor(editorAccent);
        strokePaint.setAlpha(85);
        strokePaint.setStrokeWidth(Math.max(1.2f, density));
        canvas.drawRect(safeLeft, safeTop, getWidth() - safeRight, getHeight() - safeBottom,
                strokePaint);

        if (!Float.isNaN(snapLineX)) {
            canvas.drawLine(snapLineX, safeTop, snapLineX, getHeight() - safeBottom, snapPaint);
        }

        if (!Float.isNaN(snapLineY)) {
            canvas.drawLine(safeLeft, snapLineY, getWidth() - safeRight, snapLineY, snapPaint);
        }
    }

    private void drawKeyboard(Canvas canvas, ControlProfile.Widget w, RectF rect, boolean pressed) {
        float unit = rect.width() / 40f;
        float radius = (w.isCircle() ? 20 : 5) * unit;
        fillPaint.setColor(pressed ? 0xff14232a : 0xff131c20);
        fillPaint.setAlpha(Math.round((pressed ? 221 : 153) * w.opacity));
        canvas.drawRoundRect(rect, radius, radius, fillPaint);
        strokePaint.setColor(Color.WHITE);
        strokePaint.setAlpha(Math.round(170 * w.opacity));
        strokePaint.setStrokeWidth(density);
        canvas.drawRoundRect(rect, radius, radius, strokePaint);
        canvas.save();
        canvas.translate(rect.centerX(), rect.centerY());
        canvas.scale(unit, unit);
        strokePaint.setAlpha(Math.round(255 * w.opacity));
        strokePaint.setStrokeWidth(1.6f);
        canvas.drawRoundRect(-11, -8, 11, 8, 2, 2, strokePaint);
        fillPaint.setColor(Color.WHITE);
        fillPaint.setAlpha(strokePaint.getAlpha());

        for (int x = -8; x <= 8; x += 4) {
            canvas.drawRect(x - 1, -5, x + 1, -3, fillPaint);
            canvas.drawRect(x - 1, -1, x + 1, 1, fillPaint);
        }

        canvas.drawRect(-5, 3, 5, 5, fillPaint);
        canvas.restore();
    }

    private void drawSettings(Canvas canvas, RectF rect, boolean pressed) {
        float radius = rect.width() * 0.5f;
        fillPaint.setColor(pressed ? 0xdd14232a : 0x99131c20);
        canvas.drawCircle(rect.centerX(), rect.centerY(), radius, fillPaint);
        strokePaint.setColor(0xaaffffff);
        strokePaint.setStrokeWidth(density);
        canvas.drawCircle(rect.centerX(), rect.centerY(), radius, strokePaint);
        canvas.save();
        canvas.translate(rect.centerX(), rect.centerY());
        fillPaint.setColor(0xfff6f9fa);
        canvas.drawPath(gear, fillPaint);
        canvas.restore();
    }

    private void drawJoystick(Canvas canvas, int index, ControlProfile.Widget w, RectF restRect) {
        boolean active = joystickWidgetIndex == index;
        boolean locked = active && joystickPointerSlot < 0 && joySprintHeld;
        float cx = active ? joyOriginX : restRect.centerX();
        float cy = active ? joyOriginY : restRect.centerY();
        float rad = Math.min(restRect.width(), restRect.height()) * 0.5f;
        int alpha = Math.round(w.opacity * 255f);

        fillPaint.setColor(active ? 0x3829624d : 0x26141d19);
        fillPaint.setAlpha(Math.min(255, Math.round(alpha * 0.65f)));
        canvas.drawCircle(cx, cy, rad, fillPaint);

        strokePaint.setColor(active ? 0xffb7dfcb : 0xffd1dad2);
        strokePaint.setAlpha(alpha);
        strokePaint.setStrokeWidth(Math.max(1.5f, 1.5f * density));
        canvas.drawCircle(cx, cy, rad, strokePaint);

        if (w.sprintLock && (active || mode == MODE_EDIT)) {
            float targetY = active ? joyTargetY : sprintTargetY(index, cx, cy, rad);
            if (!Float.isNaN(targetY)) {
                drawSprintTarget(canvas, cx, cy - rad, targetY, alpha,
                        locked || (active && joySprintArmed));
            }
        }

        float kx = !active || locked ? cx : joyKnobX;
        float ky = locked ? cy - rad * 0.78f : active ? joyKnobY : cy;
        float knobR = rad * 0.36f;

        fillPaint.setColor(active ? 0xff2f7a5e : 0xff23312b);
        fillPaint.setAlpha(Math.min(255, Math.round(alpha * 1.05f)));
        canvas.drawCircle(kx, ky, knobR, fillPaint);
        strokePaint.setColor(0xffedf1eb);
        strokePaint.setAlpha(alpha);
        canvas.drawCircle(kx, ky, knobR, strokePaint);
    }

    private void drawSprintTarget(Canvas canvas, float cx, float top, float y, int alpha,
            boolean highlighted) {
        float radius = SPRINT_TARGET_DP * density;
        strokePaint.setColor(highlighted ? 0xff5eead4 : 0xffd1dad2);
        strokePaint.setStrokeWidth(density);
        strokePaint.setAlpha(highlighted ? alpha : alpha * 2 / 3);
        canvas.drawLine(cx, top, cx, y + radius, strokePaint);
        fillPaint.setColor(highlighted ? 0xff29624d : 0xff18201c);
        fillPaint.setAlpha(alpha);
        canvas.drawCircle(cx, y, radius, fillPaint);
        strokePaint.setAlpha(alpha);
        strokePaint.setStrokeWidth(1.5f * density);
        canvas.drawCircle(cx, y, radius, strokePaint);
        subTextPaint.setColor(Color.WHITE);
        subTextPaint.setAlpha(alpha);
        canvas.drawText(zh ? "跑" : "RUN", cx,
                y - (subTextPaint.ascent() + subTextPaint.descent()) / 2f, subTextPaint);
    }

    private void drawButton(Canvas canvas, int index, ControlProfile.Widget w, RectF r) {
        boolean lit = widgetPressed[index] > 0 || widgetToggled[index];
        int alpha = Math.round(w.opacity * 255f);
        float radius = w.isCircle() ? Math.min(r.width(), r.height()) * 0.5f : 10f * density;

        fillPaint.setColor(lit ? 0xff29624d : 0xff18201c);
        fillPaint.setAlpha(lit ? Math.min(255, Math.round(alpha * 1.15f))
                : Math.round(alpha * 0.88f));

        if (w.isCircle()) {
            canvas.drawCircle(r.centerX(), r.centerY(), radius, fillPaint);
        } else {
            canvas.drawRoundRect(r, radius, radius, fillPaint);
        }

        strokePaint.setColor(lit ? 0xffb7dfcb : 0xffd1dad2);
        strokePaint.setAlpha(alpha);
        strokePaint.setStrokeWidth(Math.max(1.2f, (lit ? 1.8f : 1.1f) * density));

        if (w.isCircle()) {
            canvas.drawCircle(r.centerX(), r.centerY(), radius, strokePaint);
        } else {
            canvas.drawRoundRect(r, radius, radius, strokePaint);
        }

        // Subtle drag-look indicator dot in editor mode.
        if (mode == MODE_EDIT && w.dragLook) {
            fillPaint.setColor(editorAccent);
            fillPaint.setAlpha(230);
            canvas.drawCircle(r.right - 7f * density, r.top + 7f * density, 3f * density,
                    fillPaint);
        }

        String label = w.label != null && !w.label.isEmpty() ? w.label : "?";
        float fontPx = Math.min(r.height() * 0.38f, (label.length() > 2 ? 12.5f : 16f) * density);
        textPaint.setTextSize(fontPx);
        float maxWidth = r.width() * (w.isCircle() ? 0.8f : 0.92f);
        float labelWidth = textPaint.measureText(label);
        if (labelWidth > maxWidth) textPaint.setTextSize(fontPx * maxWidth / labelWidth);

        textPaint.setAlpha(Math.min(255, Math.round(alpha * 1.15f)));
        float baseline = r.centerY() - (textPaint.ascent() + textPaint.descent()) * 0.5f;
        canvas.drawText(label, r.centerX(), baseline, textPaint);
    }

    private void drawSelectionChrome(Canvas canvas, ControlProfile.Widget w, RectF r) {
        float pad = w.hitboxPad * density;
        tmpRect.set(r.left - pad, r.top - pad, r.right + pad, r.bottom + pad);

        if (w.isCircle()) {
            canvas.drawCircle(r.centerX(), r.centerY(), Math.min(r.width(),
                    r.height()) * 0.5f + pad, hitboxPaint);
        } else {
            canvas.drawRoundRect(tmpRect, 12f * density, 12f * density, hitboxPaint);
        }

        strokePaint.setColor(editorAccent);
        strokePaint.setAlpha(255);
        strokePaint.setStrokeWidth(2f * density);

        if (w.isCircle()) {
            canvas.drawCircle(r.centerX(), r.centerY(), Math.min(r.width(), r.height()) / 2f,
                    strokePaint);
        } else {
            canvas.drawRoundRect(r, 10f * density, 10f * density, strokePaint);
        }

        float hr = 4f * density;
        for (int i = 0; !profile.isHostButton(w) && i < 4; i++) {
            float x = (i & 1) == 0 ? r.left : r.right;
            float y = i < 2 ? r.top : r.bottom;
            canvas.drawRect(x - hr, y - hr, x + hr, y + hr, handlePaint);
        }

        if (editMoved) {
            String value = editHandle == 0
                    ? "X " + Math.round((r.left - safeLeft) / density)
                            + "   Y " + Math.round((r.top - safeTop) / density)
                    : Math.round(r.width() / density) + " × " + Math.round(r.height() / density);
            float cy = r.centerY() > getHeight() / 2f
                    ? safeTop + 24f * density : getHeight() - safeBottom - 24f * density;
            drawReadout(canvas, value + " dp", cy);
        }
    }

    private void drawReadout(Canvas canvas, String text, float cy) {
        float cx = (getWidth() + safeLeft - safeRight) / 2f;
        subTextPaint.setTextSize(13f * density);
        subTextPaint.setColor(editorText);
        float half = subTextPaint.measureText(text) / 2f + 12f * density;
        fillPaint.setColor(editorSurface);
        canvas.drawRect(cx - half, cy - 15f * density, cx + half, cy + 15f * density, fillPaint);
        canvas.drawText(text, cx, cy - (subTextPaint.ascent() + subTextPaint.descent()) / 2f,
                subTextPaint);
        subTextPaint.setTextSize(10f * density);
    }

    private void drawTestOverlay(Canvas canvas) {
        // Draw active finger rings & roles.
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pId[i] == MotionEvent.INVALID_POINTER_ID) continue;

            strokePaint.setColor(editorAccent);
            strokePaint.setAlpha(220);
            strokePaint.setStrokeWidth(2f * density);
            canvas.drawCircle(pLastX[i], pLastY[i], 22f * density, strokePaint);
            String tag = roleTag(pRole[i]);
            subTextPaint.setColor(editorText);
            float extent = subTextPaint.measureText(tag) / 2f + 4f * density;
            float x = Math.max(safeLeft + extent, Math.min(getWidth() - safeRight - extent,
                    pLastX[i]));
            float y = pLastY[i] < safeTop + 45f * density
                    ? pLastY[i] + 35f * density : pLastY[i] - 35f * density;

            fillPaint.setColor(editorSurface);
            canvas.drawRect(x - extent, y - 8f * density, x + extent, y + 8f * density, fillPaint);
            canvas.drawText(tag, x, y - (subTextPaint.ascent() + subTextPaint.descent()) / 2f,
                    subTextPaint);
        }

        // Draw live look vector in screen center.
        if (System.currentTimeMillis() - testLookTimestamp < 250) {
            float cx = getWidth() * 0.5f;
            float cy = getHeight() * 0.5f;
            canvas.drawLine(cx, cy, cx + testLookDx * 4f, cy + testLookDy * 4f, snapPaint);
            canvas.drawCircle(cx, cy, 4f * density, handlePaint);
        }

        // Draw active held bindings pill at bottom center.
        StringBuilder sb = new StringBuilder(zh ? "实时按键: " : "Active: ");
        boolean any = false;

        for (int i = 0; i < heldBindings.size(); i++) {
            if (heldBindings.valueAt(i) > 0) {
                if (any) sb.append(" + ");
                sb.append(shortKey(heldBindings.keyAt(i)));
                any = true;
            }
        }

        if (!any) sb.append(zh ? "无（请多指试触）" : "None (try multi-touch)");

        float cy = getHeight() - safeBottom - 26f * density;
        drawReadout(canvas, sb.toString(), cy);
    }

    private String roleTag(int role) {
        switch (role) {
            case ROLE_JOYSTICK: return zh ? "摇杆" : "Joystick";
            case ROLE_BUTTON: return zh ? "按键" : "Button";
            case ROLE_BUTTON_LOOK: return zh ? "按键 + 视角" : "Button + look";
            case ROLE_CAMERA: return zh ? "视角" : "Look";
            case ROLE_CAMERA_STANDBY: return zh ? "视角待命" : "Look standby";
            case ROLE_MENU_PASS: return zh ? "菜单" : "Menu";
            default: return zh ? "触摸" : "Touch";
        }
    }

    private String shortKey(int code) {
        for (ControlProfile.BindingChoice choice : ControlProfile.BINDING_CHOICES) {
            if (choice.code == code) return zh ? choice.shortName : choice.enLabel.split(" ")[0];
        }

        if (code >= 'A' && code <= 'Z') return String.valueOf((char) code);

        return "#" + code;
    }
}
