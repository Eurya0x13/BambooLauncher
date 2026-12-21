#include "adpf.h"
#include "thread_sched.h"

#include <android/log.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdatomic.h>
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

typedef struct AWorkDuration AWorkDuration;
typedef struct ASessionCreationConfig ASessionCreationConfig;
typedef void (*WorkSetter)(AWorkDuration *, int64_t);

enum { BAMBOO_APERF_HINT_GRAPHICS_PIPELINE = 3 };

// Scene bits match StartupSignals. A generation preserves short transitions
// (including replacing one world with another) between two presents.
static atomic_uint scene_state;

void bamboo_adpf_scene(unsigned scene) {
    unsigned old = atomic_load(&scene_state);
    unsigned next = (old & ~7u) | (scene & 7u);
    if ((scene & 8u) || ((scene & 7u) == 2 && (old & 7u) != 2)) next += 8;

    atomic_store(&scene_state, next);
}

int64_t bamboo_adpf_cpu_time(void) {
    struct timespec t;
    if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t)) return 0;
    return (int64_t)t.tv_sec * INT64_C(1000000000) + t.tv_nsec;
}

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
    int (*report2)(APerformanceHintSession *, AWorkDuration *);
    int (*prefer)(APerformanceHintSession *, bool);
    int (*reset)(APerformanceHintSession *, bool, bool, const char *);
    int (*create_session_config)(APerformanceHintManager *, ASessionCreationConfig *,
                                 APerformanceHintSession **);
    int (*max_gfx_threads)(APerformanceHintManager *);
    bool (*feature_supported)(int32_t);
    ASessionCreationConfig *(*create_config)(void);
    void (*release_config)(ASessionCreationConfig *);
    void (*config_tids)(ASessionCreationConfig *, const pid_t *, size_t);
    void (*config_target)(ASessionCreationConfig *, int64_t);
    void (*config_graphics)(ASessionCreationConfig *, bool);
    AWorkDuration *(*create_work)(void);
    void (*release_work)(AWorkDuration *);
    WorkSetter start, total, cpu, gpu;
    AWorkDuration *work;
    int64_t cpu_start_ns, sleep_cpu_ns;
    unsigned scene;
    int preference;
    size_t max_graphics_threads;
    bool resume, reported, vulkan, modern, graphics_pipeline;
    APerformanceHintManager *manager;
    APerformanceHintSession *session;
    pid_t render_tid;
    unsigned thread_revision;
    uint64_t window_revision;
    int64_t retry_threads_ns;
    bool foreground;
    bool session_attempted;
    bool retry_after_loss;
    int64_t target_ns;
    int64_t frame_start_ns;
    int64_t sleep_ns;
} adpf = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
};

// The render thread owns the filter under adpf.lock. Never take that lock
// from BambooSched: closing a session joins the worker with the lock held.
static atomic_uint pressure;
static int64_t last_present, last_budget;
static unsigned filtered, last_scene;

unsigned bamboo_adpf_frame_pressure(void) {
    return atomic_exchange_explicit(&pressure, 0, memory_order_relaxed);
}

static void reset_pressure(void) {
    last_present = 0;
    filtered = 0;
    atomic_store_explicit(&pressure, 0, memory_order_relaxed);
}

static void measure_pressure(int64_t now, int64_t end, int64_t cpu_end, int64_t budget) {
    unsigned scene = atomic_load(&scene_state);

    // Swap entry to previous swap return excludes presentation waits. Prefer thread
    // CPU time to also exclude runqueue delay and blocking within the draw itself.
    int64_t work = end - last_present - adpf.sleep_ns;

    if (adpf.cpu_start_ns > 0 && cpu_end >= adpf.cpu_start_ns) {
        work = cpu_end - adpf.cpu_start_ns - adpf.sleep_cpu_ns;
    }

    if (!last_present || budget != last_budget || scene != last_scene ||
        end > now || work <= 100000 || work >= 200000000) {
        reset_pressure();
    } else {
        // Bound the influence of a single long frame on the 1/8 EWMA.
        unsigned sample = (unsigned)(work * 1000 / budget);
        if (sample > 3000) sample = 3000;

        filtered = filtered ? (filtered * 7 + sample + 4) / 8 : sample;
        atomic_store_explicit(&pressure, filtered, memory_order_relaxed);
    }

    last_present = now;
    last_scene = scene;
    last_budget = budget;
}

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
    const bool legacy = bamboo_game_switch("BAMBOO_SCHED_LEGACY", "debug.bamboo.sched_legacy",
                                           false);
    adpf.vulkan = !legacy &&
        bamboo_game_switch("BAMBOO_ADPF_VULKAN", "debug.bamboo.adpf_vulkan", true);
    adpf.modern = !legacy &&
        bamboo_game_switch("BAMBOO_ADPF_MODERN", "debug.bamboo.adpf_modern", true);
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
    if (!adpf.available || !adpf.modern) return;
