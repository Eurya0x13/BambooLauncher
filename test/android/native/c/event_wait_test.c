#include "host/event_wait.h"

#include <assert.h>
#include <errno.h>
#include <sched.h>
#include <time.h>

static int64_t now_ns(void) {
    struct timespec now;
    assert(clock_gettime(CLOCK_MONOTONIC, &now) == 0);
    return (int64_t)now.tv_sec * 1000000000 + now.tv_nsec;
}

typedef struct {
    pthread_mutex_t lock;
    BambooEventWait wait;
    atomic_bool producer_ready;
    bool send_spurious;
} Fixture;

static void *post_event(void *arg) {
    Fixture *f = arg;
    atomic_store(&f->producer_ready, true);
    pthread_mutex_lock(&f->lock);

    if (f->send_spurious) {
        pthread_cond_signal(&f->wait.changed);
        pthread_mutex_unlock(&f->lock);
        nanosleep(&(struct timespec){.tv_nsec = 2000000}, NULL);
        pthread_mutex_lock(&f->lock);
    }

    bamboo_event_wake(&f->wait);
    pthread_mutex_unlock(&f->lock);

    return NULL;
}

static void test_blocking_and_deadlines(void) {
    Fixture f = {.lock = PTHREAD_MUTEX_INITIALIZER};
    pthread_mutex_lock(&f.lock);
    bamboo_event_wake(&f.wait);
    assert(bamboo_event_wait(&f.wait, &f.lock, -1, false) == 0);
    assert(atomic_load(&f.wait.pending));
    atomic_store(&f.wait.pending, false);

    f.wait.wake_delay_ns = 60000;
    int64_t deadline = now_ns() + 2000000;
    assert(bamboo_event_wait(&f.wait, &f.lock, deadline, false) == ETIMEDOUT);
    assert(now_ns() >= deadline && f.wait.wake_delay_ns == 60000);
    deadline = now_ns() + 3000000;
    assert(bamboo_event_wait(&f.wait, &f.lock, deadline, true) == ETIMEDOUT);
    assert(now_ns() >= deadline);

    f.send_spurious = true;
    pthread_t producer;
    assert(pthread_create(&producer, NULL, post_event, &f) == 0);
    assert(bamboo_event_wait(&f.wait, &f.lock, -1, false) == 0);
    assert(atomic_load(&f.wait.pending));
    pthread_mutex_unlock(&f.lock);
    assert(pthread_join(producer, NULL) == 0);
    pthread_cond_destroy(&f.wait.changed);
    pthread_mutex_destroy(&f.lock);
}

static void test_event_during_final_wait(void) {
    Fixture f = {.lock = PTHREAD_MUTEX_INITIALIZER};
    f.wait.wake_delay_ns = 1900000;

    // The producer must be able to publish while the consumer checks the clock.
    // Retry if the host scheduler used up the whole interval before it ran.
    bool interrupted = false;
    for (int attempt = 0; !interrupted && attempt < 20; ++attempt) {
        pthread_mutex_lock(&f.lock);
        atomic_store(&f.wait.pending, false);
        atomic_store(&f.producer_ready, false);
        pthread_t producer;
        assert(pthread_create(&producer, NULL, post_event, &f) == 0);

        while (!atomic_load(&f.producer_ready)) {
            sched_yield();
        }

        int result = bamboo_event_wait(&f.wait, &f.lock, now_ns() + 1500000, true);
        assert(result == 0 || result == ETIMEDOUT);
        interrupted = result == 0;
        pthread_mutex_unlock(&f.lock);
        assert(pthread_join(producer, NULL) == 0);
    }

    assert(interrupted && !f.wait.initialized && f.wait.wake_delay_ns == 1900000);
    pthread_mutex_destroy(&f.lock);
}

int main(void) {
    test_blocking_and_deadlines();
    test_event_during_final_wait();
    return 0;
}
