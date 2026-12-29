package com.eurya0x13.bamboo.launcher;

import android.app.Application;
import android.content.pm.ApplicationInfo;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/** Development APK only. Select once, before any main-process service or activity. */
public final class DevApplication extends Application {
    private static final String TAG = "BambooDev";
    private static final int STARTUP_GRACE_MS = 3000;

    private static native boolean isPrivate(String path, boolean directory);
    private static native boolean prepare(String path);
    private static native void finishLoad(boolean success);

    @Override
    public void onCreate() {
        super.onCreate();

        if (!getPackageName().equals(Application.getProcessName())) return;

        System.loadLibrary("bamboo_bootstrap");
        if ((getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0
                && tryOverride(new File(getFilesDir(), "bamboo-dev"))) {
            return;
        }

        load(new File(getApplicationInfo().nativeLibraryDir, "libbamboo_launcher.so"));
        Log.i(TAG, "loaded bundled");
    }

    // NativeActivity only calls dlopen. ART also needs System.load on this class loader so
    // LauncherActivity, GPUI and DownloadService can resolve the Rust library's JNI methods.
    private static void load(File library) {
        String path = library.getAbsolutePath();
        if (!prepare(path)) throw new UnsatisfiedLinkError(path);

        boolean success = false;
        try {
            System.load(path);
            success = true;
        } finally {
            finishLoad(success);
        }
    }

    private static boolean tryOverride(File directory) {
        File pending = new File(directory, "pending");
        String digest;
        try {
            if (!directory.exists()) return false;

            if (!isPrivate(directory.getAbsolutePath(), true)) {
                throw new IOException("Expected a private development directory");
            }

            File active = new File(directory, "active");
            if (!active.exists()) return false;

            if (pending.exists()) {
                Log.w(TAG, "Previous startup failed, redeploy to retry");
                return false;
            }

            digest = readDigest(active);
            File library = new File(directory, "libbamboo_launcher-" + digest + ".so");
            verify(library, digest);

            // A crash in a constructor, JNI_OnLoad or early startup leaves this marker.
            // The next launch stays bundled until the developer explicitly redeploys.
            if (!pending.createNewFile()) return false;
            load(library);
        } catch (IOException | SecurityException | UnsupportedOperationException
                | UnsatisfiedLinkError error) {
            Log.w(TAG, "Rejected development library", error);
            return false;
        }

        Log.i(TAG, "loaded " + digest);
        new Handler(Looper.getMainLooper()).postDelayed(() -> {
            if (!pending.delete()) Log.w(TAG, "Could not clear startup marker");
        }, STARTUP_GRACE_MS);
        return true;
    }

    private static InputStream openPrivate(File file) throws IOException {
        if (!isPrivate(file.getAbsolutePath(), false)) {
            throw new IOException("Expected a private read-only file");
        }

        return Files.newInputStream(file.toPath(), LinkOption.NOFOLLOW_LINKS);
    }

    private static String readDigest(File file) throws IOException {
        byte[] bytes = new byte[64];
        try (InputStream input = openPrivate(file)) {
            for (int i = 0; i < bytes.length; i++) {
                int c = input.read();
                if (!(c >= '0' && c <= '9' || c >= 'a' && c <= 'f')) {
                    throw new IOException("Invalid SHA-256");
                }
                bytes[i] = (byte) c;
            }

            if (input.read() != '\n' || input.read() != -1) {
                throw new IOException("Expected exactly one digest line");
            }
        }

        return new String(bytes, StandardCharsets.US_ASCII);
    }

    private static void verify(File file, String expected) throws IOException {
        MessageDigest digest;
        try {
            digest = MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException error) {
            throw new AssertionError(error);
        }

        byte[] buffer = new byte[128 * 1024];
        try (InputStream input = openPrivate(file)) {
            int count;
            while ((count = input.read(buffer)) != -1) {
                digest.update(buffer, 0, count);
            }
        }

        int index = 0;
        for (byte value : digest.digest()) {
            int high = Character.digit(expected.charAt(index++), 16);
            int low = Character.digit(expected.charAt(index++), 16);
            if ((value & 255) != (high << 4 | low)) {
                throw new IOException("SHA-256 mismatch");
            }
        }
    }
}