#define LOAD(field, name) adpf.field = (__typeof__(adpf.field))dlsym(lib, name)
    LOAD(prefer, "APerformanceHint_setPreferPowerEfficiency");
    LOAD(reset, "APerformanceHint_notifyWorkloadReset");
    LOAD(create_session_config, "APerformanceHint_createSessionUsingConfig");
    LOAD(max_gfx_threads, "APerformanceHint_getMaxGraphicsPipelineThreadsCount");
    LOAD(feature_supported, "APerformanceHint_isFeatureSupported");
    LOAD(create_config, "ASessionCreationConfig_create");
    LOAD(release_config, "ASessionCreationConfig_release");
    LOAD(config_tids, "ASessionCreationConfig_setTids");
    LOAD(config_target, "ASessionCreationConfig_setTargetWorkDurationNanos");
    LOAD(config_graphics, "ASessionCreationConfig_setGraphicsPipeline");
    LOAD(report2, "APerformanceHint_reportActualWorkDuration2");
    LOAD(create_work, "AWorkDuration_create");
    LOAD(release_work, "AWorkDuration_release");
    LOAD(start, "AWorkDuration_setWorkPeriodStartTimestampNanos");
    LOAD(total, "AWorkDuration_setActualTotalDurationNanos");
    LOAD(cpu, "AWorkDuration_setActualCpuDurationNanos");
    LOAD(gpu, "AWorkDuration_setActualGpuDurationNanos");
#undef LOAD
    if (!adpf.create_work || !adpf.release_work || !adpf.start || !adpf.total ||
        !adpf.cpu || !adpf.gpu) adpf.report2 = NULL;

    if (adpf.create_session_config && adpf.create_config && adpf.release_config &&
        adpf.config_tids && adpf.config_target && adpf.config_graphics &&
        (!adpf.feature_supported || adpf.feature_supported(BAMBOO_APERF_HINT_GRAPHICS_PIPELINE))) {
        const int limit = adpf.max_gfx_threads ? adpf.max_gfx_threads(adpf.manager) : 0;
        if (limit > 0) adpf.max_graphics_threads = (size_t)limit;
    }
}

static void release_work_locked(void) {
    if (adpf.work) adpf.release_work(adpf.work);
    adpf.work = NULL;
}

static void close_session_locked(void) {
    reset_pressure();
    release_work_locked();
    bamboo_thread_sched_stop();

    if (adpf.session && adpf.close_session) {
        adpf.close_session(adpf.session);
    }

    adpf.session = NULL;
    adpf.session_attempted = false;
    adpf.retry_after_loss = false;
    adpf.graphics_pipeline = false;
    adpf.render_tid = 0;
    adpf.target_ns = 0;
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    adpf.thread_revision = 0;
    adpf.retry_threads_ns = 0;
}

static APerformanceHintSession *create_session_locked(const pid_t *tids, size_t count,
                                                      int64_t target_ns, size_t *applied_count,
                                                      bool *graphics) {
    *graphics = false;
    *applied_count = count;

    if (adpf.max_graphics_threads > 0) {
        const size_t gfx_count = count < adpf.max_graphics_threads
            ? count : adpf.max_graphics_threads;
        ASessionCreationConfig *config = adpf.create_config();

        if (config) {
            adpf.config_tids(config, tids, gfx_count);
            adpf.config_target(config, target_ns);
            adpf.config_graphics(config, true);
            APerformanceHintSession *session = NULL;
            const int status = adpf.create_session_config(adpf.manager, config, &session);
            adpf.release_config(config);

            if (status == 0 && session) {
                *graphics = true;
                *applied_count = gfx_count;
                return session;
            }

            // EBUSY can still return a session handle with undefined behavior.
            if (session) adpf.close_session(session);
        }
    }

    return adpf.create_session(adpf.manager, tids, count, target_ns);
}

