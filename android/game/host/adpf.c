#include "adpf.h"
#include "thread_sched.h"

#include <android/log.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#define TAG "BambooGame"

typedef struct APerformanceHintManager APerformanceHintManager;
typedef struct APerformanceHintSession APerformanceHintSession;

typedef APerformanceHintManager *(*GetManagerFn)(void);
typedef APerformanceHintSession *(*CreateSessionFn)(
    APerformanceHintManager *, const pid_t *, size_t, int64_t);
typedef int (*SetThreadsFn)(APerformanceHintSession *, const pid_t *, size_t);
typedef int (*UpdateTargetFn)(APerformanceHintSession *, int64_t);
typedef int (*ReportActualFn)(APerformanceHintSession *, int64_t);
typedef void (*CloseSessionFn)(APerformanceHintSession *);

static struct {
    pthread_mutex_t lock;
    bool loaded;
    bool available;
    GetManagerFn get_manager;
    CreateSessionFn create_session;
    SetThreadsFn set_threads;
    UpdateTargetFn update_target;
    ReportActualFn report_actual;
    CloseSessionFn close_session;
    APerformanceHintManager *manager;
    APerformanceHintSession *session;
    pid_t render_tid;
    unsigned thread_revision;
    uint64_t window_revision;
    int64_t retry_threads_ns;
    bool foreground;
    bool session_attempted;
    int64_t target_ns;
    int64_t frame_start_ns;
    int64_t sleep_ns;
} adpf = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
};

static int64_t monotonic_ns(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
        return 0;
    }
    return (int64_t)now.tv_sec * INT64_C(1000000000) + now.tv_nsec;
}

static pid_t current_tid(void) {
    return (pid_t)syscall(SYS_gettid);
}

static int64_t clamp_target_ns(int64_t target_ns) {
    const int64_t min_target = INT64_C(4000000);   // 250 Hz ceiling
    const int64_t max_target = INT64_C(200000000); // 5 FPS idle cap
    if (target_ns < min_target) {
        return min_target;
    }
    if (target_ns > max_target) {
        return max_target;
    }
    return target_ns;
}

static void load_api_locked(void) {
    if (adpf.loaded) {
        return;
    }
    adpf.loaded = true;
    void *lib = dlopen("libandroid.so", RTLD_NOW | RTLD_LOCAL);
    if (!lib) {
        return;
    }
    adpf.get_manager = (GetManagerFn)dlsym(lib, "APerformanceHint_getManager");
    adpf.create_session = (CreateSessionFn)dlsym(lib, "APerformanceHint_createSession");
    adpf.set_threads = (SetThreadsFn)dlsym(lib, "APerformanceHint_setThreads");
    adpf.update_target = (UpdateTargetFn)dlsym(lib, "APerformanceHint_updateTargetWorkDuration");
    adpf.report_actual = (ReportActualFn)dlsym(lib, "APerformanceHint_reportActualWorkDuration");
    adpf.close_session = (CloseSessionFn)dlsym(lib, "APerformanceHint_closeSession");
    if (!adpf.get_manager || !adpf.create_session || !adpf.update_target ||
        !adpf.report_actual || !adpf.close_session) {
        return;
    }
    adpf.manager = adpf.get_manager();
    adpf.available = adpf.manager != NULL;
}

static void close_session_locked(void) {
    bamboo_thread_sched_stop();
    if (adpf.session && adpf.close_session) {
        adpf.close_session(adpf.session);
    }
    adpf.session = NULL;
    adpf.session_attempted = false;
    adpf.render_tid = 0;
    adpf.target_ns = 0;
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    adpf.thread_revision = 0;
    adpf.retry_threads_ns = 0;
}

static void apply_hint_threads_locked(pid_t tid, int64_t target_ns, int64_t now) {
    pid_t tids[BAMBOO_ADPF_MAX_THREADS] = {tid};
    const size_t count = 1 + bamboo_thread_sched_submitters(tids + 1, BAMBOO_ADPF_MAX_THREADS - 1);
    const char *action = "setThreads";
    if (!adpf.session || !adpf.set_threads || adpf.set_threads(adpf.session, tids, count) != 0) {
        APerformanceHintSession *replacement = adpf.create_session(adpf.manager, tids, count, target_ns);
        if (!replacement) {
            // Keep a working session on transient failure. Unsupported devices
            // only retry when the thread set or window changes.
            if (adpf.session) adpf.retry_threads_ns = now + INT64_C(2000000000);
            __android_log_print(ANDROID_LOG_INFO, TAG,
                                "BAMBOO_ADPF_UNAVAILABLE render_tid=%d requested_threads=%zu active_session=%d target_ns=%lld",
                                (int)tid, count, adpf.session != NULL, (long long)target_ns);
            return;
        }
        if (adpf.session) adpf.close_session(adpf.session);
        adpf.session = replacement;
        adpf.frame_start_ns = 0;
        adpf.sleep_ns = 0;
        adpf.target_ns = target_ns;
        action = "createSession";
    }
    char members[BAMBOO_ADPF_MAX_THREADS * 12] = {0};
    size_t used = 0;
    for (size_t i = 0; i < count && used < sizeof(members) - 1; ++i) {
        const size_t remaining = sizeof(members) - used;
        const int wrote = snprintf(members + used, remaining, "%s%d", i ? "," : "", (int)tids[i]);
        if (wrote < 0) break;
        used += (size_t)wrote < remaining ? (size_t)wrote : remaining - 1;
    }
    __android_log_print(ANDROID_LOG_INFO, TAG,
                        "BAMBOO_ADPF_SESSION render_tid=%d adpf_tids=%s action=%s target_ns=%lld",
                        (int)tid, members, action, (long long)target_ns);
}

