package dev.bamboo.game;

import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.os.SystemClock;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.SurfaceView;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * The game surface is the IME target. Only the current composition belongs to Android.
 * InputConnection model adapted from Android Games SDK GameTextInput (Apache-2.0):
 * https://developer.android.com/games/agdk/add-support-for-text-input
 */
final class GameTextInput extends SurfaceView {
    private static final int START = 1, AREA = 2, STOP = 3;
    private static final int CHAT_BOTTOM = Integer.MAX_VALUE;

    private static native long begin(boolean openChat);
    private static native long takeRequest();
    private static native void edit(long session, int[] codePoints, int key, int mods, int count);
    private static native void setKeyboardOffset(int pixels);

    private final InputMethodManager keyboard;
    private long session, awaitingChatUntil;
    private boolean sawKeyboard;
    private int offset, imeHeight;
    private int bottom = -1;
    private final int tapPadding;
    private GameEditConnection connection;

    GameTextInput(Context context) {
        super(context);
        keyboard = context.getSystemService(InputMethodManager.class);
        // The IME focuses the full game surface. Only Minecraft draws focus feedback.
        setDefaultFocusHighlightEnabled(false);
        setFocusableInTouchMode(true);
        tapPadding = Math.round(18 * getResources().getDisplayMetrics().density);
        if (Build.VERSION.SDK_INT < 30) {
            Rect visible = new Rect();
            getViewTreeObserver().addOnGlobalLayoutListener(() -> {
                getWindowVisibleDisplayFrame(visible);
                int[] root = new int[2];
                getRootView().getLocationOnScreen(root);
                int hidden = root[1] + getRootView().getHeight() - visible.bottom;
                // API 29 reports the navigation bar in the visible frame as well.
                int navigation = getRootWindowInsets() == null ? 0 : getRootWindowInsets().getStableInsetBottom();
                keyboardBounds(hidden > navigation ? hidden : 0, hidden > navigation);
            });
        }
    }

    private String commandDraft;

    void command(String draft) {
        if (session != 0 || awaitingChatUntil != 0) return;
        open();
        if (awaitingChatUntil != 0) commandDraft = draft;
    }

    void open() {
        if (session == 0) openAt(-1, true);
    }

    boolean isOpen() {
        return session != 0;
    }

    private void openAt(int anchor, boolean openChat) {
        bottom = anchor;
        if (session != 0) {
            applyOffset();
            return;
        }
        if (awaitingChatUntil != 0) return;
        long ticket = begin(openChat);
        if (ticket < 0) {
            awaitingChatUntil = SystemClock.uptimeMillis() + 1500;
        } else if (ticket > 0) {
            session = ticket;
            requestFocus();
            keyboard.restartInput(this);
            if (!keyboard.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)) endSession();
        }
    }

    void cursorChanged(boolean captured) {
        long request = takeRequest();
        int kind = (int)(request >>> 32);
        int position = (int)request;
        if (kind == STOP || (captured && session != 0)) cancel();
        if (awaitingChatUntil != 0) {
            if (SystemClock.uptimeMillis() > awaitingChatUntil) {
                awaitingChatUntil = 0;
                commandDraft = null;
            }
            else if (!captured) {
                awaitingChatUntil = 0;
                String draft = commandDraft;
                commandDraft = null;
                openAt(kind == START && position >= 0 ? position : CHAT_BOTTOM, false);
                if (draft != null && session > 0) edit(session, draft.codePoints().toArray(), 0, 0, 0);
                return;
            }
        }
        if (!captured && kind == START) openAt(position, false);
        else if (session != 0 && kind == AREA) {
            bottom = position;
            applyOffset();
        }
    }

    @Override public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            keyboardBounds(insets.getInsets(WindowInsets.Type.ime()).bottom,
                    insets.isVisible(WindowInsets.Type.ime()));
        }
        return super.onApplyWindowInsets(insets);
    }

    private void keyboardBounds(int height, boolean visible) {
        if (session != 0) {
            if (visible) sawKeyboard = true;
            else if (sawKeyboard) endSession();
        }
        imeHeight = visible ? height : 0;
        applyOffset();
    }

    static int upwardOffset(int height, int imeHeight, int bottom, int padding) {
        int obscured = Math.min(height, Math.max(0, imeHeight));
        if (obscured == 0 || bottom < 0) return 0;
        int target = Math.min(height, bottom);
        target += Math.min(Math.max(0, padding), height - target);
        return Math.max(0, target - (height - obscured));
    }

    private void applyOffset() {
        // Translation moves the compositor layer. Its buffer size and MC GUI scale stay fixed.
        int next = session != 0 ? upwardOffset(getHeight(), imeHeight, bottom, tapPadding) : 0;
        if (next != offset) {
            offset = next;
            setTranslationY(-next);
            setKeyboardOffset(next);
        }
    }

    private void endSession() {
        session = awaitingChatUntil = 0;
        commandDraft = null;
        sawKeyboard = false;
        bottom = -1;
        discardConnection();
    }

    private void discardConnection() {
        if (connection != null) connection.invalidate();
        connection = null;
    }

    boolean cancel() {
        boolean active = session != 0 || awaitingChatUntil != 0;
        endSession();
        if (active && getWindowToken() != null) keyboard.hideSoftInputFromWindow(getWindowToken(), 0);
        keyboardBounds(0, false);
        return active;
    }

    @Override public boolean onCheckIsTextEditor() { return session != 0; }

    @Override public InputConnection onCreateInputConnection(EditorInfo info) {
        if (session == 0) return null;
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        info.imeOptions = EditorInfo.IME_ACTION_GO | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        info.initialSelStart = info.initialSelEnd = 0;
        discardConnection();
        final long ticket = session;
        connection = new GameEditConnection(this, (characters, key, mods, count) ->
                edit(ticket, characters, key, mods, count), this::cancel);
        return connection;
    }

    @Override public boolean onKeyDown(int code, KeyEvent event) {
        return connection != null && connection.sendKeyEvent(event) || super.onKeyDown(code, event);
    }

    @Override public boolean onKeyUp(int code, KeyEvent event) {
        return connection != null && connection.sendKeyEvent(event) || super.onKeyUp(code, event);
    }

}
