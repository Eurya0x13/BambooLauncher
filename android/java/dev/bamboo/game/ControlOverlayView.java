package dev.bamboo.game;

import android.content.Context;
import android.graphics.Insets;
import android.graphics.Rect;
import android.graphics.RectF;
import android.os.Build;
import android.util.SparseIntArray;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;

/**
 * In-game multi-touch HUD. Each finger keeps its input role until release or cancellation.
 */
public final class ControlOverlayView extends View {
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
    private static final float SPRINT_TARGET_RADII = 3f;
    private static final float SPRINT_TARGET_DP = 13f;
    private static final float SPRINT_HOLD_RADII = 1.30f;

    private ControlProfile.Profile profile;
    private Sink sink;
    private boolean mousePressed;
    private Runnable settingsAction, inputAction;

    void setInputAction(Runnable action) {
        inputAction = action;
    }

    void setSettingsAction(Runnable action) {
        settingsAction = action;
    }

    private boolean captured = true;
    private float safeLeft, safeTop, safeRight, safeBottom;
    private final float density;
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
    private final boolean[] pSwipeRelocated = new boolean[MAX_POINTERS];
    private final float[] pAccumDist = new float[MAX_POINTERS];

    // Joystick runtime state.
    private int joystickPointerSlot = -1;
    private int joystickWidgetIndex = -1;
    private float joyOriginX, joyOriginY, joyKnobX, joyKnobY, joyRadius;
    private boolean joyW, joyA, joyS, joyD;
    private float joyTargetY;
    private float joyRearmY = Float.POSITIVE_INFINITY;
    private boolean joySprintHeld, joySprintArmed;
    private boolean walkPending;
    private final Runnable resumeWalk = () -> {
        if (!walkPending) return;

        walkPending = false;
        if (joystickPointerSlot < 0 || !isAttachedToWindow()) return;

        setJoystickKey('W', true, joyW);
        joyW = true;
    };

    // One synchronous JNI snapshot per changed frame. Input never waits for GPUI rendering.
    private static final int DISPLAY_STRIDE = 11;
    private Consumer<float[]> displaySink;
    private final Runnable displayFrame = this::publishDisplay;
    private float[] display = new float[0];
    private boolean displayPending;
    private int displayWidget = -1;
    private boolean displayReset;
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

