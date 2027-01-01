package com.eurya0x13.bamboo.launcher;

import java.nio.ByteBuffer;
import java.util.Arrays;

/** The last camera row may have no trailing padding. The Y plane can start at a nonzero offset. */
public final class LanCameraTest {
    public static void main(String[] args) {
        byte[] luma = new byte[6];
        ByteBuffer padded = ByteBuffer.allocateDirect(9);
        padded.put(new byte[]{77, 0, 1, 2, 88, 99, 3, 4, -1});
        padded.flip();
        padded.position(1);

        LanCamera.copyRows(padded.asReadOnlyBuffer(), 5, 3, 2, luma);
        assert Arrays.equals(luma, new byte[]{0, 1, 2, 3, 4, -1});

        byte[] next = {-1, -2, -3, -4, -5, -6};
        LanCamera.copyRows(ByteBuffer.wrap(next), 3, 3, 2, luma);
        assert Arrays.equals(luma, next);
    }
}
