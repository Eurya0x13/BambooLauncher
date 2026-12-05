package dev.bamboo.game;

import dev.glibc.worker.GuestLibraries;
import dev.glibc.worker.JvmAdapter;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardCopyOption;
import java.util.concurrent.CompletableFuture;

final class GlibcWorker {
    private static Runnable stopGameWorker;

    private GlibcWorker() {}

    private static native int initialize(String javaHome, String nativeDirectory,
            String libraryPath, String imageCatalog, String javaSpecificationVersion);
    private static native int releaseThread();
    private static native void shutdown();

    private static InputStream catalog(String name) throws IOException {
        InputStream input = GlibcWorker.class.getResourceAsStream("/bamboo-glibc/" + name);
        if (input == null) {
            throw new IOException("Missing glibc-worker catalog " + name);
        }
        return input;
    }

    static void startGame() throws IOException {
        String nativeDirectory = System.getProperty("java.library.path");
        String privateStorage = System.getProperty("bamboo.android.privateDir");
        System.load(new File(nativeDirectory, "libbamboo_glibc.so").getAbsolutePath());
        Path storage = Files.createDirectories(Paths.get(privateStorage, "glibc-worker"));
        Path images = storage.resolve("bamboo-guest-images.tsv");
        try (InputStream input = catalog("guest-images.tsv")) {
            Files.copy(input, images, StandardCopyOption.REPLACE_EXISTING);
        }
        if ("aarch64".equals(System.getProperty("os.arch"))) {
            JvmAdapter.prepareSignalRegistrations(images.toString());
            prepareProcessSignals();
        }
        start(System.getProperty("java.home"), nativeDirectory, privateStorage, images);
    }

    private static void prepareProcessSignals() throws IOException {
        // HotSpot sets SIGCHLD on first use of its Unix process implementation.
        // Initialize it before the SDK records kernel signal actions, without spawning a child.
        try {
            Class.forName("java.lang.UNIXProcess", true, null);
        } catch (ClassNotFoundException preJava9ClassAbsent) {
            try {
                Class.forName("java.lang.ProcessImpl", true, null);
            } catch (ClassNotFoundException failure) {
                throw new IOException("Missing the HotSpot Unix process implementation", failure);
            }
        }
    }

    static void start(String javaHome, String nativeDirectory, String privateStorage, Path imageCatalog)
            throws IOException {
        Path storage = Files.createDirectories(Paths.get(privateStorage, "glibc-worker"));
        File libraries;
        try (InputStream input = catalog("glibc-libs.tsv")) {
            libraries = GuestLibraries.prepare(storage.toFile(), new File(nativeDirectory), input);
        }
        // The SDK consults the catalog again when a mod calls System.load.
        String images = imageCatalog.toRealPath().toString();
        String libraryPath = libraries.getPath() + File.pathSeparator + nativeDirectory;
        CompletableFuture<Integer> startup = new CompletableFuture<>();
        CompletableFuture<Void> stopRequested = new CompletableFuture<>();
        CompletableFuture<Void> stopped = new CompletableFuture<>();
        Thread owner = new Thread(() -> {
            int status;
            try {
                status = initialize(javaHome, nativeDirectory, libraryPath, images,
                        System.getProperty("java.specification.version", ""));
            } catch (RuntimeException | Error failure) {
                startup.completeExceptionally(failure);
                return;
            }
            startup.complete(status);
            if (status == 0) {
                stopRequested.join();
                try {
                    shutdown();
                    stopped.complete(null);
                } catch (RuntimeException | Error failure) {
                    stopped.completeExceptionally(failure);
                }
            }
        }, "Bamboo glibc owner");
        owner.setDaemon(true);
        owner.start();
        int status = startup.join();
        if (status != 0) {
            throw new IOException("glibc-worker initialization failed (status " + status + ")");
        }
        stopGameWorker = () -> {
            if (releaseThread() == 0) {
                stopRequested.complete(null);
                stopped.join();
            }
        };
    }

    static void finishGame() {
        if (stopGameWorker != null) {
            stopGameWorker.run();
            stopGameWorker = null;
        }
    }
}
