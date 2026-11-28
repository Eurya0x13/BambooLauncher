package dev.bamboo.game;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.PopupWindow;

import com.eurya0x13.bamboo.launcher.R;

/** A separate, non-modal touch window over the game's NativeActivity surface. */
final class MovementPad {
    interface Input {
        void key(int androidKey, boolean pressed);
    }

    private final MovementKey[] keys;
    private final PopupWindow window;

    MovementPad(GameActivity context, View decor, Input input) {
        Context strings = StartupPanel.localizedContext(context, context.getIntent());
        int size = dp(context, 48);
        int stride = size + dp(context, 4);
        FrameLayout pad = new FrameLayout(context);
        pad.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);
        pad.setMotionEventSplittingEnabled(true);
        keys = new MovementKey[]{
            new MovementKey(context, KeyEvent.KEYCODE_W, "W", strings.getString(R.string.game_move_forward), input),
            new MovementKey(context, KeyEvent.KEYCODE_A, "A", strings.getString(R.string.game_move_left), input),
            new MovementKey(context, KeyEvent.KEYCODE_S, "S", strings.getString(R.string.game_move_back), input),
            new MovementKey(context, KeyEvent.KEYCODE_D, "D", strings.getString(R.string.game_move_right), input),
        };
        addKey(pad, keys[0], size, stride, 0);
        for (int column = 0; column < 3; column++) {
            addKey(pad, keys[column + 1], size, column * stride, stride);
        }

        window = new PopupWindow(pad, 2 * stride + size, stride + size, false);
        window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        window.setAnimationStyle(0);
        window.setTouchModal(false);
        window.setSplitTouchEnabled(true);

        WindowInsets insets = decor.getRootWindowInsets();
        Insets safe = insets == null ? Insets.NONE : StartupPanel.safeInsets(insets);
        window.showAtLocation(decor, Gravity.LEFT | Gravity.BOTTOM,
                safe.left + dp(context, 16), safe.bottom + dp(context, 20));
    }

    void dismiss() {
        for (MovementKey key : keys) key.release();
        window.dismiss();
    }

    private static void addKey(FrameLayout pad, MovementKey key, int size, int x, int y) {
        FrameLayout.LayoutParams layout = new FrameLayout.LayoutParams(size, size, Gravity.TOP | Gravity.LEFT);
        layout.leftMargin = x;
        layout.topMargin = y;
        pad.addView(key, layout);
    }

    private static int dp(Context context, int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }

    private static GradientDrawable tile(int fill, int outline, int stroke) {
        GradientDrawable tile = new GradientDrawable();
        tile.setColor(fill);
        tile.setStroke(stroke, outline);
        return tile;
    }

    private static final class MovementKey extends Button {
        private final int key;
        private final Input input;
        private final Runnable endClick = this::release;

        MovementKey(Context context, int key, String letter, String description, Input input) {
            super(context, null, android.R.attr.borderlessButtonStyle);
            this.key = key;
            this.input = input;
            setText(letter);
            setTextSize(17);
            setTypeface(Typeface.DEFAULT, Typeface.BOLD);
            setTextColor(ColorStateList.valueOf(Color.WHITE));
            setContentDescription(description);
            setStateListAnimator(null);
            setPadding(0, 0, 0, 0);
            setSoundEffectsEnabled(false);
            int stroke = dp(context, 1);
            StateListDrawable background = new StateListDrawable();
            background.addState(new int[]{android.R.attr.state_pressed}, tile(0xff29624d, 0xffb7dfcb, stroke));
            background.addState(new int[0], tile(0xc818201c, 0xccd1dad2, stroke));
            setBackground(background);
            setOnClickListener(view -> {
                press();
                postDelayed(endClick, 120);
            });
        }

        private void press() {
            removeCallbacks(endClick);
            if (isPressed()) return;
            setPressed(true);
            input.key(key, true);
        }

        void release() {
            removeCallbacks(endClick);
            if (!isPressed()) return;
            setPressed(false);
            input.key(key, false);
        }

        @Override public boolean onTouchEvent(MotionEvent event) {
            switch (event.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    press();
                    break;
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL:
                    release();
                    break;
                default:
                    break;
            }
            return true;
        }
    }
}
