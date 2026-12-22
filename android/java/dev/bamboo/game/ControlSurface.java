package dev.bamboo.game;

import android.animation.ValueAnimator;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.ClipDrawable;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.LayerDrawable;
import android.graphics.drawable.StateListDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.FrameLayout;
import android.widget.SeekBar;
import android.widget.TextView;

/** Shared native controls for game settings and the layout editor. */
abstract class ControlSurface extends FrameLayout {
    // Default dark design tokens for a game probe without launcher appearance.
    private static final int[] DEFAULT_COLORS = {
        0xff111111, 0xff1c1c1c, 0xff484848, 0xff9b9b9b, 0xffe3e3e3, 0xffc6c6c6, 0xff8bd6b6,
        0xff343434, 0xff354b41, 0xffcfe9da, 0xff003828, 0xffffb4ab, 0xff282828,
    };
    final int[] colors;
    final Typeface font;
    final boolean zh;
    final float density;

    ControlSurface(Context context, boolean zh, int[] appearance) {
        super(context);
        this.zh = zh;
        colors = appearance != null && appearance.length >= DEFAULT_COLORS.length
                ? appearance.clone() : DEFAULT_COLORS;
        Typeface face;
        try {
            face = Typeface.createFromAsset(context.getAssets(), "GoogleSans-Regular.ttf");
        } catch (RuntimeException unavailable) {
            face = Typeface.DEFAULT;
        }

        font = face;
        this.density = context.getResources().getDisplayMetrics().density;
    }

    final SeekBar slider(String title, int min, int max, int current) {
        SeekBar bar = new SeekBar(getContext());
        bar.setContentDescription(title);
        bar.setBackground(null);
        bar.setSplitTrack(false);
        bar.setPadding(dp(8), 0, dp(8), 0);
        GradientDrawable thumb = new GradientDrawable();
        thumb.setSize(dp(14), dp(14));
        thumb.setColor(colors[6]);
        bar.setThumbTintList(null);
        bar.setThumb(thumb);
        bar.setThumbOffset(dp(7));
        LayerDrawable track = new LayerDrawable(new Drawable[]{
            surface(colors[7], colors[3]),
            new ClipDrawable(new ColorDrawable(colors[6]), Gravity.LEFT, ClipDrawable.HORIZONTAL)
        });
        track.setId(0, android.R.id.background);
        track.setId(1, android.R.id.progress);
        bar.setProgressTintList(null);
        bar.setProgressBackgroundTintList(null);
        bar.setProgressDrawable(track);
        bar.setMaxHeight(dp(8));
        bar.setMinHeight(dp(8));
        bar.setMin(min);
        bar.setMax(max);
        bar.setProgress(current);

        return bar;
    }

    interface BoolConsumer {
        void accept(boolean value);
    }

    final CheckBox toggle(String text, boolean checked, BoolConsumer onChange) {
        return toggle(text, checked, onChange, false);
    }

    final CheckBox toggle(String text, boolean checked, BoolConsumer onChange, boolean animate) {
        CheckBox cb = new CheckBox(getContext());
        cb.setText(text);
        cb.setTextColor(colors[4]);
        cb.setTextSize(12);
        cb.setTypeface(font);
        cb.setMinHeight(dp(44));
        cb.setPadding(0, dp(4), 0, dp(4));
        cb.setGravity(Gravity.CENTER_VERTICAL);
        cb.setButtonDrawable(null);
        cb.setCompoundDrawablePadding(dp(8));
        StateListDrawable background = new StateListDrawable();
        background.addState(new int[]{android.R.attr.state_checked}, surface(colors[6], colors[6]));
        background.addState(new int[]{}, surface(colors[1], colors[3]));
        SwitchThumb thumb = new SwitchThumb(checked);
        LayerDrawable track = new LayerDrawable(new Drawable[]{background, thumb});
        track.setLayerInset(1, dp(4), dp(4), dp(18), dp(4));
        track.setBounds(0, 0, dp(32), dp(18));
        cb.setCompoundDrawablesRelative(null, null, track, null);
        StateListDrawable state = new StateListDrawable();
        state.addState(new int[]{android.R.attr.state_focused}, surface(colors[8], colors[6]));
        state.addState(new int[]{android.R.attr.state_pressed}, new ColorDrawable(colors[7]));
        state.addState(new int[]{}, new ColorDrawable(Color.TRANSPARENT));
        cb.setBackground(state);
        cb.setChecked(checked);
        cb.setOnCheckedChangeListener((buttonView, isChecked) -> {
            thumb.move(isChecked, animate && cb.isShown());
            onChange.accept(isChecked);
        });

        return cb;
    }

