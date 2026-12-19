package dev.bamboo.terrain;

import com.sun.management.OperatingSystemMXBean;

/** CPU sampling used by the independent early display module. */
public final class NeoForgeCpu {
    private static final long INTERVAL = 1_000_000_000L;
    private static boolean sampled;
    private static long sampledAt;
    private static long previousCpuTime = -1;
    private static double load = -1;

    private NeoForgeCpu() {}

    public static synchronized double processLoad(OperatingSystemMXBean os) {
        long now = System.nanoTime();
        if (sampled && now - sampledAt < INTERVAL) return load;

        double measured = os.getProcessCpuLoad();
        long currentCpuTime = os.getProcessCpuTime();
        load = measured >= 0 && measured <= 1 ? measured : loadBetween(previousCpuTime,
                currentCpuTime, now - sampledAt, os.getAvailableProcessors());
        sampledAt = now;
        previousCpuTime = currentCpuTime;
        sampled = true;

        return load;
    }

    static double loadBetween(long previous, long current, long elapsed, int processors) {
        if (previous < 0 || current < previous || elapsed <= 0 || processors <= 0) return -1;
        return Math.min(1.0, (double) (current - previous) / elapsed / processors);
    }

    public static String formatSystemLoad(String format, Object[] args) {
        if (args.length == 1 && args[0] instanceof Number percent) {
            double value = percent.doubleValue();
            if (!(value >= 0 && value <= 100)) return "CPU: N/A";
        }

        return String.format(format, args);
    }
}
