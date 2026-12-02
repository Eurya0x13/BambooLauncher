package dev.bamboo.game;

import dev.glibc.worker.GuestLibraries;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;

final class GlibcWorker {
    private GlibcWorker() {}

    private static native int initialize(String javaHome, String nativeDirectory,
            String libraryPath, String imageCatalog, String javaSpecificationVersion);

    private static InputStream catalog(String name) throws IOException {
        InputStream input = GlibcWorker.class.getResourceAsStream("/bamboo-glibc/" + name);
        if (input == null) {
            throw new IOException("Missing glibc-worker catalog " + name);
        }
        return input;
    }

    static void startGame() throws IOException {
        String nativeDirectory = System.getProperty("java.library.path");
        System.load(new File(nativeDirectory, "libbamboo_glibc.so").getAbsolutePath());
        start(System.getProperty("java.home"), nativeDirectory,
                System.getProperty("bamboo.android.privateDir"), null);
    }

    static void start(String javaHome, String nativeDirectory, String privateStorage, Path imageCatalog)
            throws IOException {
        Path storage = Files.createDirectories(Paths.get(privateStorage, "glibc-worker"));
        File libraries;
        try (InputStream input = catalog("glibc-libs.tsv")) {
            libraries = GuestLibraries.prepare(storage.toFile(), new File(nativeDirectory), input);
        }
        // The optional installed-image catalog must outlive this call. The SDK
        // consults it when a mod later calls System.load.
        String images = imageCatalog == null ? "" : imageCatalog.toRealPath().toString();
        CompletableFuture<Integer> startup = new CompletableFuture<>();
        Thread owner = new Thread(() -> {
            int status;
            try {
                status = initialize(javaHome, nativeDirectory, libraries.getPath(), images,
                        System.getProperty("java.specification.version", ""));
            } catch (RuntimeException | Error failure) {
                startup.completeExceptionally(failure);
                return;
            }
            startup.complete(status);
            if (status == 0) {
                try {
                    // Context zero serves the Guest control channel for this process.
                    new CountDownLatch(1).await();
                } catch (InterruptedException interrupted) {
                    Thread.currentThread().interrupt();
                }
            }
        }, "Bamboo glibc owner");
        owner.setDaemon(true);
        owner.start();
        int status = startup.join();
        if (status != 0) {
            throw new IOException("glibc-worker initialization failed (status " + status + ")");
        }
    }
}
