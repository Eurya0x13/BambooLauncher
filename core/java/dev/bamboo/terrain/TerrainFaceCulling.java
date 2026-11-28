package dev.bamboo.terrain;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.List;

/**
 * Groups intact opaque quads and selects draw ranges.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc1.16.5-0.2.0/src/main/java/me/jellysquid/mods/sodium/client/render/chunk/ChunkRenderManager.java">Sodium's legacy face selection</a>
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/DefaultChunkRenderer.java">Sodium's terrain facing and draw ranges</a>
 */
public final class TerrainFaceCulling {
    private static final int SECTION_SIZE = 16;
    private static final int CAMERA_PADDING = 3;
    private static final int DIRECTIONS = 6;
    private static final int GL_QUADS = 0x0007;
    private static final int MAX_RETAINED_BYTES = 512 * 1024;
    private static final ThreadLocal<Scratch> SCRATCH = ThreadLocal.withInitial(Scratch::new);

    @FunctionalInterface
    public interface DrawFactory<T> {
        T create(int indexCount, int instances, int firstIndex, int baseVertex, int baseInstance);
    }

    private static final class Scratch {
        byte[] directions = new byte[0];
        byte[] vertices = new byte[0];
        final int[] offsets = new int[DIRECTIONS];

        byte[] vertexStorage(int size) {
            if (size > MAX_RETAINED_BYTES) return new byte[size];
            if (vertices.length < size) vertices = new byte[size];
            return vertices;
        }
    }

    private TerrainFaceCulling() {}

    public static int[] group(ByteBuffer input, int stride, int positionOffset, int vertexCount, int indexCount) {
        return group(input, input.position(), input.limit(), stride, positionOffset, vertexCount, indexCount);
    }

    public static int[] groupQueued(ByteBuffer input, int start, int end, int stride, int vertexCount, int indexCount) {
        return group(input, start, end, stride, 0, vertexCount, indexCount);
    }

    public static int[] groupQueuedQuads(ByteBuffer input, int start, int end, int stride, int vertexCount) {
        if (vertexCount <= 0 || vertexCount / 4 > Integer.MAX_VALUE / 6) return null;
        return groupQueued(input, start, end, stride, vertexCount, vertexCount / 4 * 6);
    }

    public static int[] groupRawQuads(ByteBuffer input, int stride, int vertexCount) {
        if (input.position() != 0) return null;
        return groupQueuedQuads(input, 0, input.limit(), stride, vertexCount);
    }

    private static int[] group(ByteBuffer input, int start, int end, int stride, int positionOffset,
            int vertexCount, int indexCount) {
        if (start < 0 || end < start || end > input.limit()) return null;
        int size = end - start;
        if (vertexCount <= 0 || vertexCount % 4 != 0 || (long) vertexCount / 4 * 6 != indexCount
                || positionOffset < 0 || stride < 12 || positionOffset > stride - 12
                || input.isReadOnly() || (long) stride * vertexCount != size) return null;

        ByteBuffer vertices = input.duplicate().order(ByteOrder.nativeOrder());
        int quadSize = stride * 4;
        int quads = vertexCount / 4;
        Scratch scratch = SCRATCH.get();
        byte[] directions;
        if (quads > MAX_RETAINED_BYTES / (4 * 12)) {
            directions = new byte[quads];
        } else {
            if (scratch.directions.length < quads) scratch.directions = new byte[quads];
            directions = scratch.directions;
        }
        int[] offsets = scratch.offsets;
        Arrays.fill(offsets, 0);
        int previous = 0;
        boolean sorted = true;
        for (int quad = 0; quad < quads; quad++) {
            int face = face(vertices, start + quad * quadSize + positionOffset, stride);
            // Moving a known face across arbitrary geometry could change its depth-test ordering.
            if (face < 0) return null;
            directions[quad] = (byte) face;
            offsets[face]++;
            sorted &= face >= previous;
            previous = face;
        }

        int[] boundaries = new int[DIRECTIONS + 1];
        for (int face = 0; face < DIRECTIONS; face++) {
            boundaries[face + 1] = boundaries[face] + 6 * offsets[face];
            offsets[face] = boundaries[face] / 6 * quadSize;
        }
        if (!sorted) {
            byte[] storage = scratch.vertexStorage(size);
            vertices.position(start);
            for (int quad = 0; quad < quads; quad++) {
                int direction = directions[quad];
                int offset = offsets[direction];
                vertices.get(storage, offset, quadSize);
                offsets[direction] += quadSize;
            }
            vertices.position(start);
            vertices.put(storage, 0, size);
        }
        return boundaries;
    }

