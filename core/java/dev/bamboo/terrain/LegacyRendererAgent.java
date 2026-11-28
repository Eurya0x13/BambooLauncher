package dev.bamboo.terrain;

import dev.bamboo.atlas.AtlasAgent;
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

/** Loads the Java 8 versions of the renderer hooks using the stock client and Mojang mappings. */
public final class LegacyRendererAgent {
    private LegacyRendererAgent() {}

    public static void premain(String clientPath, Instrumentation agent) {
        String mappingPath = System.getProperty("bamboo.minecraft.clientMappings");
        if (mappingPath == null) {
            LegacyAtlasAgent.premain(clientPath, agent);
            return;
        }
        String mode = System.getProperty("bamboo.terrain", "atlas");
        if (clientPath == null || !("atlas".equals(mode) || "on".equals(mode))
                || !"vanilla".equals(System.getProperty("bamboo.minecraft.loader", "vanilla"))) return;
        try {
            Path client = Paths.get(clientPath);
            String sha1 = System.getProperty("bamboo.minecraft.clientSha1");
            if (!AtlasAgent.matchesClientSha1(client, sha1)) return;
            AtlasMappings mappings = new AtlasMappings(Paths.get(mappingPath));
            ClassLoader loader = ClassLoader.getSystemClassLoader();
            Map<String, byte[]> replacements = prepare(client, mappings);
            Map<String, byte[]> verified = AtlasAgent.patchClasses(client, loader, replacements.keySet(),
                    (name, bytes) -> replacements.get(name));
            if (AtlasAgent.install(loader, agent, verified)) {
                System.err.println("Bamboo terrain: installed legacy renderer hooks");
            }
        } catch (Exception | LinkageError failure) {
            System.err.println("Bamboo terrain: using original legacy renderer (" + failure + ")");
        }
    }

    private static Map<String, byte[]> prepare(Path client, AtlasMappings names) throws IOException {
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
            }
            result.putAll(ArrayTerrainFacingPatch.prepare(names, name -> {
                ZipEntry entry = jar.getEntry(name + ".class");
                return entry == null || result.containsKey(name) ? null : AtlasAgent.read(jar.getInputStream(entry));
            }));
        }
        return result;
    }

    private static ClassNode read(ZipFile jar, String name) throws IOException {
        ZipEntry entry = jar.getEntry(name + ".class");
        if (entry == null) return null;
        byte[] contents = AtlasAgent.read(jar.getInputStream(entry));
        ClassNode node = new ClassNode();
        new ClassReader(contents).accept(node, ClassReader.EXPAND_FRAMES);
        return name.equals(node.name) ? node : null;
    }

    private static byte[] write(ClassNode type) {
        ClassWriter writer = new ClassWriter(ClassWriter.COMPUTE_FRAMES);
        type.accept(writer);
        return writer.toByteArray();
    }
}
