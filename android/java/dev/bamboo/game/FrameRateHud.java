package dev.bamboo.game;

import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.graphics.Insets;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.BatteryManager;
import android.os.Process;
import android.os.SystemClock;
import android.system.Os;
import android.system.OsConstants;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.TextView;

import com.eurya0x13.bamboo.launcher.R;

import java.io.FileInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.text.NumberFormat;
import java.util.Locale;
import java.util.concurrent.ForkJoinPool;

/** The read-only frame counter is independent of Minecraft's render and input surfaces. */
final class FrameRateHud {
    enum Metric {
        SUBMIT(1, R.string.game_fps_submit),
        PRESENT(2, R.string.game_fps_present),
        TIME(4, R.string.game_time_label, R.string.game_frame_time_present),
        CPU(8, R.string.game_cpu_label, R.string.game_cpu),
        MEMORY(16, R.string.game_memory_label, R.string.game_rss),
        BATTERY(32, R.string.game_battery_label, R.string.game_battery_temperature);

        final int bit, title, label;

        Metric(int bit, int title) {
            this(bit, title, title);
        }
        Metric(int bit, int title, int label) {
            this.bit = bit;
            this.title = title;
            this.label = label;
        }
    }

    static final class Options {
        private final SharedPreferences preferences;
        boolean enabled;
        int mask;

        Options(Context context) {
            preferences = context.getSharedPreferences("game_hud", Context.MODE_PRIVATE);
            enabled = preferences.getBoolean("performance", true);
            int all = 0;
            for (Metric item : Metric.values()) all |= item.bit;

            mask = preferences.getInt("metrics", all) & all;
            if (mask == 0) mask = all;
        }

        boolean includes(Metric item) {
            return (mask & item.bit) != 0;
        }

        boolean needsFrames() {
            return includes(Metric.SUBMIT) || includes(Metric.PRESENT) || includes(Metric.TIME);
        }

        void save() {
            preferences.edit().putBoolean("performance", enabled).putInt("metrics", mask).apply();
        }
    }

    // The native snapshot packs 16-bit fields and uses the high bit for estimates.
    private static final int VALUE_MASK = 0xffff;
    private static final int ESTIMATED = 0x8000;
    private static final int UNAVAILABLE = 0xffff;
    private final PopupWindow window;
    private final WindowManager windowManager;
    private final TextView[] values = new TextView[Metric.values().length];
    private final Options options;
    private final int cores = Math.max(1, Runtime.getRuntime().availableProcessors());
    private long previousTime = SystemClock.uptimeMillis();
    private long previousCpu = Process.getElapsedCpuTime();
    private long nextTemperature;
    private boolean sampling;
    private final NumberFormat numbers, decimals;
    private final Context strings;
    private final String unavailable;
    private long last = -1;

