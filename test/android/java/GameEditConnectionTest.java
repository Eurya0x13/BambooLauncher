package dev.bamboo.game;

import android.app.Instrumentation;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Runs the framework's real BaseInputConnection separately from the game and keyboard. */
public final class GameEditConnectionTest extends Instrumentation {
    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        Bundle result = new Bundle();
        try {
            runOnMainSync(() -> runChecks(new View(getTargetContext())));
            result.putString("result", "Game IME tests passed");
            finish(-1, result);
        } catch (Throwable error) {
            result.putString("failure", error.toString());
            finish(0, result);
        }
    }

    static void runChecks(View target) {
        check(target);
        checkComposition(target);

        // 560px docked IME, 18dp tap padding at density 3.
        checkOffset(1080, 560, 336, true, 0);
        checkOffset(1080, 560, 500, true, 34);
        checkOffset(1080, 560, Integer.MAX_VALUE, true, 560);
        checkOffset(1080, 560, -1, true, 0);
        checkOffset(1080, 560, 1070, false, 0);
        checkOffset(1080, 120, 1070, true, 0);
        checkOffset(1080, 0, 1070, true, 0);
    }

    private static void check(View target) {
        List<String> events = new ArrayList<>();
        GameEditConnection input = new GameEditConnection(target, (points, key, mods, count) -> {
            events.add(points == null ? key + "/" + mods + "/" + count
                    : new String(points, 0, points.length));
        });
        input.setComposingText("n", 1);
        input.setComposingText("ni", 1);
        equal(events);
        input.commitText("你", 1);
        input.finishComposingText();
        input.commitText("好🙂\n", 1);
        input.deleteSurroundingText(1, 0);
        input.sendKeyEvent(new KeyEvent(1, 2, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_LEFT,
                0, KeyEvent.META_SHIFT_ON));
        input.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DPAD_LEFT));
        input.setComposingText("中", 1);
        input.performEditorAction(EditorInfo.IME_ACTION_GO);
        input.setComposingText("discard", 1);
        input.closeConnection();
        input.commitText("late", 1);
        equal(events, "你", "好🙂", "259/0/1", "263/1/1", "中", "257/0/1");
    }

    private static void checkComposition(View target) {
        List<String> events = new ArrayList<>();
        GameEditConnection input = new GameEditConnection(target, (points, key, mods, count) -> {
            events.add(points == null ? key + "/" + mods + "/" + count
                    : new String(points, 0, points.length));
        });
        checkLocal(input, "");
        input.beginBatchEdit();
        input.setComposingText("ni", 1);
        input.endBatchEdit();
        input.deleteSurroundingText(1, 0);
        checkLocal(input, "n");
        input.deleteSurroundingText(2, 0);
        checkLocal(input, "");
        equal(events);
        input.setComposingText("a🙂", 1);
        input.deleteSurroundingTextInCodePoints(1, 0);
        checkLocal(input, "a");
        input.setComposingText("b🙂", 1);
        input.deleteSurroundingText(1, 0);
        checkLocal(input, "b");
        input.setComposingText("a🙂b", 1);
        input.setSelection(2, 2);
        input.deleteSurroundingTextInCodePoints(0, 1);
        checkLocal(input, "ab");
        input.setComposingText("n", 1);
        input.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL));
        checkLocal(input, "");
        equal(events);
        input.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL));
        equal(events, "259/0/1");
        input.setComposingText("ni", 1);
        input.deleteSurroundingText(1, 0);
        input.commitText("你", 1);
        input.finishComposingText();
        checkLocal(input, "");
        input.setComposingText("测试", 1);
        input.performEditorAction(EditorInfo.IME_ACTION_SEND);
        equal(events, "259/0/1", "你", "测试", "257/0/1");
        input.setComposingText("左", 1);
        input.sendKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_LEFT));
        checkLocal(input, "");
        equal(events, "259/0/1", "你", "测试", "257/0/1", "左", "263/0/1");
        input.invalidate();
        input.setComposingText("late", 1);
        input.deleteSurroundingText(1, 0);
        equal(events, "259/0/1", "你", "测试", "257/0/1", "左", "263/0/1");

        // Sentinel must never leak into committed output.
        for (String item : events) {
            if (item.indexOf(GameEditConnection.SENTINEL) >= 0)
                throw new AssertionError("Sentinel leaked: " + item);
        }
    }

    private static void checkLocal(GameEditConnection input, String text) {
        String actual = input.getEditable().toString();
        if (!actual.equals(GameEditConnection.SENTINEL + text))
            throw new AssertionError("Unexpected composition: " + actual);
    }

    private static void checkOffset(int height, int keyboard, int y, boolean visible,
            int expected) {
        int actual = GameTextInput.editorOffset(height, keyboard, visible, y, 3f);
        if (actual != expected)
            throw new AssertionError("Expected offset " + expected + ", got " + actual);
    }

    private static void equal(List<String> actual, String... expected) {
        if (!actual.equals(Arrays.asList(expected))) throw new AssertionError(actual);
    }
}
