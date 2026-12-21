#include "host/adpf.h"
#include "host/thread_sched.h"

#include <assert.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static unsigned starts, stops, creates, closes, updates, reports, revision;
static bool nohal, deny_session, refuse_update;
static int64_t now_ns, last_report, target_ns;
static bool reject_target, modern, partial, legacy, reject_split, graphics_api, reject_gfx;
static int64_t cpu_ns;
static unsigned resets, changes, releases, splits, cfg_creates, cfg_releases, gfx_creates;
static size_t gfx_limit = 5, last_cfg_tids;
static bool efficiency, last_cfg_gfx;
typedef struct { int64_t start, total, cpu, gpu; } Work;
typedef struct { int dummy; } Config;
static Work work;
static Config cfg;

static Config *allocate_cfg(void) {
    ++cfg_creates;
    return &cfg;
}

static void free_cfg(Config *c) {
    assert(c == &cfg);
    ++cfg_releases;
}

static void cfg_set_tids(Config *c, const pid_t *tids, size_t count) {
    assert(c == &cfg && tids && count > 0);
    last_cfg_tids = count;
}

static void cfg_set_target(Config *c, int64_t n) {
    assert(c == &cfg && n > 0);
}

static void cfg_set_gfx(Config *c, bool enabled) {
    assert(c == &cfg);
    last_cfg_gfx = enabled;
}

static bool feature_supported(int32_t feature) {
    return feature == 3 && graphics_api;
}

static Work *allocate_work(void) {
    return &work;
}

static void release_work(Work *w) {
    assert(w == &work);
    ++releases;
}

static void start(Work *w, int64_t n) {
    w->start = n;
}

static void total(Work *w, int64_t n) {
    w->total = n;
}

static void cpu(Work *w, int64_t n) {
    w->cpu = n;
}

static void gpu(Work *w, int64_t n) {
    w->gpu = n;
}

static int split(void *session, Work *w) {
    assert(session && w == &work);
    ++splits;
    return reject_split ? -1 : 0;
}

static int prefer(void *session, bool value) {
    assert(session);
    ++changes;
    efficiency = value;
    return 0;
}

static int reset(void *session, bool c, bool g, const char *reason) {
    assert(session && c && g && reason);
    ++resets;
    return 0;
}

bool bamboo_game_switch(const char *env, const char *property, bool fallback) {
    assert(property);
    return !strcmp(env, "BAMBOO_SCHED_LEGACY") ? legacy : fallback;
}

static pid_t render_tid, submit_tid;
static struct APerformanceHintManager { int id; } manager;
static struct APerformanceHintSession { int id; } sessions[8];

static int max_gfx_threads(void *owner) {
    assert(owner == &manager);
    return (int)gfx_limit;
}

static unsigned open_gfx;

static int create_using_config(void *owner, Config *c, struct APerformanceHintSession **out) {
    assert(owner == &manager && c == &cfg && out);
    // The prior graphics session must be closed before opening a replacement.
    assert(open_gfx == 0);
    ++gfx_creates;

    if (reject_gfx || deny_session) {
        // Simulate EBUSY returning a session handle that caller must close before fallback.
        *out = &sessions[7];
        ++open_gfx;
        return 16;
    }

    assert(creates < 7);
    ++creates;
    ++open_gfx;
    *out = &sessions[creates - 1];

    return 0;
}

int __android_log_print(int priority, const char *tag, const char *format, ...) {
    (void)priority;
    (void)tag;
    (void)format;
    return 0;
}

int test_clock_gettime(clockid_t clock, struct timespec *now) {
    if (clock == CLOCK_THREAD_CPUTIME_ID) {
        now->tv_sec = 0;
        now->tv_nsec = cpu_ns;
        return 0;
    }

    assert(clock == CLOCK_MONOTONIC);
    now->tv_sec = now_ns / 1000000000;
    now->tv_nsec = now_ns % 1000000000;

    return 0;
}

bool bamboo_thread_sched_start(pid_t tid) {
    assert(!render_tid && tid == gettid());
    render_tid = tid;
    ++starts;
    return true;
}

void bamboo_thread_sched_stop(void) {
    if (render_tid) ++stops;
    render_tid = 0;
}