void bamboo_adpf_set_foreground(bool foreground, uint64_t revision) {
    pthread_mutex_lock(&adpf.lock);
    // Activity and render callbacks can reach this lock in either order.
    if (revision > adpf.window_revision) {
        adpf.window_revision = revision;
        adpf.foreground = foreground;
        if (!foreground && adpf.render_tid) close_session_locked();
    }
    pthread_mutex_unlock(&adpf.lock);
}

// The thread presenting the visible window owns scheduling for both APIs.
// Window creation and event polling may run on a different thread.
static void bind_presenter_locked(pid_t tid) {
    if (adpf.render_tid == tid) return;
    close_session_locked();
    adpf.render_tid = tid;
    if (!bamboo_thread_sched_start(tid)) {
        // Keep the original display priority when the A/B switch is off.
        (void)setpriority(PRIO_PROCESS, 0, -8);
    }
}

void bamboo_adpf_presented(void) {
    pthread_mutex_lock(&adpf.lock);
    if (adpf.foreground) bind_presenter_locked(current_tid());
    // No measured work interval. Never carry it into a later EGL sample.
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_frame_complete(int64_t target_ns, int64_t work_end_ns, bool focused) {
    const int64_t now = monotonic_ns();
    if (now <= 0) return;
    const pid_t tid = current_tid();
    const int64_t clamped_target = clamp_target_ns(target_ns);

    pthread_mutex_lock(&adpf.lock);
    if (!focused || !adpf.foreground) {
        adpf.frame_start_ns = 0;
        adpf.sleep_ns = 0;
        pthread_mutex_unlock(&adpf.lock);
        return;
    }
    bind_presenter_locked(tid);
    load_api_locked();
    if (!adpf.available || target_ns <= 0) {
        adpf.frame_start_ns = 0;
        adpf.sleep_ns = 0;
        pthread_mutex_unlock(&adpf.lock);
        return;
    }
    const unsigned revision = bamboo_thread_sched_revision();
    if (!adpf.session_attempted || revision != adpf.thread_revision ||
        (adpf.retry_threads_ns && now >= adpf.retry_threads_ns)) {
        adpf.session_attempted = true;
        adpf.thread_revision = revision;
        adpf.retry_threads_ns = 0;
        apply_hint_threads_locked(tid, clamped_target, now);
    }
    if (!adpf.session) {
        pthread_mutex_unlock(&adpf.lock);
        return;
    }
    if (adpf.target_ns != clamped_target) {
        if (adpf.update_target(adpf.session, clamped_target) == 0) {
            adpf.target_ns = clamped_target;
            __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_ADPF_TARGET target_ns=%lld",
                                (long long)clamped_target);
        }
    } else if (adpf.frame_start_ns > 0 && work_end_ns > adpf.frame_start_ns && work_end_ns <= now) {
        // Only measure render work up to swap entry. EGL and Swappy may block
        // inside swap. Pre-draw and game limiter waits both use GLFW event wait.
        int64_t work_ns = (work_end_ns - adpf.frame_start_ns) - adpf.sleep_ns;
        // Guard against clock/pause outliers (>200 ms) and tiny negative jitter.
        if (work_ns > INT64_C(100000) && work_ns < INT64_C(200000000)) {
            (void)adpf.report_actual(adpf.session, work_ns);
        }
    }
    adpf.frame_start_ns = now;
    adpf.sleep_ns = 0;
    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_note_sleep(int64_t sleep_ns) {
    if (sleep_ns <= 0) {
        return;
    }
    const int32_t tid = current_tid();
    pthread_mutex_lock(&adpf.lock);
    if (adpf.session && adpf.render_tid == tid) {
        adpf.sleep_ns += sleep_ns;
    }
    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_reset_frame(void) {
    pthread_mutex_lock(&adpf.lock);
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_reset_session(void) {
    pthread_mutex_lock(&adpf.lock);
    close_session_locked();
    pthread_mutex_unlock(&adpf.lock);
}
