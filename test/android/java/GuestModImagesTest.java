package dev.bamboo.game;

import java.io.File;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.Arrays;
import java.util.Collections;

public final class GuestModImagesTest {
    public static void main(String[] args) throws Exception {
        Path storage = Paths.get(args[0]).toRealPath();
        Path session = Files.createTempDirectory(storage, "jni-");
        System.setProperty("java.io.tmpdir", session.toString());
        Path plan = session.resolve("guest-images.tsv");
        String hash = String.join("", Collections.nCopies(64, "a"));
        Files.write(plan, Collections.singletonList("../outside\tdependency"));
        if (!GuestModImages.prepare(storage).isEmpty()) throw new AssertionError();

        Path dir = storage.resolve("glibc-guest/dependencies").resolve(hash);
        Files.createDirectories(dir.getParent());
        Files.createSymbolicLink(dir, storage);
        Files.write(plan, Arrays.asList(hash + "\t64", hash + "\tdependency"));
        if (!GuestModImages.prepare(storage).isEmpty()) throw new AssertionError();

        Files.delete(dir);
        Files.createDirectory(dir);
        String expected = File.pathSeparator + dir;
        if (!expected.equals(GuestModImages.prepare(storage))) throw new AssertionError();
    }
}
