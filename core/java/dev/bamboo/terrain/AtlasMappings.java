package dev.bamboo.terrain;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.StringReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import org.objectweb.asm.Type;

/** The client mapping is used only to resolve symbols. The class files still determine the layout. */
final class AtlasMappings {
    private static final String SEPARATOR = " -> ";
    private final Map<String, String> classes = new HashMap<>();
    private final Map<String, Map<String, String>> members = new HashMap<>();
    private final boolean named;

    AtlasMappings(Path path) throws IOException {
        this(path == null ? null : () -> Files.newBufferedReader(path));
    }

    @FunctionalInterface
    private interface ReaderSource {
        BufferedReader open() throws IOException;
    }

    private AtlasMappings(ReaderSource source) throws IOException {
        named = source == null;
        if (named) return;
        // Descriptors can reference classes later in the file.
        try (BufferedReader input = source.open()) {
            for (String line; (line = input.readLine()) != null;) {
                if (line.isEmpty() || Character.isWhitespace(line.charAt(0)) || line.startsWith("#")) continue;
                int to = line.lastIndexOf(SEPARATOR);
                if (to >= 0 && line.endsWith(":")) {
                    classes.put(internal(line.substring(0, to)), internal(line.substring(to + 4, line.length() - 1)));
                }
            }
        }
        try (BufferedReader input = source.open()) {
            Map<String, String> symbols = null;
            for (String line; (line = input.readLine()) != null;) {
                if (line.isEmpty() || line.startsWith("#")) continue;
                int to = line.lastIndexOf(SEPARATOR);
                if (to < 0) continue;
                if (!Character.isWhitespace(line.charAt(0))) {
                    String owner = internal(line.substring(0, to));
                    symbols = relevant(owner) ? new HashMap<>() : null;
                    if (symbols != null) members.put(type(owner), symbols);
                } else if (symbols != null) {
                    readMember(symbols, line.substring(0, to).trim(), line.substring(to + 4));
                }
            }
        }
    }

    static AtlasMappings bundledLegacyRenderer(String clientSha1) throws IOException {
        if (clientSha1 == null || clientSha1.length() != 40) return null;
        InputStream stream = AtlasMappings.class.getResourceAsStream("legacy-renderer-mappings.txt");
        if (stream == null) return null;
        String key = "[" + clientSha1 + "]";
        StringBuilder section = new StringBuilder();
        boolean found = false;
        try (BufferedReader input = new BufferedReader(new InputStreamReader(stream, StandardCharsets.UTF_8))) {
            for (String line; (line = input.readLine()) != null;) {
                if (line.startsWith("[")) {
                    if (found) break;
                    found = line.equals(key);
                } else if (found) {
                    section.append(line).append('\n');
                }
            }
        }
        if (!found) return null;
        String mappings = section.toString();
        return new AtlasMappings(() -> new BufferedReader(new StringReader(mappings)));
    }

