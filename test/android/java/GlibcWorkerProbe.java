package dev.bamboo.game;

import java.lang.ref.WeakReference;
import java.net.URL;
import java.net.URLClassLoader;
import java.util.Arrays;
import net.jpountz.lz4.LZ4Factory;

public final class GlibcWorkerProbe {
    private GlibcWorkerProbe() {}

    public static void main(String[] args) throws Exception {
        if (System.getProperty("bamboo.android.privateDir") == null) {
            System.setProperty("bamboo.android.privateDir", System.getProperty("java.io.tmpdir"));
        }
        GlibcWorker.startGame();
        try {
            // The system loader survives DestroyJavaVM. Give the probe its own
            // loader so HotSpot can retire the GNU image before arming exit.
            WeakReference<ClassLoader> loader = runIsolated();
            for (int i = 0; i < 100 && loader.get() != null; i++) {
                System.gc();
                System.runFinalization();
                Thread.sleep(10);
            }
            if (loader.get() != null) throw new IllegalStateException("LZ4 loader is still live");
        } finally {
            GlibcWorker.finishGame();
        }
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