    FrameRateHud(GameActivity activity, View decor, Options options,
            ControlProfile.Profile profile) {
        this.options = options;
        windowManager = activity.getWindowManager();
        strings = StartupPanel.localizedContext(activity, activity.getIntent());
        Locale locale = strings.getResources().getConfiguration().getLocales().get(0);
        numbers = NumberFormat.getIntegerInstance(locale);
        numbers.setGroupingUsed(false);
        decimals = NumberFormat.getNumberInstance(locale);
        decimals.setGroupingUsed(false);
        decimals.setMinimumFractionDigits(1);
        decimals.setMaximumFractionDigits(1);
        unavailable = strings.getString(R.string.game_fps_unavailable);
        LinearLayout panel = new LinearLayout(strings);
        panel.setGravity(Gravity.CENTER_VERTICAL);
        panel.setPadding(dp(strings, 3), 0, dp(strings, 3), 0);
        GradientDrawable background = new GradientDrawable();
        background.setColor(0xd9151918);
        background.setStroke(dp(strings, 1), 0x557e918b);
        panel.setBackground(background);

        // On resume the status bar can still be visible until immersive mode
        // takes effect. Only the physical cutout should offset this fixed HUD.
        Insets safe = StartupPanel.cutoutInsets(decor.getRootWindowInsets());
        int height = dp(strings, 25);
        int available = decor.getWidth() - 2 * Math.max(safe.left, safe.right);

        // Reserve both layers at once, so going through a menu never moves the numbers.
        RectF bounds = new RectF();

        for (int i = 0; i < profile.controlCount(); i++) {
            ControlProfile.computeRect(profile.controlAt(i), safe.left, safe.top, safe.right,
                    safe.bottom, decor.getWidth(), decor.getHeight(),
                    strings.getResources().getDisplayMetrics().density, bounds);
            if (bounds.top >= safe.top + height) continue;

            float center = decor.getWidth() * 0.5f;
            int space = 2 * ((int)Math.max(bounds.left - center,
                    center - bounds.right) - dp(strings, 4));
            if (space > 0) available = Math.min(available, space);
        }

        // Keep all selected values. Tighten spacing before reducing the font on narrow screens.
        for (int pass = 0; pass < 2; pass++) {
            boolean compact = pass == 1;
            panel.removeAllViews();
            addMetric(panel, Metric.SUBMIT, "≈120", 0xfff6f8f7, compact);
            addMetric(panel, Metric.PRESENT, "≈120", 0xffa5e4ca, compact);
            addMetric(panel, Metric.TIME, "≈88.8 ms", 0xffa5e4ca, compact);
            addMetric(panel, Metric.CPU, "100%", 0xffbdddff, compact);
            addMetric(panel, Metric.MEMORY, "8.88 GiB", 0xffbdddff, compact);
            addMetric(panel, Metric.BATTERY, "88.8°C", 0xffffd39c, compact);
            panel.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.makeMeasureSpec(height,
                    View.MeasureSpec.EXACTLY));
            if (panel.getMeasuredWidth() <= available) break;
        }

        int measured = panel.getMeasuredWidth();
        int usable = decor.getWidth() - 2 * Math.max(safe.left, safe.right);

        if (measured > available) {
            int target = Math.min(usable, Math.max(available, Math.round(measured * 0.86f)));
            panel.setScaleX((float)target / measured);
        }

        window = new PopupWindow(panel, measured, height, false);
        window.setAnimationStyle(0);
        window.setTouchable(false);
        window.setClippingEnabled(false);

