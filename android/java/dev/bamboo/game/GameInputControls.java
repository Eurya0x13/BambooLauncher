package dev.bamboo.game;

import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.util.TypedValue;
import android.view.DisplayCutout;
import android.view.Gravity;
import android.view.WindowInsets;
import android.widget.FrameLayout;
import android.widget.TextView;
import java.util.function.IntConsumer;

/** IME-only touch layout. Empty space forwards touches to the game surface. */
final class GameInputControls extends FrameLayout {
    GameInputControls(Context context, boolean zh, IntConsumer send) {
        super(context);
        setVisibility(GONE);
        setPadding(dp(8), dp(8), dp(8), 0);
        addKey("Tab", "Tab", Gravity.LEFT, 0, GameInputKeys.TAB, send);
        addKey("↑", zh ? "上" : "Up", Gravity.RIGHT, 0, GameInputKeys.UP, send);
        addKey("↓", zh ? "下" : "Down", Gravity.RIGHT, 52, GameInputKeys.DOWN, send);
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        DisplayCutout cutout = insets.getDisplayCutout();
        int gap = dp(8);
        setPadding(gap + (cutout == null ? 0 : cutout.getSafeInsetLeft()),
                gap + (cutout == null ? 0 : cutout.getSafeInsetTop()),
                gap + (cutout == null ? 0 : cutout.getSafeInsetRight()), 0);
        return insets;
    }

    private void addKey(String label, String description, int side, int top, int key,
            IntConsumer send) {
        TextView view = new TextView(getContext());
        view.setText(label);
        view.setContentDescription(description);
        view.setGravity(Gravity.CENTER);
        view.setTextColor(0xffffffff);
        view.setTextSize(TypedValue.COMPLEX_UNIT_DIP, key == GameInputKeys.TAB ? 15 : 23);
        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{android.R.attr.state_pressed}, background(0xdf24634e));
        states.addState(new int[0], background(0x99151918));
        view.setBackground(states);
        view.setOnClickListener(v -> send.accept(key));
        view.setFocusable(false);
        LayoutParams params = new LayoutParams(dp(48), dp(48), Gravity.TOP | side);
        params.topMargin = dp(top);
        addView(view, params);
    }

    private GradientDrawable background(int color) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(dp(8));
        shape.setStroke(dp(1), 0x55ffffff);

        return shape;
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }
}
