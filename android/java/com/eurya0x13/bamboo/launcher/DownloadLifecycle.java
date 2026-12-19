package com.eurya0x13.bamboo.launcher;

/** Called on the main looper. Queue snapshots may arrive before onStartCommand. */
final class DownloadLifecycle {
    enum Action { START, WAIT, REFRESH, IDLE }

    int active, paused;
    private boolean starting;

    Action update(int active, int paused, boolean attached) {
        this.active = active;
        this.paused = paused;
        if (attached) return Action.REFRESH;
        if (starting) return Action.WAIT;
        if (active == 0) return Action.IDLE;

        starting = true;

        return Action.START;
    }

    void startCompleted() {
        starting = false;
    }
}
