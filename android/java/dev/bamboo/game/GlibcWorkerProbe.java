package dev.bamboo.game;

import java.nio.file.Paths;
import java.util.Arrays;
import net.jpountz.lz4.LZ4Factory;

public final class GlibcWorkerProbe {
    private GlibcWorkerProbe() {}

    public static void main(String[] args) throws Exception {
        GlibcWorker.start(args[0], args[1], args[2], Paths.get(args[3]));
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
