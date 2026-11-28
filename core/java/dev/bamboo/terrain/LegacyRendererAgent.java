package dev.bamboo.terrain;

import dev.bamboo.atlas.AtlasAgent;
import dev.bamboo.atlas.AtlasMods;
import dev.bamboo.legacy.LegacyAtlasAgent;
import java.io.IOException;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.ClassNode;

/** Loads the shared renderer hooks on a Java 8-compatible game JVM. */
public final class LegacyRendererAgent {
    private LegacyRendererAgent() {}

    public static void premain(String clientPath, Instrumentation agent) {
        String mappingPath = System.getProperty("bamboo.minecraft.clientMappings");
        boolean vanilla = "vanilla".equals(System.getProperty("bamboo.minecraft.loader", "vanilla"));
        ClassLoader loader = ClassLoader.getSystemClassLoader();
        try {
            if (clientPath == null || !enabled()) return;
            if (!vanilla) {
                LegacyAtlasAgent.premain(clientPath, agent);
                return;
            }
            installVanilla(Paths.get(clientPath), System.getProperty("bamboo.minecraft.clientSha1"),
                    mappingPath == null ? null : Paths.get(mappingPath), loader, agent,
                    loader.getResource("org/lwjgl/opengl/Display.class") != null);
        } catch (Exception | LinkageError failure) {
            System.err.println("Bamboo terrain: using original legacy renderer (" + failure + ")");
        }
    }

    public static void installVanilla(Path client, String sha1, Path mappingPath,
            ClassLoader loader, Instrumentation agent, boolean legacyAtlas) throws Exception {
        if (!enabled() || AtlasMods.shouldSkipOnClasspath(loader)) return;
        AtlasMappings bundled = mappingPath == null ? AtlasMappings.bundledLegacyRenderer(sha1) : null;
        if ((!legacyAtlas && mappingPath == null && bundled == null)
                || !AtlasAgent.matchesClientSha1(client, sha1)) return;
        Map<String, byte[]> replacements = new HashMap<>();
        if (legacyAtlas) {
            try {
                replacements.putAll(LegacyAtlasAgent.prepareVanilla(client, null));
            } catch (Exception | LinkageError failure) {
                System.err.println("Bamboo atlas: using original legacy uploads (" + failure + ")");
            }
        }
        boolean atlasPrepared = !replacements.isEmpty();
        boolean geometryPrepared = false;
        if (bundled != null || mappingPath != null) {
            try {
                AtlasMappings names = bundled == null ? new AtlasMappings(mappingPath) : bundled;
                if (!atlasPrepared) {
                    try (ZipFile jar = new ZipFile(client.toFile())) {
                        replacements.putAll(LegacyNativeAtlasPatch.prepare(names, name -> readClass(jar, name)));
                        atlasPrepared = !replacements.isEmpty();
                    } catch (Exception | LinkageError failure) {
                        System.err.println("Bamboo atlas: using original native-image uploads (" + failure + ")");
                    }
                }
                Map<String, byte[]> geometry = prepare(client, names, replacements);
                geometryPrepared = !geometry.isEmpty();
                replacements.putAll(geometry);
            } catch (Exception | LinkageError failure) {
                System.err.println("Bamboo terrain: using original legacy geometry (" + failure + ")");
            }
        }
        Map<String, byte[]> verified = AtlasAgent.patchClasses(client, loader, replacements.keySet(),
                (name, bytes) -> replacements.get(name));
        if (AtlasAgent.install(loader, agent, verified)) {
            if (atlasPrepared) System.err.println("Bamboo atlas: installed vanilla legacy atlas adapter");
            if (geometryPrepared) System.err.println("Bamboo terrain: installed legacy renderer hooks");
        }
    }

    private static boolean enabled() {
        String mode = System.getProperty("bamboo.terrain", "atlas");
        return "atlas".equals(mode) || "on".equals(mode);
    }

    private static Map<String, byte[]> prepare(Path client, AtlasMappings names, Map<String, byte[]> atlas)
            throws IOException {
        Map<String, byte[]> result = new HashMap<>();
        try (ZipFile jar = new ZipFile(client.toFile())) {
            String modelName = CubeCornerHooks.MODEL;
            ClassNode model = read(jar, names.type(modelName));
            ClassNode cube = read(jar, names.type(modelName + "$Cube"));
            ClassNode vertex = read(jar, names.type(modelName + "$Vertex"));
            if (model != null && cube != null && vertex != null && LegacyCubeCornerPatch.apply(names, model, cube, vertex)) {
                for (ClassNode type : new ClassNode[] {model, cube, vertex}) result.put(type.name, write(type));
            } else if (cube == null && vertex == null) {
                ClassNode displayCube = read(jar, names.type(DisplayListCubePatch.CUBE));
                ClassNode face = read(jar, names.type(DisplayListCubePatch.FACE));
                ClassNode corner = read(jar, names.type(DisplayListCubePatch.VERTEX));
                if (displayCube != null && face != null && corner != null
                        && DisplayListCubePatch.apply(names, displayCube, face, corner)) {
                    for (ClassNode type : new ClassNode[] {displayCube, face, corner}) result.put(type.name, write(type));
                }
            }
            ClassNode particle = read(jar, names.type(LegacyParticleQuadPatch.PARTICLE));
            if (particle != null && LegacyParticleQuadPatch.apply(names, particle)) {
                result.put(particle.name, write(particle));
            } else if (particle == null) {
                ClassNode billboard = read(jar, names.type(BillboardParticlePatch.PARTICLE));
                if (billboard != null && BillboardParticlePatch.apply(names, billboard)) {
                    result.put(billboard.name, write(billboard));
                }
            }
            result.putAll(ArrayTerrainFacingPatch.prepare(names, name -> {
                if (result.containsKey(name)) return null;
                byte[] patched = atlas.get(name);
                if (patched != null) return patched;
                return readClass(jar, name);
            }));
        }
        return result;
    }

    private static ClassNode read(ZipFile jar, String name) throws IOException {
        byte[] contents = readClass(jar, name);
        if (contents == null) return null;
        ClassNode node = new ClassNode();
        new ClassReader(contents).accept(node, ClassReader.EXPAND_FRAMES);
        return name.equals(node.name) ? node : null;
    }

    private static byte[] readClass(ZipFile jar, String name) throws IOException {
        ZipEntry entry = jar.getEntry(name + ".class");
        return entry == null ? null : AtlasAgent.read(jar.getInputStream(entry));
    }

    private static byte[] write(ClassNode type) {
        ClassWriter writer = new ClassWriter(ClassWriter.COMPUTE_FRAMES);
        type.accept(writer);
        return writer.toByteArray();
    }
}
