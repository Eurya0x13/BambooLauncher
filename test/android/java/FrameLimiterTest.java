package dev.bamboo.terrain;

public final class FrameLimiterTest {
    private static int revision;

    private static void timing(int millihz, boolean paced) {
        FrameLimiter.updateTiming(((long)revision << 32) | ((long)millihz << 1) | (paced ? 1 : 0));
    }

    private static void equal(double actual, double expected) {
        if (actual == expected || Math.abs(actual - expected) < 1e-9) return;
        throw new AssertionError("expected " + expected + ", got " + actual);
    }

    private static void cap(int fps, int millihz, double advance) throws Throwable {
        revision++;
        double period = 1.0 / fps;
        FrameLimiter.beforeSwap(0);
        timing(millihz, false);
        equal(FrameLimiter.deadline(1.0, fps), 1.0);
        double late = 1.0 + period * 0.75;
        equal(FrameLimiter.completed(late), late);
        FrameLimiter.beforeSwap(0);
        timing(millihz, false);
        equal(FrameLimiter.deadline(late + period, fps), late + period - advance);
    }

    public static void main(String[] args) throws Throwable {
        cap(60, 120_000, 1.0 / 120);
        cap(120, 120_000, 0);
        cap(60, 60_000, 0);
        cap(60, 119_880, 1.0 / 60 - 1000.0 / 119_880);
        cap(120, 144_000, 1.0 / 120 - 1.0 / 144);
        cap(120, 165_000, 1.0 / 120 - 1.0 / 165);
        cap(144, 144_000, 0);
        cap(165, 165_000, 0);
        cap(60, 0, 0);

        FrameLimiter.beforeSwap(0);
        revision++;
        timing(120_000, false);
        equal(FrameLimiter.deadline(2.0, 60), 2.0);
        double late = FrameLimiter.completed(2.01);
        FrameLimiter.beforeSwap(0);
        revision++;
        timing(144_000, false);
        equal(FrameLimiter.deadline(late + 1.0 / 60, 60), late + 1.0 / 60);

        FrameLimiter.beforeSwap(0);
        timing(144_000, true);
        equal(FrameLimiter.deadline(3.0, 72), Double.NEGATIVE_INFINITY);
        equal(FrameLimiter.completed(3.0), 3.0);
        FrameLimiter.beforeSwap(0);
        timing(144_000, false);
        equal(FrameLimiter.deadline(3.0 + 1.0 / 72, 72), 3.0 + 1.0 / 72);

        FrameLimiter.beforeSwap(0);
        timing(120_000, true);
        equal(FrameLimiter.deadline(4.0, 120), Double.NEGATIVE_INFINITY);
        equal(FrameLimiter.completed(4.0), 4.0);
        FrameLimiter.beforeSwap(0);
        timing(120_000, false);
        equal(FrameLimiter.deadline(4.0 + 1.0 / 120, 120), 4.0 + 1.0 / 120);
    }
}
