package dev.bamboo.terrain;

import dev.bamboo.agent.ClientPatches;
import dev.bamboo.input.TextWidgetPatch;
import dev.bamboo.startup.StartupSignals;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.Set;

/** Installs Bamboo's adapters before the game starts resolving renderer classes. */
public final class LauncherAgent {
    private LauncherAgent() {}

    public static void premain(String clientPath, Instrumentation instrumentation) {
        // Resolve the host headless option before mods can request a desktop X11 toolkit.
        java.awt.GraphicsEnvironment.isHeadless();
        instrumentation.addTransformer(new LwjglJniTable());
        installTextWidgets(instrumentation, clientPath);
        ClassLoader loader = ClassLoader.getSystemClassLoader();
        String gameLoader = System.getProperty("bamboo.android.gameLoader", "vanilla");

        if (Boolean.getBoolean("bamboo.android.vulkanGame") && "vanilla".equals(gameLoader) &&
                clientPath != null) {
            try {
                if (VulkanSurfacePatch.install(Path.of(clientPath), loader, instrumentation))
                    System.setProperty("bamboo.android.vulkanPatched", "true");
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo Vulkan window lifecycle: " + error);
            }
        }

        try {
            if (StartupSignals.available()) {
                if ("neoforge".equals(gameLoader)) StartupModProgress.install(instrumentation);
                if (clientPath != null) StartupPatch.install(Path.of(clientPath), instrumentation);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo startup: original loading screen available (" + error + ")");
        }

        if (clientPath != null && ("fabric".equals(gameLoader) || "quilt".equals(gameLoader)
                || "neoforge".equals(gameLoader))) {
            try {
                GpuHudPatch.installModded(Path.of(clientPath), gameLoader, instrumentation);
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo F3: using original GPU sampling (" + error + ")");
            }
        }

        if ("neoforge".equals(gameLoader)) {
            try {
                NeoForgePerformance.install(instrumentation);
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo: NeoForge startup CPU sampling unavailable (" + error +
                        ")");
            }
        }

        try {
            FrameLimitPatch.install(instrumentation, loader, gameLoader, clientPath);
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo frame pacing: using original FPS limiter (" + error + ")");
        }

        try {
            if (!"vanilla".equals(gameLoader) || clientPath == null) return;

            Path client = Path.of(clientPath);
            if (ClientPatches.matchesClientSha1(client,
                    System.getProperty("bamboo.android.clientSha1"))) {
                installGpuSampler(client, loader, instrumentation);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo Android game adapters: " + error);
        }
    }

    static boolean isGameLoader(String mode, ClassLoader loader, Module module,
            ClassLoader system) {
        if (mode.equals("vanilla")) return loader == system;
        if (mode.equals("neoforge") || mode.equals("forge"))
            return module != null && "minecraft".equals(module.getName());

        if (loader == null) return false;

        String knot = mode.equals("quilt") ? "org.quiltmc.loader.impl.launch.knot."
                : "net.fabricmc.loader.impl.launch.knot.";
        String name = loader.getClass().getName();

        return name.equals(knot + "KnotClassLoader") ||
                name.equals(knot + "KnotCompatibilityClassLoader");
    }

    private static void installTextWidgets(Instrumentation instrumentation, String clientPath) {
        if (!StartupSignals.available() || clientPath == null) return;

        Module helper = StartupSignals.class.getModule();
        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(Module module, ClassLoader loader, String name,
                    Class<?> redefining, ProtectionDomain domain, byte[] bytes) {
                if (loader == null || name == null || redefining != null
                        || (name.indexOf('/') != -1 && !name.startsWith("net/minecraft/"))) {
                    return null;
                }

                try {
                    byte[] result = TextWidgetPatch.transform(bytes);
                    if (result == null) return null;

                    if (module != null && module.isNamed() && !module.canRead(helper)) {
                        instrumentation.redefineModule(module, Set.of(helper), Map.of(), Map.of(),
                                Set.of(), Map.of());
                    }

                    return result;
                } catch (RuntimeException | LinkageError unsupported) {
                    return null;
                }
            }
        });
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
