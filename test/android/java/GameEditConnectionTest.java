package dev.bamboo.game;

import android.content.Context;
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
    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }
    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            runOnMainSync(() -> {
                check(getTargetContext());
                checkOffset(1080, 636, 336, 54, 0);
                checkOffset(1080, 636, 500, 54, 110);
                checkOffset(1080, 636, 1070, 54, 636);
                checkOffset(1080, 636, -1, 54, 0);
                checkOffset(1080, 0, 1070, 54, 0);
            });
            result.putString("result", "Game IME tests passed");
            finish(-1, result);
        } catch (Throwable error) {
            result.putString("failure", error.toString());
            finish(0, result);
        }
    }

    private static void check(Context context) {
        List<String> events = new ArrayList<>();
        GameEditConnection input = new GameEditConnection(new View(context), (points, key, mods, count) -> {
            events.add(points == null ? key + "/" + mods + "/" + count : new String(points, 0, points.length));
        }, () -> events.add("hide"));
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
        equal(events, "你", "好🙂", "259/0/1", "263/1/1", "中", "257/0/1", "hide");
    }
    private static void checkOffset(int height, int keyboard, int y, int padding, int expected) {
        int actual = GameTextInput.upwardOffset(height, keyboard, y, padding);
        if (actual != expected) throw new AssertionError("Expected offset " + expected + ", got " + actual);
    }

    private static void equal(List<String> actual, String... expected) {
        if (!actual.equals(Arrays.asList(expected))) throw new AssertionError(actual);
    }
}
