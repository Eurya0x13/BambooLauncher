package dev.bamboo.terrain;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HexFormat;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FrameNode;
import org.objectweb.asm.tree.analysis.Analyzer;
import org.objectweb.asm.tree.analysis.BasicVerifier;

/** Exercises the matcher and merged renderer hooks on actual client classes. */
public final class TerrainFacingLayoutTest {
    public static void main(String[] args) throws Exception {
        if (args.length % 2 != 0) throw new IllegalArgumentException("Pass client JAR and mapping pairs");
        verifyQueuedRanges();
        for (int i = 0; i < args.length; i += 2) {
            String argument = args[i];
            boolean expected = !argument.startsWith("!");
            Path client = Path.of(expected ? argument : argument.substring(1));
            try (var archive = new ZipFile(client.toFile())) {
                AtlasPatch.Classes classes = name -> {
                    var entry = archive.getEntry(name + ".class");
                    if (entry == null) return null;
                    try (var input = archive.getInputStream(entry)) {
                        return input.readAllBytes();
                    }
                };
                var names = mappings(client, args[i + 1]);
                var patches = new HashMap<String, AtlasPatch.Replacement>();
                String uploader = names.type("com/mojang/blaze3d/vertex/VertexBufferUploader");
                boolean rawArrays = classes.read(uploader) != null;
                if (expected && !rawArrays && !usesArrayDraws(names, classes)) {
                    patches.putAll(AtlasPatch.prepare(names, classes));
                }
                var previous = new HashMap<>(patches);
                if (TerrainFacingPatch.apply(names, classes, patches) != expected) {
                    throw new AssertionError("Unexpected terrain layout for " + client);
                }
                if (expected) {
                    String mandatory = rawArrays ? uploader : patches.keySet().stream().filter(owner -> {
                        var type = new ClassNode();
                        new ClassReader(patches.get(owner).patched()).accept(type, ClassReader.SKIP_FRAMES);
                        return type.methods.stream().anyMatch(method -> method.name.equals("bamboo$finishTerrainLayer")
                                || (method.name.equals("bamboo$groupOpaqueFaces") && (method.access & Opcodes.ACC_STATIC) != 0));
                    }).findFirst().orElseThrow();
                    verifyIncomplete(names, name -> name.equals(mandatory) ? null : classes.read(name));
                    int modified = 0;
                    for (var entry : patches.entrySet()) {
                        if (entry.getValue() == previous.get(entry.getKey())) continue;
                        var type = new ClassNode();
                        new ClassReader(entry.getValue().patched()).accept(type, ClassReader.EXPAND_FRAMES);
                        if (rawArrays && type.name.equals(names.type("net/minecraft/client/renderer/chunk/RenderChunk"))) {
                            verifyRawLayerFrames(names, type);
                        }
                        for (var method : type.methods) {
                            if ((method.access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) == 0) {
                                new Analyzer<>(new BasicVerifier()).analyze(type.name, method);
                            }
                        }
                        modified++;
                    }
                    boolean vertexBuffers = classes.read(names.type("com/mojang/blaze3d/vertex/VertexBuffer")) != null;
                    String builder = names.type("com/mojang/blaze3d/vertex/BufferBuilder");
                    boolean queuedBuffers = patches.get(builder) != previous.get(builder);
                    int expectedClasses = rawArrays ? 6 : vertexBuffers && !queuedBuffers ? 4 : 5;
                    if (modified != expectedClasses) {
                        throw new AssertionError("Unexpected terrain class set");
                    }
                } else if (!patches.isEmpty()) {
                    throw new AssertionError("Changed an unsupported renderer");
                }
                System.out.println(client.getFileName() + " terrain layout " + (expected ? "verified" : "passed through"));
            }
        }
    }

    static AtlasMappings mappings(Path client, String path) throws Exception {
        if (!path.equals("bundled")) return new AtlasMappings(path.equals("-") ? null : Path.of(path));
        String sha1 = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-1").digest(Files.readAllBytes(client)));
        AtlasMappings bundled = AtlasMappings.bundledLegacyRenderer(sha1);
        if (bundled == null) throw new AssertionError("Missing bundled symbols for " + client);
        return bundled;
    }

    private static boolean usesArrayDraws(AtlasMappings names, AtlasPatch.Classes classes) throws Exception {
        byte[] bytes = classes.read(names.type(ChunkLayerFinish.BUILDER + "$DrawState"));
        if (bytes == null) return false;
        var type = new ClassNode();
        new ClassReader(bytes).accept(type, ClassReader.SKIP_CODE);
        return ChunkLayerFinish.method(names, type, "mode", "()I") != null;
    }

