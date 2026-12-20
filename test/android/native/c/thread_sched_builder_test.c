// Exercise the production scan loop with synthetic /proc samples and no real policy changes.
#include "host/thread_sched.c"

#include <assert.h>

static unsigned frame_pressure;

unsigned bamboo_adpf_frame_pressure(void) {
    return frame_pressure;
}

static const char *comm;
static unsigned born = 42;
static RenderPolicy policy;
static unsigned ticks, writes, nice_writes;
static unsigned long long sched_run_ns, sched_wait_ns;
static bool use_schedstat;
static unsigned long long render_run, render_wait;
static int64_t sample_time;
static int boot_seconds = 2;
static bool fail_write, deny_nice;
static cpu_set_t mask;
static volatile int current_nice = -10;

int __wrap_openat(int dir, const char *path, int flags, ...) {
    (void)dir;
    (void)flags;
    const bool renderer = atoi(path) == INT_MAX;
    if (!renderer && atoi(path) != getpid()) return -1;

    const char *slash = strchr(path, '/');
    if (slash && strcmp(slash, "/schedstat") == 0) {
        if (!use_schedstat) {
            errno = ENOENT;
            return -1;
        }

        int fds[2];
        assert(pipe(fds) == 0);
        assert(dprintf(fds[1], "%llu %llu 1\n", renderer ? render_run : sched_run_ns,
                       renderer ? render_wait : sched_wait_ns) > 0);
        close(fds[1]);

        return fds[0];
    }

    int fds[2];
    assert(pipe(fds) == 0);
    assert(dprintf(fds[1], "%d (%s) S 0 0 0 0 0 0 0 0 0 0 %u 0 0 0 0 0 1 0 %u\n",
                   getpid(), comm, ticks, born) > 0);
    close(fds[1]);

    return fds[0];
}

int __wrap_clock_gettime(clockid_t clock, struct timespec *now) {
    if (clock == CLOCK_BOOTTIME) {
        *now = (struct timespec){.tv_sec = boot_seconds};
        return 0;
    }

    assert(clock == CLOCK_MONOTONIC);
    now->tv_sec = ++sample_time;
    now->tv_nsec = 0;

    return 0;
}

int __wrap_sched_getaffinity(pid_t tid, size_t size, cpu_set_t *current) {
    assert(tid == getpid() && size == sizeof(mask));
    *current = mask;
    return 0;
}

int __wrap_sched_setaffinity(pid_t tid, size_t size, const cpu_set_t *next) {
    assert(tid == getpid() && size == sizeof(mask));
    ++writes;

    if (fail_write) {
        errno = EAGAIN;
        return -1;
    }

    mask = *next;

    return 0;
}

int __wrap_getpriority(int which, id_t tid) {
    (void)which;
    (void)tid;
    return current_nice;
}

int __wrap_setpriority(int which, id_t tid, int value) {
    assert(which == PRIO_PROCESS && tid == (id_t)getpid());
    ++nice_writes;

    if (deny_nice) {
        errno = EACCES;
        return -1;
    }

    if (fail_write) {
        errno = EAGAIN;
        return -1;
    }

    current_nice = value;

    return 0;
}

static ManagedTask *tasks;
static size_t count, capacity;
static BambooCpuPools pools;

static void scan(unsigned cpu_ticks, bool fail) {
    pid_t submitters[BAMBOO_ADPF_MAX_THREADS];
    ticks += cpu_ticks;
    fail_write = fail;
    assert(scan_tasks(&tasks, &count, &capacity, submitters, &pools, false, 0, 100, &policy) == 0);
}

static void scan_sched(unsigned cpu_ticks, unsigned long long run_ms, unsigned long long wait_ms,
                       bool fail) {
    sched_run_ns += run_ms * 1000000ULL;
    sched_wait_ns += wait_ms * 1000000ULL;
    scan(cpu_ticks, fail);
}

