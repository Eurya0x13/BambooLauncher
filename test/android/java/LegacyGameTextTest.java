package org.lwjgl.opengl;

import org.lwjgl.input.Keyboard;
import java.nio.ByteBuffer;

public final class LegacyGameTextTest {
    public static void main(String[] args) {
        BambooInput input = new BambooInput();
        StringBuilder expected = new StringBuilder();

        for (int i = 0; i < 512; ++i) {
            int cp = i % 2 == 0 ? 0x4e2d : 0x1f600;
            input.character(cp, i);
            expected.appendCodePoint(cp);
        }

        ByteBuffer events = ByteBuffer.allocate(17 * Keyboard.EVENT_SIZE);
        StringBuilder actual = new StringBuilder();

        do {
            events.clear();
            input.readKeyboard(events);
            events.flip();
            if (!events.hasRemaining()) break;
            while (events.hasRemaining()) {
                if (events.getInt() != Keyboard.KEY_NONE || events.get() != 1)
                    throw new AssertionError("unexpected key");

                actual.append((char) events.getInt());
                events.getLong();
                events.get();
            }
        } while (true);

        if (!expected.toString().contentEquals(actual)) throw new AssertionError("truncated paste");
    }
}
