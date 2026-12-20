package com.eurya0x13.bamboo.launcher;

import android.app.Activity;
import android.app.Dialog;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputConnectionWrapper;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import java.util.List;

/** A native editor in its own window over the NativeActivity rendering surface. */
final class KeyboardEditor {
    // Matches android.field_stroke_dp in ui/assets/design/tokens.toml.
    private static final float FIELD_STROKE_DP = 1.5f;

    interface Update {
        void send(String text, int start, int end, boolean closed);
    }

    private final Dialog dialog;
    private final EditText field;
    private final FrameLayout bar;
    private final Update update;
    private final boolean hideStatusBar;
    private boolean syncPosted;
    private boolean finished;
    private boolean imeWasVisible;

    KeyboardEditor(Activity activity, String text, String hint, int start, int end,
            boolean multiline, Typeface font, Update update) {
        this.update = update;
        Window appWindow = activity.getWindow();
        WindowInsets appInsets = appWindow.getDecorView().getRootWindowInsets();
        hideStatusBar = (appWindow.getAttributes()
                .flags & WindowManager.LayoutParams.FLAG_FULLSCREEN) != 0 ||
                (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && appInsets != null &&
                    !appInsets.isVisible(WindowInsets.Type.statusBars()));

        // NativeActivity owns its window's rendering surface. A separate window lets
        // Android draw the editor and keep IME focus independent of that surface.
        dialog = new Dialog(activity, android.R.style.Theme_Material_NoActionBar);
        FrameLayout overlay = new FrameLayout(activity);
        overlay.setOnClickListener(view -> close(true));
        overlay.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);

