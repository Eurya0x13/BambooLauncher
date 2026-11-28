package dev.bamboo.terrain;

import static org.lwjgl.opengl.GL32C.*;

import org.lwjgl.opengl.GL;
import org.lwjgl.system.MemoryStack;
import org.lwjgl.system.MemoryUtil;

import java.nio.ByteBuffer;
import java.nio.ShortBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.NavigableMap;
import java.util.TreeMap;
import java.util.WeakHashMap;

/** Shared vertex storage and indexed batches for the opaque terrain layers. */
public final class TerrainRenderer {
    public interface SectionBuffer {
        Mesh bambooMesh();

        void bambooMesh(Mesh mesh);
    }

    static final boolean ENABLED = "on".equals(System.getProperty("bamboo.terrain"));
    private static final boolean STATS = Boolean.getBoolean("bamboo.terrain.stats");
    private static final int PAGE_VERTICES = (1 << 16) - 4;
    private static final int PAGE_LIMIT = 32;
    private static final int REGION_INDEX_LIMIT = 8 * 1024 * 1024;
    private static final int STRIDE = 32;
    private static final int SECTION_BYTE = 31;
    private static final int REGION_SIZE = 64;
    private static final int SECTIONS_PER_REGION = 64;
    private static final int NO_ATTRIBUTE = -1;

    private static final List<Page> pages = new ArrayList<>();
    private static final List<Batch> pending = new ArrayList<>();
    private static final Map<Object, Shader> shaders = new WeakHashMap<>();
    private static Object program, layer;
    private static Shader shader;
    private static int programId;
    private static double cameraX, cameraY, cameraZ;
    private static int indexBuffer, indexCapacity;
    private static int regionIndexBytes;
    private static ShortBuffer indexScratch;
    private static long statsSince, batchDraws, singleDraws, vanillaDraws, uploadedBytes;
    private static long combinedDraws, combinedSections;
    private static boolean reportedBatch;

    private TerrainRenderer() {}

    private record Region(int x, int y, int z) {
        static Region containing(int x, int y, int z) {
            return new Region(x & -REGION_SIZE, y & -REGION_SIZE, z & -REGION_SIZE);
        }

        byte sectionByte(int x, int y, int z) {
            return (byte)
                    (((x - this.x) >> 4) | (((y - this.y) >> 4) << 2) | (((z - this.z) >> 4) << 4));
        }
    }

    private record Shader(int sectionAttribute, int useRegion, int modelOffset) {
        static Shader find(int program) {
            return new Shader(
                    glGetAttribLocation(program, "BambooSection"),
                    glGetUniformLocation(program, "BambooUseRegion"),
                    glGetUniformLocation(program, "ModelOffset"));
        }

        boolean supportsRegions() {
            // The standard BLOCK format occupies locations 0 through 4.
            return sectionAttribute == TerrainShader.SECTION_ATTRIBUTE
                    && useRegion >= 0
                    && modelOffset >= 0;
        }
    }

    public static final class Mesh {
        private final Batch batch;
        private final int first, capacity;
        private int vertices, x, y, z;

        private Mesh(Batch batch, int first, int capacity) {
            this.batch = batch;
            this.first = first;
            this.capacity = capacity;
        }

        private int indexCount() {
            return vertices / 4 * 6;
        }
    }

    private static final class RegionIndices {
        private final long[] commands = new long[SECTIONS_PER_REGION];
        private int size, buffer, uploadedBytes;
        private boolean current;

        private static long command(Mesh mesh) {
            return (long) mesh.first << 32 | mesh.vertices;
        }

        private boolean matches(Mesh[] meshes, int used) {
            if (size != used) {
                return false;
            }
            for (int i = 0; i < used; i++) {
                if (commands[i] != command(meshes[i])) {
                    return false;
                }
            }
            return true;
        }

        private boolean draw(Mesh[] meshes, int used) {
            // Use the shared sequential indices on the first frame of a new visible set.
            if (!matches(meshes, used)) {
                for (int i = 0; i < used; i++) {
                    commands[i] = command(meshes[i]);
                }
                size = used;
                current = false;
                return false;
            }
            if (!current && !upload(meshes, used)) {
                return false;
            }
            glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, buffer);
            glDrawElements(GL_TRIANGLES, uploadedBytes / Short.BYTES, GL_UNSIGNED_SHORT, 0L);
            return true;
        }

