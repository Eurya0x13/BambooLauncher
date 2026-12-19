#include "host/thread_sched.h"

#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <semaphore.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

// Keep /proc enumeration real. Simulate a transient failure in the second
// scan and record policy changes without altering the test runner's priority.
static char render_path[32];
static pid_t render_tid;
static int nice_value, writes;
static bool fail_first_write;
static unsigned scans, clock_selections;
static bool fallback;

int __real_pthread_condattr_setclock(pthread_condattr_t *attr, clockid_t clock);

int __wrap_pthread_condattr_setclock(pthread_condattr_t *attr, clockid_t clock) {
    assert(clock == CLOCK_MONOTONIC);
    ++clock_selections;
    return fallback ? EINVAL : __real_pthread_condattr_setclock(attr, clock);
}

static sem_t scanned;

int __real_openat(int directory, const char *path, int flags, ...);

int __wrap_openat(int directory, const char *path, int flags, ...) {
    assert(!(flags & O_CREAT));

    if (scans == 1 && !strcmp(path, render_path)) {
        errno = EIO;
        return -1;
    }

    return __real_openat(directory, path, flags);
}

int __wrap_getpriority(int which, id_t who) {
    assert(which == PRIO_PROCESS && who == (id_t)render_tid);
    return nice_value;
}

int __wrap_setpriority(int which, id_t who, int value) {
    assert(which == PRIO_PROCESS);
    if (!who) return 0;

    assert(who == (id_t)render_tid);
    ++writes;

    if (fail_first_write && writes == 1) {
        errno = EAGAIN;
        return -1;
    }

    nice_value = value;

    return 0;
}

int __wrap_sched_setaffinity(pid_t tid, size_t size, const cpu_set_t *mask) {
    assert(tid == render_tid && size == sizeof(*mask));
    return 0;
}

int __wrap_pthread_cond_timedwait(pthread_cond_t *cond, pthread_mutex_t *lock,
                                  const struct timespec *deadline) {
    struct timespec now;
    assert(!clock_gettime(fallback ? CLOCK_REALTIME : CLOCK_MONOTONIC, &now));
    assert(labs(deadline->tv_sec - now.tv_sec) <= 2);
    if (++scans < 3) return ETIMEDOUT;

    assert(sem_post(&scanned) == 0);

    return pthread_cond_wait(cond, lock);
}

unsigned bamboo_adpf_frame_pressure(void) {
    return 0;
}

int main(int argc, char **argv) {
    fallback = argc > 1 && !strcmp(argv[1], "fallback");
    render_tid = gettid();
    snprintf(render_path, sizeof(render_path), "%d/stat", (int)render_tid);
    assert(sem_init(&scanned, 0, 0) == 0);
    assert(setenv("BAMBOO_DISABLE_THREAD_SCHED", "0", 1) == 0);

    for (int run = 0; run < 2; ++run) {
        fail_first_write = run == 1;
        scans = 0;
        writes = 0;
        assert(bamboo_thread_sched_start(render_tid));
        struct timespec timeout;
        assert(clock_gettime(CLOCK_REALTIME, &timeout) == 0);
        timeout.tv_sec += 5;
        assert(sem_timedwait(&scanned, &timeout) == 0);
        bamboo_thread_sched_stop();
        assert(clock_selections == 1);
        assert(nice_value == 0 && writes == 2 + fail_first_write);
    }

    assert(sem_destroy(&scanned) == 0);
    puts("Scheduler restart and transient task read recovery passed");
}
