package dev.bamboo.terrain;

import static org.lwjgl.glfw.GLFW.*;
import static org.lwjgl.opengl.GL11.GL_QUADS;
import static org.lwjgl.opengl.GL33C.*;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Random;
import org.lwjgl.opengl.GL;
import org.lwjgl.system.MemoryUtil;

/** Exact color and depth readback from a hidden OpenGL framebuffer. */
public final class TerrainFacingPixelsTest {
    private static final int WIDTH = 168;
    private static final int STRIDE = 28;
    private static final int POSITION = 4;
    private static final TerrainFaceCulling.DrawFactory<Draw> DRAW = Draw::new;

    private record Draw(int indices, int instances, int firstIndex, int baseVertex, int baseInstance) {}
    private record Quad(int[][] points, int id) {}

    public static void main(String[] args) {
        List<Quad> quads = geometry();
        assertFallback(quads);
        assertRanges();
        ByteBuffer original = mesh(quads);
        ByteBuffer grouped = mesh(quads);
        int[] bounds = TerrainFaceCulling.group(grouped, STRIDE, POSITION, quads.size() * 4, quads.size() * 6);
        if (bounds == null || original.equals(grouped) || grouped.position() != 19) {
            throw new AssertionError("Fixture did not exercise mesh grouping");
        }
        verifyOrder(original, grouped, bounds, quads.size());

        if (!glfwInit()) throw new IllegalStateException("A desktop OpenGL context is required");
        glfwWindowHint(GLFW_VISIBLE, GLFW_FALSE);
        glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
        glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 3);
        glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_COMPAT_PROFILE);
        long window = glfwCreateWindow(WIDTH, WIDTH, "Terrain pixel fixture", 0, 0);
        if (window == 0) {
            glfwTerminate();
            throw new IllegalStateException("Could not create the test framebuffer");
        }
        try {
            glfwMakeContextCurrent(window);
            GL.createCapabilities();
            verifyPixels(original, grouped, bounds, quads.size());
        } finally {
            glfwDestroyWindow(window);
            glfwTerminate();
            MemoryUtil.memFree(original);
            MemoryUtil.memFree(grouped);
        }
    }

    private static List<Quad> geometry() {
        var result = new ArrayList<Quad>();
        for (int x = 1; x <= 13; x += 3) {
            for (int z = 1; z <= 13; z += 3) {
                int height = 1 + (x + z) % 7;
                for (int face = 0; face < 6; face++) {
                    result.add(face(x, height, z, face, result.size() + 1));
                }
            }
        }
        // Duplicate coplanar geometry must preserve the winning color under LEQUAL.
        result.add(face(4, 5, 7, 2, result.size() + 1));
        result.add(face(4, 5, 7, 2, result.size() + 1));
        Collections.shuffle(result, new Random(156));
        return result;
    }

    private static Quad face(int x, int y, int z, int side, int id) {
        int axis = side / 2;
        int[] start = {x, y, z};
        if (side % 2 == 0) start[axis]++;
        int u = (axis + (side % 2 == 0 ? 1 : 2)) % 3;
        int v = (axis + (side % 2 == 0 ? 2 : 1)) % 3;
        int[][] points = {start, start.clone(), start.clone(), start.clone()};
        points[1][u]++;
        points[2][u]++;
        points[2][v]++;
        points[3][v]++;
        return new Quad(points, id);
    }

    private static ByteBuffer mesh(List<Quad> quads) {
        ByteBuffer bytes = MemoryUtil.memAlloc(19 + STRIDE * quads.size() * 4).order(ByteOrder.nativeOrder());
        bytes.position(19);
        for (Quad quad : quads) {
            for (int[] p : quad.points) {
                int id = quad.id;
                bytes.putInt(id).putFloat(p[0]).putFloat(p[1]).putFloat(p[2]);
                bytes.putFloat((id % 7 + 1) / 8f).putFloat((id % 13 + 1) / 14f).putFloat((id % 17 + 1) / 18f);
            }
        }
        return bytes.flip().position(19);
    }

    private static void assertFallback(List<Quad> quads) {
        ByteBuffer unknown = mesh(quads);
        ByteBuffer untouched = mesh(quads);
        try {
            int index = unknown.limit() - STRIDE + POSITION;
            unknown.putFloat(index, 0.75f);
            untouched.putFloat(index, 0.75f);
            if (TerrainFaceCulling.group(unknown, STRIDE, POSITION, quads.size() * 4, quads.size() * 6) != null
                    || !unknown.equals(untouched)) throw new AssertionError("Mixed geometry was modified");
            var draws = new ArrayList<Draw>();
            TerrainFaceCulling.append(draws, 12, 1, 24, 52, 3, null, 63, true, DRAW);
            if (!draws.equals(List.of(new Draw(12, 1, 24, 52, 3)))) {
                throw new AssertionError("Fallback changed the original offsets");
            }
        } finally {
            MemoryUtil.memFree(unknown);
            MemoryUtil.memFree(untouched);
        }
    }

    private static void assertRanges() {
        if (TerrainFaceCulling.hiddenFaces(-2.1, 0, 0, 0, 0, 0) != 1
                || TerrainFaceCulling.hiddenFaces(-2, 0, 0, 0, 0, 0) != 0
                || TerrainFaceCulling.hiddenFaces(18.9, 0, 0, 0, 0, 0) != 0
                || TerrainFaceCulling.hiddenFaces(19, 0, 0, 0, 0, 0) != 2) {
            throw new AssertionError("Did not use the camera block coordinate");
        }
        int[] boundaries = {0, 6, 12, 18, 24, 30, 36};
        var ranges = new ArrayList<Draw>();
        int mask = (1 << 1) | (1 << 4);
        TerrainFaceCulling.append(ranges, 36, 1, 0, 47, 2, boundaries, mask, true, DRAW);
        if (!ranges.equals(List.of(new Draw(6, 1, 0, 47, 2), new Draw(12, 1, 12, 47, 2),
                new Draw(6, 1, 30, 47, 2)))) throw new AssertionError("Did not merge adjacent visible groups");
        ranges.clear();
        TerrainFaceCulling.append(ranges, 36, 1, 0, 47, 2, boundaries, mask, false, DRAW);
        if (!ranges.equals(List.of(new Draw(36, 1, 0, 47, 2)))) throw new AssertionError("Direct path split a group");

        int[] fullyHidden = {0, 12, 12, 12, 12, 12, 12};
        TerrainFaceCulling.append(ranges, 12, 1, 0, 0, 0, fullyHidden, 1, true, DRAW);
        if (ranges.size() != 1) throw new AssertionError("Appended a wholly hidden mesh to a nonempty group");
        ranges.clear();
        TerrainFaceCulling.append(ranges, 12, 1, 0, 0, 0, fullyHidden, 1, true, DRAW);
        if (!ranges.equals(List.of(new Draw(6, 1, 0, 0, 0)))) throw new AssertionError("Left an empty command group");
    }

    private static void verifyOrder(ByteBuffer original, ByteBuffer grouped, int[] bounds, int count) {
        for (int face = 0; face < 6; face++) {
            int lastOriginal = -1;
            for (int quad = bounds[face] / 6; quad < bounds[face + 1] / 6; quad++) {
                int start = grouped.position() + quad * STRIDE * 4;
                int id = grouped.getInt(start);
                int source = lastOriginal + 1;
                while (source < count && original.getInt(original.position() + source * STRIDE * 4) != id) source++;
                if (source == count) throw new AssertionError("Reordered a coplanar face in its group");
                int from = original.position() + source * STRIDE * 4;
                for (int byteIndex = 0; byteIndex < STRIDE * 4; byteIndex++) {
                    if (original.get(from + byteIndex) != grouped.get(start + byteIndex)) {
                        throw new AssertionError("Changed a vertex attribute");
                    }
                }
                lastOriginal = source;
            }
        }
    }

    private static void verifyPixels(ByteBuffer original, ByteBuffer grouped, int[] bounds, int quads) {
        int program = program();
        glUseProgram(program);
        glViewport(0, 0, WIDTH, WIDTH);
        glEnable(GL_CULL_FACE);
        glEnable(GL_DEPTH_TEST);
        glDepthFunc(GL_LEQUAL);
        glClearColor(0, 0, 0, 1);
        int vao = glGenVertexArrays();
        glBindVertexArray(vao);
        int indices = glGenBuffers();
        glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, indices);
        var elements = MemoryUtil.memAllocInt(quads * 6);
        for (int i = 0; i < quads; i++) {
            int base = 4 * i;
            elements.put(base).put(base + 1).put(base + 2).put(base + 2).put(base + 3).put(base);
        }
        glBufferData(GL_ELEMENT_ARRAY_BUFFER, elements.flip(), GL_STATIC_DRAW);
        MemoryUtil.memFree(elements);
        int vertexBuffer = glGenBuffers();
        glBindBuffer(GL_ARRAY_BUFFER, vertexBuffer);
        glEnableVertexAttribArray(0);
        glEnableVertexAttribArray(1);
        glVertexAttribPointer(0, 3, GL_FLOAT, false, STRIDE, POSITION);
        glVertexAttribPointer(1, 3, GL_FLOAT, false, STRIDE, 16);
        int eye = glGetUniformLocation(program, "eye");
        int forward = glGetUniformLocation(program, "forward");
        int right = glGetUniformLocation(program, "right");
        int up = glGetUniformLocation(program, "up");
        boolean reducedArrayDraw = false;
        for (float[] camera : new float[][] {
                {-6, 22, -4}, {24, 23, -5}, {22, 23, 22}, {-6, 22, 25},
                {7, -7, 22}, {8, 27, 9}, {8, 8, 8}, {-3, 10, -3},
                {-4, 14, 20}, {29, -9, 29}, {-303, 612, -575} }) {
            float[] direction = normalize(new float[] {8 - camera[0], 5 - camera[1], 7 - camera[2]});
            float[] side = normalize(new float[] {-direction[2], 0, direction[0]});
            float[] vertical = cross(side, direction);
            uniform(eye, camera);
            uniform(forward, direction);
            uniform(right, side);
            uniform(up, vertical);
            byte[] baseline = readback(original, List.of(new Draw(quads * 6, 1, 0, 0, 0)));
            int hidden = TerrainFaceCulling.hiddenFaces(camera[0], camera[1], camera[2], 0, 0, 0);
            for (boolean indirect : new boolean[] {false, true}) {
                var ranges = new ArrayList<Draw>();
                TerrainFaceCulling.append(ranges, quads * 6, 1, 0, 0, 0, bounds, hidden, indirect, DRAW);
                if (!indirect && ranges.size() != 1) throw new AssertionError("Direct path split a draw");
                if (!java.util.Arrays.equals(baseline, readback(grouped, ranges))) {
                    throw new AssertionError("Different pixels or depth at " + java.util.Arrays.toString(camera));
                }
            }
            long range = TerrainFaceCulling.visibleVertices(GL_QUADS, 0, quads * 4, bounds, hidden);
            int first = (int) (range >>> 32);
            int count = (int) range;
            byte[] arrayBaseline = readback(original, () -> glDrawArrays(GL_QUADS, 0, quads * 4));
            byte[] arrayCulled = readback(grouped, () -> glDrawArrays(GL_QUADS, first, count));
            if (!java.util.Arrays.equals(arrayBaseline, arrayCulled)) {
                throw new AssertionError("Array draw changed color or depth at " + java.util.Arrays.toString(camera));
            }
            reducedArrayDraw |= first > 0 && count < quads * 4;
        }
        if (!reducedArrayDraw) throw new AssertionError("No array draw used a reduced range with a nonzero offset");
        glDeleteBuffers(vertexBuffer);
        glDeleteBuffers(indices);
        glDeleteVertexArrays(vao);
        glDeleteProgram(program);
        System.out.println("Opaque face grouping preserved RGBA and depth for indexed and array draws");
    }

    private static byte[] readback(ByteBuffer vertices, List<Draw> draws) {
        return readback(vertices, () -> {
            for (Draw draw : draws) {
                glDrawElementsBaseVertex(GL_TRIANGLES, draw.indices, GL_UNSIGNED_INT,
                        Integer.BYTES * (long) draw.firstIndex, draw.baseVertex);
            }
        });
    }

    private static byte[] readback(ByteBuffer vertices, Runnable draws) {
        glBufferData(GL_ARRAY_BUFFER, vertices, GL_STATIC_DRAW);
        glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
        draws.run();
        ByteBuffer bytes = MemoryUtil.memAlloc(WIDTH * WIDTH * 8);
        try {
            glReadPixels(0, 0, WIDTH, WIDTH, GL_RGBA, GL_UNSIGNED_BYTE, bytes);
            boolean drawn = false;
            for (int i = 0; i < WIDTH * WIDTH * 4; i += 4) drawn |= bytes.get(i) != 0;
            if (!drawn) throw new AssertionError("Fixture produced an empty image");
            glReadPixels(0, 0, WIDTH, WIDTH, GL_DEPTH_COMPONENT, GL_FLOAT, bytes.position(WIDTH * WIDTH * 4));
            byte[] result = new byte[bytes.capacity()];
            bytes.position(0).get(result);
            if (glGetError() != GL_NO_ERROR) throw new AssertionError("OpenGL readback failed");
            return result;
        } finally {
            MemoryUtil.memFree(bytes.position(0));
        }
    }

    private static int program() {
        int vertex = shader(GL_VERTEX_SHADER, """
                #version 330
                layout(location=0) in vec3 position;
                layout(location=1) in vec3 color;
                uniform vec3 eye, forward, right, up;
                out vec3 pixelColor;
                void main() {
                    vec3 p = position - eye;
                    float z = dot(p, forward);
                    gl_Position = vec4(1.2 * dot(p, right), 1.2 * dot(p, up), 1.000098 * z - 0.20001, z);
                    pixelColor = color;
                }
                """);
        int fragment = shader(GL_FRAGMENT_SHADER, """
                #version 330
                in vec3 pixelColor;
                out vec4 color;
                void main() { color = vec4(pixelColor, 1.0); }
                """);
        int program = glCreateProgram();
        glAttachShader(program, vertex);
        glAttachShader(program, fragment);
        glLinkProgram(program);
        if (glGetProgrami(program, GL_LINK_STATUS) == GL_FALSE) throw new AssertionError(glGetProgramInfoLog(program));
        glDeleteShader(vertex);
        glDeleteShader(fragment);
        return program;
    }

    private static int shader(int type, String source) {
        int shader = glCreateShader(type);
        glShaderSource(shader, source);
        glCompileShader(shader);
        if (glGetShaderi(shader, GL_COMPILE_STATUS) == GL_FALSE) throw new AssertionError(glGetShaderInfoLog(shader));
        return shader;
    }

    private static void uniform(int location, float[] v) {
        glUniform3f(location, v[0], v[1], v[2]);
    }

    private static float[] normalize(float[] v) {
        float scale = (float) (1 / Math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]));
        return new float[] {v[0] * scale, v[1] * scale, v[2] * scale};
    }

    private static float[] cross(float[] a, float[] b) {
        return new float[] {a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]};
    }
}
