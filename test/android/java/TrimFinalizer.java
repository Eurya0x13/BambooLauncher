import java.util.concurrent.CountDownLatch;

// Simulate a mod whose finalizer stalls. A trim must never wait for application code.
public final class TrimFinalizer {
    private static final CountDownLatch blocked = new CountDownLatch(1);

    public static void prepare() {
        for (int i = 0; i < 8; i++) new TrimFinalizer();
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void finalize() throws InterruptedException {
        blocked.await();
    }
}
