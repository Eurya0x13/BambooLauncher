package dev.bamboo.terrain;

import dev.bamboo.atlas.AtlasAgent;
import dev.bamboo.atlas.AtlasMods;
import java.io.IOException;
import java.io.InputStream;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** Installs game-side rendering optimizations on the JVM supplied by either launcher. */
public final class MinecraftAgent {
    private MinecraftAgent() {}

    public static void premain(String clientPath, Instrumentation instrumentation) {
        if (clientPath == null) return;
        String mode = System.getProperty("bamboo.terrain", "atlas");
        if (!"on".equals(mode) && !"atlas".equals(mode)) return;
        try {
            Path client = Path.of(clientPath);
            String path = System.getProperty("bamboo.minecraft.clientMappings");
            Path mappings = path == null ? null : Path.of(path);
            ClassLoader loader = ClassLoader.getSystemClassLoader();
            String modLoader = System.getProperty("bamboo.minecraft.loader", "vanilla");
            if ("vanilla".equals(modLoader)) {
                AtlasAgent.install(loader, instrumentation, prepare(client, mappings, loader, true, true));
            } else {
                installModded(client, mappings, loader, instrumentation, modLoader, true);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo Minecraft: using original renderer (" + error + ")");
        }
    }

    static void installModded(Path client, Path mappings, ClassLoader loader, Instrumentation instrumentation,
            String modLoader, boolean optimize) throws Exception {
        if (!optimize) return;
        switch (modLoader) {
            case "fabric", "quilt" -> KnotAtlas.install(client, mappings, loader, instrumentation,
                    "quilt".equals(modLoader), optimize);
            case "neoforge", "forge" -> NeoForgeAtlas.install(instrumentation,
                    "neoforge".equals(modLoader) ? "NeoForge" : "Forge", optimize);
            default -> { }
        }
    }

    static Map<String, AtlasPatch.Replacement> prepareVisuals(AtlasMappings names, AtlasPatch.Classes classes,
            boolean optimize) {
        Map<String, AtlasPatch.Replacement> patches = new HashMap<>();
        if (optimize) {
            try {
                // 1.13–1.16.5 advances animation in the sprite and uploads NativeImage mipmaps.
                // Later layouts expose a separate ticker or an atlas render batch.
                Map<String, byte[]> nativeAtlas = LegacyNativeAtlasPatch.prepare(names, classes::read);
                if (nativeAtlas.isEmpty()) {
                    patches.putAll(AtlasPatch.prepare(names, classes));
                } else {
                    for (var replacement : nativeAtlas.entrySet()) {
                        String owner = replacement.getKey();
                        patches.put(owner, new AtlasPatch.Replacement(classes.read(owner), replacement.getValue()));
                    }
                }
                System.err.println("Bamboo terrain: animated sprites active");
            } catch (IOException | RuntimeException error) {
                System.err.println("Bamboo terrain: using original atlas uploads (" + error + ")");
            }
            prepareRendererOptimizations(names, classes, patches);
        }
        return patches;
    }

    private static void prepareRendererOptimizations(AtlasMappings names, AtlasPatch.Classes classes,
            Map<String, AtlasPatch.Replacement> patches) {
        try {
            if (CubeCornerPatch.apply(names, classes, patches)) {
                System.err.println("Bamboo terrain: entity cube corners prepared");
            }
        } catch (IOException | RuntimeException error) {
            System.err.println("Bamboo terrain: using original entity vertices (" + error + ")");
        }
        try {
            if (ParticleQuadPatch.apply(names, classes, patches)) {
                System.err.println("Bamboo terrain: particle quad optimization prepared");
            }
        } catch (IOException | RuntimeException error) {
            System.err.println("Bamboo terrain: using original particle vertices (" + error + ")");
        }
        try {
            if (TerrainFacingPatch.apply(names, classes, patches)) {
                System.err.println("Bamboo terrain: opaque face culling prepared");
            }
        } catch (IOException | RuntimeException error) {
            System.err.println("Bamboo terrain: using original opaque mesh draws (" + error + ")");
        }
    }

    // Mod loader entry points retain the original iterator anchors used by renderer mixins.
    static Map<String, byte[]> prepare(Path client, Path mappings, ClassLoader loader, boolean optimize,
            boolean sectionTraversal) throws Exception {
        if (optimize && loader != null && AtlasMods.shouldSkipOnClasspath(loader)) return new HashMap<>();
        try (ZipFile jar = new ZipFile(client.toFile())) {
            AtlasPatch.Classes classes = name -> {
                String resource = name + ".class";
                ZipEntry entry = jar.getEntry(resource);
                if (entry == null) return null;
                byte[] contents;
                try (InputStream input = jar.getInputStream(entry)) {
                    contents = input.readAllBytes();
                }
                if (loader != null) {
                    try (InputStream effective = loader.getResourceAsStream(resource)) {
                        if (effective == null || !MessageDigest.isEqual(contents, effective.readAllBytes())) {
                            throw new IOException("unexpected class-path entry for " + name);
                        }
                    }
                }
                return contents;
            };
            AtlasMappings bundled = null;
            if (optimize && mappings == null) {
                // Mojang mapping downloads start at 1.14.4. The original client digest
                // selects bundled symbols for the earlier obfuscated renderer.
                String sha1 = System.getProperty("bamboo.android.clientSha1",
                        System.getProperty("bamboo.minecraft.clientSha1"));
                AtlasMappings candidate = AtlasMappings.bundledLegacyRenderer(sha1);
                if (candidate != null && AtlasAgent.matchesClientSha1(client, sha1)) bundled = candidate;
            }
            var names = bundled == null ? new AtlasMappings(mappings) : bundled;
            var patches = prepareVisuals(names, classes, optimize);
            if (optimize && sectionTraversal) {
                try {
                    if (SectionTraversalPatch.apply(names, classes, patches)) {
                        System.err.println("Bamboo terrain: section traversal prepared");
                    }
                } catch (IOException | RuntimeException error) {
                    System.err.println("Bamboo terrain: using original section traversal (" + error + ")");
                }
            }
            return patchedBytes(patches);
        }
    }

    private static Map<String, byte[]> patchedBytes(Map<String, AtlasPatch.Replacement> patches) {
        Map<String, byte[]> replacements = new HashMap<>();
        patches.forEach((name, patch) -> replacements.put(name, patch.patched()));
        return replacements;
    }
}
