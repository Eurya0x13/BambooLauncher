package dev.bamboo.test.recovery;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.Intent;
import android.os.Bundle;
import android.os.Process;
import android.util.Log;
import dev.glibcworker.embeddedload.Runner;
import java.io.File;
import java.io.IOException;
import java.nio.file.FileVisitResult;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.stream.Stream;
import java.nio.file.SimpleFileVisitor;
import java.nio.file.attribute.BasicFileAttributes;

/** Exercise the borrowed carrier while the installed native launcher UI is running. */
public final class BambooRecovery extends Runner {
    private static final String PACKAGE = "com.eurya0x13.bamboo.launcher";
    private static final String ACTIVITY = PACKAGE + ".LauncherActivity";

    private Context probeStorage(Path scratch) {
        return new ContextWrapper(getContext()) {
            @Override
            public File getFilesDir() {
                return scratch.toFile();
            }

            @Override
            public File getCacheDir() {
                return scratch.toFile();
            }
        };
    }

    private static void removeProbeFiles(Path scratch) throws IOException {
        Files.walkFileTree(scratch, new SimpleFileVisitor<Path>() {
            @Override
            public FileVisitResult visitFile(Path file, BasicFileAttributes attrs)
                    throws IOException {
                Files.delete(file);
                return FileVisitResult.CONTINUE;
            }

            @Override
            public FileVisitResult postVisitDirectory(Path dir, IOException error)
                    throws IOException {
                if (error != null) throw error;
                Files.delete(dir);
                return FileVisitResult.CONTINUE;
            }
        });
    }

    @Override
    public void onStart() {
        Activity launcher = null;
        Path scratch = null;
        Bundle result = new Bundle();
        int status = Activity.RESULT_CANCELED;

        try {
            Context target = getTargetContext();
            if (!PACKAGE.equals(target.getPackageName()) ||
                    !PACKAGE.equals(Application.getProcessName())) {
                throw new IllegalStateException("Wrong launcher process");
            }

            Intent intent = new Intent(Intent.ACTION_MAIN).setClassName(PACKAGE, ACTIVITY)
                    .addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            launcher = startActivitySync(intent);
            waitForIdleSync();

            if (!ACTIVITY.equals(launcher.getClass().getName()) || launcher.isFinishing()) {
                throw new IllegalStateException("Launcher did not start");
            }

            scratch = Files.createTempDirectory(target.getCacheDir().toPath(), "gw-recovery-");
            String observation = runProbe(probeStorage(scratch));
            if (launcher.isDestroyed() || launcher.isFinishing()) {
                throw new IllegalStateException("Launcher did not survive Guest recovery");
            }

            try (Stream<String> maps = Files.lines(Paths.get("/proc/self/maps"))) {
                if (!maps.anyMatch(line -> line.contains("/libbamboo_launcher.so"))) {
                    throw new IllegalStateException("Launcher native library is not mapped");
                }
            }
            runOnMainSync(() -> result.putString("launcher_ui", "pid=" + Process.myPid()
                    + " tid=" + Process.myTid() + " activity=" + ACTIVITY + " native_mapped=true"));
            result.putString("embedded", observation);
            status = Activity.RESULT_OK;
        } catch (Throwable failure) {
            result.putString("embedded_error", Log.getStackTraceString(failure));
        } finally {
            if (launcher != null) runOnMainSync(launcher::finish);
            try {
                if (scratch != null) removeProbeFiles(scratch);
            } catch (IOException failure) {
                result.putString("cleanup_error", failure.toString());
                status = Activity.RESULT_CANCELED;
            }
        }

        finish(status, result);
    }
}
