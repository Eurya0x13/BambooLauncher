package dev.bamboo.legacy;

import java.nio.FloatBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Map;
import org.lwjgl.BufferUtils;
import org.lwjgl.Sys;
import org.lwjgl.opengl.Display;
import org.lwjgl.util.vector.Vector3f;

/** Verifies the old client's classpath against the bundled binding and host JNI fixture. */
public final class LegacyLwjglBindingTest {
    public static void main(String[] args) throws Exception {
        if (args.length != 4) {
            throw new IllegalArgumentException("Pass the vanilla JAR, its SHA-1, the Bamboo JAR and the utility JAR");
        }
        Path client = Paths.get(args[0]);
        Path bindings = Paths.get(args[2]);
        Path utility = Paths.get(args[3]);
        ClassLoader loader = ClassLoader.getSystemClassLoader();

        requireSource(Sys.class, bindings);
        requireSource(Display.class, bindings);
        requireSource(Vector3f.class, utility);
        if (!Sys.getVersion().startsWith("2.9.4") || !Sys.is64Bit()) {
            throw new AssertionError("Unexpected LWJGL core or JNI binding");
        }
        FloatBuffer coordinates = BufferUtils.createFloatBuffer(3);
        new Vector3f(3, 4, 0).store(coordinates);
        if (coordinates.get(1) != 4) {
            throw new AssertionError("The original utility could not use the bundled core");
        }

        Class<?> main = Class.forName("net.minecraft.client.main.Main", false, loader);
        requireSource(main, client);
        main.getMethod("main", String[].class);
        Map<String, byte[]> planned = LegacyAtlasPatch.prepare(client, args[1], null);
        int atlases = 0;
        int groupedBuffers = 0;
        for (String name : planned.keySet()) {
            Class<?> type = Class.forName(name, false, loader);
            requireSource(type, client);
            if (LegacyAtlas.Atlas.class.isAssignableFrom(type)) {
                atlases++;
            }
            if (LegacyAtlas.Mesh.class.isAssignableFrom(type)) {
                for (var field : type.getDeclaredFields()) {
                    if (field.getName().equals("bamboo$faceBoundaries") && field.getType() == int[].class) {
                        groupedBuffers++;
                    }
                }
            }
        }
        if (atlases != 1) {
            throw new AssertionError("Expected one transformed vanilla atlas and found " + atlases);
        }
        if (groupedBuffers != 1) {
            throw new AssertionError("Expected one VBO with both atlas usage and face ranges and found " + groupedBuffers);
        }
        System.out.println(client.getFileName() + " loaded LWJGL " + Sys.getVersion()
                + " JNI, original lwjgl_util and the deferred atlas adapter on Java "
                + System.getProperty("java.version"));
    }

    private static void requireSource(Class<?> type, Path jar) throws Exception {
        Path loaded = Paths.get(type.getProtectionDomain().getCodeSource().getLocation().toURI());
        if (!Files.isSameFile(loaded, jar)) {
            throw new AssertionError(type.getName() + " resolved to " + loaded + " instead of " + jar);
        }
    }
}
