package dev.bamboo.legacy;

import dev.bamboo.atlas.AtlasAgent;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.nio.file.Paths;

/** Installs the shared LWJGL 2 rendering adapter on Java 8 and newer. */
public final class LegacyAtlasAgent {
    private LegacyAtlasAgent() {}

    public static void premain(String arguments, Instrumentation agent) {
        String mode = System.getProperty("bamboo.terrain", "atlas");
        if (arguments == null || !("atlas".equals(mode) || "on".equals(mode))) return;
        ClassLoader loader = ClassLoader.getSystemClassLoader();
        String gameLoader = System.getProperty("bamboo.minecraft.loader", "vanilla");
        String sha1 = System.getProperty("bamboo.minecraft.clientSha1");
        try {
            Path client = Paths.get(arguments);
            if ("forge".equals(gameLoader)) {
                ForgeAtlas.install(client, sha1, loader, agent);
            } else if ("vanilla".equals(gameLoader) && AtlasAgent.matchesClientSha1(client, sha1)) {
                installVanilla(client, new LegacyClientClasses(client), loader, agent);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo atlas: using original legacy uploads (" + error + ")");
        }
    }

    static void installVanilla(Path client, LegacyClientClasses classes, ClassLoader loader, Instrumentation agent)
            throws Exception {
        if (AtlasAgent.install(loader, agent, LegacyAtlasLayout.resolve(client, classes).patchClasses(client, loader))) {
            System.err.println("Bamboo atlas: installed vanilla legacy atlas adapter");
        }
    }
}
