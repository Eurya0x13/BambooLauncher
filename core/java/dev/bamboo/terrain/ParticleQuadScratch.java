package dev.bamboo.terrain;

/** Per-thread positions for the stock camera quaternion used by old particle renderers. */
public final class ParticleQuadScratch {
    private static final ThreadLocal<ParticleQuadScratch> CURRENT =
            ThreadLocal.withInitial(ParticleQuadScratch::new);

    public final float[] rotated = new float[12];
    private final float[] positioned = new float[12];
    private Class<?> quaternion;
    private int x, y, z, w;
    public boolean valid;

    private ParticleQuadScratch() {}

    public static ParticleQuadScratch current() {
        return CURRENT.get();
    }

    public boolean reuse(Class<?> type, float x, float y, float z, float w) {
        int xBits = Float.floatToRawIntBits(x);
        int yBits = Float.floatToRawIntBits(y);
        int zBits = Float.floatToRawIntBits(z);
        int wBits = Float.floatToRawIntBits(w);
        if (valid && quaternion == type && this.x == xBits && this.y == yBits && this.z == zBits && this.w == wBits) {
            return true;
        }
        valid = false;
        quaternion = type;
        this.x = xBits;
        this.y = yBits;
        this.z = zBits;
        this.w = wBits;
        return false;
    }

    @SuppressWarnings("strictfp") // Java 8 also has to round the product before translation.
    public strictfp float[] position(float x, float y, float z, float size) {
        for (int i = 0; i < rotated.length; i += 3) {
            positioned[i] = rotated[i] * size + x;
            positioned[i + 1] = rotated[i + 1] * size + y;
            positioned[i + 2] = rotated[i + 2] * size + z;
        }
        return positioned;
    }

    @SuppressWarnings("strictfp")
    public strictfp float[] billboard(float x, float y, float z, float rightX, float rightZ, float size) {
        float px = x * size, nx = -x * size;
        float py = y * size, ny = -y * size;
        float pz = z * size, nz = -z * size;
        float rx = rightX * size, rz = rightZ * size;
        positioned[0] = nx - rx;
        positioned[1] = ny;
        positioned[2] = nz - rz;
        positioned[3] = nx + rx;
        positioned[4] = py;
        positioned[5] = nz + rz;
        positioned[6] = px + rx;
        positioned[7] = py;
        positioned[8] = pz + rz;
        positioned[9] = px - rx;
        positioned[10] = ny;
        positioned[11] = pz - rz;
        return positioned;
    }
}