        try {
            window.showAtLocation(decor, Gravity.TOP | Gravity.CENTER_HORIZONTAL, 0, safe.top);
            sampleResources();
        } catch (WindowManager.BadTokenException ignored) {
        }
    }

    boolean isShowing() {
        return window.isShowing();
    }

    private void addMetric(LinearLayout panel, Metric item, String example, int color,
            boolean compact) {
        if (!options.includes(item)) return;

        int gap = dp(strings, compact ? 3 : 6);
        LinearLayout group = new LinearLayout(strings);
        group.setGravity(Gravity.CENTER_VERTICAL);
        group.setPadding(gap, 0, gap, 0);

        if (panel.getChildCount() > 0) {
            View divider = new View(strings);
            divider.setBackgroundColor(0x50ffffff);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(dp(strings, 1), dp(strings,
                    12));
            lp.setMarginEnd(gap);
            group.addView(divider, lp);
        }

        TextView label = new TextView(strings);
        label.setText(item.label);
        label.setTextColor(0xffdadee0);
        label.setSingleLine();
        label.setTextSize(TypedValue.COMPLEX_UNIT_DIP, compact ? 10 : 11);
        group.addView(label);

        TextView value = new TextView(strings);
        value.setText(unavailable);
        value.setTextColor(color);
        value.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        value.setMaxLines(1);
        value.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);
        value.setTextSize(TypedValue.COMPLEX_UNIT_DIP, compact ? 11 : 12);

        // A fixed numeric column prevents re-centering the entire bar on a digit change.
        int width = (int)Math.ceil(value.getPaint().measureText(example)) + dp(strings, 1);
        value.setAutoSizeTextTypeUniformWithConfiguration(8, compact ? 11 : 12, 1,
                TypedValue.COMPLEX_UNIT_DIP);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(width,
                LinearLayout.LayoutParams.MATCH_PARENT);
        lp.setMarginStart(dp(strings, compact ? 3 : 4));
        group.addView(value, lp);
        panel.addView(group, LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.MATCH_PARENT);
        values[item.ordinal()] = value;
    }

    void update(long rates) {
        if (rates != last) {
            updateReading(Metric.SUBMIT, rates, 32, false);
            updateReading(Metric.PRESENT, rates, 16, false);
            updateReading(Metric.TIME, rates, 0, true);
            last = rates;
        }

        sampleResources();
    }

    private void sampleResources() {
        TextView cpu = values[Metric.CPU.ordinal()];
        TextView memory = values[Metric.MEMORY.ordinal()];
        TextView battery = values[Metric.BATTERY.ordinal()];
        long now = SystemClock.uptimeMillis();

        if (cpu != null && now - previousTime >= 500) {
            long used = Process.getElapsedCpuTime();
            long percent = Math.round((used - previousCpu) * 100.0 / (now - previousTime) / cores);
            cpu.setText(used < previousCpu ? unavailable : strings.getString(R.string.game_percent,
                    Math.min(100, percent)));
            previousCpu = used;
            previousTime = now;
        }

        boolean checkBattery = battery != null && now >= nextTemperature;
        if (sampling || (memory == null && !checkBattery)) return;

        sampling = true;
        if (checkBattery) nextTemperature = now + 10000;

        ForkJoinPool.commonPool().execute(() -> {
            long rss = -1;
            int temperature = Integer.MIN_VALUE;

            try {
                rss = memory == null ? -1 : residentBytes();
                temperature = checkBattery ? batteryTemperature() : Integer.MIN_VALUE;
            } finally {
                long finalRss = rss;
                int finalTemperature = temperature;
                window.getContentView().post(() -> {
                    sampling = false;
                    if (!window.isShowing()) return;
                    if (memory != null) memory.setText(finalRss <= 0 ? unavailable :
                            strings.getString(R.string.game_rss_gib, finalRss / 1073741824.0));

                    if (checkBattery) battery.setText(finalTemperature == Integer.MIN_VALUE
                            ? unavailable : strings.getString(R.string.game_temperature_celsius,
                                    finalTemperature / 10.0));
                });
            }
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
            Intent state = strings.registerReceiver(null,
                    new IntentFilter(Intent.ACTION_BATTERY_CHANGED));

            return state == null ? Integer.MIN_VALUE :
                    state.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, Integer.MIN_VALUE);
        } catch (RuntimeException unavailable) {
            return Integer.MIN_VALUE;
        }
    }

    void syncDisplayMode(int modeId, float refreshRate) {
        View content = window.getContentView();
        View root = content != null ? content.getRootView() : null;
        if (root == null || !(root.getLayoutParams() instanceof WindowManager.LayoutParams)) return;

        WindowManager.LayoutParams params = (WindowManager.LayoutParams) root.getLayoutParams();
        if (params.preferredDisplayModeId == modeId &&
                Math.abs(params.preferredRefreshRate - refreshRate) < 0.01f) {
            return;
        }

        params.preferredDisplayModeId = modeId;
        params.preferredRefreshRate = refreshRate;

        try {
            windowManager.updateViewLayout(root, params);
        } catch (IllegalArgumentException ignored) {
        }
    }

    void dismiss() {
        window.dismiss();
    }

    private void updateReading(Metric item, long rates, int shift, boolean milliseconds) {
        TextView label = values[item.ordinal()];
        if (label == null) return;

        int reading = (int) (rates >>> shift) & VALUE_MASK;
        if (reading == ((int) (last >>> shift) & VALUE_MASK)) return;
        if (reading == UNAVAILABLE) {
            label.setText(unavailable);
            return;
        }

        int magnitude = reading & ~ESTIMATED;
        String value = milliseconds
                ? strings.getString(R.string.game_frame_time_ms, decimals.format(magnitude / 10.0))
                : numbers.format(magnitude);
        label.setText((reading & ESTIMATED) == 0 ? value
                : strings.getString(R.string.game_fps_estimated, value));
    }

    private static int dp(Context context, int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }
}
