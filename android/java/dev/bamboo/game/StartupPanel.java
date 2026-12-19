package dev.bamboo.game;

import android.animation.Keyframe;
import android.animation.ObjectAnimator;
import android.animation.PropertyValuesHolder;
import android.animation.ValueAnimator;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Insets;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.Animatable;
import android.graphics.drawable.ClipDrawable;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.LayerDrawable;
import android.os.Build;
import android.util.TypedValue;
import android.view.DisplayCutout;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.animation.AccelerateDecelerateInterpolator;
import android.view.animation.Interpolator;
import android.view.animation.LinearInterpolator;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

import com.eurya0x13.bamboo.launcher.R;

import java.util.Locale;

/** The launcher's full-screen progress view in the game's NativeActivity. */
final class StartupPanel extends FrameLayout {
    // Stage values match BambooStartupStage in android/game/host/startup_state.h.
    private static final int WAITING_FOR_SURFACE = 1;
    private static final int MODS = 4;
    private static final int RESOURCES = 5;
    private static final int WAITING_FOR_FRAME = 6;
    static final int READY = 7;
    static final int SPLASH = 8;
    private static final int[] STAGE_LABEL = {0, R.string.startup_preparing_window,
            R.string.startup_starting_java, R.string.startup_starting_minecraft,
            R.string.startup_constructing_mods, R.string.startup_applying_resources,
            R.string.startup_waiting_for_frame, R.string.startup_window_ready};

    // The color positions match StartupAppearance in the launcher design system.
    private static final int CANVAS = 0;
    private static final int CONTROL_BORDER = 3;
    private static final int TEXT = 4;
    private static final int MUTED_TEXT = 5;
    private static final int ACCENT = 6;
    private static final int TRACK = 7;
    private static final int[] FALLBACK = {0xff111111, 0xff1c1c1c, 0xff484848, 0xff9b9b9b,
            0xffe3e3e3, 0xffc6c6c6, 0xff8bd6b6, 0xff343434};

    private final Context strings;
    private final Typeface font;
    private final Typeface emphasized;
    private final TextView title, overallCount, stageLabel, stageCount, attribution, affiliation;
    private final LinearLayout progressStack, footer;
    private final ProgressBar overall, detail;
    private final ImageView bamboo;
    private final ObjectAnimator sway;
    private final int pagePadding, trackHeight;
    private final LinearLayout.LayoutParams detailCaptionLayout;
    private Insets safe = Insets.NONE;
    private int centerGap, lastWidth, lastHeight;
    private int lastStage = -1;
    private int lastCompleted, lastTotal, lastMilestones, lastMilestoneTotal;

