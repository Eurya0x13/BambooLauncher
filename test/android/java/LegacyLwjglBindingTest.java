package dev.bamboo.legacy;

import java.nio.FloatBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import org.lwjgl.BufferUtils;
import org.lwjgl.Sys;
import org.lwjgl.opengl.Display;
import org.lwjgl.util.vector.Vector3f;

/** Verifies the old client's classpath against the bundled binding and host JNI fixture. */
public final class LegacyLwjglBindingTest {
    public static void main(String[] args) throws Exception {
        if (args.length != 3) {
            throw new IllegalArgumentException(
                    "Pass the vanilla JAR, the Bamboo JAR and the utility JAR");
        }

        Path client = Paths.get(args[0]);
        Path bindings = Paths.get(args[1]);
        Path utility = Paths.get(args[2]);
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
        System.out.println(client.getFileName() + " loaded LWJGL " + Sys.getVersion()
                + " JNI and original lwjgl_util on Java "
                + System.getProperty("java.version"));
    }

    private static void requireSource(Class<?> type, Path jar) throws Exception {
        Path loaded = Paths.get(type.getProtectionDomain().getCodeSource().getLocation().toURI());
        if (!Files.isSameFile(loaded, jar)) {
            throw new AssertionError(type.getName() + " resolved to " + loaded + " instead of " +
                    jar);
        }
    }
}
