package dev.bamboo.terrain;

import dev.bamboo.atlas.AtlasAgent;
import dev.bamboo.input.TextWidgetPatch;
import dev.bamboo.startup.StartupSignals;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.util.Map;

/** Installs Bamboo's adapters before the game starts resolving renderer classes. */
public final class LauncherAgent {
    private LauncherAgent() {}

    public static void premain(String clientPath, Instrumentation instrumentation) {
        TextWidgetPatch.install(instrumentation, clientPath);
        ClassLoader loader = ClassLoader.getSystemClassLoader();
        String mode = System.getProperty("bamboo.terrain", "atlas");
        boolean regions = "on".equals(mode);
        boolean atlas = regions || "atlas".equals(mode);
        String atlasLoader = System.getProperty("bamboo.android.atlasLoader", "vanilla");
        String mappingPath = System.getProperty("bamboo.android.clientMappings");
        if (Boolean.getBoolean("bamboo.android.vulkanGame") && "vanilla".equals(atlasLoader) && clientPath != null) {
            try {
                if (VulkanSurfacePatch.install(Path.of(clientPath), loader, instrumentation))
                    System.setProperty("bamboo.android.vulkanPatched", "true");
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo Vulkan window lifecycle: " + error);
            }
        }
        try {
            if (StartupSignals.available()) {
                if ("neoforge".equals(atlasLoader)) StartupModProgress.install(instrumentation);
                if (clientPath != null) StartupPatch.install(Path.of(clientPath), instrumentation);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo startup: original loading screen available (" + error + ")");
        }
        if (clientPath != null && ("fabric".equals(atlasLoader) || "quilt".equals(atlasLoader)
                || "neoforge".equals(atlasLoader))) {
            try {
                GpuHudPatch.installModded(Path.of(clientPath), atlasLoader, instrumentation);
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo F3: using original GPU sampling (" + error + ")");
            }
        }
        if ("fabric".equals(atlasLoader) || "quilt".equals(atlasLoader)) {
            try {
                if (clientPath != null) {
                    MinecraftAgent.installModded(Path.of(clientPath), mappingPath == null ? null : Path.of(mappingPath),
                            loader, instrumentation, atlasLoader, atlas);
                }
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo terrain: " + atlasLoader + " integration unavailable (" + error + ")");
            }
            return;
        }
        if ("neoforge".equals(atlasLoader) || "forge".equals(atlasLoader)) {
            boolean neo = "neoforge".equals(atlasLoader);
            if (neo) {
                try {
                    NeoForgePerformance.install(instrumentation);
                } catch (Exception | LinkageError error) {
                    System.err.println("Bamboo: NeoForge startup CPU sampling unavailable (" + error + ")");
                }
            }
            try {
                if (clientPath != null) {
                    MinecraftAgent.installModded(Path.of(clientPath), null, loader, instrumentation, atlasLoader, atlas);
                }
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo terrain: " + atlasLoader + " integration unavailable (" + error + ")");
            }
            return;
        }
        try {
            FrameLimitPatch.install(instrumentation, loader);
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo frame pacing: using original FPS limiter (" + error + ")");
        }

        boolean adaptDraws = regions || Boolean.getBoolean("bamboo.terrain.stats");
        try {
            if (clientPath == null) return;
            Path client = Path.of(clientPath);
            boolean verified = false;
            try {
                verified = AtlasAgent.install(loader, instrumentation, checkedRenderer(client, loader, atlas, adaptDraws));
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo terrain: using original renderer (" + error + ")");
            }
            if (verified || AtlasAgent.matchesClientSha1(client, System.getProperty("bamboo.android.clientSha1"))) {
                installGpuSampler(client, loader, instrumentation);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo Android game adapters: " + error);
        }
    }

    static boolean isGameLoader(String mode, ClassLoader loader, Module module, ClassLoader system) {
        if (mode.equals("vanilla")) return loader == system;
        if (mode.equals("neoforge")) return module != null && "minecraft".equals(module.getName());
        if (loader == null) return false;
        String knot = mode.equals("quilt") ? "org.quiltmc.loader.impl.launch.knot." : "net.fabricmc.loader.impl.launch.knot.";
        String name = loader.getClass().getName();
        return name.equals(knot + "KnotClassLoader") || name.equals(knot + "KnotCompatibilityClassLoader");
    }

    static Map<String, byte[]> checkedRenderer(Path client, ClassLoader loader, boolean atlas, boolean adaptDraws)
            throws Exception {
        String path = System.getProperty("bamboo.android.clientMappings");
        Map<String, byte[]> replacements = MinecraftAgent.prepare(client, path == null ? null : Path.of(path), loader,
                atlas, true);
        if (atlas && adaptDraws && TerrainPatch.supports(client)) {
            Map<String, byte[]> regions = AtlasAgent.patchClasses(client, loader, TerrainPatch.CLASSES,
                    (name, original) -> TerrainPatch.transform(name, replacements.getOrDefault(name, original)));
            replacements.putAll(regions);
            System.err.println("Bamboo terrain: region draw hooks active");
        }
        return replacements;
    }

    private static void installGpuSampler(Path client, ClassLoader loader,
            Instrumentation instrumentation) {
        try {
            if (GpuHudPatch.install(client, loader, instrumentation)) {
                System.err.println("Bamboo F3: GPU HUD sampling enabled (1 Hz)");
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo F3: using original GPU sampling (" + error + ")");
        }
    }

}