static void apply_hint_threads_locked(pid_t tid, int64_t target_ns, int64_t now) {
    pid_t tids[BAMBOO_ADPF_MAX_THREADS] = {tid};
    const size_t count = 1 + bamboo_thread_sched_submitters(tids + 1, BAMBOO_ADPF_MAX_THREADS - 1);
    size_t applied_count = count;

    if (adpf.graphics_pipeline && adpf.max_graphics_threads &&
        count > adpf.max_graphics_threads) {
        applied_count = adpf.max_graphics_threads;
    }

    const char *action = "setThreads";
    if (!adpf.session || !adpf.set_threads ||
        adpf.set_threads(adpf.session, tids, applied_count) != 0) {
        const bool closed_graphics = adpf.session && adpf.graphics_pipeline;
        // Graphics-pipeline thread counts are cumulative across open sessions on API 36+.
        // Close the previous graphics session before creating its replacement to avoid EBUSY.
        if (closed_graphics) {
            adpf.retry_after_loss = true;
            adpf.close_session(adpf.session);
            adpf.session = NULL;
            adpf.graphics_pipeline = false;
            release_work_locked();
        }

        bool graphics = false;
        APerformanceHintSession *replacement = create_session_locked(tids, count, target_ns,
                                                                     &applied_count, &graphics);
        if (!replacement && closed_graphics && count > 1) {
            applied_count = 1;
            replacement = create_session_locked(tids, 1, target_ns, &applied_count, &graphics);
            if (replacement) adpf.retry_threads_ns = now + INT64_C(2000000000);
        }

        if (!replacement) {
            // Keep a working session on transient failure. Unsupported devices
            // only retry when the thread set or window changes.
            if (adpf.session || adpf.retry_after_loss)
                adpf.retry_threads_ns = now + INT64_C(2000000000);

            __android_log_print(ANDROID_LOG_INFO, TAG,
                                "BAMBOO_ADPF_UNAVAILABLE render_tid=%d requested_threads=%zu "
                                "active_session=%d target_ns=%lld",
                                (int)tid, count, adpf.session != NULL, (long long)target_ns);

            return;
        }

        if (adpf.session) adpf.close_session(adpf.session);

        release_work_locked();
        adpf.session = replacement;
        adpf.retry_after_loss = false;
        adpf.graphics_pipeline = graphics;
        adpf.preference = -1;
        adpf.reported = false;
        if (adpf.report2) adpf.work = adpf.create_work();

        adpf.frame_start_ns = 0;
        adpf.sleep_ns = 0;
        adpf.target_ns = target_ns;
        action = graphics ? "createSessionGraphics" : "createSession";
    }

    char members[BAMBOO_ADPF_MAX_THREADS * 12] = {0};
    size_t used = 0;

    for (size_t i = 0; i < applied_count && used < sizeof(members) - 1; ++i) {
        const size_t remaining = sizeof(members) - used;
        const int wrote = snprintf(members + used, remaining, "%s%d", i ? "," : "", (int)tids[i]);
        if (wrote < 0) break;

        used += (size_t)wrote < remaining ? (size_t)wrote : remaining - 1;
    }

    __android_log_print(ANDROID_LOG_INFO, TAG,
                        "BAMBOO_ADPF_SESSION render_tid=%d adpf_tids=%s action=%s "
                        "graphics=%d target_ns=%lld",
                        (int)tid, members, action, adpf.graphics_pipeline, (long long)target_ns);
}

