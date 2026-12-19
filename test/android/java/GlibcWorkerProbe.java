package dev.bamboo.game;

import java.lang.ref.WeakReference;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardOpenOption;
import java.util.Arrays;
import java.util.Collections;
import net.jpountz.lz4.LZ4Factory;

public final class GlibcWorkerProbe {
    private GlibcWorkerProbe() {}

    // The standalone fixture is pinned in test-codecs.sh. Use the same per-launch
    // approval format as the game, before the worker initializes.
    static void prepareImages() throws Exception {
        Path plan = Paths.get(System.getProperty("java.io.tmpdir"), "guest-images.tsv");
        Files.write(plan, Collections.singletonList(
                "25f2e16f54b0232d281fc882ba88c3fb6a4d4ae80c9df35d3c3e19457be8b7cc\t86081"),
                StandardOpenOption.CREATE_NEW);
    }

    public static void main(String[] args) throws Exception {
        if (args.length == 1 && "--host-managed".equals(args[0])) {
            verifyAndRetire();
            return;
        }

        // The standalone Java processor loads both classes in the application loader.
        String original = System.getProperty("java.io.tmpdir");
        Path session = Files.createTempDirectory(Paths.get(original), "jni-");
        System.setProperty("bamboo.android.privateDir", original);
        System.setProperty("java.io.tmpdir", session.toString());

        try {
            prepareImages();
            GlibcWorker.startGame();

            try {
                verifyAndRetire();
            } finally {
                GlibcWorker.finishGame();
            }
        } finally {
            System.setProperty("java.io.tmpdir", original);
            Files.deleteIfExists(session.resolve("guest-images.tsv"));
            Files.deleteIfExists(session);
        }
    }

    private static void verifyAndRetire() throws Exception {
        // The system loader survives DestroyJavaVM. Give the probe its own
        // loader so HotSpot can retire the GNU image before arming exit.
        WeakReference<ClassLoader> loader = runIsolated();
        for (int i = 0; i < 100 && loader.get() != null; i++) {
            System.gc();
            System.runFinalization();
            Thread.sleep(10);
        }

        if (loader.get() != null) throw new IllegalStateException("LZ4 loader is still live");
    }

    private static WeakReference<ClassLoader> runIsolated() throws Exception {
        URL jar = GlibcWorkerProbe.class.getProtectionDomain().getCodeSource().getLocation();
        try (URLClassLoader loader = new URLClassLoader(new URL[] {jar}, null)) {
            Class<?> payload = loader.loadClass("dev.bamboo.game.GlibcWorkerProbe$Payload");
            payload.getMethod("verifyLz4").invoke(null);
            return new WeakReference<>(loader);
        }
    }

    public static final class Payload {
        public static void verifyLz4() {
            byte[] input = new byte[65536];
            for (int index = 0; index < input.length; index++) {
                input[index] = (byte)(index % 211);
            }

            LZ4Factory factory = LZ4Factory.nativeInstance();
            byte[] compressed = factory.fastCompressor().compress(input);
            byte[] restored = factory.fastDecompressor().decompress(compressed, input.length);

            if (!Arrays.equals(input, restored)) {
                throw new IllegalStateException("Native LZ4 round trip differs");
            }

            System.out.printf("BAMBOO_GLIBC_LZ4_OK java=%s input=%d compressed=%d%n",
                    System.getProperty("java.runtime.version"), input.length, compressed.length);
        }
    }
}
