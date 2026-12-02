package dev.bamboo.game;

import android.text.Editable;
import android.text.Selection;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;

final class GameEditConnection extends BaseInputConnection {
    interface Destination {
        void edit(int[] codePoints, int key, int mods, int count);
    }

    private final Destination destination;
    private final Runnable dismiss;
    private boolean active = true;

    GameEditConnection(View target, Destination destination, Runnable dismiss) {
        super(target, true);
        this.destination = destination;
        this.dismiss = dismiss;
    }

    void invalidate() { active = false; }

    private void flush() {
        Editable composition = getEditable();
        if (active && composition.length() != 0) {
            int[] points = composition.toString().codePoints().filter(GameInputKeys::printable).toArray();
            if (points.length != 0) destination.edit(points, 0, 0, 0);
        }
        composition.clear();
        Selection.setSelection(composition, 0);
    }

    @Override public boolean commitText(CharSequence text, int cursor) {
        super.commitText(text, cursor);
        flush();
        return true;
    }

    @Override public boolean finishComposingText() {
        super.finishComposingText();
        flush();
        return true;
    }

    @Override public void closeConnection() {
        invalidate();
        super.closeConnection();
    }

    @Override public boolean deleteSurroundingText(int before, int after) {
        if (getEditable().length() != 0) return super.deleteSurroundingText(before, after);
        return deleteGameText(before, after);
    }

    @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) {
        if (getEditable().length() != 0) return super.deleteSurroundingTextInCodePoints(before, after);
        return deleteGameText(before, after);
    }

    private boolean deleteGameText(int before, int after) {
        if (!active) return false;
        if (before > 0) destination.edit(null, GameInputKeys.BACKSPACE, 0, before);
        if (after > 0) destination.edit(null, GameInputKeys.DELETE, 0, after);
        return true;
    }

    @Override public boolean performEditorAction(int id) {
        if (!active) return false;
        finishComposingText();
        destination.edit(null, GameInputKeys.ENTER, 0, 1);
        dismiss.run();
        return true;
    }

    @Override public boolean sendKeyEvent(KeyEvent event) {
        if (!active) return false;
        int code = event.getKeyCode();
        int mods = (event.isShiftPressed() ? 1 : 0) | (event.isCtrlPressed() ? 2 : 0);
        int key = GameInputKeys.glfw(code, event.isCtrlPressed());
        if (event.getAction() == KeyEvent.ACTION_MULTIPLE && event.getCharacters() != null)
            return commitText(event.getCharacters(), 1);
        if (key == 0 && !GameInputKeys.printable(event.getUnicodeChar())) return false;
        if (event.getAction() != KeyEvent.ACTION_DOWN) return true;
        if (key == GameInputKeys.ENTER) return performEditorAction(EditorInfo.IME_ACTION_GO);
        if (key != 0) destination.edit(null, key, mods, 1);
        else commitText(new String(Character.toChars(event.getUnicodeChar())), 1);
        return true;
    }
}
