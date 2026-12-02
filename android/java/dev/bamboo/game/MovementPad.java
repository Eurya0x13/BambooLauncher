package dev.bamboo.game;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.util.SparseIntArray;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.PopupWindow;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Non-modal touch targets; fingers starting in the gaps belong to the game Surface. */
final class MovementPad {
    interface Input {
        void send(long session, int binding, boolean pressed);
    }

    static final class Spec {
        final int gravity, x, y, width, height, binding;
        final String label, description, trigger;

        Spec(JSONObject json) throws JSONException {
            String anchor = json.getString("anchor");
            gravity = (anchor.startsWith("top_") ? Gravity.TOP : Gravity.BOTTOM)
                    | (anchor.endsWith("_right") ? Gravity.RIGHT : Gravity.LEFT);
            x = json.getInt("x");
            y = json.getInt("y");
            width = json.getInt("width");
            height = json.getInt("height");
            binding = json.getInt("binding");
            label = json.getString("label");
            description = json.getString("description");
            trigger = json.getString("trigger");
        }
    }

    static Spec[] parse(String layout) {
        if (layout == null) return new Spec[0];
        try {
            JSONArray array = new JSONArray(layout);
            Spec[] specs = new Spec[array.length()];
            for (int i = 0; i < specs.length; i++) specs[i] = new Spec(array.getJSONObject(i));
            return specs;
        } catch (JSONException e) {
            throw new IllegalArgumentException("Invalid compiled game controls", e);
        }
    }

    final long session;
    private final Input input;
    private final Spec[] specs;
    private final MovementKey[] keys;
    private final PopupWindow[] windows;
    private final View decor;
    private final SparseIntArray held = new SparseIntArray();
    private final View.OnLayoutChangeListener onResize = (v, l, t, r, b, ol, ot, or, ob) -> position();

    MovementPad(GameActivity context, View decor, Spec[] specs, long session, Input input) {
        this.session = session;
        this.input = input;
        this.decor = decor;
        this.specs = specs;
        keys = new MovementKey[specs.length];
        windows = new PopupWindow[specs.length];
        for (int i = 0; i < specs.length; i++) {
            keys[i] = new MovementKey(context, specs[i]);
            PopupWindow window = new PopupWindow(keys[i], 1, 1, false);
            window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            window.setAnimationStyle(0);
            window.setTouchModal(false);
            window.setSplitTouchEnabled(true);
            windows[i] = window;
        }
        position();
        decor.addOnLayoutChangeListener(onResize);
    }

    private void position() {
        WindowInsets insets = decor.getRootWindowInsets();
        Insets safe = insets == null ? Insets.NONE : StartupPanel.safeInsets(insets);
        Context context = decor.getContext();
        int availableWidth = Math.max(1, decor.getWidth() - safe.left - safe.right);
        int availableHeight = Math.max(1, decor.getHeight() - safe.top - safe.bottom);
        for (int i = 0; i < specs.length; i++) {
            Spec s = specs[i];
            int width = Math.min(availableWidth, dp(context, s.width));
            int height = Math.min(availableHeight, dp(context, s.height));
            int x = Math.min(dp(context, s.x), availableWidth - width)
                    + ((s.gravity & Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.RIGHT ? safe.right : safe.left);
            int y = Math.min(dp(context, s.y), availableHeight - height)
                    + ((s.gravity & Gravity.VERTICAL_GRAVITY_MASK) == Gravity.BOTTOM ? safe.bottom : safe.top);
            PopupWindow window = windows[i];
            if (window.isShowing()) window.update(x, y, width, height);
            else {
                window.setWidth(width);
                window.setHeight(height);
                window.showAtLocation(decor, s.gravity, x, y);
            }
        }
    }

    void dismiss() {
        decor.removeOnLayoutChangeListener(onResize);
        for (int i = 0; i < keys.length; i++) {
            keys[i].finish(false);
            windows[i].dismiss();
        }
    }

    private void change(int binding, boolean down) {
        int previous = held.get(binding);
        if (down) held.put(binding, previous + 1);
        else if (previous > 1) held.put(binding, previous - 1);
        else held.delete(binding);
        if ((down && previous == 0) || (!down && previous == 1))
            input.send(session, binding, down);
    }

    private void tap(int binding) {
        change(binding, true);
        change(binding, false);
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

    private final class MovementKey extends Button {
        private final Spec spec;
        private boolean active;
        private int owner = MotionEvent.INVALID_POINTER_ID;

        MovementKey(Context context, Spec spec) {
            super(context, null, android.R.attr.borderlessButtonStyle);
            this.spec = spec;
            setText(spec.label);
            setTextSize(17);
            setTypeface(Typeface.DEFAULT, Typeface.BOLD);
            setTextColor(ColorStateList.valueOf(Color.WHITE));
            setContentDescription(spec.description);
            setStateListAnimator(null);
            setPadding(0, 0, 0, 0);
            setSoundEffectsEnabled(false);
            int stroke = dp(context, 1);
            StateListDrawable background = new StateListDrawable();
            background.addState(new int[]{android.R.attr.state_pressed}, tile(0xff29624d, 0xffb7dfcb, stroke));
            background.addState(new int[0], tile(0xc818201c, 0xccd1dad2, stroke));
            setBackground(background);
            setOnClickListener(view -> {
                if (!active) {
                    press();
                    finish(true);
                }
            });
        }

        private void press() {
            active = true;
            setPressed(true);
            if (spec.trigger.equals("hold")) change(spec.binding, true);
            else if (spec.trigger.equals("down")) tap(spec.binding);
        }

        void finish(boolean completed) {
            owner = MotionEvent.INVALID_POINTER_ID;
            if (!active) return;
            active = false;
            setPressed(false);
            if (spec.trigger.equals("hold")) change(spec.binding, false);
            else if (completed && spec.trigger.equals("up")) tap(spec.binding);
        }

        @Override public boolean onTouchEvent(MotionEvent event) {
            switch (event.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    owner = event.getPointerId(0);
                    press();
                    break;
                case MotionEvent.ACTION_POINTER_UP:
                case MotionEvent.ACTION_UP:
                    if (event.getPointerId(event.getActionIndex()) == owner) finish(true);
                    break;
                case MotionEvent.ACTION_CANCEL:
                    finish(false);
                    break;
            }
            return true;
        }
    }
}
