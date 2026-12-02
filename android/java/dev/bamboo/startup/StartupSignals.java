package dev.bamboo.startup;

/** Publishes game startup events from the embedded JVM to the Android host. */
public final class StartupSignals {
    private static final int MODS = 4;
    private static final int RESOURCES = 5;
    private static final int RESOURCE_SCALE = 1000;

    private static volatile boolean connected;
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
        if (editable && connected) textInputClicked0();
    }
    public static native boolean vulkanSurfaceStale();
    public static native boolean awaitVulkanWindow();
    public static native int vulkanPreTransform(int currentTransform, int supportedTransforms);
    public static native int vulkanPresent(long device, long queue, long info, long presentProc, long timingProc);
    public static native void vulkanSwapchainDestroyed();

    // HotSpot calls premain before JNI_CreateJavaVM returns to the host. The agent can
    // select a policy before native methods are available.
    private static synchronized void connected() {
        setLifecycle(observingFrames);
        connected = true;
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
