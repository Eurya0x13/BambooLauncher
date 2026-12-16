package dev.bamboo.game;

import android.content.Context;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.TextUtils;
import android.text.style.ForegroundColorSpan;
import android.text.style.UnderlineSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.TextView;

/**
 * Non-focusable adaptive IME companion bar.
 * Sits flush above docked keyboards and parks at the top safe area for floating/Game-Mode keyboards,
 * showing only uncommitted IME text. The game owns the editable content.
 */
final class GameInputBar {
    interface Callbacks {
        void onKey(int glfwKey);
        void onPaste();
        void onEnter();
        void onClose();
    }

    private static final int MIN_DOCKED_IME_DP = 100;

    private final Context context;
    private final WindowManager windowManager;
    private final boolean zh;
    private final PopupWindow popup;
    private final LinearLayout container;
    private final HorizontalScrollView previewScroll;
    private final TextView preview;
    private String composing = "";
    private boolean showing;
    private int lastX = Integer.MIN_VALUE, lastY = Integer.MIN_VALUE, lastWidth = -1;
    private int appliedModeId;
    private float appliedRefreshRate;

    GameInputBar(Context context, boolean zh, Callbacks callbacks) {
        this.context = context;
        this.windowManager = context.getSystemService(WindowManager.class);
        this.zh = zh;

        container = new LinearLayout(context);
        container.setOrientation(LinearLayout.HORIZONTAL);
        container.setGravity(Gravity.CENTER_VERTICAL);
        container.setPadding(dp(8), dp(4), dp(6), dp(4));
        GradientDrawable background = new GradientDrawable();
        background.setColor(0xe6151918);
        background.setStroke(dp(1), 0x667e918b);
        background.setCornerRadius(dp(8));
        container.setBackground(background);

        previewScroll = new HorizontalScrollView(context);
        previewScroll.setHorizontalScrollBarEnabled(false);
        previewScroll.setOverScrollMode(View.OVER_SCROLL_NEVER);
        previewScroll.setFillViewport(true);

        preview = new TextView(context);
        preview.setSingleLine(true);
        preview.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        preview.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f);
        preview.setTypeface(Typeface.SANS_SERIF);
        preview.setEllipsize(TextUtils.TruncateAt.START);
        previewScroll.addView(preview, new HorizontalScrollView.LayoutParams(
                HorizontalScrollView.LayoutParams.WRAP_CONTENT,
                HorizontalScrollView.LayoutParams.MATCH_PARENT));

        LinearLayout.LayoutParams previewParams = new LinearLayout.LayoutParams(0, dp(30), 1f);
        previewParams.setMarginEnd(dp(6));
        container.addView(previewScroll, previewParams);

        addChip("Tab", () -> callbacks.onKey(GameInputKeys.TAB), false);
        addChip("↑", () -> callbacks.onKey(GameInputKeys.UP), false);
        addChip("↓", () -> callbacks.onKey(GameInputKeys.DOWN), false);
        addChip(zh ? "粘贴" : "Paste", callbacks::onPaste, false);
        addChip("↵", callbacks::onEnter, true);
        addChip("✕", callbacks::onClose, false);

