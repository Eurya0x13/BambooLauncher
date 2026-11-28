package dev.bamboo.terrain;

/** Position results owned by one cube compilation on the current render thread. */
public final class CubeCornerScratch {
    private static final ThreadLocal<CubeCornerScratch> PER_THREAD =
            ThreadLocal.withInitial(CubeCornerScratch::new);

    public final Object[] positions = new Object[8];
    public int valid;
    public boolean packedCornersInitialized;
    private boolean inUse;
    private double[] scaled;

    private CubeCornerScratch() {}

    public static CubeCornerScratch acquire() {
        CubeCornerScratch scratch = PER_THREAD.get();
        if (scratch.inUse) return null;
        scratch.inUse = true;
        scratch.valid = 0;
        return scratch;
    }

    public static void release(CubeCornerScratch scratch) {
        if (scratch != null) scratch.inUse = false;
    }

    public static void reset(CubeCornerScratch scratch) {
        if (scratch != null) scratch.valid = 0;
    }

    public double[] scaledPositions() {
        if (scaled == null) scaled = new double[8 * 3];
        return scaled;
    }
}
