package dev.bamboo.game;

import dev.glibc.worker.GuestImages;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.HashMap;
import java.util.Map;

/** Consume the launcher's session manifest before any mod runs. */
final class GuestModImages {
    private GuestModImages() {}

    static String prepare(Path storage) {
        try {
            Path root = Paths.get(System.getProperty("java.io.tmpdir"));
            Path manifest = root.resolve("guest-images.tsv");

            if (!Files.isRegularFile(manifest, LinkOption.NOFOLLOW_LINKS)
                    || !Files.isDirectory(root, LinkOption.NOFOLLOW_LINKS)
                    || !storage.toRealPath().equals(root.toRealPath().getParent())
                    || !root.getFileName().toString().startsWith("jni-")) return "";

            Map<String, Long> approved = new HashMap<>();
            StringBuilder paths = new StringBuilder();

            for (String row : Files.readAllLines(manifest)) {
                String[] fields = row.split("\\t");
                if (fields.length != 2 || !fields[0].matches("[a-f0-9]{64}")) {
                    throw new IOException("Invalid guest manifest");
                }

                if (fields[1].equals("dependency")) {
                    Path path = storage.resolve("glibc-guest/dependencies").resolve(fields[0]);
                    if (!Files.isDirectory(path, LinkOption.NOFOLLOW_LINKS)
                            || !path.toRealPath().equals(storage.toRealPath()
                                .resolve("glibc-guest/dependencies").resolve(fields[0]))
                            || path.toString().matches(".*[:;$].*")) {
                        throw new IOException("Invalid guest dependency path");
                    }

                    paths.append(File.pathSeparator).append(path);
                } else {
                    approved.put(fields[0], Long.parseLong(fields[1]));
                }
            }

            if (approved.isEmpty()) return "";

            GuestImages.allowPrivateImages(root.toFile(), approved);
            System.err.println("Bamboo GNU JNI: registered " + approved.size() + " mod images");

            return paths.toString();
        } catch (IOException | RuntimeException failure) {
            System.err.println("Bamboo GNU JNI: private images unavailable: " + failure);
        }

        return "";
    }
}
