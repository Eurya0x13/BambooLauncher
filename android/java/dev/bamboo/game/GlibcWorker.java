package dev.bamboo.game;

import dev.glibc.worker.GuestImages;
import dev.glibc.worker.GuestLibraries;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardCopyOption;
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

    static void start(String javaHome, String nativeDirectory, String privateStorage, Path scratch)
            throws IOException {
        Path storage = Files.createDirectories(Paths.get(privateStorage, "glibc-worker"));
        File libraries;
        try (InputStream input = catalog("glibc-libs.tsv")) {
            libraries = GuestLibraries.prepare(storage.toFile(), new File(nativeDirectory), input);
        }
        Path stagedImages = scratch.resolve("images.tsv");
        try (InputStream input = catalog("guest-images.tsv")) {
            Files.copy(input, stagedImages);
        }
        // The SDK reads this catalog on demand. Concurrent writes under this name have the same hash.
        String imageCatalogHash = GuestImages.sha256(stagedImages.toFile());
        Path images = storage.resolve("guest-images-" + imageCatalogHash + ".tsv");
        if (!Files.exists(images, LinkOption.NOFOLLOW_LINKS)) {
            try {
                Files.move(stagedImages, images, StandardCopyOption.ATOMIC_MOVE);
            } catch (FileAlreadyExistsException existing) {
                // Another probe published the catalog first. Verify it below.
            }
        }
        if (!Files.isRegularFile(images, LinkOption.NOFOLLOW_LINKS) ||
                !imageCatalogHash.equals(GuestImages.sha256(images.toFile()))) {
            throw new IOException("Cached glibc-worker image catalog differs");
        }
        CompletableFuture<Integer> startup = new CompletableFuture<>();
        Thread owner = new Thread(() -> {
            int status;
            try {
                status = initialize(javaHome, nativeDirectory, libraries.getPath(), images.toString(),
                        System.getProperty("java.specification.version", ""));
            } catch (RuntimeException | Error failure) {
                startup.completeExceptionally(failure);
                return;
            }
            startup.complete(status);
            if (status == 0) {
                try {
                    // Keep the runtime owner attached until the validation child exits.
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