    private static boolean relevant(String name) {
        return name.startsWith("net/minecraft/client/renderer/texture/")
                || name.startsWith("net/minecraft/client/renderer/chunk/")
                || name.startsWith("net/minecraft/client/renderer/state/level/")
                || name.equals("net/minecraft/client/renderer/state/QuadParticleRenderState")
                || name.equals("net/minecraft/client/particle/SingleQuadParticle")
                || name.equals("net/minecraft/client/particle/Particle")
                || name.startsWith("com/mojang/renderpearl/api/")
                || name.startsWith("com/mojang/blaze3d/vertex/MeshData")
                || name.startsWith("com/mojang/blaze3d/vertex/VertexFormat")
                || name.equals("com/mojang/blaze3d/pipeline/RenderPipeline")
                || name.equals("com/mojang/blaze3d/vertex/VertexBuffer")
                || name.equals("com/mojang/blaze3d/vertex/BufferUploader")
                || name.equals("com/mojang/blaze3d/vertex/VertexBufferUploader")
                || name.equals("com/mojang/blaze3d/vertex/Tesselator")
                || name.startsWith("com/mojang/blaze3d/vertex/BufferBuilder")
                || name.equals("com/mojang/blaze3d/vertex/ByteBufferBuilder")
                || name.equals("com/mojang/blaze3d/vertex/DefaultVertexFormat")
                || name.equals("com/mojang/blaze3d/vertex/VertexConsumer")
                || name.equals("com/mojang/blaze3d/vertex/PoseStack$Pose")
                || name.equals("com/mojang/blaze3d/systems/RenderSystem")
                || name.equals("com/mojang/blaze3d/platform/GlStateManager")
                || name.equals("com/mojang/blaze3d/platform/GLX")
                || name.equals("net/minecraft/client/renderer/ChunkBufferBuilderPack")
                || name.equals("net/minecraft/client/renderer/ChunkRenderList")
                || name.equals("net/minecraft/client/renderer/RenderList")
                || name.equals("net/minecraft/client/renderer/VboRenderList")
                || name.equals("net/minecraft/world/level/BlockLayer")
                || name.equals("net/minecraft/client/renderer/RenderType")
                || name.equals("net/minecraft/client/renderer/DynamicGpuData$IndexedDraw")
                || name.equals("net/minecraft/world/phys/Vec3")
                || name.equals("net/minecraft/core/BlockPos")
                || name.equals("net/minecraft/core/BlockPos$MutableBlockPos")
                || name.equals("net/minecraft/core/Vec3i")
                || name.equals("net/minecraft/client/model/geom/ModelPart")
                || name.startsWith("net/minecraft/client/model/geom/ModelPart$")
                || name.equals(DisplayListCubePatch.CUBE)
                || name.equals(DisplayListCubePatch.FACE)
                || name.equals(DisplayListCubePatch.VERTEX)
                || name.equals("com/mojang/math/Quaternion")
                || name.equals("com/mojang/math/Vector3f")
                || name.equals("com/mojang/math/Vector4f")
                || name.equals("net/minecraft/client/renderer/LevelRenderer")
                || name.equals("net/minecraft/client/renderer/LevelRenderer$RenderChunkInfo")
                || name.equals("net/minecraft/client/renderer/block/model/BakedQuad")
                || name.startsWith("net/minecraft/client/resources/model/geometry/BakedQuad");
    }

    private void readMember(Map<String, String> symbols, String declaration, String runtime) {
        int open = declaration.indexOf('(');
        int start = 0;
        if (Character.isDigit(declaration.charAt(0))) {
            start = declaration.indexOf(':', declaration.indexOf(':') + 1) + 1;
        }
        int space = declaration.indexOf(' ', start);
        String result = descriptor(declaration.substring(start, space));
        String name;
        String desc;
        if (open < 0) {
            name = declaration.substring(space + 1);
            desc = result;
        } else {
            name = declaration.substring(space + 1, open);
            // Inlined frames name another owner's method, not a member of this class.
            if (name.contains(".")) return;
            String parameters = declaration.substring(open + 1, declaration.indexOf(')', open));
            StringBuilder method = new StringBuilder("(");
            if (!parameters.isEmpty()) {
                for (String parameter : parameters.split(",")) method.append(descriptor(parameter));
            }
            desc = method.append(')').append(result).toString();
        }
        String key = runtime + " " + desc;
        String previous = symbols.putIfAbsent(key, name);
        if (previous != null && !previous.equals(name)) symbols.put(key, "");
    }

    private static String internal(String name) {
        return name.replace('.', '/');
    }

    String type(String name) {
        return named ? name : classes.getOrDefault(name, name);
    }

    String member(String owner, String runtime, String desc) {
        if (named) return runtime;
        Map<String, String> symbols = members.get(owner);
        return symbols == null ? null : symbols.get(runtime + " " + desc);
    }

    String runtimeMember(String owner, String symbol, String desc) {
        if (named) return symbol;
        Map<String, String> symbols = members.get(owner);
        if (symbols == null) return null;
        String match = null;
        String suffix = " " + desc;
        for (Map.Entry<String, String> entry : symbols.entrySet()) {
            String key = entry.getKey();
            if (!entry.getValue().equals(symbol) || !key.endsWith(suffix)) continue;
            if (match != null) return null;
            match = key.substring(0, key.length() - suffix.length());
        }
        return match;
    }

    private String descriptor(String name) {
        if (name.endsWith("[]")) return "[" + descriptor(name.substring(0, name.length() - 2));
        switch (name) {
            case "boolean": return "Z";
            case "byte": return "B";
            case "short": return "S";
            case "char": return "C";
            case "int": return "I";
            case "long": return "J";
            case "float": return "F";
            case "double": return "D";
            case "void": return "V";
            default: return Type.getObjectType(type(internal(name))).getDescriptor();
        }
    }
}
