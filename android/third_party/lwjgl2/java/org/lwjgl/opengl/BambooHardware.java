package org.lwjgl.opengl;

import java.util.List;

/** Android hardware information and frame timing for the legacy debug screen. */
public final class BambooHardware {
    private static final int LOGICAL_CPUS = Integer.getInteger("bamboo.android.logicalCpus", -1);
    private static final boolean MOBILEGL = Boolean.getBoolean("bamboo.android.legacyMobileGL");
    private static final String CPU = deviceCpu();
    private static final long SAMPLE_INTERVAL = 1_000_000_000L;
    private static final String GPU_LABEL = "Game GPU (est.): ";
    private static long lastSample;
    private static long lastCpuTime = -1;
    private static boolean sampled;
    private static String gameCpu = "Game CPU: N/A";
    private static ContextCapabilities gpuContext;
    private static boolean gpuTimingSupported;
    private static int gpuQuery;
    private static boolean measuringGpu;
    private static boolean attemptedGpuSample;
    private static long lastGpuAttempt;
    private static long gpuFrameStart;
    private static long gpuFrameInterval;
    private static String gameGpu = GPU_LABEL + "N/A";

    private BambooHardware() {}

    private static String property(String name) {
        String value = System.getProperty(name, "").trim();
        return "unknown".equalsIgnoreCase(value) ? "" : value;
    }

    private static String deviceCpu() {
        String model = property("bamboo.android.soc");
        String manufacturer = property("bamboo.android.socManufacturer");
        if (!model.isEmpty() && !manufacturer.isEmpty()
                && !model.regionMatches(true, 0, manufacturer, 0, manufacturer.length())) {
            model = manufacturer + " " + model;
        }
        if (LOGICAL_CPUS <= 0) return model;
        return model.isEmpty() ? LOGICAL_CPUS + " logical CPUs" : LOGICAL_CPUS + "x " + model;
    }

    public static String cpuName(String original) {
        return CPU.isEmpty() ? original : CPU;
    }

    static int usagePercent(long elapsed, long used, int capacity) {
        if (elapsed <= 0 || used < 0 || capacity <= 0) return -1;
        return (int)Math.round(Math.min(100.0, 100.0 * used / elapsed / capacity));
    }

    private static String gameCpuLine() {
        long now = System.nanoTime();
        if (!sampled || now - lastSample >= SAMPLE_INTERVAL) {
            long cpuTime = BambooWindow.getProcessCpuTime();
            int percent = lastCpuTime < 0 || cpuTime < 0 ? -1
                    : usagePercent(now - lastSample, cpuTime - lastCpuTime, LOGICAL_CPUS);
            gameCpu = percent < 0 ? "Game CPU: N/A" : "Game CPU: " + percent + "%";
            lastSample = now;
            lastCpuTime = cpuTime;
            sampled = true;
        }
        return gameCpu;
    }

    private static boolean initializeGpuTiming(ContextCapabilities context) {
        // The legacy capability table contains the game's own calls. Load the
        // optional diagnostic functions only when F3 first requests GPU timing.
        context.glGenQueries = GLContext.getFunctionAddress("glGenQueries");
        context.glBeginQuery = GLContext.getFunctionAddress("glBeginQuery");
        context.glEndQuery = GLContext.getFunctionAddress("glEndQuery");
        context.glGetQueryiv = GLContext.getFunctionAddress("glGetQueryiv");
        context.glGetQueryObjectiv = GLContext.getFunctionAddress("glGetQueryObjectiv");
        context.glGetQueryObjectui64v = GLContext.getFunctionAddress("glGetQueryObjectui64v");
        return context.glGenQueries != 0
                && context.glBeginQuery != 0 && context.glEndQuery != 0 && context.glGetQueryiv != 0
                && context.glGetQueryObjectiv != 0 && context.glGetQueryObjectui64v != 0
                && GL15.glGetQueryi(GL33.GL_TIME_ELAPSED, GL15.GL_QUERY_COUNTER_BITS) > 0;
    }

    public static void beginGpuFrame(boolean showDebug) {
        if (!MOBILEGL || (!showDebug && !awaitingFrameInterval())) return;
        beginGpuFrame(showDebug, System.nanoTime());
    }

    private static boolean awaitingFrameInterval() {
        return gpuQuery != 0 && gpuFrameInterval == 0;
    }

    static void beginGpuFrame(boolean showDebug, long now) {
        if (awaitingFrameInterval()) gpuFrameInterval = now - gpuFrameStart;
        if (!showDebug || (attemptedGpuSample && now - lastGpuAttempt < SAMPLE_INTERVAL)) return;
        attemptedGpuSample = true;
        lastGpuAttempt = now;

        ContextCapabilities context = GLContext.getCapabilities();
        if (gpuContext != context) {
            gpuContext = context;
            gpuQuery = 0;
            measuringGpu = false;
            gameGpu = GPU_LABEL + "N/A";
            gpuTimingSupported = initializeGpuTiming(context);
        }
        if (!gpuTimingSupported) return;

        if (gpuQuery != 0) {
            // Keep the pending query across F3 toggles so reopening cannot start an extra sample.
            // MobileGL's regular result path may flush. Read only an available result
            // with the no-wait query mode, and let the normal swap submit the sample.
            if (GL15.glGetQueryObjecti(gpuQuery, GL15.GL_QUERY_RESULT_AVAILABLE) == 0) return;
            long gpuTime = GL33.glGetQueryObjectui64(gpuQuery, GL44.GL_QUERY_RESULT_NO_WAIT);
            int percent = gpuTime > 0 ? usagePercent(gpuFrameInterval, gpuTime, 1) : -1;
            if (percent >= 0) gameGpu = GPU_LABEL + percent + "%";
        } else {
            gpuQuery = GL15.glGenQueries();
            if (gpuQuery == 0) return;
        }
        gpuFrameStart = now;
        gpuFrameInterval = 0;
        GL15.glBeginQuery(GL33.GL_TIME_ELAPSED, gpuQuery);
        measuringGpu = true;
    }

    public static void endGpuFrame() {
        if (measuringGpu) {
            GL15.glEndQuery(GL33.GL_TIME_ELAPSED);
            measuringGpu = false;
        }
    }

    public static List<String> addUsageLines(List<String> lines) {
        // The stock hardware section precedes target-block information.
        lines.add(5, gameCpuLine());
        lines.add(10, gameGpu);
        return lines;
    }
}
