package dev.bamboo.game;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.atomic.AtomicBoolean;

public final class EmbeddedSession {
    private static int launches;

    private static native int acquireSurface();

    private static native boolean report(long pid, int session, int generation);

    public static void main(String[] args) throws Exception {
        int generation = acquireSurface();
        if (generation <= 0) {
            throw new IllegalStateException("No live native surface");
        }

        int session = ++launches;
        Path directory = Path.of(System.getProperty("user.dir"));
        Path marker = Files.createTempFile(directory, ".session-", ".tmp");
        AtomicBoolean completed = new AtomicBoolean();
        Thread task = new Thread(() -> completed.set(true), "Bamboo session worker");

        try {
            task.start();
            task.join();

            if (!completed.get()) {
                throw new IllegalStateException("Worker did not complete");
            }

            Files.writeString(marker, Integer.toString(generation));

            if (!Files.readString(marker).equals(Integer.toString(generation))) {
                throw new IllegalStateException("Session file round trip failed");
            }
        } finally {
            Files.delete(marker);
        }

        if (!report(ProcessHandle.current().pid(), session, generation)) {
            throw new IllegalStateException("HotSpot runs in the wrong process");
        }
    }
}
