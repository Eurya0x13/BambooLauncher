package dev.bamboo.game;

import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.os.BatteryManager;
import android.os.Process;
import android.os.SystemClock;
import android.system.Os;
import android.system.OsConstants;

import java.io.FileInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ForkJoinPool;

/** Samples Android process data. GPUI owns formatting, layout and rendering. */
final class FrameRateHud {
    static final class Options {
        private final SharedPreferences preferences;
        boolean enabled;
        int mask;

        Options(Context context) {
            preferences = context.getSharedPreferences("game_hud", Context.MODE_PRIVATE);
            enabled = preferences.getBoolean("performance", true);
            mask = preferences.getInt("metrics", 63) & 63;
            if (mask == 0) mask = 63;
        }

        boolean needsFrames() {
            return (mask & 7) != 0;
        }

        void save() {
            preferences.edit().putBoolean("performance", enabled).putInt("metrics", mask).apply();
        }
    }

    private static native void nativeSample(long session, int mask, long frames,
            int cpu, long rss, int temperature);

    private final GameActivity owner;
    private final int mask;
    private final int cores = Math.max(1, Runtime.getRuntime().availableProcessors());
    private long previousTime = SystemClock.uptimeMillis();
    private long previousCpu = Process.getElapsedCpuTime();
    private long nextTemperature;
    private long frames = -1;
    private int cpu = -1;
    private long rss = -1;
    private int temperature = Integer.MIN_VALUE;
    private boolean sampling;

    FrameRateHud(GameActivity owner, Options options) {
        this.owner = owner;
        mask = options.mask;
    }

    void publish(GamePanel panel) {
        if (panel != null) nativeSample(panel.session, mask, frames, cpu, rss, temperature);
    }

    void update(long rates) {
        frames = rates;
        long now = SystemClock.uptimeMillis();
        if ((mask & 8) != 0 && now > previousTime) {
            long used = Process.getElapsedCpuTime();
            double delta = (used - previousCpu) * 100.0 / (now - previousTime) / cores;
            cpu = used < previousCpu ? -1 : (int) Math.min(100, Math.round(delta));
            previousCpu = used;
            previousTime = now;
        }

        boolean memory = (mask & 16) != 0;
        boolean battery = (mask & 32) != 0 && now >= nextTemperature;
        if (sampling || (!memory && !battery)) {
            owner.publishHud(this);
            return;
        }

        sampling = true;
        if (battery) nextTemperature = now + 10000;
        ForkJoinPool.commonPool().execute(() -> {
            long bytes = memory ? residentBytes() : -1;
            int reading = battery ? batteryTemperature() : Integer.MIN_VALUE;
            owner.runOnUiThread(() -> {
                sampling = false;
                rss = bytes;
                if (battery) temperature = reading;
                owner.publishHud(this);
            });
        });
    }

    // Sample the entire :game process, including the embedded JVM and native allocations.
    private static long residentBytes() {
        try (FileInputStream statm = new FileInputStream("/proc/self/statm")) {
            byte[] data = new byte[128];
            int count = statm.read(data);
            if (count <= 0) return -1;

            String line = new String(data, 0, count, StandardCharsets.US_ASCII);
            int start = line.indexOf(' ') + 1;
            int end = line.indexOf(' ', start);

            if (start == 0 || end <= start) return -1;

            return Long.parseLong(line.substring(start,
                    end)) * Os.sysconf(OsConstants._SC_PAGESIZE);
        } catch (IOException | NumberFormatException | SecurityException unavailable) {
            return -1;
        }
    }

    private int batteryTemperature() {
        try {
            Intent state = owner.registerReceiver(null,
                    new IntentFilter(Intent.ACTION_BATTERY_CHANGED));

            return state == null ? Integer.MIN_VALUE :
                    state.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, Integer.MIN_VALUE);
        } catch (RuntimeException unavailable) {
            return Integer.MIN_VALUE;
        }
    }
}
