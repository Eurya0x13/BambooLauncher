package dev.bamboo.terrain;

/** Render-thread sampling for Minecraft's F3 GPU reading. */
public final class GpuHudSampler {
    private static final long INTERVAL_NS = 1_000_000_000L;
    private static boolean visible;
    private static boolean sampled;
    private static long lastSample;
    private static long frameDuration;

    private GpuHudSampler() {}

    public static boolean request(boolean visible) {
        return request(visible, visible ? System.nanoTime() : 0);
    }

    static boolean request(boolean shown, long now) {
        visible = shown;
        if (!shown || (sampled && now - lastSample < INTERVAL_NS)) return false;

        sampled = true;
        lastSample = now;

        return true;
    }

    public static double idleValue(double previous) {
        return visible ? previous : 0.0;
    }

    public static void endFrame(boolean profiled, long duration) {
        if (profiled) frameDuration = duration;
    }

    public static long duration(long currentFrameDuration) {
        return frameDuration > 0 ? frameDuration : currentFrameDuration;
    }
}