int main(void) {
    BambooCpu cpus[] = {{0, 1}, {1, 1}, {2, 2}, {3, 2}};
    pools = bamboo_cpu_partition(cpus, 4);
    monitor.pin_high = true;
    comm = "Render thread";
    monitor.render_tid = getpid();
    mask = pools.allowed;
    scan(0, true);
    assert(!policy.since);
    scan(0, false);
    assert(policy.since == 200 && policy.nice_value == -10);
    Task child = {.tid = getpid(), .start = 201};
    for (int priority = -20; priority < -10; ++priority) {
        current_nice = priority;
        assert(!inherited_render_policy(&child, &policy, &pools));
    }

    current_nice = -20;
    scan(0, false);
    assert(policy.nice_value == -20 && inherited_render_policy(&child, &policy, &pools));
    current_nice = -19;
    assert(!inherited_render_policy(&child, &policy, &pools));
    current_nice = -16;
    assert(!inherited_render_policy(&child, &policy, &pools));
    current_nice = -10;
    assert(inherited_render_policy(&child, &policy, &pools));
    scan(0, false);
    current_nice = -20;
    assert(!inherited_render_policy(&child, &policy, &pools));
    current_nice = 0;
    scan(0, false);
    current_nice = -10;
    assert(!inherited_render_policy(&child, &policy, &pools));
    scan(0, false);
    assert(inherited_render_policy(&child, &policy, &pools));
    mask = pools.allowed;
    scan(0, false);
    mask = pools.high;
    assert(!inherited_render_policy(&child, &policy, &pools));
    boot_seconds = 3;
    scan(0, false);
    assert(policy.since == 300 && !inherited_render_policy(&child, &policy, &pools));
    current_nice = -20;
    scan(0, false);
    monitor.render_tid = 0;
    comm = "Signal Catcher";
    born = 100;
    writes = nice_writes = 0;
    scan(0, false);
    born = 300;
    scan(0, false);
    born = 301;
    current_nice = -8;
    scan(0, false);
    current_nice = 0;
    scan(0, false);
    mask = pools.allowed;
    current_nice = -10;
    scan(0, false);
    assert(!count && !writes && !nice_writes);

    // A Java priority reset can leave just the render mask. Only release known
    // workers, including namesakes of the real renderer, without writing nice.
    const char *workers[] = {"HttpClient-1-Se", "Signaling", "Batterynotifier",
                             "Netty Local IO ", "Sound engine", "Render thread"};
    current_nice = 0;
    mask = pools.high;
    comm = "Custom worker";
    scan(0, false);
    assert(!count && !writes && !nice_writes);
    comm = "Sound engine";
    current_nice = -16;
    scan(0, false);
    current_nice = 4;
    scan(0, false);
    current_nice = 0;
    mask = pools.background;
    scan(0, false);
    assert(!count && !writes && !nice_writes);

    for (size_t i = 0; i < sizeof(workers) / sizeof(workers[0]); ++i) {
        ++born;
        comm = workers[i];
        mask = pools.high;
        writes = 0;
        scan(0, false);
        scan(0, false);
        assert(count == 1 && writes == 1 && !nice_writes && current_nice == 0);
        assert(CPU_EQUAL(&mask, &pools.allowed));
        assert(restore_task(tasks) && CPU_EQUAL(&mask, &pools.high) && !nice_writes);
    }

    ++born;
    writes = 0;

    // Clean unknown threads are left untouched even under high CPU load.
    mask = pools.allowed;
    current_nice = 0;
    comm = "Sound engine";
    for (int i = 0; i < 5; ++i) scan(90, false);

    assert(!count && !writes && !nice_writes);

    // Unknown threads inheriting Render thread affinity/nice are sanitized back to allowed + nice
    // 0,
    // without being fenced onto background cores.
    ++born;
    mask = pools.high;
    current_nice = -10;
    scan(90, false);
    assert(count == 1 && writes == 1 && nice_writes == 1 && CPU_EQUAL(&mask, &pools.allowed) &&
           current_nice == 0);

    // OEM boosters (e.g. HyperOS) can raise Render thread to nice -20; children inheriting -20 +
    // high
    // must still be sanitized back to allowed + nice 0.
    ++born;
    comm = "Netty Local IO ";
    mask = pools.high;
    current_nice = -20;
    writes = nice_writes = 0;
    scan(50, false);
    assert(count == 1 && writes == 1 && nice_writes == 1 && CPU_EQUAL(&mask, &pools.allowed) &&
           current_nice == 0);

    // Switching role restores the original affinity/nice before applying the new role.
    comm = "DH-LOD Builder ";
    writes = nice_writes = 0;
    scan(0, false);
    assert(writes == 1 && nice_writes == 2 && CPU_EQUAL(&mask, &pools.high) && current_nice == 4);
    writes = nice_writes = 0;
    scan(30, false);
    scan(15, false);
    scan(25, false);
    assert(!writes && !nice_writes);
    scan(25, true);
    assert(writes == 1 && !nice_writes && CPU_EQUAL(&mask, &pools.high));
    scan(25, false);
    assert(writes == 2 && !nice_writes && CPU_EQUAL(&mask, &pools.background));
    scan(0, false);
    scan(15, false);
    scan(0, false);
    assert(writes == 2);
    scan(0, true);
    scan(0, false);
    assert(writes == 4 && CPU_EQUAL(&mask, &pools.high) && current_nice == 4 && !nice_writes);
    scan(70, false);
    scan(70, false);
    assert(writes == 5 && CPU_EQUAL(&mask, &pools.background));
    comm = "Netty Server IO";
    scan(70, true);
    scan(70, false);

    // After restoring DH-LOD Builder back to inherited high/-20, Netty Server IO is sanitized to
    // allowed/0.
    assert(count == 1 && CPU_EQUAL(&mask, &pools.allowed) && current_nice == 0);

    // Worker-Main can start before the render policy. A failed priority write
    // must not cancel the builder load samples or force initial placement.
    ++born;
    comm = "Worker-Main-1";
    mask = pools.allowed;
    current_nice = -10;
    writes = nice_writes = 0;
    scan(0, true);
    assert(!writes && nice_writes == 1 && current_nice == -10);
    scan(50, false);
    assert(!writes && nice_writes == 2 && current_nice == 4);
    scan(50, false);
    assert(writes == 1 && CPU_EQUAL(&mask, &pools.background));
    scan(0, false);
    scan(0, false);
    assert(writes == 2 && CPU_EQUAL(&mask, &pools.allowed) && current_nice == 4);
    assert(restore_task(tasks) && current_nice == -10);

    for (int baseline = 0; baseline <= 8; baseline += 8) {
        ++born;
        writes = nice_writes = 0;
        current_nice = baseline;
        scan(0, false);
        assert(!writes && !nice_writes && current_nice == baseline);
    }

    ++born;
    current_nice = -10;
    for (int i = 0; i < 5; ++i) scan(0, true);

    assert(nice_writes == 3 && !writes);
    assert(setenv("BAMBOO_DISABLE_BUILDER_NICE", "1", 1) == 0);
    ++born;
    writes = nice_writes = 0;
    scan(0, false);
    scan(50, false);
    scan(50, false);
    assert(current_nice == -10 && !nice_writes && writes == 1 &&
           CPU_EQUAL(&mask, &pools.background));
    assert(unsetenv("BAMBOO_DISABLE_BUILDER_NICE") == 0);

    // Contended builders with low execution time but high runqueue wait still count as busy.
    use_schedstat = true;
    sched_run_ns = sched_wait_ns = 0;
    ++born;
    comm = "Worker-Main-2";
    mask = pools.allowed;
    current_nice = -10;
    writes = nice_writes = 0;
    scan_sched(0, 100, 50, false);
    assert(!writes && nice_writes == 1 && current_nice == 4);

    // 10% run + 18% runqueue wait = 28% demand (>= 25%) restricts after two windows.
    scan_sched(10, 100, 180, false);
    assert(!writes);
    scan_sched(10, 100, 180, false);
    assert(writes == 1 && CPU_EQUAL(&mask, &pools.background));

    // While restricted, 5% run + 12% runqueue wait = 17% (> 10%) must NOT release back to big
    // cores.
    scan_sched(5, 50, 120, false);
    scan_sched(5, 50, 120, false);
    assert(writes == 1 && CPU_EQUAL(&mask, &pools.background));

    // Truly idle (2% run + 2% wait = 4% <= 10%) releases affinity after two windows, keeping nice =
    // 4.
    scan_sched(2, 20, 20, false);
    scan_sched(2, 20, 20, false);
    assert(writes == 2 && CPU_EQUAL(&mask, &pools.allowed) && current_nice == 4);

    // If schedstat stays 0/0 while stat ticks advance, fall back to stat ticks.
    ++born;
    sched_run_ns = sched_wait_ns = 0;
    mask = pools.allowed;
    current_nice = 4;
    writes = nice_writes = 0;
    scan(0, false);
    scan(40, false);
    scan(40, false);
    assert(writes == 1 && !nice_writes && CPU_EQUAL(&mask, &pools.background));

    // A nonzero snapshot can also freeze. Fall back to ticks in both windows.
    ++born;
    mask = pools.allowed;
    scan_sched(0, 1000, 100, false);
    scan(40, false);
    assert(!tasks->restricted);
    scan(40, false);
    assert(tasks->restricted);
    scan(2, false);
    scan(2, false);
    assert(!tasks->restricted);

    scan_sched(5, 50, 200, false);
    scan_sched(5, 50, 200, false);
    assert(tasks->restricted);
    scan_sched(2, 20, 20, false);
    use_schedstat = false;
    scan_sched(5, 50, 200, false);
    assert(tasks->restricted && !tasks->streak);
    use_schedstat = true;
    scan_sched(5, 50, 200, false);
    assert(tasks->restricted && !tasks->streak);
    scan_sched(2, 20, 20, false);
    assert(tasks->restricted);
    scan_sched(2, 20, 20, false);
    assert(!tasks->restricted && current_nice == 4);

    // No cross-reset delta. Permanent loss must still permit tick-based release.
    scan_sched(25, 250, 0, false);
    scan_sched(25, 250, 0, false);
    sched_wait_ns = 0;
    scan_sched(2, 20, 0, false);
    assert(tasks->restricted && !tasks->streak);
    scan_sched(5, 50, 200, false);
    use_schedstat = false;
    scan(1, false);
    scan(1, false);
    assert(tasks->restricted);
    scan(1, false);
    assert(!tasks->restricted);
    assert(setenv("BAMBOO_BUILDER_TICKS_ONLY", "1", 1) == 0);
    ++born;
    use_schedstat = true;
    scan(0, false);
    scan_sched(5, 50, 200, false);
    scan_sched(5, 50, 200, false);
    assert(!tasks->restricted && current_nice == 4);
    assert(unsetenv("BAMBOO_BUILDER_TICKS_ONLY") == 0);

    // Render thread already boosted to nice -20 by an OEM keeps -20 and still records RenderPolicy.
    ++born;
    use_schedstat = false;
    comm = "Render thread";
    monitor.render_tid = getpid();
    mask = pools.allowed;
    current_nice = -20;
    policy = (RenderPolicy){0};
    writes = nice_writes = 0;
    scan(0, false);
    assert(writes == 1 && !nice_writes && CPU_EQUAL(&mask, &pools.high) && current_nice == -20);
    assert(policy.since == 300 && policy.nice_value == -20);
    monitor.render_tid = 0;

    monitor.pin_high = false;
    mask = pools.allowed;
    current_nice = 0;
    writes = nice_writes = 0;
    ManagedTask render = {.task.tid = getpid(), .attempts_left = 1};
    apply_policy(&render, BAMBOO_THREAD_RENDER, &pools, true, &policy, 100);
    assert(!writes && current_nice == -10 && policy.owns_priority && !policy.owns_affinity);
    Task worker = {.tid = getpid(), .start = 301, .name = "Sound engine"};
    assert(inherited_render_policy(&worker, &policy, &pools));
    current_nice = 0;
    assert(!inherited_render_policy(&worker, &policy, &pools));
    ManagedTask submit = {.task.tid = getpid(), .attempts_left = 1};
    apply_policy(&submit, BAMBOO_THREAD_SUBMIT, &pools, true, NULL, 100);
    assert(!writes && current_nice == -8);
    BambooCpu tri[] = {{0,1},{1,1},{2,2},{3,2},{4,3}};
    pools = bamboo_cpu_partition(tri, 5);
    monitor.gc_non_prime = true;
    mask = pools.allowed;
    ManagedTask gc = {.task.tid = getpid(), .attempts_left = 1};
    apply_policy(&gc, BAMBOO_THREAD_CONCURRENT_GC, &pools, true, NULL, 100);
    assert(CPU_EQUAL(&mask, &pools.non_prime) && current_nice == 10);
    assert(!candidate(BAMBOO_THREAD_NORMAL, "mali-utility-wo"));
    assert(!candidate(BAMBOO_THREAD_OTHER, "Sound engine"));
    assert(!candidate(BAMBOO_THREAD_SUBMIT, "gdrv1"));
    assert(!candidate(BAMBOO_THREAD_SERVER, "Server thread"));
    assert(!candidate(BAMBOO_THREAD_STW, "VM Thread"));
    const char *protected[] = {"Netty Local IO", "Netty Server IO", "Finalizer", "Reference Handl",
        "Service Thread", "Monitor Deflati", "Common-Cleaner", "Signal Dispatch", "VsyncReceiver",
        "InsetsAnimation"};

    for (size_t i = 0; i < sizeof(protected) / sizeof(*protected); ++i)
        assert(!candidate(bamboo_thread_role(protected[i], false), protected[i]));

    Pressure severe = {.scene = 2, .heat = 3};
    assert(!desired_cap(BAMBOO_THREAD_OTHER, false, &severe));
    assert(desired_cap(BAMBOO_THREAD_OTHER, true, &severe) == 10);
    BambooThreadRole pools_to_limit[] = {BAMBOO_THREAD_COMPILER, BAMBOO_THREAD_BUILDER,
        BAMBOO_THREAD_CONCURRENT_GC, BAMBOO_THREAD_WORKER, BAMBOO_THREAD_NORMAL};

    for (size_t i = 0; i < sizeof(pools_to_limit) / sizeof(*pools_to_limit); ++i)
        assert(desired_cap(pools_to_limit[i], false, &severe) == 10);

    ManagedTask short_sample = {.ticks_only = true};
    Task busy_task = {.cpu_ticks = 18};
    assert(demand(-1, &short_sample, &busy_task, 399, 100) < 0);
    assert(demand(-1, &short_sample, &busy_task, 450, 100) == 0.4);

    Pressure pressure = {0};
    for (int i = 0; i < 4; ++i) update_pressure(&pressure, .01, 1500, 0);

    assert(!pressure.contended);
    update_pressure(&pressure, .04, 1100, 0);
    assert(!pressure.contended);
    update_pressure(&pressure, .04, 1100, 0);
    assert(pressure.contended);
    for (int i = 0; i < 3; ++i) update_pressure(&pressure, .03, 1100, 0);

    assert(pressure.contended);
    update_pressure(&pressure, .01, 1100, 0);
    update_pressure(&pressure, .01, 1100, 0);
    assert(pressure.contended);
    update_pressure(&pressure, .02, 1100, 0);
    assert(!pressure.contended);
    update_pressure(&pressure, .08, 0, 0);
    assert(!pressure.contended);
    update_pressure(&pressure, .08, 0, 0);
    assert(pressure.contended);
    update_pressure(&pressure, .04, 900, 0);
    update_pressure(&pressure, .04, 900, 0);
    assert(pressure.contended);
    update_pressure(&pressure, .04, 900, 0);
    assert(!pressure.contended);
    update_pressure(&pressure, .06, 900, 2);
    update_pressure(&pressure, .06, 900, 2);
    assert(pressure.contended);
    bamboo_thread_sched_scene(2);
    monitor.closed_loop = true;
    monitor.render_tid = INT_MAX;
    policy = (RenderPolicy){0};
    use_schedstat = true;

    for (int builder = 0; builder < 2; ++builder) {
        count = 0;
        comm = builder ? "Worker-Main-1" : "Mystery Pool";
        mask = pools.allowed;
        current_nice = builder ? -10 : 0;
        const int base = builder ? 4 : 0;
        for (int i = 0; i < 4; ++i) scan_sched(5, 50, 250, false);

        assert(current_nice == base && CPU_EQUAL(&mask, &pools.allowed));
        frame_pressure = 1100;
        render_run += 96000000;
        render_wait += 4000000;
        scan_sched(5, 50, 250, false);
        assert(current_nice == base);
        render_run += 96000000;
        render_wait += 4000000;
        scan_sched(5, 50, 250, false);
        assert(current_nice == (builder ? 8 : 6));
        assert(CPU_EQUAL(&mask, builder ? &pools.non_prime : &pools.background));
        frame_pressure = 900;
        for (int i = 0; i < 3; ++i) scan_sched(5, 50, 250, false);

        assert(current_nice == base && CPU_EQUAL(&mask, &pools.allowed));
        bamboo_thread_sched_thermal(2);
        scan_sched(5, 50, 250, false);
        assert(current_nice == base && CPU_EQUAL(&mask, &pools.allowed));
        bamboo_thread_sched_thermal(3);
        scan_sched(0, 0, 0, false);
        assert(current_nice == 10);
        scan_sched(0, 0, 0, false);
        assert(current_nice == (builder ? 10 : 0));
        if (!builder) assert(CPU_EQUAL(&mask, &pools.allowed));

        bamboo_thread_sched_thermal(0);
        scan_sched(0, 0, 0, false);
        assert(current_nice == base && CPU_EQUAL(&mask, &pools.allowed));
    }

    count = 0;
    comm = "Worker-Main-1";
    mask = pools.allowed;
    current_nice = -10;

    for (unsigned phase = 0; phase < 4; ++phase) {
        const unsigned scenes[] = {1, 2, 6, 2};
        bamboo_thread_sched_scene(scenes[phase]);
        frame_pressure = 900;

        for (int i = 0; i < 4; ++i) {
            render_run += 4000000;
            render_wait += 4000000;
            scan_sched(20, 250, 50, false);
        }

        assert(!monitor.pressure.contended && current_nice == 4);
        assert(CPU_EQUAL(&mask, &pools.allowed));

        for (int i = 0; i < 3; ++i) {
            render_run += 80000000;
            render_wait += 20000000;
            scan_sched(20, 250, 50, false);
        }

        bool world = scenes[phase] == 2;
        assert(monitor.pressure.contended == world);
        assert(CPU_EQUAL(&mask, world ? &pools.non_prime : &pools.allowed));
        assert(current_nice == (world ? 8 : 4));
    }

    bamboo_thread_sched_thermal(3);
    scan_sched(20, 250, 50, false);
    assert(current_nice == 10 && CPU_EQUAL(&mask, &pools.background));
    bamboo_thread_sched_thermal(2);
    scan_sched(20, 250, 50, false);
    assert(current_nice == 8 && CPU_EQUAL(&mask, &pools.non_prime));
    bamboo_thread_sched_scene(1);
    scan_sched(20, 250, 50, false);
    assert(current_nice == 4 && CPU_EQUAL(&mask, &pools.allowed));
    monitor.pressure = (Pressure){.scene = 2};

    // Thermal limits restore the post-role baseline on cooling, even after
    // transient failures. A missing nice allowance must never strand a task.
    ManagedTask compiler = {.task.tid = getpid(), .candidate = true};
    mask = pools.non_prime;
    current_nice = 10;
    monitor.pressure.heat = 2;
    control_task(-1, &compiler, &compiler.task, BAMBOO_THREAD_COMPILER, &pools, 0, 100);
    assert(CPU_EQUAL(&mask, &pools.background) && current_nice == 10);
    monitor.pressure.heat = 1;
    fail_write = true;
    control_task(-1, &compiler, &compiler.task, BAMBOO_THREAD_COMPILER, &pools, 0, 100);
    assert(compiler.moved);
    fail_write = false;
    control_task(-1, &compiler, &compiler.task, BAMBOO_THREAD_COMPILER, &pools, 0, 100);
    assert(!compiler.moved && CPU_EQUAL(&mask, &pools.non_prime));

    // Cooling during contention restores non-prime cores. Reheating must still take effect.
    monitor.pressure.contended = true;
    const int thermal_cycle[] = {2, 1, 2, 0};
    for (size_t i = 0; i < sizeof(thermal_cycle) / sizeof(thermal_cycle[0]); ++i) {
        monitor.pressure.heat = thermal_cycle[i];
        control_task(-1, &compiler, &compiler.task, BAMBOO_THREAD_COMPILER, &pools, 0, 100);

        const bool warm = thermal_cycle[i] >= 2;
        assert(CPU_EQUAL(&mask, warm ? &pools.background : &pools.builders));
        assert(compiler.moved == warm && current_nice == 10);
    }

    monitor.pressure.contended = false;

    monitor.nice_floor = 20;
    current_nice = 0;
    adjust_cap(&compiler, 6, &pools, &pools.background);
    assert(current_nice == 0 && compiler.moved);
    assert(restore_task(&compiler) && CPU_EQUAL(&mask, &pools.non_prime));
    CPU_ZERO(&mask);
    CPU_SET(1, &mask);
    adjust_cap(&compiler, 10, &pools, &pools.background);
    assert(!compiler.moved && !compiler.lowered);

    // On 4+4, JIT shares the builder pool during contention. Concurrent GC stays on little cores.
    BambooCpu quad[] = {{0,1},{1,1},{2,1},{3,1},{4,2},{5,2},{6,2},{7,2}};
    pools = bamboo_cpu_partition(quad, 8);
    assert(CPU_COUNT(&pools.non_prime) == 0 && pools.high_count == 4);
    monitor.nice_floor = -20;
    ManagedTask builder = {.task.tid = getpid(), .candidate = true, .hot = true};
    mask = pools.allowed;
    current_nice = 4;
    monitor.pressure = (Pressure){.scene = 2, .contended = true};
    control_task(-1, &builder, &builder.task, BAMBOO_THREAD_BUILDER, &pools, 0, 100);
    assert(CPU_EQUAL(&mask, &pools.builders) && CPU_COUNT(&mask) == 6);
    assert(current_nice == 8);
    monitor.pressure = (Pressure){.scene = 6, .heat = 2};
    control_task(-1, &builder, &builder.task, BAMBOO_THREAD_BUILDER, &pools, 0, 100);
    assert(CPU_EQUAL(&mask, &pools.allowed) && current_nice == 4);
    assert(!desired_cap(BAMBOO_THREAD_COMPILER, true, &monitor.pressure));
    assert(!desired_cap(BAMBOO_THREAD_CONCURRENT_GC, true, &monitor.pressure));
    monitor.gc_non_prime = true;
    monitor.nice_floor = -20;
    monitor.pressure = (Pressure){.scene = 2};
    mask = pools.allowed;
    current_nice = 0;
    ManagedTask c2 = {.task.tid = getpid(), .attempts_left = 1, .candidate = true};
    apply_policy(&c2, BAMBOO_THREAD_COMPILER, &pools, true, NULL, 100);
    assert(CPU_EQUAL(&mask, &pools.allowed) && current_nice == 10);
    monitor.pressure.contended = true;

    // Change pools in both directions without changing nice or leaving contention.
    const int levels[] = {0, 1, 2, 3, 1, 0};
    for (size_t i = 0; i < sizeof(levels) / sizeof(levels[0]); ++i) {
        monitor.pressure.heat = levels[i];
        control_task(-1, &c2, &c2.task, BAMBOO_THREAD_COMPILER, &pools, 0, 100);

        const cpu_set_t *expected = levels[i] < 2 ? &pools.builders : &pools.background;
        assert(CPU_EQUAL(&mask, expected) && current_nice == 10 && c2.moved);
    }

    monitor.pressure.contended = false;
    control_task(-1, &c2, &c2.task, BAMBOO_THREAD_COMPILER, &pools, 0, 100);
    assert(CPU_EQUAL(&mask, &pools.allowed) && current_nice == 10 && !c2.moved);
    ManagedTask g1 = {.task.tid = getpid(), .attempts_left = 1, .candidate = true};
    mask = pools.allowed;
    current_nice = 0;
    apply_policy(&g1, BAMBOO_THREAD_CONCURRENT_GC, &pools, true, NULL, 100);
    assert(CPU_EQUAL(&mask, &pools.allowed) && current_nice == 10);
    monitor.pressure.contended = true;
    control_task(-1, &g1, &g1.task, BAMBOO_THREAD_CONCURRENT_GC, &pools, 0, 100);
    assert(CPU_EQUAL(&mask, &pools.background) && g1.moved);
    monitor.pressure.contended = false;
    control_task(-1, &g1, &g1.task, BAMBOO_THREAD_CONCURRENT_GC, &pools, 0, 100);
    assert(CPU_EQUAL(&mask, &pools.allowed) && !g1.moved);

    // On 4+2 (< 4 big cores), compiler and concurrent GC remain on background cores.
    BambooCpu hexa[] = {{0,1},{1,1},{2,1},{3,1},{4,2},{5,2}};
    pools = bamboo_cpu_partition(hexa, 6);
    mask = pools.allowed;
    current_nice = 0;
    ManagedTask c2_small = {.task.tid = getpid(), .attempts_left = 1, .candidate = true};
    apply_policy(&c2_small, BAMBOO_THREAD_COMPILER, &pools, true, NULL, 100);
    assert(CPU_EQUAL(&mask, &pools.background) && current_nice == 10);

    // Mali event/command driver helpers are collected for ADPF without losing EXEMPT role.
    assert(bamboo_thread_role("mali-event-hand", false) == BAMBOO_THREAD_EXEMPT);
    assert(bamboo_thread_role("mali-cpu-comman", false) == BAMBOO_THREAD_EXEMPT);
    assert(is_adpf_graphics_helper("mali-event-hand"));
    assert(is_adpf_graphics_helper("mali-cpu-comman"));
    assert(!is_adpf_graphics_helper("AudioTrack"));

    // A renamed demoted thread must finish restoring when raising nice hits EACCES.
    ManagedTask renamed = {.task.tid = getpid(), .nice_changed = true, .nice_value = 0};
    current_nice = 10;
    deny_nice = true;
    assert(restore_task(&renamed) && !renamed.nice_changed && current_nice == 10);
    deny_nice = false;

    free(tasks);
    puts("Builder affinity recovery, retry and inheritance sanitization passed");
}