    private final class SwitchThumb extends ColorDrawable {
        private int offset;
        private ValueAnimator slide;

        SwitchThumb(boolean checked) {
            super(colors[checked ? 10 : 3]);
            offset = checked ? dp(14) : 0;
        }

        void move(boolean checked, boolean animate) {
            if (slide != null) slide.cancel();

            setColor(colors[checked ? 10 : 3]);
            int target = checked ? dp(14) : 0;
            if (!animate || !ValueAnimator.areAnimatorsEnabled()) {
                offset = target;
                invalidateSelf();
                return;
            }

            slide = ValueAnimator.ofInt(offset, target);
            slide.setDuration(220);
            slide.setInterpolator(Motion.RESPONSE);
            slide.addUpdateListener(anim -> {
                offset = (Integer) anim.getAnimatedValue();
                invalidateSelf();
            });
            slide.start();
        }

        @Override
        public void draw(Canvas canvas) {
            canvas.save();
            canvas.translate(offset, 0);
            super.draw(canvas);
            canvas.restore();
        }
    }

    final Button barButton(String label, boolean active) {
        Button b = new Button(getContext(), null, android.R.attr.borderlessButtonStyle);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(13);
        b.setSingleLine();
        b.setEllipsize(TextUtils.TruncateAt.END);
        b.setTypeface(font);
        b.setPadding(dp(7), 0, dp(7), 0);
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        b.setMinHeight(0);
        b.setMinimumHeight(0);
        b.setStateListAnimator(null);
        b.setIncludeFontPadding(false);
        b.setGravity(Gravity.CENTER);
        styleBarButton(b, active, false);

        return b;
    }

    final void styleBarButton(Button button, boolean active, boolean primary) {
        button.setSelected(active);
        int fill = primary ? colors[6] : active ? colors[8]
                : Color.TRANSPARENT;
        int text = primary ? colors[10] : active ? colors[9] : colors[4];
        int border = primary || active ? colors[6] : colors[3];

        button.setTextColor(new ColorStateList(new int[][]{
            {-android.R.attr.state_enabled}, {android.R.attr.state_pressed}, {}
        }, new int[]{colors[5], colors[4], text}));
        StateListDrawable background = new StateListDrawable();
        background.addState(new int[]{-android.R.attr.state_enabled}, surface(colors[1],
                colors[2]));
        background.addState(new int[]{android.R.attr.state_pressed}, surface(colors[7], colors[6]));
        background.addState(new int[]{android.R.attr.state_focused}, surface(fill, colors[6]));
        background.addState(new int[]{}, surface(fill, border));
        button.setBackground(background);
    }

    final void styleDanger(Button button) {
        int foreground = Color.valueOf(colors[11]).luminance() > 0.18f ? Color.BLACK : Color.WHITE;
        button.setTextColor(foreground);
        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{android.R.attr.state_pressed}, surface(colors[11], foreground));
        states.addState(new int[]{android.R.attr.state_focused}, surface(colors[11], foreground));
        states.addState(new int[]{}, surface(colors[11], colors[11]));
        button.setBackground(states);
    }

    final TextView labelText(String text, float sp, boolean bold) {
        TextView tv = new TextView(getContext());
        tv.setText(text);
        tv.setTextColor(colors[4]);
        tv.setTextSize(sp);
        tv.setTypeface(font, bold ? Typeface.BOLD : Typeface.NORMAL);
        tv.setPadding(0, dp(4), 0, dp(2));

        return tv;
    }

    final GradientDrawable surface(int fill, int stroke) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(fill);
        d.setStroke(Math.max(1, dp(1)), stroke);
        return d;
    }

    final int dp(int value) {
        return Math.round(value * density);
    }
}
