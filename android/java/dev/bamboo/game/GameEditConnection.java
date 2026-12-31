package dev.bamboo.game;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.text.Editable;
import android.text.Selection;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.view.inputmethod.TextAttribute;

import java.util.HashSet;
import java.util.function.Supplier;

final class GameEditConnection extends BaseInputConnection {
    // Some IMEs suppress Backspace when the local editor appears empty.
    static final char SENTINEL = '\u200B';
    static final int SENTINEL_CURSOR = 1;
    // One request expands into individual GLFW key pairs while the input lock is held.
    private static final int MAX_DELETE_KEYS = 1024;

    interface Destination {
        void edit(int[] codePoints, int key, int mods, int count);
    }

    private final View target;
    private final InputMethodManager imm;
    private final Destination destination;
    private final Supplier<CharSequence> clipboard;
    private final HashSet<Long> physicalKeys = new HashSet<>();
    private boolean active = true;
    private int batchDepth;

    GameEditConnection(View target, Destination destination) {
        this(target, destination, () -> readClipboard(target));
    }

    GameEditConnection(View target, Destination destination, Supplier<CharSequence> clipboard) {
        super(target, true);
        this.target = target;
        this.imm = target.getContext().getSystemService(InputMethodManager.class);
        this.destination = destination;
        this.clipboard = clipboard;
        resetToSentinel(false);
    }