        private boolean upload(Mesh[] meshes, int used) {
            int bytes = 0;
            for (int i = 0; i < used; i++) {
                bytes += meshes[i].indexCount() * Short.BYTES;
            }
            if (regionIndexBytes - uploadedBytes + bytes > REGION_INDEX_LIMIT) {
                return false;
            }
            if (indexScratch == null) {
                indexScratch = MemoryUtil.memAllocShort(PAGE_VERTICES / 4 * 6);
            }
            indexScratch.clear();
            for (int i = 0; i < used; i++) {
                Mesh mesh = meshes[i];
                quadIndices(indexScratch, mesh.first, mesh.vertices);
            }
            indexScratch.flip();
            if (buffer == 0) {
                buffer = glGenBuffers();
            }
            if (buffer == 0) {
                return false;
            }
            glBindBuffer(GL_COPY_WRITE_BUFFER, buffer);
            glBufferData(GL_COPY_WRITE_BUFFER, indexScratch, GL_STATIC_DRAW);
            int allocated = glGetBufferParameteri(GL_COPY_WRITE_BUFFER, GL_BUFFER_SIZE);
            glBindBuffer(GL_COPY_WRITE_BUFFER, 0);
            if (allocated != bytes) {
                return false;
            }
            regionIndexBytes += bytes - uploadedBytes;
            uploadedBytes = bytes;
            current = true;
            return true;
        }

