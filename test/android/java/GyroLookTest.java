package dev.bamboo.game;

/** Sensor timestamps are independent of the Android callback or display frame rate. */
public final class GyroLookTest {
    private static final long MS = 1_000_000L;
    private static final long START = 86_400_000L * MS;

    private static void near(double actual, double expected) {
        double tolerance = Math.max(1e-7, Math.abs(expected) * 1e-6);
        assert Math.abs(actual - expected) <= tolerance : actual + " != " + expected;
    }

    private static void session() {
        long active = (1L << 36) | 1;
        long menu = active - 1;
        assert GyroLook.session(active, active, true, true, false) == active;
        assert GyroLook.session(active, 1, true, true, false) == 0;
        assert GyroLook.session(active, 0, true, true, false) == 0;
        assert GyroLook.session(menu, menu, true, true, false) == 0;
        assert GyroLook.session(active, active, false, true, false) == 0;
        assert GyroLook.session(active, active, true, false, false) == 0;
        assert GyroLook.session(active, active, true, true, true) == 0;
    }

    private static void rotation() {
        // Test each physical axis separately. A diagonal alone can hide an X/Y swap.
        int[][] xAxis = {{0, -1}, {-1, 0}, {0, 1}, {1, 0}};
        int[][] yAxis = {{-1, 0}, {0, 1}, {1, 0}, {0, -1}};
        for (int r = 0; r < 4; r++) {
            for (int sign : new int[]{-1, 1}) {
                direction(r, sign, 0, xAxis[r], sign);
                direction(r, 0, sign, yAxis[r], sign);
            }
        }
    }

    private static void direction(int rotation, int x, int y, int[] axis, int sign) {
        GyroLook look = new GyroLook();
        assert !look.sample(START, x, y, rotation, 100);
        assert look.sample(START + 10 * MS, x, y, rotation, 100);
        double distance = Math.hypot(look.dx(), look.dy());
        assert distance > 0;
        near(look.dx(), distance * axis[0] * sign);
        near(look.dy(), distance * axis[1] * sign);
    }

    private static void restAndOutliers() {
        GyroLook look = new GyroLook();
        long t = START;
        for (int i = 0; i < 400; i++) {
            t += 5 * MS;
            float noise = (i % 2 == 0) ? 0.005f : -0.005f;
            assert !look.sample(t, noise, 0.003f, 1, 300) : i;
        }
        for (float bad : new float[]{Float.NaN, Float.POSITIVE_INFINITY, -13f}) {
            t += 10 * MS;
            assert !look.sample(t, bad, 1, 1, 100);
            t += 10 * MS;
            assert !look.sample(t, 1, bad, 1, 100);
            t += 10 * MS;
            assert !look.sample(t, 1, 0, 1, 100);
            near(look.dx(), 0);
            near(look.dy(), 0);
            t += 10 * MS;
            assert look.sample(t, 1, 0, 1, 100);
            assert Double.isFinite(look.dx()) && look.dx() < 0;
            near(look.dy(), 0);
        }
    }

    private static void discontinuities() {
        GyroLook look = new GyroLook();
        long t = START;
        assert !look.sample(t, 1, 0, 1, 100);
        t += 10 * MS;
        assert look.sample(t, 1, 0, 1, 100);
        double step = look.dx();
        assert !look.sample(t, 1, 0, 1, 100);
        assert !look.sample(t - MS, 1, 0, 1, 100);
        near(look.dx(), 0);
        t += 100 * MS;
        assert look.sample(t, 1, 0, 1, 100);
        near(look.dx(), 10 * step);
        t += 100 * MS + 1;
        assert !look.sample(t, 1, 0, 1, 100);
        t += 10 * MS;
        assert look.sample(t, 1, 0, 1, 100);
        near(look.dx(), step);

        // No mixed-axis step during a flip between the two landscape orientations.
        t += 10 * MS;
        assert !look.sample(t, 1, 0, 3, 100);
        t += 10 * MS;
        assert look.sample(t, 1, 0, 3, 100);
        near(look.dx(), -step);

        // A new control session can begin well inside the normal sampling interval.
        look.reset();
        near(look.dx(), 0);
        near(look.dy(), 0);
        t += MS;
        assert !look.sample(t, 0, 1, 3, 100);
        t += 10 * MS;
        assert look.sample(t, 0, 1, 3, 100);
        near(look.dx(), 0);
        near(look.dy(), step);
    }

    private static double integrate(int stepMs, int percent) {
        GyroLook look = new GyroLook();
        double distance = 0;
        for (int ms = 0; ms <= 1000; ms += stepMs) {
            if (look.sample(START + ms * MS, 1, 0, 1, percent)) {
                distance -= look.dx();
                near(look.dy(), 0);
            }
        }
        return distance;
    }

    public static void main(String[] args) {
        session();
        rotation();
        restAndOutliers();
        discontinuities();
        double normal = integrate(10, 100);
        // 1 rad/s minus the continuous dead zone, at 0.15 degrees per cursor count.
        near(normal, Math.toDegrees(0.99) / 0.15);
        near(integrate(5, 100), normal);
        near(integrate(20, 100), normal);
        near(integrate(10, 10), normal * 0.1);
        near(integrate(10, 300), normal * 3);
        near(integrate(10, -1), normal * 0.1);
        near(integrate(10, 301), normal * 3);
        System.out.println("Gyroscope rotation, timing and sensitivity passed");
    }
}
