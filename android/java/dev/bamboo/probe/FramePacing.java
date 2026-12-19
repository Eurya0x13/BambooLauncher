package dev.bamboo.probe;

import java.lang.invoke.MethodHandle;

/** Opt-in 1.21.4 QA handoff. The game still runs its deadline bookkeeping. */
public final class FramePacing {
    private static final ThreadLocal<FramePacing> CURRENT = ThreadLocal.withInitial(
            FramePacing::new);
    private static final PacingScenario SCENARIO = PacingScenario.fromProperty();
    private static final boolean GAME_OWNS_LIMITER =
            Boolean.getBoolean("bamboo.probe.gameOwnsLimiter");
    private static final boolean LIMITER_TIMING = Boolean.getBoolean("bamboo.probe.limiterTiming");
    private Object tracker;
    private MethodHandle getLimit;
    private long gameWindow, window;
    private boolean consumed, paced, skipNextWait;
    private int offered;
    private double vanillaDeadline, firstClock;

    static native void checkNative();

    private static native void offer(long window, int fps);

    private static native boolean receipt(long window);

    private static native boolean focused(long window);

    public static void arm(Object client, Object tracker, MethodHandle getLimit, long gameWindow) {
        FramePacing frame = CURRENT.get();
        frame.tracker = tracker;
        frame.getLimit = getLimit;
        frame.gameWindow = gameWindow;
        frame.window = 0;
        frame.consumed = frame.paced = frame.skipNextWait = false;
        frame.offered = 0;
        if (SCENARIO != null) SCENARIO.begin(client);
    }

    public static void beforeSwap(long window) throws Throwable {
        FramePacing frame = CURRENT.get();
        if (frame.tracker == null || frame.consumed || window != frame.gameWindow) return;

        frame.consumed = true;
        frame.window = window;
        frame.offered = (int)frame.getLimit.invoke(frame.tracker);
        FrameLifecycle.record(FrameLifecycle.PACING_CAP, frame.offered);

        if (!GAME_OWNS_LIMITER && frame.offered > 0 && frame.offered < 260)
            offer(window, frame.offered);
    }

    public static void afterSwap(long window) {
        FramePacing frame = CURRENT.get();
        if (frame.window == 0 || frame.window != window) return;

        frame.paced = !GAME_OWNS_LIMITER && frame.offered > 0 && frame.offered < 260 &&
                receipt(window);
        FrameLifecycle.record(FrameLifecycle.PACING_RECEIPT, frame.paced ? 1 : 0);
        frame.window = 0;
        if (SCENARIO != null) SCENARIO.swapped(frame.offered, frame.paced, focused(window));
    }

    public static int effectiveLimit(int fps) {
        FramePacing frame = CURRENT.get();
        frame.skipNextWait = frame.paced;
        frame.paced = false;
        if (SCENARIO != null) SCENARIO.effective(fps);

        return fps;
    }

    public static double deadline(double vanillaDeadline) {
        // The final clock read and lastDrawTime write still execute in vanilla.
        if (SCENARIO != null) SCENARIO.deadline(vanillaDeadline);

        FramePacing frame = CURRENT.get();
        boolean skip = frame.skipNextWait;
        frame.skipNextWait = false;
        if (LIMITER_TIMING) frame.vanillaDeadline = vanillaDeadline;

        return skip ? Double.NEGATIVE_INFINITY : vanillaDeadline;
    }

    public static double initialClock(double time) {
        CURRENT.get().firstClock = time;
        return time;
    }

    public static double updatedClock(double time) {
        if (SCENARIO != null) SCENARIO.updatedClock(time);
        if (LIMITER_TIMING) {
            FramePacing frame = CURRENT.get();

            // Emit after vanilla's clock reads so tracing the first read cannot delay its wait.
            FrameLifecycle.record(FrameLifecycle.LIMITER_ENTRY_US,
                    (int)Math.rint((frame.firstClock - frame.vanillaDeadline) * 1e6));
            FrameLifecycle.record(FrameLifecycle.LIMITER_RETURN_US,
                    (int)Math.rint((time - frame.vanillaDeadline) * 1e6));
        }

        return time;
    }

    public static void waited() {
        if (SCENARIO != null) SCENARIO.waited();
    }

    public static void finish() {
        FramePacing frame = CURRENT.get();
        frame.tracker = null;
        frame.window = 0;
        frame.paced = frame.skipNextWait = false;
        if (SCENARIO != null) SCENARIO.finish();
    }
}