    private static CharSequence readClipboard(View target) {
        if (!target.hasWindowFocus() || !target.isFocused()) return null;
        ClipboardManager manager = target.getContext().getSystemService(ClipboardManager.class);
        if (manager == null) return null;
        try {
            ClipData clip = manager.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) return null;
            // Never open a content URI or dispatch an Intent for a game text field.
            return clip.getItemAt(0).getText();
        } catch (SecurityException denied) {
            return null;
        }
    }

    void invalidate() {
        active = false;
        releaseKeys();
    }

    void releaseKeys() {
        physicalKeys.clear();
    }

    private static boolean validChar(int codePoint) {
        return codePoint != SENTINEL && GameInputKeys.printable(codePoint);
    }

    private void ensureSentinel() {
        Editable ed = getEditable();
        if (ed.length() == 0 || ed.charAt(0) != SENTINEL) {
            ed.insert(0, String.valueOf(SENTINEL));
        }

        int start = Selection.getSelectionStart(ed);
        int end = Selection.getSelectionEnd(ed);

        if (start < SENTINEL_CURSOR || end < SENTINEL_CURSOR) {
            int clampedStart = Math.max(SENTINEL_CURSOR, start);
            int clampedEnd = Math.max(SENTINEL_CURSOR, end);
            Selection.setSelection(ed, Math.min(clampedStart, ed.length()), Math.min(clampedEnd,
                    ed.length()));
        }
    }

    private void resetToSentinel(boolean sync) {
        Editable ed = getEditable();
        removeComposingSpans(ed);
        ed.replace(0, ed.length(), String.valueOf(SENTINEL));
        Selection.setSelection(ed, SENTINEL_CURSOR);
        if (sync) maybeSyncSelection();
    }

    private String currentUserText() {
        Editable ed = getEditable();
        if (ed.length() <= SENTINEL_CURSOR) return "";

        StringBuilder builder = new StringBuilder(ed.length() - SENTINEL_CURSOR);
        for (int i = 0; i < ed.length(); i++) {
            char c = ed.charAt(i);
            if (c != SENTINEL) builder.append(c);
        }

        return builder.toString();
    }

    private void maybeSyncSelection() {
        if (batchDepth > 0 || !active || imm == null || !target.isAttachedToWindow()) return;

        Editable ed = getEditable();
        int selStart = Math.max(SENTINEL_CURSOR, Selection.getSelectionStart(ed));
        int selEnd = Math.max(SENTINEL_CURSOR, Selection.getSelectionEnd(ed));
        int compStart = getComposingSpanStart(ed);
        int compEnd = getComposingSpanEnd(ed);

        if (compStart >= 0 && compStart < SENTINEL_CURSOR) compStart = SENTINEL_CURSOR;
        if (compEnd >= 0 && compEnd < compStart) compStart = compEnd = -1;

        imm.updateSelection(target, selStart, selEnd, compStart, compEnd);
    }

    private void flush() {
        String text = currentUserText();
        if (active && !text.isEmpty()) {
            int[] points = text.codePoints().filter(GameEditConnection::validChar).toArray();
            if (points.length != 0) {
                destination.edit(points, 0, 0, 0);
            }
        }

        resetToSentinel(true);
    }

    @Override
    public boolean beginBatchEdit() {
        if (!active) return false;
        batchDepth++;
        return true;
    }

    @Override
    public boolean endBatchEdit() {
        if (batchDepth > 0) batchDepth--;
        if (batchDepth == 0) maybeSyncSelection();
        return batchDepth > 0;
    }

    @Override
    public boolean setComposingText(CharSequence text, int newCursorPosition) {
        if (!active) return false;

        ensureSentinel();
        boolean result = super.setComposingText(text, newCursorPosition);
        ensureSentinel();
        maybeSyncSelection();

        return result;
    }

    @Override
    public boolean setComposingRegion(int start, int end) {
        if (!active) return false;

        ensureSentinel();
        int clampedStart = Math.max(SENTINEL_CURSOR, start);
        int clampedEnd = Math.max(SENTINEL_CURSOR, end);
        boolean result = super.setComposingRegion(clampedStart, clampedEnd);

        maybeSyncSelection();

        return result;
    }

    @Override
    public boolean setSelection(int start, int end) {
        if (!active) return false;

        ensureSentinel();
        int clampedStart = Math.max(SENTINEL_CURSOR, start);
        int clampedEnd = Math.max(SENTINEL_CURSOR, end);
        boolean result = super.setSelection(clampedStart, clampedEnd);

        maybeSyncSelection();

        return result;
    }

    @Override
    public boolean replaceText(int start, int end, CharSequence text, int cursor,
            TextAttribute attributes) {
        return replaceRange(start, end, text, cursor);
    }

    private boolean replaceRange(int start, int end, CharSequence text, int cursor) {
        if (!active || start < 0 || end < 0) return false;

        // API 34's BaseInputConnection replaces the local Editable without calling commitText.
        Editable ed = getEditable();
        int lo = Math.max(SENTINEL_CURSOR, Math.min(ed.length(), Math.min(start, end)));
        int hi = Math.max(SENTINEL_CURSOR, Math.min(ed.length(), Math.max(start, end)));
        if (splitsPair(ed, lo) || splitsPair(ed, hi)) return false;

        removeComposingSpans(ed);
        Selection.setSelection(ed, lo, hi);
        return commitText(text, cursor);
    }

    @Override
    public boolean commitText(CharSequence text, int cursor) {
        if (!active) return false;

        ensureSentinel();

        // BaseInputConnection ends its own batch before we clear committed text.
        // Publish only the final cursor, never a transient position in MC's text.
        beginBatchEdit();

        try {
            if (!super.commitText(text, cursor)) return false;
            flush();
            return true;
        } finally {
            endBatchEdit();
        }
    }

    @Override
    public boolean finishComposingText() {
        if (!active) return false;

        beginBatchEdit();

        try {
            if (!super.finishComposingText()) return false;
            flush();
            return true;
        } finally {
            endBatchEdit();
        }
    }

    @Override
    public void closeConnection() {
        invalidate();
        super.closeConnection();
    }

    @Override
    public boolean deleteSurroundingText(int before, int after) {
        return deleteAroundCursor(before, after, false);
    }

    @Override
    public boolean deleteSurroundingTextInCodePoints(int before, int after) {
        return deleteAroundCursor(before, after, true);
    }

    private boolean deleteAroundCursor(int before, int after, boolean codePoints) {
        if (!active || before < 0 || after < 0) return false;

        ensureSentinel();
        Editable ed = getEditable();
        if (ed.length() == SENTINEL_CURSOR) {
            if (before > MAX_DELETE_KEYS || after > MAX_DELETE_KEYS - before) return false;
            if (before > 0) destination.edit(null, GameInputKeys.BACKSPACE, 0, before);
            if (after > 0) destination.edit(null, GameInputKeys.DELETE, 0, after);
            return true;
        }

        // BaseInputConnection deletes *outside* the composing span, which would
        // remove our sentinel. Edit the preedit directly. Never carry an oversized
        // deletion into the game while a composition is active.
        int a = Selection.getSelectionStart(ed), b = Selection.getSelectionEnd(ed);
        int lo = Math.min(a, b), hi = Math.max(a, b);
        if (splitsPair(ed, lo) || splitsPair(ed, hi)) return false;

        int left, right;
        if (codePoints) {
            int back = Math.min(before, Character.codePointCount(ed, SENTINEL_CURSOR, lo));
            int forward = Math.min(after, Character.codePointCount(ed, hi, ed.length()));
            left = Character.offsetByCodePoints(ed, lo, -back);
            right = Character.offsetByCodePoints(ed, hi, forward);
        } else {
            left = lo - Math.min(before, lo - SENTINEL_CURSOR);
            right = hi + Math.min(after, ed.length() - hi);
            if (splitsPair(ed, left)) left--;
            if (splitsPair(ed, right)) right++;
        }

        if (right > hi) ed.delete(hi, right);
        if (left < lo) ed.delete(left, lo);
        if (ed.length() == SENTINEL_CURSOR) {
            resetToSentinel(true);
        } else {
            maybeSyncSelection();
        }

        return true;
    }

    private static boolean splitsPair(CharSequence text, int index) {
        return index > 0 && index < text.length()
                && Character.isSurrogatePair(text.charAt(index - 1), text.charAt(index));
    }

    private boolean deleteKey(boolean backward) {
        Editable ed = getEditable();
        int a = Selection.getSelectionStart(ed);
        int b = Selection.getSelectionEnd(ed);
        if (a == b) return deleteSurroundingTextInCodePoints(backward ? 1 : 0, backward ? 0 : 1);
        if (a < SENTINEL_CURSOR || b < SENTINEL_CURSOR || splitsPair(ed, a) || splitsPair(ed, b))
            return false;

        // A physical key deletes the selection. IME surrounding-text requests preserve it.
        ed.delete(Math.min(a, b), Math.max(a, b));
        if (ed.length() == SENTINEL_CURSOR) resetToSentinel(true);
        else maybeSyncSelection();
        return true;
    }

    @Override
    public boolean performContextMenuAction(int id) {
        if (!active) return false;
        if (id == android.R.id.paste || id == android.R.id.pasteAsPlainText) {
            CharSequence text = clipboard.get();
            if (text == null || text.length() == 0) return false;
            Editable ed = getEditable();
            int a = Selection.getSelectionStart(ed);
            int b = Selection.getSelectionEnd(ed);
            return a == b ? commitText(text.toString(), 1) : replaceRange(a, b, text.toString(), 1);
        }
        if (id == android.R.id.selectAll) {
            if (getEditable().length() > SENTINEL_CURSOR)
                return setSelection(SENTINEL_CURSOR, getEditable().length());
            destination.edit(null, 'A', 2, 1);
            return true;
        }
        return super.performContextMenuAction(id);
    }

    void flushAndEnter() {
        if (!active) return;
        finishComposingText();
        destination.edit(null, GameInputKeys.ENTER, 0, 1);
    }

    @Override
    public boolean performEditorAction(int id) {
        if (!active) return false;
        flushAndEnter();
        return true;
    }

    @Override
    public boolean sendKeyEvent(KeyEvent event) {
        if (!active) return false;

        int code = event.getKeyCode();
        int mods = (event.isShiftPressed() ? 1 : 0) | (event.isCtrlPressed() ? 2 : 0);
        int key = GameInputKeys.glfw(code, event.isCtrlPressed());

        if (event.getAction() == KeyEvent.ACTION_MULTIPLE && event.getCharacters() != null)
            return commitText(event.getCharacters(), 1);

        // Repeats can outlive the connection that received the original physical key down.
        if (event.getDeviceId() > 0) {
            long id = ((long) event.getDeviceId() << 32) | (code & 0xffffffffL);
            if (event.getAction() == KeyEvent.ACTION_UP) {
                physicalKeys.remove(id);
            } else if (event.getRepeatCount() == 0) {
                physicalKeys.add(id);
            } else if (!physicalKeys.contains(id)) {
                return true;
            }
        }

        if (code == KeyEvent.KEYCODE_PASTE || (mods == 2 && key == 'V')) {
            if (event.getAction() != KeyEvent.ACTION_DOWN || event.getRepeatCount() != 0)
                return true;
            if (performContextMenuAction(android.R.id.paste)) return true;
        }
        if (mods == 2 && key == 'A' && event.getAction() == KeyEvent.ACTION_DOWN)
            return performContextMenuAction(android.R.id.selectAll);

        if (key == 0 && !validChar(event.getUnicodeChar())) return false;
        if (event.getAction() != KeyEvent.ACTION_DOWN) return true;
        if (key == GameInputKeys.ENTER) return performEditorAction(EditorInfo.IME_ACTION_GO);
        if (mods == 0 || getEditable().length() > SENTINEL_CURSOR) {
            if (key == GameInputKeys.BACKSPACE) return deleteKey(true);
            if (key == GameInputKeys.DELETE) return deleteKey(false);
        }

        if (key != 0) {
            if (getEditable().length() > SENTINEL_CURSOR) finishComposingText();
            destination.edit(null, key, mods, 1);
        } else {
            commitText(new String(Character.toChars(event.getUnicodeChar())), 1);
        }

        return true;
    }
}
