package dev.bamboo.game;

import android.text.Editable;
import android.text.Selection;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;

final class GameEditConnection extends BaseInputConnection {
    // Some IMEs suppress Backspace when the local editor appears empty.
    static final char SENTINEL = '\u200B';
    static final int SENTINEL_CURSOR = 1;

    interface Destination {
        void edit(int[] codePoints, int key, int mods, int count);
    }

    interface Listener {
        void onComposingChanged(String composing);
    }

    private final View target;
    private final InputMethodManager imm;
    private final Destination destination;
    private final Listener listener;
    private boolean active = true;
    private int batchDepth;
    private String lastComposing = "";

    GameEditConnection(View target, Destination destination, Listener listener) {
        super(target, true);
        this.target = target;
        this.imm = target.getContext().getSystemService(InputMethodManager.class);
        this.destination = destination;
        this.listener = listener;
        resetToSentinel(false);
    }

    void invalidate() {
        notifyComposing("");
        active = false;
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
            Selection.setSelection(ed, Math.min(clampedStart, ed.length()), Math.min(clampedEnd, ed.length()));
        }
    }

    private void resetToSentinel(boolean sync) {
        Editable ed = getEditable();
        removeComposingSpans(ed);
        ed.replace(0, ed.length(), String.valueOf(SENTINEL));
        Selection.setSelection(ed, SENTINEL_CURSOR);
        notifyComposing("");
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

    private void notifyComposing(String value) {
        if (!active || listener == null || lastComposing.equals(value)) return;
        lastComposing = value;
        listener.onComposingChanged(value);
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

    @Override public boolean beginBatchEdit() {
        batchDepth++;
        return true;
    }

    @Override public boolean endBatchEdit() {
        if (batchDepth > 0) batchDepth--;
        if (batchDepth == 0) maybeSyncSelection();
        return batchDepth > 0;
    }

    @Override public boolean setComposingText(CharSequence text, int newCursorPosition) {
        if (!active) return false;
        ensureSentinel();
        boolean result = super.setComposingText(text, newCursorPosition);
        ensureSentinel();
        notifyComposing(currentUserText());
        maybeSyncSelection();
        return result;
    }

    @Override public boolean setComposingRegion(int start, int end) {
        if (!active) return false;
        ensureSentinel();
        int clampedStart = Math.max(SENTINEL_CURSOR, start);
        int clampedEnd = Math.max(SENTINEL_CURSOR, end);
        boolean result = super.setComposingRegion(clampedStart, clampedEnd);
        notifyComposing(currentUserText());
        maybeSyncSelection();
        return result;
    }

    @Override public boolean setSelection(int start, int end) {
        if (!active) return false;
        ensureSentinel();
        int clampedStart = Math.max(SENTINEL_CURSOR, start);
        int clampedEnd = Math.max(SENTINEL_CURSOR, end);
        boolean result = super.setSelection(clampedStart, clampedEnd);
        maybeSyncSelection();
        return result;
    }

    @Override public boolean commitText(CharSequence text, int cursor) {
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

    @Override public boolean finishComposingText() {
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

    @Override public void closeConnection() {
        invalidate();
        super.closeConnection();
    }

    @Override public boolean deleteSurroundingText(int before, int after) {
        return deleteAroundCursor(before, after, false);
    }

    @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) {
        return deleteAroundCursor(before, after, true);
    }

    private boolean deleteAroundCursor(int before, int after, boolean codePoints) {
        if (!active || before < 0 || after < 0) return false;
        ensureSentinel();
        Editable ed = getEditable();
        if (ed.length() == SENTINEL_CURSOR) {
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
        if (ed.length() == SENTINEL_CURSOR) resetToSentinel(true);
        else {
            notifyComposing(currentUserText());
            maybeSyncSelection();
        }
        return true;
    }

    private static boolean splitsPair(CharSequence text, int index) {
        return index > 0 && index < text.length()
                && Character.isSurrogatePair(text.charAt(index - 1), text.charAt(index));
    }

    void flushAndEnter() {
        if (!active) return;
        finishComposingText();
        destination.edit(null, GameInputKeys.ENTER, 0, 1);
    }

    @Override public boolean performEditorAction(int id) {
        if (!active) return false;
        flushAndEnter();
        return true;
    }

    @Override public boolean sendKeyEvent(KeyEvent event) {
        if (!active) return false;
        int code = event.getKeyCode();
        int mods = (event.isShiftPressed() ? 1 : 0) | (event.isCtrlPressed() ? 2 : 0);
        int key = GameInputKeys.glfw(code, event.isCtrlPressed());
        if (event.getAction() == KeyEvent.ACTION_MULTIPLE && event.getCharacters() != null)
            return commitText(event.getCharacters(), 1);
        if (key == 0 && !validChar(event.getUnicodeChar())) return false;
        if (event.getAction() != KeyEvent.ACTION_DOWN) return true;
        if (key == GameInputKeys.ENTER) return performEditorAction(EditorInfo.IME_ACTION_GO);
        if (mods == 0 || getEditable().length() > SENTINEL_CURSOR) {
            if (key == GameInputKeys.BACKSPACE) return deleteSurroundingTextInCodePoints(1, 0);
            if (key == GameInputKeys.DELETE) return deleteSurroundingTextInCodePoints(0, 1);
        }
        if (key != 0) destination.edit(null, key, mods, 1);
        else commitText(new String(Character.toChars(event.getUnicodeChar())), 1);
        return true;
    }
}
