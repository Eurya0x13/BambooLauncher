package dev.bamboo.test.gameprocess;

import java.io.File;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.time.Duration;
import java.util.Arrays;
import java.util.HexFormat;
import net.fabricmc.api.ClientModInitializer;

public final class SnappySession implements ClientModInitializer {
    private static final String NATIVE_SHA256 =
            "d2540392eb2d856e425685a0314d0a6d641379ecd74d7d7f1475391d90fb1e54";
    private static final String JAR_SHA256 =
            "1c03ce77b3f2e926c25a952612e372404d80bc88c6c8052bede964804fabd732";
    private static final Path SNAPPY_JAR = Path.of("bamboo-snappy-qa.jar");
    private static final Path COMMAND = Path.of("bamboo-snappy-qa.request");
    private static final Path RESULT = Path.of("bamboo-snappy-qa.result");

    private Method compress;
    private Method uncompress;

    @Override
    public void onInitializeClient() {
        try {
            if (!JAR_SHA256.equals(digest(SNAPPY_JAR))) {
                throw new AssertionError("Expected the original Snappy JAR");
            }

            URLClassLoader snappy = new URLClassLoader(
                    new URL[]{SNAPPY_JAR.toUri().toURL()}, ClassLoader.getPlatformClassLoader());
            Class<?> api = Class.forName("org.xerial.snappy.Snappy", false, snappy);
            compress = api.getMethod("compress", byte[].class);
            uncompress = api.getMethod("uncompress", byte[].class);

            String runtime = System.getProperty("java.runtime.name");
            try {
                if (runtime.contains("Android") &&
                        "aarch64".equals(System.getProperty("os.arch"))) {
                    System.setProperty("java.runtime.name", "OpenJDK Runtime Environment");
                }

                roundTrip();
            } finally {
                System.setProperty("java.runtime.name", runtime);
            }

            Class<?> loader = Class.forName("org.xerial.snappy.SnappyLoader", true, snappy);
            Field loaded = loader.getDeclaredField("nativeLibFile");
            loaded.setAccessible(true);
            File nativeFile = (File) loaded.get(null);
            if (nativeFile == null) {
                throw new AssertionError("Snappy did not extract a bundled library");
            }

            String sha256 = digest(nativeFile.toPath());
            if (!NATIVE_SHA256.equals(sha256)) {
                throw new AssertionError("Unexpected bundled Snappy image " + sha256);
            }

            record("startup");
            Thread probe = new Thread(this::awaitWorldProbe, "Bamboo GNU JNI verification");
            probe.setDaemon(true);
            probe.start();
        } catch (Exception failure) {
            throw new IllegalStateException("Snappy JNI startup check failed", failure);
        }
    }

    private void awaitWorldProbe() {
        long expires = System.nanoTime() + Duration.ofMinutes(10).toNanos();
        try {
            while (System.nanoTime() < expires) {
                if (Files.deleteIfExists(COMMAND)) {
                    roundTrip();
                    record("world");
                    return;
                }

                Thread.sleep(200);
            }
        } catch (Exception failure) {
            failure.printStackTrace();
        }
    }

    private void roundTrip() throws Exception {
        byte[] expected = new byte[64 * 1024];
        for (int i = 0; i < expected.length; i++) {
            expected[i] = (byte) (i ^ (i >>> 8));
        }

        byte[] encoded = (byte[]) compress.invoke(null, (Object) expected);
        byte[] decoded = (byte[]) uncompress.invoke(null, (Object) encoded);

        if (!Arrays.equals(expected, decoded)) {
            throw new AssertionError("Original Snappy JNI round trip failed");
        }
    }

    private static String digest(Path path) throws Exception {
        byte[] bytes = Files.readAllBytes(path);
        return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
    }

    private static void record(String phase) throws Exception {
        String maps = Files.readString(Path.of("/proc/self/maps"));
        boolean art = maps.contains("/libart.so");
        boolean hotspot = maps.contains("/libjvm.so");
        boolean guest = maps.contains("/libguest_libc.so") ||
                maps.contains("/libc.so.6") || maps.contains("/libguest_loader.so");

        if (!art || !hotspot || !guest) {
            throw new AssertionError("Expected ART, HotSpot and GNU guest in one PID");
        }

        String result = "phase=" + phase + " pid=" + ProcessHandle.current().pid()
                + " art=" + art + " hotspot=" + hotspot + " guest=" + guest
                + " snappy_sha256=" + NATIVE_SHA256;
        Files.writeString(RESULT, result + "\n");
        System.out.println("BAMBOO_GAME_PROCESS " + result);
    }
}
