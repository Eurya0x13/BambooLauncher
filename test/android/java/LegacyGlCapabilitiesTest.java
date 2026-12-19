import java.lang.reflect.Method;
import java.nio.FloatBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import org.lwjgl.BufferUtils;
import org.lwjgl.LWJGLException;
import org.lwjgl.opengl.BambooDebugText;
import org.lwjgl.opengl.BambooHardware;
import org.lwjgl.opengl.ContextCapabilities;
import org.lwjgl.opengl.GL11;
import org.lwjgl.opengl.GLContext;

/** Exercises the packaged LWJGL 2 capability initializer against a real GL context. */
public final class LegacyGlCapabilitiesTest {
    private static native void rejectDrawArrays();

    private static native void prepareText();

    private static native void clearText();

    private static native int[] readText();

    private static native void setGpuQueryReady(boolean ready);

    private static native int[] gpuQueryCalls();

    public static void main(String[] args) throws Exception {
        System.setProperty("bamboo.android.legacyMobileGL", "true");
        GLContext.loadOpenGLLibrary();

        try {
            GLContext.useContext(new Object());
            ContextCapabilities caps = GLContext.getCapabilities();
            if (!caps.OpenGL11 || !caps.OpenGL13 || !caps.OpenGL14 || !caps.OpenGL15 ||
                    !caps.OpenGL30 || caps.OpenGL21 || caps.GL_ARB_compatibility) {
                throw new AssertionError("Unexpected vanilla capability selection");
            }

            if (GL11.glGetString(GL11.GL_RENDERER).isEmpty()) {
                throw new AssertionError("Could not query the backend renderer");
            }

            GL11.glTranslatef(3, 5, 7);
            FloatBuffer matrix = BufferUtils.createFloatBuffer(16);
            GL11.glGetFloat(GL11.GL_MODELVIEW_MATRIX, matrix);

            if (matrix.get(12) != 3 || matrix.get(13) != 5 || matrix.get(14) != 7) {
                throw new AssertionError("LWJGL 2 did not reach the Zig matrix stack");
            }

            checkDebugText();
            checkGpuTiming();
            GLContext.useContext(null);
            rejectDrawArrays();

            try {
                GLContext.useContext(new Object());
                throw new AssertionError(
                        "Capability initialization accepted a missing drawing entry");
            } catch (LWJGLException expected) {
                if (!expected.getMessage().contains("glDrawArrays")) throw expected;
            }
        } finally {
            GLContext.useContext(null);
            GLContext.unloadOpenGLLibrary();
        }

        System.out.println(
                "LWJGL 2 capabilities, debug glyph batching and GPU query cadence passed");
    }

    private static void checkDebugText() {
        prepareText();
        int[] original = drawText("A\u00e9");
        int[] batched = drawText("AB");

        if (original[0] != 2 || batched[0] != 1 ||
                original[1] == original[16] || !Arrays.equals(Arrays.copyOfRange(original, 1, 17),
                    Arrays.copyOfRange(batched, 1, 17))) {
            throw new AssertionError("Debug batching changed glyph pixels or draw count");
        }
    }

    private static void checkGpuTiming() throws Exception {
        Method begin = BambooHardware.class.getDeclaredMethod("beginGpuFrame", boolean.class,
                long.class);
        begin.setAccessible(true);
        long start = 42;
        long second = 1_000_000_000L;
        debugFrame(begin, false, start - 1);
        checkGpuCalls(0, 0, 0, 0, 0);
        debugFrame(begin, true, start);
        debugFrame(begin, false, start + 16_000_000L);
        debugFrame(begin, true, start + second - 1);
        checkGpuCalls(1, 1, 1, 0, 0);

        debugFrame(begin, true, start + second);
        checkGpuCalls(1, 2, 2, 1, 1);
        checkGpuLine("50%");
        debugFrame(begin, true, start + second + 20_000_000L);

        setGpuQueryReady(false);
        debugFrame(begin, true, start + 2 * second);
        checkGpuCalls(1, 2, 2, 2, 1);
        checkGpuLine("50%");
        setGpuQueryReady(true);
        debugFrame(begin, true, start + 2 * second + 16_000_000L);
        debugFrame(begin, false, start + 3 * second);
        checkGpuCalls(1, 2, 2, 2, 1);
        debugFrame(begin, true, start + 3 * second);
        checkGpuCalls(1, 3, 3, 3, 2);
        checkGpuLine("40%");

        GLContext.useContext(new Object());
        debugFrame(begin, true, start + 4 * second);
        checkGpuCalls(2, 4, 4, 3, 2);
        checkGpuLine("N/A");
    }

    private static void debugFrame(Method begin, boolean visible, long now) throws Exception {
        begin.invoke(null, visible, now);
        BambooHardware.endGpuFrame();
    }

    private static void checkGpuCalls(int... expected) {
        int[] calls = gpuQueryCalls();
        if (!Arrays.equals(calls, expected))
            throw new AssertionError("GPU calls " + Arrays.toString(calls));
    }

    private static void checkGpuLine(String expected) {
        var hardware = new ArrayList<>(Collections.nCopies(10, ""));
        String line = BambooHardware.addUsageLines(hardware).get(10);
        if (!line.equals("Game GPU (est.): " + expected)) throw new AssertionError(line);
    }

    private static int[] drawText(String line) {
        clearText();
        BambooDebugText.beginLine(line);
        drawGlyph(-1, 0);
        drawGlyph(0, 1);
        BambooDebugText.endLine();

        return readText();
    }

    private static void drawGlyph(float left, float right) {
        BambooDebugText.beginGlyph(GL11.GL_TRIANGLE_STRIP);
        BambooDebugText.texCoord(0, 0);
        BambooDebugText.vertex(left, -1, 0);
        BambooDebugText.texCoord(0, 1);
        BambooDebugText.vertex(left, 1, 0);
        BambooDebugText.texCoord(1, 0);
        BambooDebugText.vertex(right, -1, 0);
        BambooDebugText.texCoord(1, 1);
        BambooDebugText.vertex(right, 1, 0);
        BambooDebugText.endGlyph();
    }
}
