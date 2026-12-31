package dev.bamboo.game;

/** Integrate calibrated device angular velocity into relative GLFW cursor counts. */
final class GyroLook {
    // At 100%, one degree of physical rotation contributes 1 / 0.15 cursor units.
    // The game still applies its own mouse sensitivity and inversion.
    private static final double COUNTS_PER_RADIAN = 180.0 / (Math.PI * 0.15);
    private static final long MAX_GAP_NS = 100_000_000L;
    private static final float DEAD_ZONE = 0.01f;
    private static final float MAX_SPEED = 12f;

    private long previous;
    private int orientation;
    private double dx, dy;

    static long session(long expected, long current, boolean world, boolean foreground,
            boolean blocked) {
        return world && foreground && !blocked && expected == current && (current & 1L) != 0
                ? current : 0L;
    }

    static int sensitivity(int percent) {
        return Math.max(10, Math.min(300, percent));
    }

    void reset() {
        previous = 0;
        dx = dy = 0;
    }

    double dx() {
        return dx;
    }

    double dy() {
        return dy;
    }

    boolean sample(long timestampNs, float x, float y, int rotation, int percent) {
        dx = dy = 0;
        if (timestampNs <= 0 || !Float.isFinite(x) || !Float.isFinite(y)
                || rotation < 0 || rotation > 3 || Math.abs(x) > MAX_SPEED
                || Math.abs(y) > MAX_SPEED) {
            reset();
            return false;
        }

        long last = previous;
        if (timestampNs <= last) return false;
        previous = timestampNs;
        if (last == 0 || orientation != rotation || timestampNs - last > MAX_GAP_NS) {
            orientation = rotation;
            return false;
        }

        // A continuous dead zone rejects static bias without a step at the threshold.
        double rateX = Math.copySign(Math.max(0f, Math.abs(x) - DEAD_ZONE), x);
        double rateY = Math.copySign(Math.max(0f, Math.abs(y) - DEAD_ZONE), y);
        if (rateX == 0 && rateY == 0) return false;

        // Sensor axes follow natural device orientation. Remap the two axes
        // for Surface.ROTATION_* before converting yaw and pitch to cursor deltas.
        double gain = (timestampNs - last) * 1e-9 * COUNTS_PER_RADIAN * sensitivity(percent) / 100;
        switch (rotation) {
            case 0:
                dx = -rateY * gain;
                dy = -rateX * gain;
                break;
            case 1:
                dx = -rateX * gain;
                dy = rateY * gain;
                break;
            case 2:
                dx = rateY * gain;
                dy = rateX * gain;
                break;
            case 3:
                dx = rateX * gain;
                dy = -rateY * gain;
                break;
        }

        return true;
    }
}