void bamboo_adpf_set_foreground(bool foreground, uint64_t revision) {
    pthread_mutex_lock(&adpf.lock);

    // Activity and render callbacks can reach this lock in either order.
    if (revision > adpf.window_revision) {
        if (foreground && !adpf.foreground && adpf.window_revision) adpf.resume = true;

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

    reset_pressure();

    // No measured work interval. Never carry it into a later EGL sample.
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    pthread_mutex_unlock(&adpf.lock);
}

static void scene_locked(void) {
    if (!adpf.modern) return;

    unsigned state = atomic_load(&scene_state);

    // MENU also covers world generation before the client level is assigned.
    // No scene currently guarantees idle work.
    const int prefer = 0;

    if (prefer != adpf.preference || state != adpf.scene || adpf.resume)
        adpf.frame_start_ns = 0;

    if (adpf.prefer && prefer != adpf.preference) (void)adpf.prefer(adpf.session, prefer);
    if (adpf.reset && (adpf.resume || (state >> 3) != (adpf.scene >> 3)))
        (void)adpf.reset(adpf.session, true, true, adpf.resume ? "resume" : "world");

    adpf.resume = false;
    adpf.preference = prefer;
    adpf.scene = state;
}

static void report_locked(int64_t work_ns, int64_t cpu_end_ns) {
    int64_t cpu = cpu_end_ns - adpf.cpu_start_ns - adpf.sleep_cpu_ns;
    bool split = false;

    if (adpf.work && adpf.cpu_start_ns > 0 && cpu > 0) {
        adpf.start(adpf.work, adpf.frame_start_ns);
        adpf.total(adpf.work, work_ns);
        adpf.cpu(adpf.work, cpu > work_ns ? work_ns : cpu);

        // Waiting for a queue or a fence is not a measurement of GPU time.
        adpf.gpu(adpf.work, 0);
        split = adpf.report2(adpf.session, adpf.work) == 0;
        if (!split) release_work_locked();
    }

    if (!split && adpf.report_actual(adpf.session, work_ns)) return;
    if (!adpf.reported) {
        adpf.reported = true;
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_ADPF_REPORT split=%d work_ns=%lld",
                            split, (long long)work_ns);
    }
}

static void complete(int64_t target_ns, int64_t work_end_ns, int64_t cpu_end_ns, bool focused,
                     bool vk) {
    const int64_t now = monotonic_ns();
    if (now <= 0) return;

    const pid_t tid = current_tid();
    const int64_t clamped_target = clamp_target_ns(target_ns);

    pthread_mutex_lock(&adpf.lock);

    if (!focused || !adpf.foreground) {
        reset_pressure();
        adpf.frame_start_ns = 0;
        adpf.sleep_ns = 0;
        pthread_mutex_unlock(&adpf.lock);

        return;
    }

    bind_presenter_locked(tid);

    if (target_ns > 0) {
        measure_pressure(now, work_end_ns, cpu_end_ns, clamped_target);
    } else {
        reset_pressure();
    }

    load_api_locked();
    if (!adpf.available || target_ns <= 0 || (vk && !adpf.vulkan)) goto done;

    const unsigned revision = bamboo_thread_sched_revision();
    if (!adpf.session_attempted || revision != adpf.thread_revision ||
        (adpf.retry_threads_ns && now >= adpf.retry_threads_ns)) {
        adpf.session_attempted = true;
        adpf.thread_revision = revision;
        adpf.retry_threads_ns = 0;
        apply_hint_threads_locked(tid, clamped_target, now);
    }

    if (!adpf.session) goto done;

    scene_locked();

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
            report_locked(work_ns, cpu_end_ns);
        }
    }

    adpf.frame_start_ns = now;
done:
    adpf.cpu_start_ns = bamboo_adpf_cpu_time();
    adpf.sleep_cpu_ns = 0;
    adpf.sleep_ns = 0;
    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_frame_complete(int64_t target_ns, int64_t work_end_ns, int64_t cpu_end_ns,
                                bool focused) {
    complete(target_ns, work_end_ns, cpu_end_ns, focused, false);
}

void bamboo_adpf_vulkan_complete(int refresh_millihz, int64_t work_end_ns, int64_t cpu_end_ns) {
    int64_t period = refresh_millihz > 0 ? INT64_C(1000000000000) / refresh_millihz : 0;
    complete(period, work_end_ns, cpu_end_ns, true, true);
}

void bamboo_adpf_note_sleep(int64_t sleep_ns, int64_t cpu_start_ns) {
    if (sleep_ns <= 0) {
        return;
    }

    const int32_t tid = current_tid();
    pthread_mutex_lock(&adpf.lock);

    if (adpf.render_tid == tid) {
        adpf.sleep_ns += sleep_ns;

        if (cpu_start_ns > 0) {
            int64_t end = bamboo_adpf_cpu_time();
            if (end > cpu_start_ns) adpf.sleep_cpu_ns += end - cpu_start_ns;
        }
    }

    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_reset_frame(void) {
    pthread_mutex_lock(&adpf.lock);
    reset_pressure();
    adpf.frame_start_ns = 0;
    adpf.sleep_ns = 0;
    pthread_mutex_unlock(&adpf.lock);
}

void bamboo_adpf_reset_session(void) {
    pthread_mutex_lock(&adpf.lock);
    close_session_locked();
    pthread_mutex_unlock(&adpf.lock);
}
