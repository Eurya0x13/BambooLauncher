package dev.bamboo.game;

public final class PanelKeyboardTest {
    public static void main(String[] args) {
        PanelKeyboard keyboard = new PanelKeyboard();
        int[] releases = {0};
        Runnable release = () -> releases[0]++;
        assert !keyboard.show(keyboard.token(), 1, release);
        keyboard.attach();
        Object first = keyboard.token();
        keyboard.attach();
        assert first == keyboard.token();
        assert keyboard.show(first, 1, release);
        assert keyboard.show(first, 3, release);
        assert !keyboard.hide(first, 2);
        assert keyboard.owned();

        keyboard.detach();
        keyboard.detach();
        assert releases[0] == 1;
        assert !keyboard.owned();
        Object suspended = keyboard.token();
        assert !keyboard.show(first, 4, release);
        assert !keyboard.show(suspended, 5, release);

        keyboard.attach();
        Object second = keyboard.token();
        assert !keyboard.show(first, 6, release);
        assert !keyboard.show(suspended, 7, release);
        assert keyboard.show(second, 8, release);
        assert !keyboard.hide(first, 9);
        assert keyboard.hide(second, 10);
        assert !keyboard.show(second, 9, release);
        assert !keyboard.show(second, 10, release);
        keyboard.detach();
        assert releases[0] == 1;

        // A queued show can span a suspend/resume without a Surface callback.
        keyboard.attach();
        Object pending = keyboard.token();
        keyboard.detach();
        keyboard.attach();
        assert !keyboard.show(pending, 11, release);
        assert keyboard.show(keyboard.token(), 12, release);
        keyboard.detach();
        assert releases[0] == 2;

        System.out.println("Game panel keyboard lifecycle passed");
    }
}