        setWillNotDraw(true);
    }

    /** The receiver must read synchronously. The next frame reuses this array. */
    public void setDisplaySink(Consumer<float[]> sink) {
        cancelDisplay();
        displaySink = sink;
        displayReset = true;
        requestDisplay();
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        displayReset = true;
        requestDisplay();
    }

    @Override
    protected void onDetachedFromWindow() {
        releaseAllInputs();
        cancelDisplay();
        super.onDetachedFromWindow();
    }

    private void cancelDisplay() {
        if (displayPending) removeCallbacks(displayFrame);
        displayPending = false;
    }

    private void requestDisplay() {
        requestDisplay(-1);
    }

    // A layout change or a second dirty widget promotes the pending frame to a full scan.
    private void requestDisplay(int widget) {
        if (displayPending) {
            if (displayWidget != widget) displayWidget = -1;
            return;
        }
        if (displaySink == null || !isAttachedToWindow()) return;

        displayWidget = widget;
        displayPending = true;
        postOnAnimation(displayFrame);
    }

    private boolean put(int index, float value) {
        if (display[index] == value) return false;
        display[index] = value;
        return true;
    }

    // Profile.controlAt order: ordinary widgets, input, settings. The native
    // hit rectangles include the safe inset. Do not apply it a second time.
    private void publishDisplay() {
        displayPending = false;
        if (displaySink == null || !isAttachedToWindow()) return;

        int count = profile == null ? 0 : profile.controlCount();
        if (count > widgetPressed.length || widgetRects.size() != count) return;
        int length = count * DISPLAY_STRIDE;
        boolean changed = displayReset;
        if (display.length != length) {
            display = new float[length];
            changed = true;
        }

        boolean single = !changed && displayWidget >= 0 && displayWidget < count;
        int first = single ? displayWidget : 0;
        int end = single ? first + 1 : count;
        for (int i = first; i < end; i++) {
            ControlProfile.Widget w = profile.controlAt(i);
            RectF r = widgetRects.get(i);
            boolean visible = w.visibleIn(captured, profile.look.menuAssistEnabled);
            boolean active = i == joystickWidgetIndex;
            boolean locked = active && joystickPointerSlot < 0 && joySprintHeld;
            boolean target = active && w.sprintLock && !Float.isNaN(joyTargetY);
            float dx = active && !locked ? joyKnobX - joyOriginX : 0f;
            float dy = locked ? -joyRadius * 0.78f : active ? joyKnobY - joyOriginY : 0f;
            int sprint = target ? (locked || joySprintArmed ? 2 : 1) : 0;
            int offset = i * DISPLAY_STRIDE;

            // An in-flight joystick keeps its real center across transient inset changes.
            changed |= put(offset, visible ? 1 : 0);
            changed |= put(offset + 1, active ? joyOriginX - joyRadius : r.left);
            changed |= put(offset + 2, active ? joyOriginY - joyRadius : r.top);
            changed |= put(offset + 3, active ? joyRadius * 2f : r.width());
            changed |= put(offset + 4, active ? joyRadius * 2f : r.height());
            changed |= put(offset + 5, widgetPressed[i] > 0 ? 1 : 0);
            changed |= put(offset + 6, widgetToggled[i] ? 1 : 0);
            changed |= put(offset + 7, dx);
            changed |= put(offset + 8, dy);
            changed |= put(offset + 9, sprint);
            changed |= put(offset + 10, target ? joyTargetY : 0f);
        }

        displayReset = false;
        if (changed) displaySink.accept(display);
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

    public void setProfile(ControlProfile.Profile profile) {
        releaseAllInputs();
        this.profile = profile;
        displayReset = true;
        recomputeLayout();
    }

    public void setCaptured(boolean captured) {
        if (this.captured == captured) return;

        releaseAllInputs();
        this.captured = captured;
        recomputeLayout();
    }

    public void releaseAllInputs() {
        // UP posts host actions outside pointer dispatch. A profile, capture or
        // Surface change can retire their owning input stream before that post runs.
        if (settingsAction != null) removeCallbacks(settingsAction);
        if (inputAction != null) removeCallbacks(inputAction);

        boolean menuLayer = !captured;
        for (int i = 0; i < MAX_POINTERS; i++) {
            if (pRole[i] == ROLE_MENU_PASS && sink != null) {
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

        if (sink != null) {
            for (int i = 0; i < heldBindings.size(); i++) {
                int code = heldBindings.keyAt(i);
                if (heldBindings.valueAt(i) > 0) sink.onPadKey(code, false, menuLayer);
            }
        }

        heldBindings.clear();
        requestDisplay();
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);

        releaseAllInputs();
        updateSafeInsets();
        recomputeLayout();
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        Insets safe = StartupPanel.controlInsets(insets);
        if (safeLeft != safe.left || safeTop != safe.top || safeRight != safe.right ||
                safeBottom != safe.bottom) {
            // Transient system bars move the controls without ending the touch stream.
            // Keep each pointer's owner and the joystick origin until UP or CANCEL.
            updateSafeInsets(insets);
            recomputeLayout();
            refreshSprintTarget();
            for (int i = 0; i < MAX_POINTERS; i++) {
                if (pRole[i] != ROLE_SWIPE_BUTTON) continue;

                // A stationary finger also receives MOVE when another finger moves,
                // and UP includes a final move sample. Only resume sliding after
                // this finger moves away from its position at the layout change.
                pSwipeRelocated[i] =
                        hitTestWidget(pLastX[i], pLastY[i], captured, true) != pWidget[i];
                pDownX[i] = pLastX[i];
                pDownY[i] = pLastY[i];
            }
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
        requestDisplay();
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
        if (profile == null || getWidth() <= 0) return;

        exclusionRects.clear();
        if (captured) {
            int edgeBand = Math.round(40f * density);
            int maxHeight = Math.round(200f * density);
            List<Rect> leftCandidates = new ArrayList<>();
            List<Rect> rightCandidates = new ArrayList<>();

            for (int i = 0; i < profile.controlCount() && i < widgetRects.size(); i++) {
                ControlProfile.Widget w = profile.controlAt(i);
                if (!w.visibleIn(captured, profile.look.menuAssistEnabled)) continue;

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
        if (sink != null && event.isFromSource(InputDevice.SOURCE_MOUSE)) {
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
        if (sink != null && event.isFromSource(InputDevice.SOURCE_MOUSE)) {
            return handlePhysicalMouse(event);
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
        pSwipeRelocated[slot] = false;
        pDragged[slot] = false;
        pAccumDist[slot] = 0f;
        pWidget[slot] = -1;
        pRole[slot] = ROLE_NONE;

        boolean cap = captured;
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

            if (sink != null) {
                sink.onMenuTouch(TOUCH_DOWN, pointerId, x, y, timeNs);
            }

            return;
        }

        // The floating joystick owns unhandled touches on the left half so the left thumb
        // cannot take over the camera.
        int floatingJoy = findFloatingJoystickIndex();
        if (floatingJoy >= 0 && joystickPointerSlot < 0 && x < getWidth() * 0.48f
                && insideControls(x, y)) {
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
            case ROLE_JOYSTICK: {
                float oldX = joyKnobX;
                float oldY = joyKnobY;
                boolean armed = joySprintArmed;
                updateJoystick(x, y);

                // Other fingers can move while this stick stays still or at the rim.
                if (oldX != joyKnobX || oldY != joyKnobY || armed != joySprintArmed) {
                    requestDisplay(joystickWidgetIndex);
                }
                break;
            }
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
                if (pSwipeRelocated[slot]) {
                    float mx = x - pDownX[slot], my = y - pDownY[slot];
                    if (mx * mx + my * my <= 64f * density * density) break;
                    pSwipeRelocated[slot] = false;
                }

                int current = pWidget[slot];
                int next = hitTestWidget(x, y, captured, true);

                if (next != current) {
                    releaseWidget(current, false, !captured);
                    pWidget[slot] = next;
                    if (next >= 0) pressWidget(next, !captured);
                }

                break;
            }
            case ROLE_MENU_PASS:
                if (sink != null) {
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
        // Insets may move the host buttons even while a finger stays still.
        // Recheck the original target, including its normal touch padding.
        boolean hostTap = role == ROLE_BUTTON && widgetIdx >= profile.widgets.size() && completed
                && !pDragged[slot] && Math.hypot(x - pDownX[slot], y - pDownY[slot]) <= 8f * density
                && hitTestWidget(x, y, captured, false) == widgetIdx;

        pId[slot] = MotionEvent.INVALID_POINTER_ID;
        pRole[slot] = ROLE_NONE;
        pWidget[slot] = -1;
        pDragged[slot] = false;
        pAccumDist[slot] = 0f;

        if (widgetIdx >= 0 && role != ROLE_JOYSTICK) {
            releaseWidget(widgetIdx, completed, !captured);

            if (hostTap && widgetPressed[widgetIdx] == 0) {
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
                if (sink != null) {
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

        if (sink != null) sink.onPadLook(outDx, outDy);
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
        joyRearmY = Float.POSITIVE_INFINITY;
        widgetPressed[widgetIndex] = 1;
        updateJoystick(x, y);
        requestDisplay();
    }

    // Keep the stick fixed. Only the guide and its hit test follow the safe area.
    private void refreshSprintTarget() {
        int index = joystickWidgetIndex;
        if (index < 0 || !profile.controlAt(index).sprintLock) return;

        float next = sprintTargetY(index, joyOriginX, joyOriginY, joyRadius);
        if (Float.compare(next, joyTargetY) == 0) return;

        joyTargetY = next;
        int slot = joystickPointerSlot;
        if (slot < 0) return; // Already locked. Relayout must not send any keys.

        float y = pLastY[slot];
        boolean inside = onSprintTarget(pLastX[slot], y);
        joySprintArmed &= inside;
        // UP repeats the last sample. A guide moving under a resting finger is not a pull.
        joyRearmY = inside && !joySprintArmed ? y - 8f * density : Float.POSITIVE_INFINITY;
    }

    private boolean onSprintTarget(float x, float y) {
        return y <= joyTargetY + SPRINT_TARGET_DP * density && insideControls(x, y)
                && Math.abs(x - joyOriginX) <= joyRadius * 0.65f;
    }

    private float sprintTargetY(int index, float cx, float cy, float radius) {
        float targetRadius = SPRINT_TARGET_DP * density;
        float margin = targetRadius + 6f * density;
        if (cx - targetRadius < safeLeft || cx + targetRadius > getWidth() - safeRight) {
            return Float.NaN;
        }
        float y = Math.max(cy - SPRINT_TARGET_RADII * radius, safeTop + margin);

        for (int i = 0; i < widgetRects.size(); i++) {
            if (i == index || !profile.controlAt(i).visibleIn(true, false)) continue;

            RectF other = widgetRects.get(i);
            if (other.top >= cy || other.right < cx - margin || other.left > cx + margin) continue;

            y = Math.max(y, other.bottom + margin);
        }

        // Never let a cramped floating origin turn ordinary forward movement into a lock.
        if (y + targetRadius > getHeight() - safeBottom) return Float.NaN;
        return cy - y >= 1.32f * radius + targetRadius ? y : Float.NaN;
    }

    private void updateJoystick(float x, float y) {
        if (joystickWidgetIndex < 0 || joystickWidgetIndex >= profile.controlCount()) return;

        ControlProfile.Widget w = profile.controlAt(joystickWidgetIndex);
        float dx = x - joyOriginX;
        float dy = y - joyOriginY;
        float mag = (float) Math.hypot(dx, dy);
        // Match the editor thumb: normalized displacement times 42.5% of
        // the diameter. Movement sectors and sprint use the original vector.
        float travel = mag > joyRadius ? 0.85f * joyRadius / mag : 0.85f;
        joyKnobX = joyOriginX + dx * travel;
        joyKnobY = joyOriginY + dy * travel;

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

        boolean onTarget = sprint && onSprintTarget(x, y);
        joySprintArmed = onTarget && y <= joyRearmY;
        if (!onTarget || joySprintArmed) joyRearmY = Float.POSITIVE_INFINITY;

        if (joySprintHeld != sprint) {
            joySprintHeld = sprint;
            changeBinding(w.sprintBinding, sprint, false);
        }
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

        requestDisplay();
    }

    private void setJoystickKey(int key, boolean next, boolean prev) {
        if (next != prev) changeBinding(key, next, false);
    }

    private void pressWidget(int index, boolean menuLayer) {
        if (index < 0 || index >= profile.controlCount()) return;

        ControlProfile.Widget w = profile.controlAt(index);
        int owners = ++widgetPressed[index];
        if (owners == 1) requestDisplay();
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
        if (widgetPressed[index] == 0) requestDisplay();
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
            if (prev == 0 && sink != null)
                sink.onPadKey(code, true, menuLayer);
        } else if (prev > 1) {
            heldBindings.put(code, prev - 1);
        } else if (prev == 1) {
            heldBindings.delete(code);
            if (sink != null) sink.onPadKey(code, false, menuLayer);
        }
    }

    private static boolean swipeButton(ControlProfile.Widget widget) {
        return !widget.isJoystick() && widget.swipeThrough && "hold".equals(widget.trigger);
    }

    private boolean insideControls(float x, float y) {
        return x >= safeLeft && x < getWidth() - safeRight
                && y >= safeTop && y < getHeight() - safeBottom;
    }

    private int hitTestWidget(float x, float y, boolean captured, boolean swipeOnly) {
        // Clip expanded hitboxes only. Camera, menu passthrough and existing
        // pointer owners must still receive motion and terminal events.
        if (!insideControls(x, y)) return -1;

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
}