        bar = new FrameLayout(activity);
        bar.setPadding(dp(12), dp(4), dp(12), dp(4));
        bar.setClickable(true);
        overlay.addView(bar, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM));

        field = new EditText(activity) {
            @Override
            public boolean onKeyPreIme(int key, KeyEvent event) {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R && key == KeyEvent.KEYCODE_BACK &&
                        event.getAction() == KeyEvent.ACTION_UP) {
                    close(true);
                    return true;
                }

                return super.onKeyPreIme(key, event);
            }

            @Override
            public InputConnection onCreateInputConnection(EditorInfo info) {
                InputConnection connection = super.onCreateInputConnection(info);
                if (connection == null) return null;

                return new InputConnectionWrapper(connection, false) {
                    @Override
                    public boolean finishComposingText() {
                        boolean result = super.finishComposingText();
                        scheduleSync();
                        return result;
                    }
                };
            }
        };
        boolean password = hint != null && hint.startsWith("\u0001");
        field.setSingleLine(!multiline);
        field.setInputType(InputType.TYPE_CLASS_TEXT
                | (password ? InputType.TYPE_TEXT_VARIATION_PASSWORD
                        : multiline ? InputType.TYPE_TEXT_FLAG_MULTI_LINE : 0));
        field.setImeOptions(EditorInfo.IME_FLAG_NO_FULLSCREEN
                | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
                | (multiline ? EditorInfo.IME_ACTION_NONE : EditorInfo.IME_ACTION_DONE));
        field.setTextSize(16);
        field.setTypeface(font);
        field.setIncludeFontPadding(false);
        field.setGravity(Gravity.START | (multiline ? Gravity.TOP : Gravity.CENTER_VERTICAL));
        field.setMinHeight(dp(48));
        field.setMaxLines(multiline ? 3 : 1);
        field.setPadding(dp(10), dp(6), dp(10), dp(6));
        field.setHint(password ? hint.substring(1) : hint);
        field.setSaveEnabled(false);
        field.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        field.setText(text);
        field.setSelection(Math.max(0, Math.min(start, text.length())),
                Math.max(0, Math.min(end, text.length())));
        field.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence text, int start, int count,
                    int after) {}

            @Override
            public void onTextChanged(CharSequence text, int start, int before,
                    int count) {}

            @Override
            public void afterTextChanged(Editable text) {
                scheduleSync();
            }
        });
        field.setOnEditorActionListener((view, action, event) -> {
            if (action != EditorInfo.IME_ACTION_DONE) return false;
            close(true);
            return true;
        });
        bar.addView(field, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT));

        dialog.setContentView(overlay);
        dialog.setOnDismissListener(ignored -> close(true));
        Window window = dialog.getWindow();
        window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        window.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
                | WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            WindowManager.LayoutParams params = window.getAttributes();
            params.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            window.setAttributes(params);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false);
            window.setStatusBarColor(Color.TRANSPARENT);
            window.setNavigationBarColor(Color.TRANSPARENT);
            window.setNavigationBarContrastEnforced(false);
            overlay.setOnApplyWindowInsetsListener((view, insets) -> {
                positionBar(insets);

                if (insets.isVisible(WindowInsets.Type.ime())) {
                    imeWasVisible = true;
                } else if (imeWasVisible) {
                    // Also handles keyboards that dismiss themselves without a Back key event.
                    overlay.post(() -> close(true));
                }

                return insets;
            });
            overlay.setWindowInsetsAnimationCallback(new WindowInsetsAnimation.Callback(
                    WindowInsetsAnimation.Callback.DISPATCH_MODE_STOP) {
                @Override
                public WindowInsets onProgress(
                        WindowInsets insets, List<WindowInsetsAnimation> running) {
                    positionBar(insets);
                    return insets;
                }
            });
        } else if (hideStatusBar) {
            window.getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_FULLSCREEN);
        }
    }

    void setColors(int surface, int text, int muted, int accent) {
        bar.setBackgroundColor(surface);
        GradientDrawable control = new GradientDrawable();
        control.setColor(surface);
        control.setStroke(dp(FIELD_STROKE_DP), accent);
        field.setBackground(control);
        field.setTextColor(text);
        field.setHintTextColor(muted);
        field.setHighlightColor((accent & 0x00ffffff) | 0x50000000);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            field.setTextCursorDrawable(new ColorDrawable(accent) {
                private final Paint paint = new Paint();

                @Override
                public int getIntrinsicWidth() {
                    return dp(2);
                }

                @Override
                public void draw(Canvas canvas) {
                    Rect bounds = getBounds();
                    float height = Math.min(bounds.height(), field.getTextSize() * 1.2f);
                    float top = bounds.exactCenterY() - height / 2;

                    paint.setColor(getColor());
                    canvas.drawRect(bounds.left, top, bounds.right, top + height, paint);
                }
            });
        }
    }

    boolean show() {
        try {
            dialog.show();
        } catch (WindowManager.BadTokenException detached) {
            finished = true;
            return false;
        }

        dialog.getWindow().setLayout(
                WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && hideStatusBar
                && dialog.getWindow().getInsetsController() != null) {
            dialog.getWindow().getInsetsController().hide(WindowInsets.Type.statusBars());
        }

        field.requestFocus();
        field.post(() -> {
            InputMethodManager imm = finished ? null : inputMethod();
            if (imm != null) imm.showSoftInput(field, InputMethodManager.SHOW_IMPLICIT);
        });
        return true;
    }

    void close(boolean accept) {
        if (finished) return;

        finished = true;

        if (accept) {
            sendUpdate(true);
        }

        InputMethodManager imm = inputMethod();
        if (imm != null) imm.hideSoftInputFromWindow(field.getWindowToken(), 0);

        try {
            dialog.dismiss();
        } catch (IllegalArgumentException ignored) {
        }
    }

    private void scheduleSync() {
        if (finished || syncPosted) return;

        syncPosted = true;
        field.post(() -> {
            syncPosted = false;

            // Candidate text stays in the native editor until the IME commits it.
            if (!finished && BaseInputConnection.getComposingSpanStart(field.getText()) < 0) {
                sendUpdate(false);
            }
        });
    }

    private void sendUpdate(boolean closed) {
        update.send(field.getText().toString(), field.getSelectionStart(), field.getSelectionEnd(),
                closed);
    }

    private void positionBar(WindowInsets insets) {
        Insets safe = insets.getInsets(WindowInsets.Type.systemBars() |
                WindowInsets.Type.displayCutout());
        Insets ime = insets.getInsets(WindowInsets.Type.ime());
        FrameLayout.LayoutParams params = (FrameLayout.LayoutParams) bar.getLayoutParams();
        int left = Math.max(safe.left, ime.left);
        int right = Math.max(safe.right, ime.right);

        if (params.leftMargin != left || params.rightMargin != right) {
            params.leftMargin = left;
            params.rightMargin = right;
            bar.setLayoutParams(params);
        }

        bar.setTranslationY(-Math.max(safe.bottom, ime.bottom));
    }

    private InputMethodManager inputMethod() {
        return field.getContext().getSystemService(InputMethodManager.class);
    }

    private int dp(float value) {
        return Math.round(value * dialog.getContext().getResources().getDisplayMetrics().density);
    }
}
