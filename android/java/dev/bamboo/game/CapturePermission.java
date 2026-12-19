package dev.bamboo.game;

import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;

/** One Android permission dialog may serve several synchronous OpenAL device opens. */
final class CapturePermission {
    private final BooleanSupplier granted;
    private final Consumer<Runnable> post;
    private final Runnable ask;
    private CompletableFuture<Boolean> pending;
    private boolean denied, closed;

    CapturePermission(BooleanSupplier granted, Consumer<Runnable> post, Runnable ask) {
        this.granted = granted;
        this.post = post;
        this.ask = ask;
    }

    boolean acquire(boolean mayWait) {
        CompletableFuture<Boolean> result;
        synchronized (this) {
            if (closed) return false;
            if (granted.getAsBoolean()) return true;

            // Voice mods retry the default device immediately after an open fails.
            if (denied) return false;
            if (pending == null) {
                pending = new CompletableFuture<>();
                result = pending;
                post.accept(() -> show(result));
            } else {
                result = pending;
            }
        }

        if (!mayWait) return result.getNow(false);
        try {
            return result.get();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return false;
        } catch (ExecutionException e) {
            return false;
        }
    }

    private synchronized void show(CompletableFuture<Boolean> request) {
        if (pending != request) return;
        if (granted.getAsBoolean()) {
            finish(true);
        } else {
            ask.run();
        }
    }

    synchronized void answer(boolean allowed) {
        if (pending == null) return;
        denied = !allowed;
        finish(allowed);
    }

    // Backgrounding before a prompt is shown is not a denial. A future open can retry.
    synchronized void unavailable() {
        finish(false);
    }

    synchronized void close() {
        closed = true;
        finish(false);
    }

    private void finish(boolean allowed) {
        if (pending != null) pending.complete(allowed);
        pending = null;
    }
}
