#include "event_wait.h"

#include <errno.h>
#include <time.h>

// Nanoseconds on CLOCK_MONOTONIC. Only short foreground frame timeouts need a
// precise finish. A single scheduling stall should not turn into sustained spin.
static const int64_t max_frame_wait_ns = 100000000;
static const int64_t wake_margin_ns = 50000;
static const int64_t max_lead_ns = 2000000;
static const int64_t outlier_ns = 8000000;

static int64_t monotonic_ns(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
        return -1;
    }

    return (int64_t)now.tv_sec * 1000000000 + now.tv_nsec;
}

void bamboo_event_wake(BambooEventWait *wait) {
    if (!atomic_load_explicit(&wait->pending, memory_order_relaxed)) {
        atomic_store_explicit(&wait->pending, true, memory_order_relaxed);

        if (wait->initialized) {
            pthread_cond_signal(&wait->changed);
        }
    }
}

static int initialize_condition(BambooEventWait *wait) {
    pthread_condattr_t attributes;
    int error = pthread_condattr_init(&attributes);

    if (error) {
        return error;
    }

    error = pthread_condattr_setclock(&attributes, CLOCK_MONOTONIC);

    if (!error) {
        error = pthread_cond_init(&wait->changed, &attributes);
    }

    pthread_condattr_destroy(&attributes);
    wait->initialized = !error;

    return error;
}

static int block_until(BambooEventWait *wait, pthread_mutex_t *lock, int64_t deadline_ns) {
    struct timespec deadline = {0};
    if (deadline_ns >= 0) {
        deadline.tv_sec = deadline_ns / 1000000000;
        deadline.tv_nsec = deadline_ns % 1000000000;
    }

    int error = wait->initialized ? 0 : initialize_condition(wait);
    while (!error && !atomic_load_explicit(&wait->pending, memory_order_relaxed)) {
        error = deadline_ns < 0 ? pthread_cond_wait(&wait->changed, lock)
                                : pthread_cond_timedwait(&wait->changed, lock, &deadline);
    }

    // A producer can acquire the mutex as the timed wait expires.
    if (error == ETIMEDOUT && atomic_load_explicit(&wait->pending, memory_order_relaxed)) {
        return 0;
    }

    return error;
}

int bamboo_event_wait(BambooEventWait *wait, pthread_mutex_t *lock,
                      int64_t deadline_ns, bool frame_timeout) {
    if (atomic_load_explicit(&wait->pending, memory_order_relaxed)) {
        return 0;
    }

    if (!frame_timeout || deadline_ns < 0) {
        return block_until(wait, lock, deadline_ns);
    }

    int64_t now = monotonic_ns();
    if (now < 0) {
        return errno;
    }

    if (deadline_ns - now > max_frame_wait_ns) {
        return block_until(wait, lock, deadline_ns);
    }

    int64_t wake_at = deadline_ns - wait->wake_delay_ns - wake_margin_ns;
    if (now < wake_at) {
        int error = block_until(wait, lock, wake_at);
        if (error != ETIMEDOUT) {
            return error;
        }

        now = monotonic_ns();

        if (now < 0) {
            return errno;
        }

        int64_t late = now - wake_at;
        if (late >= 0 && late <= outlier_ns) {
            if (late > max_lead_ns - wake_margin_ns) {
                late = max_lead_ns - wake_margin_ns;
            }

            wait->wake_delay_ns += (late - wait->wake_delay_ns) / 8;
        }
    }

    if (now >= deadline_ns) {
        return ETIMEDOUT;
    }

    // Only the atomic notification is read without the queue lock. Touch,
    // lifecycle and postEmptyEvent can all interrupt this last short interval.
    pthread_mutex_unlock(lock);

    while (!atomic_load_explicit(&wait->pending, memory_order_relaxed) && now < deadline_ns) {
#if defined(__aarch64__) || defined(__arm__)
        __asm__ __volatile__("yield" ::: "memory");
#elif defined(__x86_64__) || defined(__i386__)
        __asm__ __volatile__("pause" ::: "memory");
#endif
        now = monotonic_ns();

        if (now < 0) {
            break;
        }
    }

    int result = now < 0 ? errno : ETIMEDOUT;
    pthread_mutex_lock(lock);

    return atomic_load_explicit(&wait->pending, memory_order_relaxed) ? 0 : result;
}
