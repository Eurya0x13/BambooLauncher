package dev.bamboo.game;

public final class GamePerformanceManagerTest implements GamePerformanceManager.Platform {
    private int reads;
    private String states = "";
    private String changes = "";
    private boolean available = true;

    @Override
    public void readMode() {
        ++reads;
    }

    @Override
    public boolean reportState(boolean loading, int scene) {
        states += (loading ? "+" : "-") + scene;
        changes += loading ? "+" : "-";
        return available;
    }

    public static void main(String[] args) {
        GamePerformanceManagerTest platform = new GamePerformanceManagerTest();
        GamePerformanceManager manager = new GamePerformanceManager(platform);
        manager.resume(0);
        manager.resume(0);
        manager.pause();
        manager.pause();
        manager.resume(0);
        manager.startupFinished(0);
        manager.startupFinished(0);
        manager.pause();
        manager.resume(0);
        assert platform.reads == 3 && platform.changes.equals("+-+-");

        // Failure before the first frame, or completion while backgrounded.
        manager = new GamePerformanceManager(platform);
        manager.resume(0);
        manager.pause();
        manager.startupFinished(0);
        manager.resume(0);
        manager.pause();
        assert platform.changes.equals("+-+-+-");

        manager = new GamePerformanceManager(platform);
        platform.available = false;
        manager.resume(0);
        manager.pause();
        platform.available = true;
        manager.resume(0);
        platform.available = false;
        manager.startupFinished(0);
        platform.available = true;
        manager.pause(); // Retry an unacknowledged end.
        manager.resume(0);
        assert platform.changes.equals("+-+-+-++--");
        platform = new GamePerformanceManagerTest();
        manager = new GamePerformanceManager(platform);
        manager.resume(0);
        assert manager.sampleDelayMs(100) == 0;
        manager.sceneChanged(5); // menu and initial reload still masked by startup
        manager.startupFinished(1);
        manager.sceneChanged(2);
        manager.sceneChanged(2);
        manager.sceneChanged(6);
        manager.pause();
        assert manager.sampleDelayMs(900) < 0;
        manager.resume(6);
        assert manager.sampleDelayMs(1100) == 9000;
        assert manager.sampleDelayMs(10100) == 0;
        manager.sceneChanged(2);
        manager.sceneChanged(1);
        manager.pause();
        manager.resume(2);
        assert platform.states.equals("+0-1-2+2-0+2-2-1-0-2") : platform.states;
        System.out.println("Android game mode lifecycle passed");
    }
}
