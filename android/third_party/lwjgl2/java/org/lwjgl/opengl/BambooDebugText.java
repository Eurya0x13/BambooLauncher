package org.lwjgl.opengl;

/** Batches legacy debug overlay text within each font texture. */
public final class BambooDebugText {
    private static final boolean MOBILEGL = Boolean.getBoolean("bamboo.android.legacyMobileGL");
    private static final int VERTEX_FLOATS = 5;
    private static final int GLYPH_FLOATS = 4 * VERTEX_FLOATS;
    private static float[] vertices = new float[0];
    private static int size;
    private static boolean batching;
    private static float u;
    private static float v;

    private BambooDebugText() {}

    public static void beginLine(String text) {
        batching = false;
        if (!MOBILEGL || text.length() < 2) return;
        for (int i = 0; i < text.length(); i++) {
            char character = text.charAt(i);
            // Plain ASCII uses one font page and has no inline GL state changes.
            if (character < ' ' || character > '~') return;
        }
        int capacity = text.length() * GLYPH_FLOATS;
        if (vertices.length < capacity) vertices = new float[capacity];
        size = 0;
        batching = true;
    }

    public static void beginGlyph(int mode) {
        if (!batching) GL11.glBegin(mode);
    }

    public static void texCoord(float s, float t) {
        if (batching) {
            u = s;
            v = t;
        } else {
            GL11.glTexCoord2f(s, t);
        }
    }

    public static void vertex(float x, float y, float z) {
        if (!batching) {
            GL11.glVertex3f(x, y, z);
            return;
        }
        vertices[size++] = x;
        vertices[size++] = y;
        vertices[size++] = z;
        vertices[size++] = u;
        vertices[size++] = v;
    }

    public static void endGlyph() {
        if (!batching) GL11.glEnd();
    }

    public static void cancelLine() {
        batching = false;
    }

    public static void endLine() {
        if (!batching) return;
        batching = false;
        if (size == 0) return;

        GL11.glBegin(GL11.GL_QUADS);
        try {
            for (int base = 0; base < size; base += GLYPH_FLOATS) {
                // The quad keeps the strip's winding, diagonal and final texture coordinates.
                emit(base + 2 * VERTEX_FLOATS);
                emit(base);
                emit(base + VERTEX_FLOATS);
                emit(base + 3 * VERTEX_FLOATS);
            }
        } finally {
            GL11.glEnd();
        }
    }

    private static void emit(int offset) {
        GL11.glTexCoord2f(vertices[offset + 3], vertices[offset + 4]);
        GL11.glVertex3f(vertices[offset], vertices[offset + 1], vertices[offset + 2]);
    }
}
