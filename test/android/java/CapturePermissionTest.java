package dev.bamboo.game;

import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.FutureTask;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;

public final class CapturePermissionTest {
    private final AtomicBoolean granted = new AtomicBoolean();
    private final AtomicInteger prompts = new AtomicInteger();
    private final BlockingQueue<Runnable> ui = new LinkedBlockingQueue<>();
    private volatile CountDownLatch checked;
    private final CapturePermission permission = new CapturePermission(() -> {
        CountDownLatch latch = checked;
        if (latch != null) latch.countDown();
        return granted.get();
    }, ui::add, prompts::incrementAndGet);

    private static void check(boolean ok) {
        if (!ok) throw new AssertionError();
    }

    private FutureTask<Boolean> open() {
        FutureTask<Boolean> call = new FutureTask<>(() -> permission.acquire(true));
        Thread thread = new Thread(call);
        thread.setDaemon(true);
        thread.start();

        return call;
    }

    private Runnable nextUiTask() throws Exception {
        Runnable task = ui.poll(2, TimeUnit.SECONDS);
        check(task != null);
        return task;
    }

    private void grantAndRecheck() throws Exception {
        check(ui.isEmpty());
        FutureTask<Boolean> first = open();
        nextUiTask().run();

        // A second open on the UI thread joins the request without blocking it.
        check(!permission.acquire(false));
        check(ui.isEmpty() && !first.isDone());
        checked = new CountDownLatch(1);
        FutureTask<Boolean> other = open();
        check(checked.await(2, TimeUnit.SECONDS));
        check(!other.isDone());
        granted.set(true);
        permission.answer(true);
        check(first.get(2, TimeUnit.SECONDS) && other.get(2, TimeUnit.SECONDS));
        check(permission.acquire(false) && prompts.get() == 1);
        granted.set(false);
        check(!permission.acquire(false));
        nextUiTask().run();
        check(prompts.get() == 2);
        permission.answer(false);
        check(!permission.acquire(true) && ui.isEmpty());
        granted.set(true); // Permission granted later in Android settings.
        check(permission.acquire(true));
    }

    private void lifecycle() throws Exception {
        FutureTask<Boolean> background = open();
        Runnable stale = nextUiTask();
        permission.unavailable();
        check(!background.get(2, TimeUnit.SECONDS));
        FutureTask<Boolean> retry = open();
        Runnable current = nextUiTask();
        stale.run();
        check(prompts.get() == 0);
        current.run();
        check(prompts.get() == 1);
        permission.close();
        check(!retry.get(2, TimeUnit.SECONDS));
        permission.answer(true); // A late result must not reopen a destroyed Activity.
        granted.set(true);
        check(!permission.acquire(true));
    }

    public static void main(String[] args) throws Exception {
        new CapturePermissionTest().grantAndRecheck();
        new CapturePermissionTest().lifecycle();
        System.out.println("OpenAL capture permission checks passed");
    }
}