        popup = new PopupWindow(container, WindowManager.LayoutParams.WRAP_CONTENT, dp(HEIGHT_DP), false);
        popup.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        popup.setInputMethodMode(PopupWindow.INPUT_METHOD_NOT_NEEDED);
        popup.setAnimationStyle(0);
        popup.setClippingEnabled(false);
        popup.setTouchModal(false);
        popup.setSplitTouchEnabled(false);
        renderPreview();
    }

    private void addChip(String label, Runnable action, boolean accent) {
        TextView chip = new TextView(context);
        chip.setText(label);
        chip.setSingleLine(true);
        chip.setGravity(Gravity.CENTER);
        chip.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f);
        chip.setTypeface(Typeface.SANS_SERIF, accent ? Typeface.BOLD : Typeface.NORMAL);
        chip.setTextColor(accent ? 0xff0d1f19 : 0xffe6efec);
        chip.setMinWidth(dp(30));
        chip.setPadding(dp(8), 0, dp(8), 0);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(accent ? 0xff7cd6b0 : 0x33ffffff);
        bg.setCornerRadius(dp(6));
        chip.setBackground(bg);
        chip.setOnClickListener(v -> action.run());
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT, dp(28));
        params.setMarginStart(dp(4));
        container.addView(chip, params);
    }

    static final int HEIGHT_DP = 38, GAP_DP = 4;

    static int occupiedHeight(int height, int ime, boolean visible, float density) {
        if (!isDockedKeyboard(height, ime, visible, density)) return 0;
        return Math.min(height, ime + Math.round(HEIGHT_DP * density) + Math.round(GAP_DP * density));
    }

    static boolean isDockedKeyboard(int screenHeight, int imeHeight, boolean imeVisible, float density) {
        int minDocked = Math.round(MIN_DOCKED_IME_DP * Math.max(1f, density));
        return imeVisible && imeHeight >= minDocked && screenHeight > 0 && imeHeight < screenHeight;
    }

    void show(View anchor, int imeHeight, boolean imeVisible) {
        if (anchor == null || anchor.getWindowToken() == null || !anchor.isAttachedToWindow()) return;
        int[] geom = computeGeometry(anchor, imeHeight, imeVisible);
        int x = geom[0], y = geom[1], width = geom[2];
        if (!showing) {
            popup.setWidth(width);
            try {
                popup.showAtLocation(anchor, Gravity.TOP | Gravity.START, x, y);
                showing = true;
                lastX = x;
                lastY = y;
                lastWidth = width;
                applyDisplayMode();
            } catch (WindowManager.BadTokenException ignored) {
                showing = false;
            }
        } else if (x != lastX || y != lastY || width != lastWidth) {
            popup.update(x, y, width, dp(HEIGHT_DP));
            lastX = x;
            lastY = y;
            lastWidth = width;
        }
    }

    void updatePosition(View anchor, int imeHeight, boolean imeVisible) {
        if (!showing) return;
        show(anchor, imeHeight, imeVisible);
    }

    void dismiss() {
        showing = false;
        lastX = lastY = Integer.MIN_VALUE;
        lastWidth = -1;
        if (popup.isShowing()) {
            try {
                popup.dismiss();
            } catch (IllegalArgumentException ignored) {
            }
        }
    }

    void setComposing(String value) {
        composing = value == null ? "" : value;
        renderPreview();
    }

    void syncDisplayMode(int modeId, float refreshRate) {
        appliedModeId = modeId;
        appliedRefreshRate = refreshRate;
        if (showing) applyDisplayMode();
    }

    private void applyDisplayMode() {
        if (windowManager == null) return;
        View content = popup.getContentView();
        View root = content != null ? content.getRootView() : null;
        if (root == null || !(root.getLayoutParams() instanceof WindowManager.LayoutParams)) return;
        WindowManager.LayoutParams params = (WindowManager.LayoutParams) root.getLayoutParams();
        if (params.preferredDisplayModeId == appliedModeId
                && Math.abs(params.preferredRefreshRate - appliedRefreshRate) < 0.01f) {
            return;
        }
        params.preferredDisplayModeId = appliedModeId;
        params.preferredRefreshRate = appliedRefreshRate;
        try {
            windowManager.updateViewLayout(root, params);
        } catch (IllegalArgumentException ignored) {
        }
    }

    private void renderPreview() {
        if (composing.isEmpty()) {
            preview.setTextColor(0xff8ea29b);
            preview.setText(zh ? "输入中…" : "Typing…");
            return;
        }
        SpannableStringBuilder span = new SpannableStringBuilder();
        span.append(composing);
        span.setSpan(new ForegroundColorSpan(0xffa5e4ca), 0, span.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        span.setSpan(new UnderlineSpan(), 0, span.length(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        preview.setTextColor(0xfff6f8f7);
        preview.setText(span);
        previewScroll.post(() -> previewScroll.fullScroll(View.FOCUS_RIGHT));
    }

    private int[] computeGeometry(View anchor, int imeHeight, boolean imeVisible) {
        int screenWidth = anchor.getWidth();
        int screenHeight = anchor.getHeight();
        int safeLeft = dp(8), safeRight = dp(8), safeTop = dp(6);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            WindowInsets rootInsets = anchor.getRootWindowInsets();
            if (rootInsets != null && rootInsets.getDisplayCutout() != null) {
                safeLeft = Math.max(safeLeft, rootInsets.getDisplayCutout().getSafeInsetLeft() + dp(6));
                safeRight = Math.max(safeRight, rootInsets.getDisplayCutout().getSafeInsetRight() + dp(6));
                safeTop = Math.max(safeTop, rootInsets.getDisplayCutout().getSafeInsetTop() + dp(6));
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && rootInsets != null) {
                Insets cutout = rootInsets.getInsets(WindowInsets.Type.displayCutout());
                safeLeft = Math.max(safeLeft, cutout.left + dp(6));
                safeRight = Math.max(safeRight, cutout.right + dp(6));
                safeTop = Math.max(safeTop, cutout.top + dp(6));
            }
        }
        int usableWidth = Math.max(dp(240), screenWidth - safeLeft - safeRight);
        float density = context.getResources().getDisplayMetrics().density;
        boolean docked = isDockedKeyboard(screenHeight, imeHeight, imeVisible, density);

        int width = docked ? usableWidth : Math.min(usableWidth, dp(520));
        int x = docked ? safeLeft : safeLeft + (usableWidth - width) / 2;
        int y = docked
                ? Math.max(safeTop, screenHeight - occupiedHeight(screenHeight, imeHeight, imeVisible, density))
                : safeTop;
        return new int[]{x, y, width};
    }

    private int dp(int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }
}