    private static void verifyRawLayerFrames(AtlasMappings names, ClassNode chunk) {
        String layer = "net/minecraft/world/level/BlockLayer";
        String signature = "(" + ChunkLayerFinish.ref(names, layer) + "FFF"
                + ChunkLayerFinish.ref(names, ChunkLayerFinish.BUILDER)
                + ChunkLayerFinish.ref(names, "net/minecraft/client/renderer/chunk/CompiledChunk") + ")V";
        var finish = ChunkLayerFinish.method(names, chunk, "preEndLayer", signature);
        if (finish == null) throw new AssertionError("Missing raw terrain layer finish");
        for (var op : finish.instructions) {
            if (op instanceof FrameNode frame && (frame.local == null || frame.local.size() < 2
                    || !chunk.name.equals(frame.local.get(0)) || !names.type(layer).equals(frame.local.get(1)))) {
                throw new AssertionError("Terrain grouping cannot read the chunk and layer after sorting");
            }
        }
    }

    private static void verifyQueuedRanges() {
        int vertexSize = 16;
        int quadSize = 4 * vertexSize;
        int start = 8;
        int second = start + 2 * quadSize;
        int end = second + quadSize;
        var bytes = ByteBuffer.allocate(end + 8).order(ByteOrder.nativeOrder());
        int[][] negativeX = {{3, 1, 1}, {3, 1, 2}, {3, 2, 2}, {3, 2, 1}};
        int[][] positiveX = {{4, 1, 1}, {4, 2, 1}, {4, 2, 2}, {4, 1, 2}};
        writeQuad(bytes.position(start), negativeX, 1);
        writeQuad(bytes, positiveX, 2);
        writeQuad(bytes, negativeX, 3);
        byte[] first = Arrays.copyOfRange(bytes.array(), start, start + quadSize);
        byte[] next = Arrays.copyOfRange(bytes.array(), start + quadSize, second);
        byte[] following = Arrays.copyOfRange(bytes.array(), second, end);
        bytes.position(4).limit(end);

        int[] ranges = TerrainFaceCulling.groupQueued(bytes, start, second, vertexSize, 8, 12);
        if (!Arrays.equals(ranges, new int[] {0, 6, 12, 12, 12, 12, 12})
                || !Arrays.equals(next, Arrays.copyOfRange(bytes.array(), start, start + quadSize))
                || !Arrays.equals(first, Arrays.copyOfRange(bytes.array(), start + quadSize, second))
                || !Arrays.equals(following, Arrays.copyOfRange(bytes.array(), second, end))) {
            throw new AssertionError("Grouping one queued mesh changed another mesh or its vertex data");
        }
        int[] secondRanges = TerrainFaceCulling.groupQueued(bytes, second, end, vertexSize, 4, 6);
        if (!Arrays.equals(secondRanges, new int[] {0, 0, 6, 6, 6, 6, 6}) || bytes.position() != 4 || bytes.limit() != end
                || TerrainFaceCulling.groupQueued(bytes, second + 1, end + 1, vertexSize, 4, 6) != null) {
            throw new AssertionError("Queued mesh offsets or buffer state changed");
        }
        long range = TerrainFaceCulling.visibleVertices(7, 0, 8, ranges, 1);
        if (range != (4L << 32 | 4)
                || TerrainFaceCulling.visibleVertices(4, 0, 8, ranges, 1) != 8
                || TerrainFaceCulling.visibleVertices(7, 4, 8, ranges, 1) != (4L << 32 | 8)
                || TerrainFaceCulling.visibleVertices(7, 0, 7, ranges, 1) != 7) {
            throw new AssertionError("The array draw must use vertex offsets and preserve other primitives");
        }
        ByteBuffer raw = bytes.duplicate().position(second).limit(end).slice();
        if (!Arrays.equals(TerrainFaceCulling.groupRawQuads(raw, vertexSize, 4), secondRanges)
                || TerrainFaceCulling.groupRawQuads(raw.position(1), vertexSize, 4) != null) {
            throw new AssertionError("Raw upload ranges must start at the beginning of the buffer");
        }
    }

    private static void writeQuad(ByteBuffer bytes, int[][] points, int marker) {
        for (int[] p : points) {
            bytes.putFloat(p[0]).putFloat(p[1]).putFloat(p[2]).putInt(marker);
        }
    }

    private static void verifyIncomplete(AtlasMappings names, AtlasPatch.Classes classes) throws Exception {
        var incomplete = new HashMap<String, AtlasPatch.Replacement>();
        try {
            if (TerrainFacingPatch.apply(names, classes, incomplete)) {
                throw new AssertionError("Installed an incomplete terrain patch");
            }
        } catch (IllegalStateException expected) {
            if (!expected.getMessage().contains("SectionCompiler")) throw expected;
        }
        if (!incomplete.isEmpty()) throw new AssertionError("Published part of a terrain patch");
    }
}
