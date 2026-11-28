package dev.bamboo.terrain;

import java.lang.invoke.MethodHandle;
import java.nio.file.Path;

/** Deadline state owned by the vanilla render thread. Times are in GLFW seconds. */
public final class FrameLimiter {
    private static final int UNLIMITED = 260;
    private static boolean nativeAvailable;
    private static Object tracker;
    private static MethodHandle getLimit;
    private static long displayMode;
    private static boolean paced;
    private static boolean preDrawOwned;
    private static int cap;
    private static boolean limitedSinceFlip;
    private static double period;
    private static double planned;

    private FrameLimiter() {}

    private static native void requestPacing(long window, int fps, boolean handoff);
    private static native long swapState(long window);
    private static native boolean prepareFilament(int fps);
    private static native boolean supportsDraw();
    private static native boolean prepareDraw(int fps);

    static boolean connect() {
        String library = System.getProperty("org.lwjgl.glfw.libname");
        if (library == null || !Path.of(library).isAbsolute()) return false;
        try {
            System.load(library);
            swapState(0);
            requestPacing(0, 0, false);
            nativeAvailable = true;
        } catch (LinkageError | SecurityException error) {
            System.err.println("Bamboo frame pacing: display timing unavailable (" + error + ")");
        }
        return nativeAvailable;
    }

    static boolean connectFilament() {
        try {
            // Resolve the optional JNI method without asking the native scheduler to wait.
            prepareFilament(0);
            return true;
        } catch (LinkageError error) {
            System.err.println("Bamboo frame pacing: Filament unavailable (" + error + ")");
            return false;
        }
    }

    static boolean connectDraw() {
        try {
            return supportsDraw();
        } catch (LinkageError ignored) {
            return false;
        }
    }

    public static void beforeDraw(Object gameTracker, MethodHandle readLimit) throws Throwable {
        preDrawOwned = prepareDraw((int)readLimit.invoke(gameTracker));
    }

    public static void beforeFilamentDraw(Object gameTracker, MethodHandle readLimit) throws Throwable {
        preDrawOwned = prepareFilament((int)readLimit.invoke(gameTracker));
    }

    public static void request(Object gameTracker, MethodHandle readLimit) {
        tracker = gameTracker;
        getLimit = readLimit;
    }

    public static void beforeSwap(long window) throws Throwable {
        if (!limitedSinceFlip) cap = 0;
        limitedSinceFlip = false;
        Object current = tracker;
        tracker = null;
        paced = current != null && preDrawOwned;
        if (current != null) preDrawOwned = false;
        if (nativeAvailable && current != null) {
            // flipFrame polls input before reaching the native swap.
            int fps = (int)getLimit.invoke(current);
            if (fps > 0 && fps < UNLIMITED) requestPacing(window, fps, !paced);
        }
    }

    public static void afterSwap(long window) {
        if (nativeAvailable) {
            boolean preDrawOwned = paced;
            updateTiming(swapState(window));
            // The pre-draw wait still belongs to this frame if native fell back while submitting it.
            paced |= preDrawOwned;
        }
    }

    static void updateTiming(long state) {
        long mode = state & ~1L;
        if (displayMode != mode) cap = 0;
        displayMode = mode;
        paced = (state & 1L) != 0;
    }

    static double compensation(double framePeriod, int physicalMillihz) {
        if (physicalMillihz <= 0) return 0;
        double refreshPeriod = 1000.0 / physicalMillihz;
        // Keep a full panel period between deadlines, even when repaying debt.
        return Math.max(0, Math.min(framePeriod * 0.5, framePeriod - refreshPeriod));
    }

    public static double deadline(double vanilla, int fps) {
        if (paced) {
            // Native pacing already owned this frame's wait. Vanilla still samples
            // the clock and updates lastDrawTime, even after a failed submit.
            paced = false;
            cap = 0;
            return Double.NEGATIVE_INFINITY;
        }
        if (fps <= 0 || fps >= UNLIMITED || !Double.isFinite(vanilla)) {
            cap = 0;
            return vanilla;
        }
        limitedSinceFlip = true;
        if (fps != cap) {
            cap = fps;
            period = 1.0 / fps;
            planned = vanilla;
        } else {
            double advance = compensation(period, (int)displayMode >>> 1);
            planned = Math.max(vanilla - advance, Math.min(vanilla, planned + period));
        }
        return planned;
    }

    public static double completed(double now) {
        if (cap != 0 && (!Double.isFinite(now) || now - planned >= period)) {
            cap = 0;
        }
        return now;
    }
}
