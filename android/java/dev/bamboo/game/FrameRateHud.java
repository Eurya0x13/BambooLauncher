package dev.bamboo.game;

import android.content.Context;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.TextView;

import com.eurya0x13.bamboo.launcher.R;

import java.text.NumberFormat;
import java.util.Locale;

/** The read-only frame counter is independent of Minecraft's render and input surfaces. */
final class FrameRateHud {
    // The native snapshot packs 16-bit fields and uses the high bit for estimates.
    private static final int VALUE_MASK = 0xffff;
    private static final int ESTIMATED = 0x8000;
    private static final int UNAVAILABLE = 0xffff;
    private final PopupWindow window;
    private final TextView submitted, presented, frameTime;
    private final NumberFormat numbers, decimals;
    private final Context strings;
    private final String unavailable;
    private long last = -1;

    FrameRateHud(GameActivity activity, View decor) {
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
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setPadding(dp(strings, 8), dp(strings, 4), dp(strings, 8), dp(strings, 4));
        GradientDrawable background = new GradientDrawable();
        background.setColor(0xe618201c);
        background.setStroke(dp(strings, 1), 0xff84938a);
        panel.setBackground(background);
        submitted = addRate(panel, R.string.game_fps_submit, 0xffedf1eb);
        presented = addRate(panel, R.string.game_fps_present, 0xffa5d8bf);
        frameTime = addRate(panel, R.string.game_frame_time_present, 0xffa5d8bf);
        frameTime.setMinEms(8);

        int wrap = LinearLayout.LayoutParams.WRAP_CONTENT;
        window = new PopupWindow(panel, wrap, wrap, false);
        window.setAnimationStyle(0);
        window.setTouchable(false);
        WindowInsets insets = decor.getRootWindowInsets();
        Insets safe = insets == null ? Insets.NONE : StartupPanel.safeInsets(insets);
        int margin = dp(strings, 12);
        boolean rtl = decor.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
        window.showAtLocation(decor, Gravity.TOP | Gravity.START,
                (rtl ? safe.right : safe.left) + margin, safe.top + margin);
    }

    private TextView addRate(LinearLayout panel, int labelId, int color) {
        Context context = panel.getContext();
        LinearLayout row = new LinearLayout(context);
        row.setGravity(Gravity.CENTER_VERTICAL);
        TextView label = new TextView(context);
        label.setText(labelId);
        label.setTextColor(0xffccd7ce);
        label.setTextSize(12);
        row.addView(label, new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1));

        TextView value = new TextView(context);
        value.setText(unavailable);
        value.setTextSize(13);
        value.setTextColor(color);
        value.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        value.setGravity(Gravity.END);
        value.setMinEms(4);
        LinearLayout.LayoutParams valueLayout = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        valueLayout.setMarginStart(dp(context, 8));
        row.addView(value, valueLayout);
        panel.addView(row, LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        return value;
    }

    void update(long rates) {
        if (rates == last) return;
        updateReading(submitted, rates, 32, false);
        updateReading(presented, rates, 16, false);
        updateReading(frameTime, rates, 0, true);
        last = rates;
    }

    void dismiss() {
        window.dismiss();
    }

    private void updateReading(TextView label, long rates, int shift, boolean milliseconds) {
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
        label.setText((reading & ESTIMATED) == 0 ? value : strings.getString(R.string.game_fps_estimated, value));
    }

    private static int dp(Context context, int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }
}