    // A unit square on the block lattice can meet an orthogonal face only at its boundary.
    private static int face(ByteBuffer bytes, int position, int stride) {
        int a = point(bytes, position);
        int b = point(bytes, position + stride);
        int c = point(bytes, position + 2 * stride);
        int d = point(bytes, position + 3 * stride);
        if ((a | b | c | d) < 0 || b + d - a != c) return -1;
        int ab = b - a;
        int ad = d - a;
        int axisB = axis(ab);
        int axisD = axis(ad);
        if (axisB < 0 || axisD < 0 || axisB == axisD) return -1;
        int normal = 3 - axisB - axisD;
        boolean positive = ((axisB + 1) % 3 == axisD) == ((ab > 0) == (ad > 0));
        return 2 * normal + (positive ? 0 : 1);
    }

    private static int point(ByteBuffer bytes, int offset) {
        float x = bytes.getFloat(offset);
        float y = bytes.getFloat(offset + 4);
        float z = bytes.getFloat(offset + 8);
        int ix = (int) x;
        int iy = (int) y;
        int iz = (int) z;
        if (ix < 0 || ix > SECTION_SIZE || iy < 0 || iy > SECTION_SIZE || iz < 0 || iz > SECTION_SIZE
                || ix != x || iy != y || iz != z) return -1;
        return ix | (iy << 5) | (iz << 10);
    }

    private static int axis(int edge) {
        switch (edge) {
            case 1:
            case -1: return 0;
            case 32:
            case -32: return 1;
            case 1024:
            case -1024: return 2;
            default: return -1;
        }
    }

    public static int hiddenFaces(double x, double y, double z, int sectionX, int sectionY, int sectionZ) {
        return hiddenAxis(x - sectionX) | (hiddenAxis(y - sectionY) << 2) | (hiddenAxis(z - sectionZ) << 4);
    }

    private static int hiddenAxis(double camera) {
        // Compare the camera's block coordinate with the padded section bounds.
        if (camera < 1 - CAMERA_PADDING) return 1;
        if (camera >= SECTION_SIZE + CAMERA_PADDING) return 2;
        return 0;
    }

    /** Packs a single shared-index range as first index in the high word and count in the low word. */
    public static long visibleRange(int[] boundaries, int firstIndex, int indexCount, int hidden, boolean keepCommand) {
        if (boundaries == null || hidden == 0 || firstIndex != 0 || boundaries[DIRECTIONS] != indexCount) {
            return packRange(firstIndex, indexCount);
        }
        int start = indexCount;
        int end = 0;
        for (int face = 0; face < DIRECTIONS; face++) {
            int from = boundaries[face];
            int to = boundaries[face + 1];
            if ((hidden & (1 << face)) == 0 && from != to) {
                start = Math.min(start, from);
                end = to;
            }
        }
        if (start >= end) return packRange(firstIndex, keepCommand ? 6 : 0);
        return packRange(start, end - start);
    }

    public static long visibleVertices(int mode, int first, int count, int[] boundaries, int hidden) {
        if (mode != GL_QUADS || first != 0 || boundaries == null || hidden == 0
                || count < 0 || count % 4 != 0 || count / 4 > Integer.MAX_VALUE / 6) {
            return packRange(first, count);
        }
        long range = visibleRange(boundaries, 0, count / 4 * 6, hidden, false);
        return packRange((int) (range >>> 32) / 6 * 4, (int) range / 6 * 4);
    }

    private static long packRange(int firstIndex, int count) {
        return ((long) firstIndex << 32) | Integer.toUnsignedLong(count);
    }

    public static <T> void append(List<T> draws, int indexCount, int instances, int firstIndex, int baseVertex,
            int baseInstance, int[] boundaries, int hidden, boolean multiDraw, DrawFactory<T> factory) {
        if (boundaries == null || hidden == 0 || firstIndex != 0 || boundaries[DIRECTIONS] != indexCount) {
            draws.add(factory.create(indexCount, instances, firstIndex, baseVertex, baseInstance));
            return;
        }
        if (!multiDraw) {
            long range = visibleRange(boundaries, firstIndex, indexCount, hidden, draws.isEmpty());
            if ((int) range != 0) draws.add(factory.create((int) range, instances, (int) (range >>> 32), baseVertex, baseInstance));
            return;
        }
        int start = -1;
        int end = -1;
        for (int face = 0; face < DIRECTIONS; face++) {
            int from = boundaries[face];
            int to = boundaries[face + 1];
            if ((hidden & (1 << face)) != 0 || from == to) continue;
            if (start == -1) {
                start = from;
            } else if (from != end) {
                draws.add(factory.create(end - start, instances, start, baseVertex, baseInstance));
                start = from;
            }
            end = to;
        }
        if (start >= 0) {
            draws.add(factory.create(end - start, instances, start, baseVertex, baseInstance));
        } else if (draws.isEmpty()) {
            // The game allocates an indirect command slice for every group it has created.
            draws.add(factory.create(6, instances, 0, baseVertex, baseInstance));
        }
    }
}
