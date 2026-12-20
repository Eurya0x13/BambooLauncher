package dev.bamboo.startup;

/** Publishes game startup events from the embedded JVM to the Android host. */
public final class StartupSignals {
    private static final int MODS = 4;
    private static final int RESOURCES = 5;
    private static final int RESOURCE_SCALE = 1000;

    private static volatile boolean connected;
    // Startup progress stops at the first frame. Scene changes stay connected
    // for the rest of the JVM lifetime, including later resource reloads.
    private static volatile boolean hostReady;
    private static int scene;
    private static java.lang.ref.WeakReference<Object> lastLevel;
    private static final int MENU = 1, WORLD = 2, RELOADING = 4;

    private static native void gameScene0(int snapshot);

    private static void publishScene(int next) {
        if (next == scene) return;
        scene = next;
        if (hostReady) gameScene0(next);
    }

    public static synchronized void levelTrackingReady() {
        // Java initializes references to null. Keep any earlier assignment
        // from a delegating constructor or Quick Play.
        if ((scene & ~RELOADING) == 0) publishScene(scene | MENU);
    }

    public static synchronized void levelChanged(Object level) {
        // A dimension change may replace a world without an intervening menu.
        if (level != null && lastLevel != null && lastLevel.get() != level && hostReady)
            gameScene0(scene | 8);

        lastLevel = level == null ? null : new java.lang.ref.WeakReference<>(level);
        publishScene((scene & RELOADING) | (level == null ? MENU : WORLD));
    }

    public static synchronized void overlayChanged(Object overlay, Class<?> vanilla,
            boolean forge) {
        boolean loading = overlay != null && isLoadingOverlay(overlay.getClass(), vanilla, forge);
        publishScene(loading ? scene | RELOADING : scene & ~RELOADING);
    }

    private static volatile boolean observingFrames;
    private static volatile boolean completedLoad;
    private static volatile int lastResourceProgress = -1;

    private StartupSignals() {}

    private static native void setLifecycle(boolean required);

    private static native void showPrompt();

    private static native void clearFrame0();

    private static native boolean beginFrame0();

    private static native void frameDrawn0();

    private static native boolean progress(int stage, int completed, int total);

    private static native void textInputClicked0();

    public static void textInputClicked(boolean editable) {
        if (editable && hostReady) textInputClicked0();
    }

    public static native boolean vulkanSurfaceStale();

    public static native boolean awaitVulkanWindow();

    public static native int vulkanPreTransform(int currentTransform, int supportedTransforms);

    public static native int vulkanPresent(long device, long queue, long info, long presentProc,
            long timingProc, boolean fifo);

    public static native void vulkanSwapchainDestroyed();

    // HotSpot calls premain before JNI_CreateJavaVM returns to the host. The agent can
    // select a policy before native methods are available.
    private static synchronized void connected() {
        setLifecycle(observingFrames);
        connected = true;
        hostReady = true;
        if (scene != 0) gameScene0(scene);
    }

    public static synchronized void expectGameLifecycle() {
        if (connected) setLifecycle(true);
        observingFrames = true;
    }

    public static synchronized void useGameSplash() {
        observingFrames = false;
        if (connected) setLifecycle(false);
    }

    public static synchronized void showGamePrompt() {
        if (connected) showPrompt();
        connected = false;
        observingFrames = false;
    }

    public static boolean available() {
        return StartupSignals.class.getClassLoader() == null;
    }

    public static boolean observingFrames() {
        return connected && observingFrames;
    }

    public static void gameLoadCompleted() {
        completedLoad = true;
    }

    public static boolean gameLoadComplete() {
        return completedLoad;
    }

    public static boolean isLoadingOverlay(Class<?> actual, Class<?> vanilla, boolean forge) {
        if (actual == vanilla) return true;
        if (!forge) return false;

        String name = actual.getName();

        return name.equals("net.neoforged.neoforge.client.loading.NeoForgeLoadingOverlay")
                || name.equals("net.minecraftforge.client.loading.ForgeLoadingOverlay");
    }

    public static void clearFrame() {
        if (observingFrames()) clearFrame0();
    }

    public static void beginFrame() {
        if (observingFrames() && !beginFrame0()) observingFrames = false;
    }

    public static void frameDrawn() {
        if (observingFrames()) frameDrawn0();
    }

    public static void mods() {
        mods(0, 0);
    }

    public static void mods(int completed, int total) {
        if (connected) connected = progress(MODS, completed, total);
    }

    public static void resources(float fraction) {
        if (!connected || !Float.isFinite(fraction) || fraction < 0 || fraction > 1) return;

        int completed = Math.round(fraction * RESOURCE_SCALE);
        if (completed == lastResourceProgress) return;

        lastResourceProgress = completed;
        connected = progress(RESOURCES, completed, RESOURCE_SCALE);
    }
}
