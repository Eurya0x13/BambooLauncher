package dev.bamboo.game;

/** Activity-thread lifecycle only. Frame scheduling stays in the native host. */
final class GamePerformanceManager {
    // Snapshot shared with StartupSignals, independently of the splash lifetime.
    static final int UNKNOWN = 0, MENU = 1, WORLD = 2, RELOADING = 4;
    static final long THERMAL_INTERVAL_MS = 10_000;

    interface Platform {
        void readMode();

        boolean reportState(boolean loading, int scene);
    }

    private final Platform platform;
    private boolean foreground;
    private boolean startupComplete;
    private int snapshot;
    private boolean reportedLoading;
    private int reportedScene = UNKNOWN;
    private long nextSampleMs;

    GamePerformanceManager(Platform platform) {
        this.platform = platform;
    }

    void resume(int current) {
        if (foreground) return;

        foreground = true;
        snapshot = current;
        platform.readMode();
        publish();
    }

    void startupFinished(int current) {
        startupComplete = true;
        snapshot = current;
        publish();
    }

    void sceneChanged(int current) {
        if (snapshot == current) return;
        snapshot = current;
        publish();
    }

    void pause() {
        foreground = false;
        publish();
    }

    // Respect the sampling interval across rapid Home/resume transitions too.
    long sampleDelayMs(long now) {
        if (!foreground) return -1;
        if (now < nextSampleMs) return nextSampleMs - now;

        nextSampleMs = now + THERMAL_INTERVAL_MS;
        return 0;
    }

    private void publish() {
        boolean loading = foreground && (!startupComplete || (snapshot & RELOADING) != 0);
        int scene = foreground && startupComplete ? snapshot & ~RELOADING : UNKNOWN;

        if ((reportedLoading != loading || reportedScene != scene) &&
                platform.reportState(loading, scene)) {
            reportedLoading = loading;
            reportedScene = scene;
        }
    }
}
