package com.eurya0x13.bamboo.launcher;

import static com.eurya0x13.bamboo.launcher.DownloadLifecycle.Action.*;

public final class DownloadLifecycleTest {
    public static void main(String[] args) {
        DownloadLifecycle queue = new DownloadLifecycle();
        assert queue.update(0, 0, false) == IDLE;

        // Restore paused work without starting another service.
        assert queue.update(0, 2, false) == IDLE;
        assert queue.update(1, 1, false) == START;
        assert queue.update(2, 0, false) == WAIT;

        // Everything finishes before Android delivers the start callback.
        assert queue.update(0, 0, false) == WAIT;
        queue.startCompleted();
        assert queue.active == 0 && queue.paused == 0;
        assert queue.update(1, 0, false) == START;
        queue.startCompleted(); // A refused start must allow retry on resume.
        assert queue.update(1, 0, false) == START;
        queue.startCompleted();
        assert queue.update(1, 1, true) == REFRESH;
        assert queue.update(0, 2, true) == REFRESH;
        assert queue.paused == 2 && queue.active == 0;
        assert queue.update(0, 2, false) == IDLE;
        System.out.println("Download foreground lifecycle passed");
    }
}
