package com.eurya0x13.bamboo.launcher;

import android.graphics.Insets;
import android.graphics.Rect;
import android.os.Build;
import android.view.DisplayCutout;
import android.view.HapticFeedbackConstants;
import android.view.WindowInsets;

import dev.gpui.mobile.GpuiInputActivity;

/** Window bridges shared by the two isolated GPUI processes. */
public abstract class BambooGpuiActivity extends GpuiInputActivity {
    protected volatile boolean resumed;

    private static native void nativeDisplayCutout(int left, int top, int right, int bottom,
            int leftStart, int leftEnd, int rightStart, int rightEnd,
            int waterfallLeft, int waterfallRight, int imeBottom);

    protected Insets safeArea(WindowInsets insets, Insets defaults) {
        return defaults;
    }

    @Override
    protected void onCreate(android.os.Bundle state) {
        super.onCreate(state);
        // GPUI handles IME overlap locally. Keep adjustResize on API 29 for legacy insets.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setSoftInputMode(
                    android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING);
        }
    }

    @Override
    protected final void onGpuiWindowInsets(WindowInsets insets) {
        DisplayCutout cutout = insets.getDisplayCutout();
        int safeLeft = cutout == null ? 0 : cutout.getSafeInsetLeft();
        int safeTop = cutout == null ? 0 : cutout.getSafeInsetTop();
        int safeRight = cutout == null ? 0 : cutout.getSafeInsetRight();
        int safeBottom = cutout == null ? 0 : cutout.getSafeInsetBottom();
        int leftStart = 0, leftEnd = 0, rightStart = 0, rightEnd = 0;
        int waterfallLeft = 0, waterfallRight = 0;

        if (cutout != null) {
            Rect left = cutout.getBoundingRectLeft();
            Rect right = cutout.getBoundingRectRight();
            leftStart = left.top;
            leftEnd = left.bottom;
            rightStart = right.top;
            rightEnd = right.bottom;

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Insets waterfall = cutout.getWaterfallInsets();
                waterfallLeft = waterfall.left;
                waterfallRight = waterfall.right;
            }
        }

        int navLeft = 0, navRight = 0, navBottom = 0;
        int imeBottom = 0;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            imeBottom = insets.getInsets(WindowInsets.Type.ime()).bottom;
            Insets nav = insets.getInsets(WindowInsets.Type.navigationBars());
            navLeft = nav.left;
            navRight = nav.right;
            navBottom = nav.bottom;
        } else {
            @SuppressWarnings("deprecation")
            int sysLeft = insets.getSystemWindowInsetLeft();
            @SuppressWarnings("deprecation")
            int sysRight = insets.getSystemWindowInsetRight();
            @SuppressWarnings("deprecation")
            int sysBottom = insets.getSystemWindowInsetBottom();

            navLeft = sysLeft;
            navRight = sysRight;
            @SuppressWarnings("deprecation")
            int stableBottom = insets.getStableInsetBottom();
            navBottom = Math.min(sysBottom, stableBottom);
            if (sysBottom > stableBottom) imeBottom = sysBottom;
        }

        Insets safe = safeArea(insets, Insets.of(
                Math.max(safeLeft, navLeft), safeTop,
                Math.max(safeRight, navRight), Math.max(safeBottom, navBottom)));
        nativeDisplayCutout(
                safe.left, safe.top, safe.right, safe.bottom,
                leftStart, leftEnd, rightStart, rightEnd,
                Math.max(waterfallLeft, navLeft), Math.max(waterfallRight, navRight),
                imeBottom);
    }

    // Values match bamboo_design::android::Haptic. Use performHapticFeedback
    // without override flags so both system and view preferences are respected.
    protected final int hapticKind(int semantic) {
        boolean launcher = this instanceof LauncherActivity;
        switch (semantic) {
            case 0:
                return HapticFeedbackConstants.CLOCK_TICK;
            case 1:
                return Build.VERSION.SDK_INT >= 34 ? HapticFeedbackConstants.SEGMENT_TICK
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 2:
                if (Build.VERSION.SDK_INT >= 34) return HapticFeedbackConstants.TOGGLE_ON;
                return launcher ? hapticKind(5) : HapticFeedbackConstants.CLOCK_TICK;
            case 3:
                return Build.VERSION.SDK_INT >= 34 ? HapticFeedbackConstants.TOGGLE_OFF
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 4:
                return HapticFeedbackConstants.LONG_PRESS;
            case 5:
                if (Build.VERSION.SDK_INT >= 30) return HapticFeedbackConstants.CONFIRM;
                return launcher ? HapticFeedbackConstants.CONTEXT_CLICK
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 6:
                if (Build.VERSION.SDK_INT >= 30) return HapticFeedbackConstants.REJECT;
                return launcher ? HapticFeedbackConstants.LONG_PRESS
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 7:
                if (Build.VERSION.SDK_INT >= 34) {
                    return HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE;
                }
                return launcher ? hapticKind(5) : HapticFeedbackConstants.CLOCK_TICK;
            case 8: // Rich menu open
                return hapticKind(5);
            case 9: // Rich detent
                return HapticFeedbackConstants.CONTEXT_CLICK;
            case 10: // Strong single pulse, without starting a long-press gesture.
                return HapticFeedbackConstants.LONG_PRESS;
            case 11:
                return hapticKind(4);
            case 12:
                return hapticKind(6);
            case 13:
                return hapticKind(7);
            default:
                return -1;
        }
    }

    public void bambooHapticFeedback(int semantic) {
        if (hapticKind(semantic) < 0) return;
        runOnUiThread(() -> {
            if (resumed && hasWindowFocus() && !isFinishing() && !isDestroyed()) {
                playHaptic(semantic);
            }
        });
    }

    protected void playHaptic(int semantic) {
        getWindow().getDecorView().performHapticFeedback(hapticKind(semantic));
    }
}