        private void close() {
            if (buffer != 0) {
                glDeleteBuffers(buffer);
                regionIndexBytes -= uploadedBytes;
            }
        }
    }

    private static final class Batch {
        private final Page page;
        private final Region region;
        private final Mesh[] meshes = new Mesh[SECTIONS_PER_REGION];
        private final Map<Object, RegionIndices> indices = new IdentityHashMap<>();
        private int used, references;

        private Batch(Page page, Region region) {
            this.page = page;
            this.region = region;
        }

        private void draw(Shader active) {
            page.bind(active.sectionAttribute);
            offset(active.modelOffset, region.x, region.y, region.z);
            if (used == 1) {
                drawMesh(meshes[0]);
            } else if (indices.computeIfAbsent(layer, key -> new RegionIndices())
                    .draw(meshes, used)) {
                if (STATS) {
                    combinedDraws++;
                    combinedSections += used;
                }
            } else {
                glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, indexBuffer);
                try (MemoryStack stack = MemoryStack.stackPush()) {
                    var counts = stack.mallocInt(used);
                    var offsets = stack.callocPointer(used);
                    var bases = stack.mallocInt(used);
                    for (int i = 0; i < used; i++) {
                        counts.put(i, meshes[i].indexCount());
                        bases.put(i, meshes[i].first);
                    }
                    glMultiDrawElementsBaseVertex(
                            GL_TRIANGLES, counts, GL_UNSIGNED_SHORT, offsets, bases);
                }
            }
            if (STATS) {
                batchDraws++;
                singleDraws += used;
            }
            for (int i = 0; i < used; i++) {
                meshes[i] = null;
            }
            used = 0;
        }

        private void close() {
            indices.values().forEach(RegionIndices::close);
        }
    }

    private static final class Page {
        private final int buffer;
        private final NavigableMap<Integer, Integer> free = new TreeMap<>();
        private final Map<Region, Batch> batches = new HashMap<>();
        private int array, sectionAttribute = NO_ATTRIBUTE, allocations;

        private Page(int buffer) {
            this.buffer = buffer;
            free.put(0, PAGE_VERTICES);
        }

        private Mesh allocate(Region region, int vertices) {
            for (var range : free.entrySet()) {
                int count = range.getValue();
                if (count < vertices) {
                    continue;
                }
                int first = range.getKey();
                free.remove(first);
                if (count != vertices) {
                    free.put(first + vertices, count - vertices);
                }
                Batch batch = batches.computeIfAbsent(region, key -> new Batch(this, key));
                batch.references++;
                allocations++;
                return new Mesh(batch, first, vertices);
            }
            return null;
        }

        private void release(Mesh mesh) {
            int first = mesh.first;
            int count = mesh.capacity;
            var before = free.lowerEntry(first);
            var after = free.higherEntry(first);
            if (after != null && first + count == after.getKey()) {
                count += after.getValue();
                free.remove(after.getKey());
            }
            if (before != null && before.getKey() + before.getValue() == first) {
                first = before.getKey();
                count += before.getValue();
                free.remove(first);
            }
            free.put(first, count);
            if (--mesh.batch.references == 0) {
                batches.remove(mesh.batch.region);
                mesh.batch.close();
            }
            if (--allocations == 0) {
                pages.remove(this);
                glDeleteVertexArrays(array);
                glDeleteBuffers(buffer);
                if (pages.isEmpty() && indexBuffer != 0) {
                    glDeleteBuffers(indexBuffer);
                    indexBuffer = indexCapacity = 0;
                    MemoryUtil.memFree(indexScratch);
                    indexScratch = null;
                }
            }
        }

        private void bind(int positionTag) {
            if (array == 0) {
                array = glGenVertexArrays();
                glBindVertexArray(array);
                glBindBuffer(GL_ARRAY_BUFFER, buffer);
                attribute(0, 3, GL_FLOAT, false, 0);
                attribute(1, 4, GL_UNSIGNED_BYTE, true, 12);
                attribute(2, 2, GL_FLOAT, false, 16);
                glEnableVertexAttribArray(3);
                glVertexAttribIPointer(3, 2, GL_SHORT, STRIDE, 24);
                attribute(4, 3, GL_BYTE, true, 28);
                glBindBuffer(GL_ARRAY_BUFFER, 0);
            } else {
                glBindVertexArray(array);
            }
            if (sectionAttribute != positionTag) {
                if (sectionAttribute != NO_ATTRIBUTE) {
                    glDisableVertexAttribArray(sectionAttribute);
                }
                if (positionTag != NO_ATTRIBUTE) {
                    glBindBuffer(GL_ARRAY_BUFFER, buffer);
                    attribute(positionTag, 1, GL_UNSIGNED_BYTE, false, SECTION_BYTE);
                    glBindBuffer(GL_ARRAY_BUFFER, 0);
                }
                sectionAttribute = positionTag;
            }
        }
    }

    private static void attribute(
            int location, int count, int kind, boolean normalized, int offset) {
        glEnableVertexAttribArray(location);
        glVertexAttribPointer(location, count, kind, normalized, STRIDE, offset);
    }

    private static void quadIndices(ShortBuffer indices, int first, int vertices) {
        for (int v = first; v < first + vertices; v += 4) {
            indices.put((short) v).put((short) (v + 1)).put((short) (v + 2));
            indices.put((short) (v + 2)).put((short) (v + 3)).put((short) v);
        }
    }

    private static void drawMesh(Mesh mesh) {
        glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, indexBuffer);
        glDrawElementsBaseVertex(
                GL_TRIANGLES, mesh.indexCount(), GL_UNSIGNED_SHORT, 0L, mesh.first);
    }

    private static boolean ensureIndices(int vertices) {
        if (vertices <= indexCapacity) {
            return true;
        }
        int capacity =
                Math.min(PAGE_VERTICES, Math.max(1024, Integer.highestOneBit(vertices - 1) << 1));
        // The largest table is 192 KiB, above the default LWJGL stack limit.
        var indices = MemoryUtil.memAllocShort(capacity / 4 * 6);
        try {
            quadIndices(indices, 0, capacity);
            indices.flip();
            if (indexBuffer == 0) {
                indexBuffer = glGenBuffers();
            }
            if (indexBuffer == 0) {
                return false;
            }
            glBindBuffer(GL_COPY_WRITE_BUFFER, indexBuffer);
            glBufferData(GL_COPY_WRITE_BUFFER, indices, GL_STATIC_DRAW);
            int size = glGetBufferParameteri(GL_COPY_WRITE_BUFFER, GL_BUFFER_SIZE);
            glBindBuffer(GL_COPY_WRITE_BUFFER, 0);
            if (size != indices.remaining() * Short.BYTES) {
                return false;
            }
            indexCapacity = capacity;
            return true;
        } finally {
            MemoryUtil.memFree(indices);
        }
    }

    private static Mesh allocate(Region region, int vertices) {
        // Co-locate nearby meshes whenever a page has enough room.
        for (Page page : pages) {
            if (page.batches.containsKey(region)) {
                Mesh mesh = page.allocate(region, vertices);
                if (mesh != null) {
                    return mesh;
                }
            }
        }
        for (Page page : pages) {
            Mesh mesh = page.allocate(region, vertices);
            if (mesh != null) {
                return mesh;
            }
        }
        if (pages.size() >= PAGE_LIMIT) {
            return null;
        }
        int buffer = glGenBuffers();
        if (buffer == 0) {
            return null;
        }
        glBindBuffer(GL_COPY_WRITE_BUFFER, buffer);
        glBufferData(GL_COPY_WRITE_BUFFER, (long) PAGE_VERTICES * STRIDE, GL_DYNAMIC_DRAW);
        int size = glGetBufferParameteri(GL_COPY_WRITE_BUFFER, GL_BUFFER_SIZE);
        glBindBuffer(GL_COPY_WRITE_BUFFER, 0);
        if (size != PAGE_VERTICES * STRIDE) {
            glDeleteBuffers(buffer);
            return null;
        }
        Page page = new Page(buffer);
        pages.add(page);
        return page.allocate(region, vertices);
    }

    public static boolean upload(
            SectionBuffer buffer, ByteBuffer data, int vertices, int x, int y, int z) {
        if (!ENABLED
                || vertices < 4
                || vertices > PAGE_VERTICES
                || (vertices & 3) != 0
                || data.remaining() != vertices * STRIDE
                || !GL.getCapabilities().OpenGL32) {
            return false;
        }
        Mesh previous = buffer.bambooMesh();
        Region region = Region.containing(x, y, z);
        Mesh mesh = previous;
        if (mesh == null || !mesh.batch.region.equals(region) || mesh.capacity < vertices) {
            mesh = allocate(region, vertices);
        }
        if (mesh == null) {
            return false;
        }
        if (!ensureIndices(vertices)) {
            if (mesh != previous) {
                mesh.batch.page.release(mesh);
            }
            return false;
        }
        // The standard BLOCK format pads its final packed normal by one byte.
        // Store the 4x4x4 section offset in that byte without changing any original attributes.
        byte tag = region.sectionByte(x, y, z);
        for (int offset = data.position() + SECTION_BYTE; offset < data.limit(); offset += STRIDE) {
            data.put(offset, tag);
        }
        glBindBuffer(GL_COPY_WRITE_BUFFER, mesh.batch.page.buffer);
        glBufferSubData(GL_COPY_WRITE_BUFFER, (long) mesh.first * STRIDE, data);
        glBindBuffer(GL_COPY_WRITE_BUFFER, 0);
        mesh.vertices = vertices;
        mesh.x = x;
        mesh.y = y;
        mesh.z = z;
        if (previous != null && previous != mesh) {
            previous.batch.page.release(previous);
        }
        buffer.bambooMesh(mesh);
        if (STATS) {
            uploadedBytes += data.remaining();
        }
        return true;
    }

    public static void release(SectionBuffer buffer) {
        Mesh mesh = buffer.bambooMesh();
        if (mesh != null) {
            buffer.bambooMesh(null);
            mesh.batch.page.release(mesh);
        }
    }

    public static void beginLayer(
            Object active, int id, Object renderLayer, double x, double y, double z) {
        program = active;
        layer = renderLayer;
        programId = id;
        shader = null;
        cameraX = x;
        cameraY = y;
        cameraZ = z;
    }

    public static boolean enqueue(SectionBuffer buffer) {
        Mesh mesh = buffer.bambooMesh();
        if (mesh == null) {
            return false;
        }
        if (shader == null) {
            shader = shaders.get(program);
            if (shader == null) {
                shader = Shader.find(programId);
                shaders.put(program, shader);
            }
        }
        if (shader.supportsRegions()) {
            Batch batch = mesh.batch;
            if (batch.used == 0) {
                pending.add(batch);
            }
            batch.meshes[batch.used++] = mesh;
        } else {
            // A resource pack can supply its own shader. The stored vertices keep
            // their section-local positions, so draw them with the original offset.
            mesh.batch.page.bind(NO_ATTRIBUTE);
            offset(shader.modelOffset, mesh.x, mesh.y, mesh.z);
            drawMesh(mesh);
            if (STATS) {
                vanillaDraws++;
            }
        }
        return true;
    }

    private static void offset(int uniform, int x, int y, int z) {
        if (uniform >= 0) {
            glUniform3f(
                    uniform, (float) (x - cameraX), (float) (y - cameraY), (float) (z - cameraZ));
        }
    }

    public static void vanillaDraw() {
        if (STATS) {
            vanillaDraws++;
        }
    }

    public static void finishLayer() {
        if (!pending.isEmpty()) {
            glUniform1i(shader.useRegion, 1);
            for (Batch batch : pending) {
                batch.draw(shader);
            }
            glUniform1i(shader.useRegion, 0);
            pending.clear();
            if (!reportedBatch) {
                reportedBatch = true;
                System.err.println("Bamboo terrain: first region submission");
            }
        }
        if (shader != null && shader.modelOffset >= 0) {
            glUniform3f(shader.modelOffset, 0, 0, 0);
        }
        program = null;
        layer = null;
        if (STATS) {
            long now = System.nanoTime();
            if (statsSince == 0) {
                statsSince = now;
            } else if (now - statsSince >= 2_000_000_000L) {
                System.err.printf(
                        "Bamboo terrain stats elapsedNs=%d original=%d batchedSections=%d"
                                + " submissions=%d combinedDraws=%d combinedSections=%d pages=%d"
                                + " uploadedBytes=%d%n",
                        now - statsSince,
                        vanillaDraws,
                        singleDraws,
                        batchDraws,
                        combinedDraws,
                        combinedSections,
                        pages.size(),
                        uploadedBytes);
                statsSince = now;
                vanillaDraws =
                        singleDraws =
                                batchDraws = uploadedBytes = combinedDraws = combinedSections = 0;
            }
        }
    }
}