    StartupPanel(Context context, Intent launch) {
        super(context);
        strings = localizedContext(context, launch);
        int[] palette = launch.getIntArrayExtra(GameActivity.STARTUP_COLORS);
        if (palette == null || palette.length < FALLBACK.length) palette = FALLBACK;

        pagePadding = dp(launch.getFloatExtra(GameActivity.STARTUP_PADDING, 12f));
        trackHeight = dp(launch.getFloatExtra(GameActivity.STARTUP_TRACK_HEIGHT, 8f));
        font = loadFont(context, "GoogleSans-Regular.ttf", Typeface.DEFAULT);
        emphasized = loadFont(context, "GoogleSans-SemiBold.ttf", Typeface.create(font, 600,
                false));
        setBackgroundColor(palette[CANVAS]);
        applySafeInsets(Insets.NONE);
        setOnApplyWindowInsetsListener((view, insets) -> {
            applySafeInsets(safeInsets(insets));
            return insets;
        });

        title = label(R.string.startup_wordmark, 36, palette[TEXT], true);
        title.setLetterSpacing(-.045f);
        title.setGravity(Gravity.CENTER);
        title.setAccessibilityHeading(true);
        addView(title);

        progressStack = vertical();
        String overallLabel = strings.getString(R.string.startup_overall_progress);
        overallCount = label(0, 14, palette[TEXT], false);
        addRow(progressStack, labelRow(label(R.string.startup_overall_progress, 14, palette[TEXT],
                true), overallCount), 0, LayoutParams.WRAP_CONTENT);
        overall = progressBar(overallLabel, palette);
        addRow(progressStack, overall, dp(6), trackHeight);
        stageLabel = label(0, 14, palette[MUTED_TEXT], false);
        stageCount = label(0, 14, palette[MUTED_TEXT], false);
        detailCaptionLayout = addRow(progressStack, labelRow(stageLabel, stageCount), dp(16),
                LayoutParams.WRAP_CONTENT);
        detail = progressBar(strings.getString(R.string.startup_stage_progress), palette);
        detail.setIndeterminateDrawable(new SweepTrack(palette, dp(1)));
        addRow(progressStack, detail, dp(6), trackHeight);
        addView(progressStack);

        footer = new LinearLayout(context);
        footer.setGravity(Gravity.BOTTOM);
        LinearLayout notice = vertical();
        attribution = label(R.string.startup_copyright, 13, palette[TEXT], true);
        affiliation = label(R.string.startup_affiliation, 12, palette[MUTED_TEXT], false);
        addRow(notice, attribution, 0, LayoutParams.WRAP_CONTENT);
        addRow(notice, affiliation, dp(4), LayoutParams.WRAP_CONTENT);
        footer.addView(notice, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
        bamboo = new ImageView(context);
        bamboo.setImageResource(Color.luminance(palette[CANVAS]) < 0.3f
                ? R.drawable.bamboo_dark : R.drawable.bamboo_light);
        bamboo.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        LinearLayout.LayoutParams mark = new LinearLayout.LayoutParams(dp(36), dp(36));
        mark.setMarginStart(dp(16));
        footer.addView(bamboo, mark);
        addView(footer);

        Interpolator ease = new AccelerateDecelerateInterpolator();
        Keyframe right = Keyframe.ofFloat(.32f, 6);
        Keyframe left = Keyframe.ofFloat(.68f, -4);
        Keyframe center = Keyframe.ofFloat(1, 0);

        right.setInterpolator(ease);
        left.setInterpolator(ease);
        center.setInterpolator(ease);
        sway = ObjectAnimator.ofPropertyValuesHolder(bamboo, PropertyValuesHolder.ofKeyframe(
                View.ROTATION, Keyframe.ofFloat(0, 0), right, left, center));
        sway.setInterpolator(new LinearInterpolator());
        sway.setDuration(4200);
        sway.setRepeatCount(ValueAnimator.INFINITE);
        update(WAITING_FOR_SURFACE, 0, 0, 0, 0);
    }

    void update(int stage, int completed, int total, int milestones, int milestoneTotal) {
        if (stage == lastStage && completed == lastCompleted && total == lastTotal
                && milestones == lastMilestones && milestoneTotal == lastMilestoneTotal) return;

        if (lastStage < 0 || milestones != lastMilestones || milestoneTotal != lastMilestoneTotal) {
            overall.setMax(Math.max(1, milestoneTotal));
            overall.setProgress(milestones, milestoneTotal == lastMilestoneTotal
                    && milestones > lastMilestones && ValueAnimator.areAnimatorsEnabled());
            overallCount.setText(milestoneTotal > 0
                    ? strings.getString(R.string.startup_stages_complete, milestones,
                        milestoneTotal) : "");
        }

        if (stage != lastStage) stageLabel.setText(STAGE_LABEL[stage]);

        boolean measured = total > 0;
        detail.setIndeterminate(!measured);

        if (measured) {
            stageCount.setText(stage == RESOURCES || stage == READY
                    ? strings.getString(R.string.startup_stage_percent, 100L * completed / total)
                    : strings.getString(R.string.startup_stage_count, completed, total));
            detail.setMax(total);
            detail.setProgress(completed, stage == lastStage && total == lastTotal
                    && completed > lastCompleted && ValueAnimator.areAnimatorsEnabled());
        } else {
            stageCount.setText("");
        }

        lastStage = stage;
        lastCompleted = completed;
        lastTotal = total;
        lastMilestones = milestones;
        lastMilestoneTotal = milestoneTotal;
    }

    void awaitSurface() {
        update(WAITING_FOR_FRAME, 0, 0, Math.max(0, Math.min(lastMilestones,
                lastMilestoneTotal - 1)), lastMilestoneTotal);
    }

    private void applySafeInsets(Insets insets) {
        safe = insets;
        setPadding(Math.max(dp(16), pagePadding + safe.left), safe.top, Math.max(dp(16),
                pagePadding + safe.right), Math.max(dp(16), pagePadding + safe.bottom));
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int width = MeasureSpec.getSize(widthSpec);
        int height = MeasureSpec.getSize(heightSpec);
        int contentWidth = Math.max(0, width - getPaddingLeft() - getPaddingRight());
        int unoccludedHeight = Math.max(0, height - safe.top - safe.bottom);

        if (contentWidth != lastWidth || unoccludedHeight != lastHeight) {
            lastWidth = contentWidth;
            lastHeight = unoccludedHeight;
            float scale = getResources().getDisplayMetrics().density;
            boolean shortScreen = unoccludedHeight <= dp(300);
            centerGap = shortScreen ? dp(12) : clamp(unoccludedHeight / 20, dp(16), dp(28));
            detailCaptionLayout.topMargin = dp(shortScreen ? 12 : 16);
            title.setTextSize(clamp(Math.min(width * .074f, unoccludedHeight * .17f) / scale, 36f,
                    88f));
            attribution.setTextSize(clamp(unoccludedHeight * .035f / scale, 13f, 16f));
            affiliation.setTextSize(clamp(unoccludedHeight * .032f / scale, 12f, 14f));
            int size = clamp(Math.round(Math.min(width * .08f, unoccludedHeight * .16f)), dp(36),
                    dp(80));
            bamboo.getLayoutParams().width = size;
            bamboo.getLayoutParams().height = size;
            bamboo.setPivotX(size * .5f);
            bamboo.setPivotY(size * .88f);
        }

        int progressWidth = Math.min(contentWidth, Math.min(dp(640),
                Math.round(width * (width <= dp(640) ? .82f : .64f))));
        measureRow(title, contentWidth);
        measureRow(progressStack, progressWidth);
        measureRow(footer, contentWidth);
        setMeasuredDimension(width, height);
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        int safeTop = getPaddingTop();
        int safeBottom = bottom - top - getPaddingBottom();
        int insetLeft = getPaddingLeft();
        int contentWidth = right - left - insetLeft - getPaddingRight();
        int footerTop = safeBottom - footer.getMeasuredHeight();
        int gap = Math.max(0, Math.min(centerGap, (footerTop - safeTop - dp(8)
                - title.getMeasuredHeight() - progressStack.getMeasuredHeight()) / 2));
        int latestMidpoint = footerTop - dp(8) - progressStack.getMeasuredHeight() - gap;
        int midpoint = Math.max(safeTop + title.getMeasuredHeight() + gap,
                Math.min((safeTop + safeBottom) / 2, latestMidpoint));

        layoutRow(title, insetLeft, midpoint - gap - title.getMeasuredHeight());
        layoutRow(progressStack, insetLeft + (contentWidth - progressStack.getMeasuredWidth()) / 2,
                midpoint + gap);
        layoutRow(footer, insetLeft, Math.max(footerTop, progressStack.getBottom() + dp(8)));
    }

    private static void measureRow(View child, int width) {
        child.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
    }

    private static void layoutRow(View child, int left, int top) {
        child.layout(left, top, left + child.getMeasuredWidth(), top + child.getMeasuredHeight());
    }

    @Override
    protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        if (sway == null) return;
        if (visibility == VISIBLE && ValueAnimator.areAnimatorsEnabled()) {
            if (!sway.isStarted()) sway.start();
        } else {
            stopSway();
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        stopSway();
        super.onDetachedFromWindow();
    }

    private void stopSway() {
        sway.cancel();
        bamboo.setRotation(0);
    }

    private LinearLayout vertical() {
        LinearLayout column = new LinearLayout(getContext());
        column.setOrientation(LinearLayout.VERTICAL);
        return column;
    }

    private LinearLayout labelRow(TextView label, TextView value) {
        LinearLayout row = new LinearLayout(getContext());
        row.setBaselineAligned(true);
        row.addView(label, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT,
                LayoutParams.WRAP_CONTENT);
        params.setMarginStart(dp(12));
        row.addView(value, params);

        return row;
    }

    private static LinearLayout.LayoutParams addRow(LinearLayout parent, View child, int top,
            int height) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT,
                height);
        params.topMargin = top;
        parent.addView(child, params);
        return params;
    }

    private TextView label(int resource, int sp, int color, boolean bold) {
        TextView label = new TextView(strings);
        if (resource != 0) label.setText(resource);

        label.setTypeface(bold ? emphasized : font);
        label.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        label.setTextColor(color);
        label.setIncludeFontPadding(false);

        return label;
    }

    private ProgressBar progressBar(String label, int[] palette) {
        ProgressBar bar = new ProgressBar(getContext(), null,
                android.R.attr.progressBarStyleHorizontal);
        Drawable fill = new ClipDrawable(new ColorDrawable(palette[ACCENT]),
                Gravity.START, ClipDrawable.HORIZONTAL);
        GradientDrawable track = new GradientDrawable();

        track.setColor(palette[TRACK]);
        track.setStroke(dp(1), palette[CONTROL_BORDER]);
        LayerDrawable drawable = new LayerDrawable(new Drawable[]{track, fill});
        drawable.setId(0, android.R.id.background);
        drawable.setId(1, android.R.id.progress);
        int stroke = dp(1);
        drawable.setLayerInset(1, stroke, stroke, stroke, stroke);
        bar.setProgressDrawable(drawable);
        bar.setProgressTintList(null);
        bar.setProgressBackgroundTintList(null);
        bar.setIndeterminate(false);
        bar.setContentDescription(label);

        return bar;
    }

    private static final class SweepTrack extends Drawable implements Animatable {
        private final Paint paint = new Paint();
        private final ValueAnimator sweep = ValueAnimator.ofFloat(-.22f, 1f);
        private final int border, fill, accent, stroke;
        private float offset;

        SweepTrack(int[] palette, int stroke) {
            this.stroke = stroke;
            border = palette[CONTROL_BORDER];
            fill = palette[TRACK];
            accent = palette[ACCENT];
            sweep.setDuration(1800);
            sweep.setRepeatCount(ValueAnimator.INFINITE);
            sweep.addUpdateListener(animation -> {
                offset = (float)animation.getAnimatedValue();
                invalidateSelf();
            });
        }

        @Override
        public void draw(Canvas canvas) {
            Rect bounds = getBounds();
            paint.setColor(border);
            canvas.drawRect(bounds, paint);
            float left = bounds.left + stroke;
            float top = bounds.top + stroke;
            float right = bounds.right - stroke;
            float bottom = bounds.bottom - stroke;
            float width = right - left;

            paint.setColor(fill);
            canvas.drawRect(left, top, right, bottom, paint);
            paint.setColor(accent);
            canvas.drawRect(left + width * Math.max(0, offset), top,
                    left + width * Math.min(1, offset + .22f), bottom, paint);
        }

        @Override
        public void start() {
            if (ValueAnimator.areAnimatorsEnabled()) sweep.start();
        }

        @Override
        public void stop() {
            sweep.cancel();
            offset = 0;
            invalidateSelf();
        }

        @Override
        public boolean isRunning() {
            return sweep.isRunning();
        }

        @Override
        public void setAlpha(int alpha) {}

        @Override
        public void setColorFilter(ColorFilter filter) {}

        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    private static Typeface loadFont(Context context, String name, Typeface fallback) {
        try {
            return Typeface.createFromAsset(context.getAssets(), name);
        } catch (RuntimeException missingFont) {
            return fallback;
        }
    }

    static Context localizedContext(Context context, Intent launch) {
        String language = launch.getStringExtra(GameActivity.STARTUP_LANGUAGE);
        if (language == null) return context;

        Configuration configuration = new Configuration(context.getResources().getConfiguration());
        configuration.setLocale(Locale.forLanguageTag(language));

        return context.createConfigurationContext(configuration);
    }

    static Insets safeInsets(WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            return insets.getInsets(WindowInsets.Type.systemBars() |
                    WindowInsets.Type.displayCutout());
        }

        return cutoutInsets(insets);
    }

    // Gesture navigation can reserve a larger bottom band than the visible bar.
    // Keep the editor and live controls in the same coordinates, without moving the game.
    @SuppressWarnings("deprecation")
    static Insets controlInsets(WindowInsets insets) {
        if (insets == null) return Insets.NONE;

        Insets safe = safeInsets(insets);
        Insets gestures = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                ? insets.getInsets(WindowInsets.Type.mandatorySystemGestures())
                : insets.getMandatorySystemGestureInsets();
        int bottom = Math.max(safe.bottom, gestures.bottom);

        return Insets.of(safe.left, safe.top, safe.right, bottom);
    }

    static Insets cutoutInsets(WindowInsets insets) {
        if (insets == null) return Insets.NONE;

        DisplayCutout cutout = insets.getDisplayCutout();

        return cutout == null ? Insets.NONE : Insets.of(cutout.getSafeInsetLeft(),
                cutout.getSafeInsetTop(), cutout.getSafeInsetRight(), cutout.getSafeInsetBottom());
    }

    private int dp(float value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private static int clamp(int value, int min, int max) {
        return Math.max(min, Math.min(value, max));
    }

    private static float clamp(float value, float min, float max) {
        return Math.max(min, Math.min(value, max));
    }
}