unsigned bamboo_thread_sched_revision(void) {
    return revision;
}

size_t bamboo_thread_sched_submitters(pid_t *tids, size_t capacity) {
    assert(capacity >= 1);
    if (!submit_tid) return 0;

    tids[0] = submit_tid;
    return 1;
}

static struct APerformanceHintManager *get_manager(void) {
    return nohal ? NULL : &manager;
}

static void check_threads(const pid_t *tids, size_t count) {
    assert(tids[0] == render_tid);
    assert(count == (submit_tid ? 2u : 1u));
    if (submit_tid) assert(tids[1] == submit_tid);
}

static struct APerformanceHintSession *create(struct APerformanceHintManager *owner,
                                              const pid_t *tids, size_t count, int64_t target) {
    assert(owner == &manager && target == 8333333);
    if (count == 1 && submit_tid) {
        assert(tids[0] == render_tid);
    } else {
        check_threads(tids, count);
    }
    assert(creates < 8);
    ++creates;

    return deny_session ? NULL : &sessions[creates - 1];
}

static int set_threads(struct APerformanceHintSession *session, const pid_t *tids, size_t count) {
    assert(session);

    if (graphics_api && gfx_limit == 1) {
        assert(count == 1u && tids[0] == render_tid);
    } else {
        check_threads(tids, count);
    }

    ++updates;
    return refuse_update ? -1 : 0;
}

static void close_session(struct APerformanceHintSession *session) {
    assert(session);
    if (open_gfx > 0) --open_gfx;
    ++closes;
}

static int update_target(struct APerformanceHintSession *session, int64_t target) {
    assert(session && target > 0);
    if (reject_target) return -1;

    target_ns = target;
    return 0;
}

static int report(struct APerformanceHintSession *session, int64_t work) {
    assert(session);
    last_report = work;
    ++reports;
    return 0;
}

void *test_dlopen(const char *name, int flags) {
    (void)flags;
    assert(strcmp(name, "libandroid.so") == 0);
    return &manager;
}

void *test_dlsym(void *handle, const char *name) {
    assert(handle == &manager);

    if (modern) {
        if (!strcmp(name, "APerformanceHint_notifyWorkloadReset")) return reset;
        if (!strcmp(name, "APerformanceHint_setPreferPowerEfficiency")) return prefer;
        if (!strcmp(name, "APerformanceHint_reportActualWorkDuration2")) return split;
        if (!strcmp(name, "AWorkDuration_create")) return allocate_work;
        if (!strcmp(name, "AWorkDuration_release")) return release_work;
        if (!strcmp(name, "AWorkDuration_setWorkPeriodStartTimestampNanos")) return start;
        if (!strcmp(name, "AWorkDuration_setActualTotalDurationNanos")) return total;
        if (!strcmp(name, "AWorkDuration_setActualCpuDurationNanos")) return cpu;
        if (!partial && !strcmp(name, "AWorkDuration_setActualGpuDurationNanos")) return gpu;
        if (graphics_api) {
            if (!strcmp(name, "APerformanceHint_createSessionUsingConfig"))
                return create_using_config;

            if (!strcmp(name, "APerformanceHint_getMaxGraphicsPipelineThreadsCount"))
                return max_gfx_threads;

            if (!strcmp(name, "APerformanceHint_isFeatureSupported")) return feature_supported;
            if (!strcmp(name, "ASessionCreationConfig_create")) return allocate_cfg;
            if (!strcmp(name, "ASessionCreationConfig_release")) return free_cfg;
            if (!strcmp(name, "ASessionCreationConfig_setTids")) return cfg_set_tids;
            if (!strcmp(name, "ASessionCreationConfig_setTargetWorkDurationNanos"))
                return cfg_set_target;

            if (!strcmp(name, "ASessionCreationConfig_setGraphicsPipeline")) return cfg_set_gfx;
        }
    }

    if (!strcmp(name, "APerformanceHint_getManager")) return get_manager;
    if (!strcmp(name, "APerformanceHint_createSession")) return create;
    if (!strcmp(name, "APerformanceHint_setThreads")) return set_threads;
    if (!strcmp(name, "APerformanceHint_updateTargetWorkDuration")) return update_target;
    if (!strcmp(name, "APerformanceHint_reportActualWorkDuration")) return report;
    if (!strcmp(name, "APerformanceHint_closeSession")) return close_session;

    return NULL;
}

