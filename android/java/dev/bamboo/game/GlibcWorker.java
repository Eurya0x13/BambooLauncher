package dev.bamboo.game;

import dev.glibc.worker.GuestLibraries;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardCopyOption;

final class GlibcWorker {
    private static boolean started;

    private GlibcWorker() {}

    private static native int initialize(String nativeDirectory, String libraryPath,
            String imageCatalog);

    private static native int armExit();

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
        File libraries;
        try (InputStream input = catalog("glibc-libs.tsv")) {
            libraries = GuestLibraries.prepare(storage.toFile(), new File(nativeDirectory), input);
        }

        // The SDK consults the catalog again when a mod calls System.load.
        String catalogPath = images.toRealPath().toString();
        String libraryPath = libraries.getPath() + File.pathSeparator + nativeDirectory;
        libraryPath += GuestModImages.prepare(Paths.get(privateStorage));
        GuestLibraries.prepareSignalRegistrations(catalogPath);
        int status = initialize(nativeDirectory, libraryPath, catalogPath);
        if (status != 0) {
            throw new IOException("BambooJDK Guest startup failed (status " + status + ")");
        }

        started = true;
    }

    // Called on the launch thread after main, immediately before DestroyJavaVM.
    static void finishGame() throws IOException {
        if (!started) return;

        int status = armExit();
        if (status != 0) {
            throw new IOException("BambooJDK Guest exit failed (status " + status + ")");
        }

        started = false;
    }
}
