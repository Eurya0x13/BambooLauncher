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
static bool deny_session, refuse_update;
static int64_t now_ns, last_report, target_ns;
static bool reject_target;
static pid_t render_tid, submit_tid;
static struct APerformanceHintManager { int id; } manager;
static struct APerformanceHintSession { int id; } sessions[8];

int __android_log_print(int priority, const char *tag, const char *format, ...) {
    (void)priority;
    (void)tag;
    (void)format;
    return 0;
}

int test_clock_gettime(clockid_t clock, struct timespec *now) {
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

unsigned bamboo_thread_sched_revision(void) { return revision; }

size_t bamboo_thread_sched_submitters(pid_t *tids, size_t capacity) {
    assert(capacity >= 1);
    if (!submit_tid) return 0;
    tids[0] = submit_tid;
    return 1;
}

static struct APerformanceHintManager *get_manager(void) { return &manager; }

static void check_threads(const pid_t *tids, size_t count) {
    assert(tids[0] == render_tid);
    assert(count == (submit_tid ? 2u : 1u));
    if (submit_tid) assert(tids[1] == submit_tid);
}

static struct APerformanceHintSession *create(struct APerformanceHintManager *owner, const pid_t *tids,
                                              size_t count, int64_t target) {
    assert(owner == &manager && target == 8333333);
    check_threads(tids, count);
    assert(creates < 8);
    ++creates;
    return deny_session ? NULL : &sessions[creates - 1];
}

static int set_threads(struct APerformanceHintSession *session, const pid_t *tids, size_t count) {
    assert(session);
    check_threads(tids, count);
    ++updates;
    return refuse_update ? -1 : 0;
}

static void close_session(struct APerformanceHintSession *session) {
    assert(session);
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
    bamboo_adpf_frame_complete(8333333, now_ns, true);
}

static void *present_from_worker(void *unused) {
    (void)unused;
    bamboo_adpf_presented();
    assert(render_tid == gettid());
    return NULL;
}

int main(void) {
    frame();
    assert(!starts);
    bamboo_adpf_set_foreground(true, 1);
    bamboo_adpf_frame_complete(0, now_ns, true);
    assert(starts == 1 && !creates);
    frame();
    assert(starts == 1 && creates == 1 && !reports);
    bamboo_adpf_note_sleep(2000000);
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
    bamboo_adpf_note_sleep(1500000);
    bamboo_adpf_note_sleep(500000);
    now_ns += 16000000;
    bamboo_adpf_frame_complete(8333333, now_ns - 8000000, true);
    assert(reports == before + 1 && last_report == 6000000);

    // A transition should not train a new budget with an old frame.
    before = reports;
    reject_target = true;
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns, true);
    assert(!target_ns && reports == before);
    reject_target = false;
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns, true);
    assert(target_ns == 16666666 && reports == before);
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns - 3000000, true);
    assert(reports == before + 1 && last_report == 13000000);
    bamboo_adpf_reset_frame();
    now_ns += 16000000;
    bamboo_adpf_frame_complete(16666666, now_ns, true);
    assert(reports == before + 1);
    now_ns += 50000000;
    bamboo_adpf_frame_complete(50000000, now_ns, true);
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