static void frame(void) {
    now_ns += 8000000;
    bamboo_adpf_frame_complete(8333333, now_ns, 0, true);
}

static void *present_from_worker(void *unused) {
    (void)unused;
    bamboo_adpf_presented();
    assert(render_tid == gettid());
    return NULL;
}

static void present(void) {
    now_ns += 16000000;
    cpu_ns += 4000000;
    bamboo_adpf_vulkan_complete(120000, now_ns - 8000000, bamboo_adpf_cpu_time());
}

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "nohal")) {
        nohal = true;
        bamboo_adpf_set_foreground(true, 1);
        present();
        present();

        // 16 ms between presents, 8 ms to swap entry, only 4 ms on CPU.
        assert(!creates && bamboo_adpf_frame_pressure() == 480);
        bamboo_adpf_reset_frame();
        present();
        int64_t before_wait = cpu_ns;
        cpu_ns += 1000000;
        bamboo_adpf_note_sleep(4000000, before_wait);
        present();
        assert(bamboo_adpf_frame_pressure() == 480);
        bamboo_adpf_scene(2);
        present();
        assert(!bamboo_adpf_frame_pressure());
        bamboo_adpf_reset_frame();
        frame();
        bamboo_adpf_note_sleep(2000000, 0);
        frame();
        assert(bamboo_adpf_frame_pressure() == 720);
        frame();
        bamboo_adpf_set_foreground(false, 2);
        assert(!bamboo_adpf_frame_pressure());

        return 0;
    }

    if (argc > 1 && !strcmp(argv[1], "graphics-retry")) {
        modern = true;
        graphics_api = true;
        submit_tid = gettid() + 1;
        bamboo_adpf_set_foreground(true, 1);
        present();
        assert(open_gfx == 1);

        refuse_update = deny_session = true;
        ++revision;
        present();
        assert(open_gfx == 0);
        unsigned previous = gfx_creates;
        now_ns += 2000000000;
        present();
        assert(gfx_creates > previous && open_gfx == 0);

        previous = gfx_creates;
        deny_session = false;
        now_ns += 2000000000;
        present();
        assert(gfx_creates > previous && open_gfx == 1);
        bamboo_adpf_reset_session();
        return 0;
    }

    if (argc > 1 && !strcmp(argv[1], "graphics")) {
        modern = true;
        graphics_api = true;
        gfx_limit = 1;
        submit_tid = gettid() + 1;
        bamboo_adpf_set_foreground(true, 1);
        present();
        assert(gfx_creates == 1 && creates == 1 && cfg_creates == 1 && cfg_releases == 1);
        assert(last_cfg_gfx && last_cfg_tids == 1);

        // EBUSY closes the returned handle and falls back cleanly to createSession.
        reject_gfx = true;
        refuse_update = true;
        ++revision;
        present();
        assert(gfx_creates == 2 && creates == 2 && closes == 2 && cfg_releases == 2);
        bamboo_adpf_reset_session();
        assert(closes == 3);

        return 0;
    }

    if (argc > 1) {
        legacy = !strcmp(argv[1], "legacy");
        partial = !strcmp(argv[1], "partial");
        modern = true;
        bamboo_adpf_set_foreground(true, 1);
        bamboo_adpf_scene(1);
        present();
        cpu_ns += 1000000;
        bamboo_adpf_note_sleep(2000000, 4000000);
        present();

        if (legacy) {
            assert(starts == 1 && !creates && !reports && !splits);
            return 0;
        }

        assert(!efficiency && changes == 1 && !resets);

        if (partial) {
            assert(!splits && reports == 1 && last_report == 6000000);
        } else {
            assert(splits == 1 && work.total == 6000000 && work.cpu == 4000000 &&
                   work.start == 16000000 && !work.gpu && !reports);
        }

        bamboo_adpf_scene(2);
        present();
        assert(!efficiency && changes == 1 && resets == 1);
        bamboo_adpf_scene(2 | 4);
        present();
        assert(!efficiency && resets == 1);
        bamboo_adpf_scene(2);
        present();
        assert(!efficiency && resets == 2);
        bamboo_adpf_set_foreground(false, 2);
        bamboo_adpf_set_foreground(true, 3);
        present();
        assert(resets == 3);
        reject_split = true;
        present();
        present();
        assert(resets == 3 && reports == (partial ? 3u : 2u));
        bamboo_adpf_reset_session();
        assert(releases == (partial ? 0u : 2u));

        return 0;
    }

    frame();
    assert(!starts);
    bamboo_adpf_set_foreground(true, 1);
    bamboo_adpf_frame_complete(0, now_ns, 0, true);
    assert(starts == 1 && !creates);
    frame();
    assert(starts == 1 && creates == 1 && !reports);
    bamboo_adpf_note_sleep(2000000, 0);
    frame();
    assert(reports == 1 && last_report == 6000000);

    submit_tid = render_tid + 1;
    ++revision;
    refuse_update = deny_session = true;
    frame();
    assert(updates == 1 && creates == 2 && !closes);
    frame();
    assert(updates == 1 && creates == 2 && reports == 3);
    deny_session = false;
    now_ns += 2000000000;
    frame();
    assert(updates == 2 && creates == 3 && closes == 1);
    refuse_update = false;
    submit_tid = 0;
    ++revision;
    frame();
    assert(updates == 3 && creates == 3);

    bamboo_adpf_set_foreground(false, 3);
    bamboo_adpf_set_foreground(true, 2);
    frame();
    assert(stops == 1 && starts == 1 && closes == 2);
    bamboo_adpf_set_foreground(true, 4);
    bamboo_adpf_set_foreground(false, 3);
    deny_session = true;
    frame();
    assert(starts == 2 && creates == 4);
    now_ns += 3000000000;
    frame();
    assert(creates == 4);
    bamboo_adpf_reset_session();
    assert(stops == 2 && closes == 2);
    deny_session = false;
    frame();
    assert(starts == 3 && creates == 5);

    // Exclude an 8 ms swap and 2 ms of GLFW wait from a 16 ms cycle.
    unsigned before = reports;
    bamboo_adpf_note_sleep(1500000, 0);
    bamboo_adpf_note_sleep(500000, 0);
    now_ns += 16000000;
    bamboo_adpf_frame_complete(8333333, now_ns - 8000000, 0, true);
    assert(reports == before + 1 && last_report == 6000000);

    // A transition should not train a new budget with an old frame.
    before = reports;
    reject_target = true;
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns, 0, true);
    assert(!target_ns && reports == before);
    reject_target = false;
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns, 0, true);
    assert(target_ns == 16666666 && reports == before);
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns - 3000000, 0, true);
    assert(reports == before + 1 && last_report == 13000000);
    bamboo_adpf_reset_frame();
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns, 0, true);
    assert(reports == before + 1);
    now_ns += 50000000;
    bamboo_adpf_frame_complete(50000000, now_ns, 0, true);
    assert(target_ns == 50000000);
    bamboo_adpf_set_foreground(false, 5);
    assert(stops == 3 && closes == 3);

    // Untimed Vulkan presents use the same foreground and ownership rules.
    before = reports;
    bamboo_adpf_presented();
    assert(!render_tid);
    bamboo_adpf_set_foreground(true, 6);
    bamboo_adpf_presented();
    bamboo_adpf_presented();
    assert(render_tid == gettid() && starts == 4 && creates == 5);
    pthread_t worker;
    assert(pthread_create(&worker, NULL, present_from_worker, NULL) == 0);
    assert(pthread_join(worker, NULL) == 0);
    assert(starts == 5 && stops == 4 && reports == before);
    bamboo_adpf_reset_session();
    assert(!render_tid && stops == 5);
    bamboo_adpf_presented();
    bamboo_adpf_set_foreground(false, 7);
    bamboo_adpf_presented();
    assert(!render_tid && starts == 6 && stops == 6);
    bamboo_adpf_set_foreground(true, 8);
    bamboo_adpf_presented();
    frame();
    bamboo_adpf_presented();
    frame();
    assert(starts == 7 && creates == 6 && reports == before);
    bamboo_adpf_reset_session();
    puts("ADPF lifecycle and membership recovery passed");
}
