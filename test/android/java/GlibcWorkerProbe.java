package dev.bamboo.game;

import java.io.FileNotFoundException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Arrays;
import net.jpountz.lz4.LZ4Factory;

public final class GlibcWorkerProbe {
    private GlibcWorkerProbe() {}

    public static void main(String[] args) throws Exception {
        if (args.length == 0) {
            System.setProperty("bamboo.android.privateDir", System.getProperty("java.io.tmpdir"));
            GlibcWorker.startGame();
        } else {
            Path images = Paths.get(args[3], "images.tsv");
            try (InputStream input = GlibcWorkerProbe.class.getResourceAsStream("/guest-images.tsv")) {
                if (input == null) {
                    throw new FileNotFoundException("Missing LZ4 probe image catalog");
                }
                Files.copy(input, images);
            }
            GlibcWorker.start(args[0], args[1], args[2], images);
        }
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
