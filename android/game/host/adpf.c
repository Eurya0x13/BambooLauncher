#include "adpf.h"

#include <android/log.h>
#include <dlfcn.h>
#include <pthread.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#define TAG "BambooGame"

typedef struct APerformanceHintManager APerformanceHintManager;
typedef struct APerformanceHintSession APerformanceHintSession;

typedef APerformanceHintManager *(*GetManagerFn)(void);
typedef APerformanceHintSession *(*CreateSessionFn)(
    APerformanceHintManager *, const int32_t *, size_t, int64_t);
typedef int (*UpdateTargetFn)(APerformanceHintSession *, int64_t);
typedef int (*ReportActualFn)(APerformanceHintSession *, int64_t);
typedef void (*CloseSessionFn)(APerformanceHintSession *);

static struct {
    pthread_mutex_t lock;
    bool loaded;
    bool available;
    GetManagerFn get_manager;
    CreateSessionFn create_session;
    UpdateTargetFn update_target;
    ReportActualFn report_actual;
    CloseSessionFn close_session;
    APerformanceHintManager *manager;
    APerformanceHintSession *session;
    int32_t render_tid;
    int64_t target_ns;
    int64_t frame_start_ns;
    int64_t sleep_ns;
    bool priority_applied;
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

static int32_t current_tid(void) {
    return (int32_t)syscall(SYS_gettid);
}

static int64_t clamp_target_ns(int64_t target_ns) {
    const int64_t min_target = INT64_C(4000000);   // 250 Hz ceiling
    const int64_t max_target = INT64_C(33333333);  // 30 Hz floor
    if (target_ns <= 0) {
        return INT64_C(8333333);
    }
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
    if (adpf.session && adpf.close_session) {
        adpf.close_session(adpf.session);
    }
    adpf.session = NULL;
    adpf.render_tid = 0;
    adpf.target_ns = 0;
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    adpf.priority_applied = false;
}

void bamboo_adpf_frame_complete(int64_t target_ns, bool focused) {
    const int64_t now = monotonic_ns();
    if (now <= 0) {
        return;
    }
    const int32_t tid = current_tid();
    const int64_t clamped_target = clamp_target_ns(target_ns);

    pthread_mutex_lock(&adpf.lock);
    if (!focused) {
        adpf.frame_start_ns = 0;
        adpf.sleep_ns = 0;
        pthread_mutex_unlock(&adpf.lock);
        return;
    }
    if (!adpf.priority_applied || adpf.render_tid != tid) {
        // Elevate the Minecraft render thread to Android THREAD_PRIORITY_URGENT_DISPLAY (-8).
        (void)setpriority(PRIO_PROCESS, 0, -8);
        adpf.priority_applied = true;
    }
    load_api_locked();
    if (!adpf.available) {
        adpf.render_tid = tid;
        pthread_mutex_unlock(&adpf.lock);
        return;
    }
    if (adpf.session && adpf.render_tid != tid) {
        close_session_locked();
        adpf.priority_applied = true;
    }
    if (!adpf.session) {
        const int32_t tids[1] = {tid};
        adpf.session = adpf.create_session(adpf.manager, tids, 1, clamped_target);
        adpf.render_tid = tid;
        adpf.target_ns = clamped_target;
        adpf.frame_start_ns = now;
        adpf.sleep_ns = 0;
        if (adpf.session) {
            __android_log_print(ANDROID_LOG_INFO, TAG,
                                "BAMBOO_ADPF_SESSION tid=%d target_ns=%lld",
                                tid, (long long)clamped_target);
        } else {
            adpf.available = false;
            __android_log_print(ANDROID_LOG_INFO, TAG,
                                "BAMBOO_ADPF_UNAVAILABLE tid=%d", tid);
        }
        pthread_mutex_unlock(&adpf.lock);
        return;
    }
    if (adpf.target_ns != clamped_target) {
        if (adpf.update_target(adpf.session, clamped_target) == 0) {
            adpf.target_ns = clamped_target;
        }
    }
    if (adpf.frame_start_ns > 0 && now > adpf.frame_start_ns) {
        int64_t work_ns = (now - adpf.frame_start_ns) - adpf.sleep_ns;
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

void bamboo_adpf_shutdown(void) {
    pthread_mutex_lock(&adpf.lock);
    close_session_locked();
    pthread_mutex_unlock(&adpf.lock);
}
