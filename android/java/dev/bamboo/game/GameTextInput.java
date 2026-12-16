package dev.bamboo.game;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.os.SystemClock;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.SurfaceView;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.util.List;

/**
 * The game surface is the IME target. Only the current composition belongs to Android.
 * InputConnection model adapted from Android Games SDK GameTextInput (Apache-2.0):
 * https://developer.android.com/games/agdk/add-support-for-text-input
 *
 * Only a docked IME moves the game layer. The framebuffer remains at its original size.
 */
final class GameTextInput extends SurfaceView {
    private static final int START = 1, AREA = 2, STOP = 3;
    private static final int CHAT_BOTTOM = Integer.MAX_VALUE;

    private static native long begin(boolean openChat);
    private static native long takeRequest();
    private static native void edit(long session, int[] codePoints, int key, int mods, int count);
    private static native void setKeyboardOffset(int pixels);

    private final InputMethodManager keyboard;
    private int offset;
    private long session, awaitingChatUntil;
    private boolean sawKeyboard, imeVisible;
    private int imeHeight;
    private int bottom = -1;
    private boolean zh = true;
    private int preferredModeId;
    private float preferredRefreshRate;
    private GameEditConnection connection;
    private GameInputBar inputBar;
    private String commandDraft;

    GameTextInput(Context context) {
        super(context);
        keyboard = context.getSystemService(InputMethodManager.class);
        // The IME focuses the full game surface. Only Minecraft draws focus feedback.
        setDefaultFocusHighlightEnabled(false);
        setFocusableInTouchMode(true);
        if (Build.VERSION.SDK_INT >= 30) {
            setWindowInsetsAnimationCallback(new WindowInsetsAnimation.Callback(
                    WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                @Override public WindowInsets onProgress(WindowInsets insets,
                        List<WindowInsetsAnimation> running) {
                    int bottomInset = insets.getInsets(WindowInsets.Type.ime()).bottom;
                    boolean visible = insets.isVisible(WindowInsets.Type.ime());
                    if (inputBar != null && session != 0) {
                        inputBar.updatePosition(GameTextInput.this, bottomInset, visible);
                    }
                    return insets;
                }
            });
        } else {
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

    void setLanguage(boolean zh) {
        this.zh = zh;
    }

    void syncDisplayMode(int modeId, float refreshRate) {
        preferredModeId = modeId;
        preferredRefreshRate = refreshRate;
        if (inputBar != null) inputBar.syncDisplayMode(modeId, refreshRate);
    }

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
            showInputBar();
            return;
        }
        if (awaitingChatUntil != 0) return;
        long ticket = begin(openChat);
        if (ticket < 0) {
            awaitingChatUntil = SystemClock.uptimeMillis() + 1500;
        } else if (ticket > 0) {
            session = ticket;
            sawKeyboard = false;
            requestFocus();
            keyboard.restartInput(this);
            if (!keyboard.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)) {
                endSession();
                return;
            }
            showInputBar();
        }
    }

    private void showInputBar() {
        if (session == 0) return;
        if (inputBar == null) {
            inputBar = new GameInputBar(getContext(), zh, new GameInputBar.Callbacks() {
                @Override public void onKey(int glfwKey) {
                    if (session == 0) return;
                    if (connection != null) connection.finishComposingText();
                    edit(session, null, glfwKey, 0, 1);
                }

                @Override public void onPaste() {
                    pasteFromClipboard();
                }

                @Override public void onEnter() {
                    if (session == 0) return;
                    if (connection != null) {
                        connection.flushAndEnter();
                    } else {
                        edit(session, null, GameInputKeys.ENTER, 0, 1);
                    }
                }

                @Override public void onClose() {
                    cancel();
                }
            });
            inputBar.syncDisplayMode(preferredModeId, preferredRefreshRate);
        }
        applyOffset();
        inputBar.show(this, imeHeight, imeVisible);
    }

    private void pasteFromClipboard() {
        if (session == 0) return;
        ClipboardManager clipboard = getContext().getSystemService(ClipboardManager.class);
        if (clipboard == null || !clipboard.hasPrimaryClip()) return;
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return;
        CharSequence raw = clip.getItemAt(0).coerceToText(getContext());
        if (raw == null || raw.length() == 0) return;
        if (connection != null) connection.finishComposingText();
        int[] points = raw.toString().codePoints()
                .filter(c -> c != GameEditConnection.SENTINEL && GameInputKeys.printable(c))
                .toArray();
        if (points.length == 0) return;
        edit(session, points, 0, 0, 0);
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
            } else if (!captured) {
                awaitingChatUntil = 0;
                String draft = commandDraft;
                commandDraft = null;
                openAt(kind == START && position >= 0 ? position : CHAT_BOTTOM, false);
                if (draft != null && session > 0) {
                    int[] points = draft.codePoints().toArray();
                    edit(session, points, 0, 0, 0);
                }
                return;
            }
        }
        if (!captured && kind == START) openAt(position, false);
        else if (session != 0 && kind == AREA) {
            bottom = position;
            showInputBar();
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
        imeVisible = visible;
        imeHeight = visible ? height : 0;
        if (session == 0) return;
        // A visible floating IME can have zero bottom inset.
        if (visible) sawKeyboard = true;
        else if (sawKeyboard) {
            endSession();
            return;
        }
        applyOffset();
        if (inputBar != null) inputBar.updatePosition(this, imeHeight, imeVisible);
    }

    private void applyOffset() {
        float density = getResources().getDisplayMetrics().density;
        int next = session == 0 ? 0 : editorOffset(getHeight(), imeHeight, imeVisible, bottom, density);
        if (next == offset) return;
        offset = next;
        setTranslationY(-next);
        setKeyboardOffset(next);
    }

    static int editorOffset(int height, int imeHeight, boolean visible, int bottom, float density) {
        int obscured = GameInputBar.occupiedHeight(height, imeHeight, visible, density);
        int padding = Math.round(18 * density);
        if (obscured == 0 || bottom < 0) return 0;
        int target = Math.min(height, bottom);
        target += Math.min(Math.max(0, padding), height - target);
        return Math.max(0, target - (height - obscured));
    }

    private void endSession() {
        session = awaitingChatUntil = 0;
        commandDraft = null;
        sawKeyboard = false;
        bottom = -1;
        applyOffset();
        discardConnection();
        if (inputBar != null) {
            inputBar.dismiss();
            inputBar = null;
        }
    }

    private void discardConnection() {
        if (connection != null) connection.invalidate();
        connection = null;
    }

    boolean cancel() {
        boolean active = session != 0 || awaitingChatUntil != 0;
        endSession();
        if (active && getWindowToken() != null) keyboard.hideSoftInputFromWindow(getWindowToken(), 0);
        imeVisible = false;
        imeHeight = 0;
        return active;
    }

    @Override public boolean onCheckIsTextEditor() { return session != 0; }

    @Override public InputConnection onCreateInputConnection(EditorInfo info) {
        if (session == 0) return null;
        // Avoid TYPE_TEXT_FLAG_NO_SUGGESTIONS: many Chinese/OEM IMEs disable pinyin candidates
        // or force English mode when it is set. Keep NO_EXTRACT_UI/NO_FULLSCREEN for landscape games.
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_NORMAL;
        info.imeOptions = EditorInfo.IME_ACTION_SEND | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        info.initialSelStart = info.initialSelEnd = GameEditConnection.SENTINEL_CURSOR;
        discardConnection();
        final long ticket = session;
        connection = new GameEditConnection(this, (characters, key, mods, count) ->
                edit(ticket, characters, key, mods, count), composing -> {
            if (session == ticket && inputBar != null) inputBar.setComposing(composing);
        });
        return connection;
    }

    @Override public boolean onKeyDown(int code, KeyEvent event) {
        return connection != null && connection.sendKeyEvent(event) || super.onKeyDown(code, event);
    }

    @Override public boolean onKeyUp(int code, KeyEvent event) {
        return connection != null && connection.sendKeyEvent(event) || super.onKeyUp(code, event);
    }
}
