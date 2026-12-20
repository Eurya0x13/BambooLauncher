#include "thread_sched.h"
#include "adpf.h"
#include "mods/thread_roles.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

#ifdef __ANDROID__
#include <android/log.h>
#include <sys/system_properties.h>
#define SCHED_LOG(...) __android_log_print(ANDROID_LOG_INFO, "BambooGame", __VA_ARGS__)
#else
#define SCHED_LOG(...) fprintf(stderr, __VA_ARGS__)
#endif

static int compare_cpu(const void *left, const void *right) {
    const BambooCpu *a = left, *b = right;
    if (a->capacity != b->capacity) return a->capacity < b->capacity ? -1 : 1;
    return a->id - b->id;
}

BambooCpuPools bamboo_cpu_partition(BambooCpu *cpus, size_t count) {
    BambooCpuPools pools = {.count = (unsigned)count};
    for (size_t i = 0; i < count; ++i) CPU_SET(cpus[i].id, &pools.allowed);

    pools.builders = pools.allowed;
    if (count < 4) return pools;

    qsort(cpus, count, sizeof(*cpus), compare_cpu);
    if (!cpus[0].capacity || cpus[0].capacity == cpus[count - 1].capacity) return pools;

    // Keep the lowest capacity cluster intact. A single CPU on either
    // side is too restrictive for the JVM and GPU worker pools.
    size_t low = 1;
    while (low < count && cpus[low].capacity == cpus[0].capacity) ++low;
    if (low < 2 || count - low < 2) return pools;

    pools.split = true;
    pools.background_count = (unsigned)low;
    pools.high_count = (unsigned)(count - pools.background_count);

    for (size_t i = 0; i < count; ++i) {
        CPU_SET(cpus[i].id, i < pools.background_count ? &pools.background : &pools.high);
    }

    size_t highest = count - 1;
    while (highest && cpus[highest - 1].capacity == cpus[count - 1].capacity) --highest;

    const size_t fastest_count = count - highest;
    if (fastest_count <= 2 && (fastest_count < pools.high_count || highest >= 6)) {
        for (size_t i = highest; i < count; ++i) CPU_SET(cpus[i].id, &pools.prime);
        for (size_t i = 0; i < highest; ++i) CPU_SET(cpus[i].id, &pools.non_prime);
    }

    // Leave the fastest cluster free if there is a middle tier. With two tiers
    // reserve up to two fast cores, keeping at least one for generation.
    if (highest > low && CPU_COUNT(&pools.non_prime)) {
        pools.builders = pools.non_prime;
    } else {
        CPU_CLR(cpus[count - 1].id, &pools.builders);
        if (pools.high_count >= 4) CPU_CLR(cpus[count - 2].id, &pools.builders);
    }

    return pools;
}

static unsigned read_cpu_value(int cpu, const char *file) {
    char path[128];
    snprintf(path, sizeof(path), "/sys/devices/system/cpu/cpu%d/%s", cpu, file);
    FILE *input = fopen(path, "r");
    unsigned value = 0;

    if (input) {
        if (fscanf(input, "%u", &value) != 1) value = 0;
        fclose(input);
    }

    return value;
}

static pthread_once_t topology_once = PTHREAD_ONCE_INIT;
static BambooCpuPools topology;

static void read_topology(void) {
    cpu_set_t allowed;
    if (sched_getaffinity(0, sizeof(allowed), &allowed) != 0) {
        const long count = sysconf(_SC_NPROCESSORS_ONLN);
        topology.count = count > 0 ? (unsigned)count : 0;
        return;
    }

    BambooCpu cpus[CPU_SETSIZE];
    size_t count = 0;

    // The kernel's affinity result omits unavailable CPUs and the process cpuset's exclusions.
    for (int cpu = 0; cpu < CPU_SETSIZE; ++cpu) {
        if (!CPU_ISSET(cpu, &allowed)) continue;
        cpus[count++] = (BambooCpu){cpu, read_cpu_value(cpu, "cpu_capacity")};
    }

    // Never compare scheduler capacities and kHz, or mix hardware and policy limits.
    const char *fallback[] = {"cpufreq/cpuinfo_max_freq", "cpufreq/scaling_max_freq"};
    for (size_t pass = 0; pass < 2; ++pass) {
        size_t i = 0;
        while (i < count && cpus[i].capacity) ++i;
        if (i == count) break;
        for (i = 0; i < count; ++i) cpus[i].capacity = read_cpu_value(cpus[i].id, fallback[pass]);
    }

    topology = bamboo_cpu_partition(cpus, count);
}

const BambooCpuPools *bamboo_cpu_pools(void) {
    pthread_once(&topology_once, read_topology);
    return &topology;
}

static bool starts_with(const char *text, const char *prefix) {
    return strncmp(text, prefix, strlen(prefix)) == 0;
}

static bool starts_with_ci(const char *text, const char *prefix) {
    for (; *prefix; ++text, ++prefix) {
        unsigned char a = (unsigned char)*text, b = (unsigned char)*prefix;
        if (a >= 'A' && a <= 'Z') a = (unsigned char)(a + ('a' - 'A'));
        if (b >= 'A' && b <= 'Z') b = (unsigned char)(b + ('a' - 'A'));
        if (a != b) return false;
    }

    return true;
}

// Mesa util_queue names threads as "<proc_prefix>:<tag><index>" (or "<tag><index>").
static bool is_mesa_queue(const char *name, const char *tag) {
    const char *colon = strrchr(name, ':');
    const char *tail = colon ? colon + 1 : name;
    const size_t length = strlen(tag);

    if (strncmp(tail, tag, length) != 0) return false;

    const char *digits = tail + length;
    if (*digits < '0' || *digits > '9') return false;
    for (++digits; *digits; ++digits) {
        if (*digits < '0' || *digits > '9') return false;
    }

    return true;
}

BambooThreadRole bamboo_thread_role(const char *name, bool actual_render_tid) {
    if (starts_with(name, "GC Thread#") || strcmp(name, "VM Thread") == 0 ||
        starts_with(name, "G1 Main Marker") || starts_with(name, "Safepoint"))
        return BAMBOO_THREAD_STW;

    if (actual_render_tid) return BAMBOO_THREAD_RENDER;
    if (strcmp(name, "mali-cmar-backe") == 0 ||
        is_mesa_queue(name, "zfq") || is_mesa_queue(name, "gdrv") || is_mesa_queue(name, "gl") ||
        starts_with(name, "gallium_drv")) return BAMBOO_THREAD_SUBMIT;

    if (strcmp(name, "Server thread") == 0) return BAMBOO_THREAD_SERVER;
    if (strcmp(name, "mali-utility-wo") == 0 ||
        is_mesa_queue(name, "zcfq") || is_mesa_queue(name, "sh") || is_mesa_queue(name, "shlo")) {
        return BAMBOO_THREAD_NORMAL;
    }

    if (strcmp(name, "AudioTrack") == 0 || strcmp(name, "RenderThread") == 0 ||
        strcmp(name, "GPU completion") == 0 || strcmp(name, "HWC release") == 0 ||
        strcmp(name, "mali-mem-purge") == 0 || strcmp(name, "mali-compiler") == 0 ||
        strcmp(name, "mali-event-hand") == 0 || strcmp(name, "mali-cpu-comman") == 0 ||
        starts_with_ci(name, "adreno") || starts_with_ci(name, "kgsl") ||
        starts_with_ci(name, "esx-") || starts_with_ci(name, "esx_") ||
        starts_with_ci(name, "qgl-") || starts_with_ci(name, "qgl_") ||
        starts_with_ci(name, "gsl-") || starts_with_ci(name, "gsl_") ||
        starts_with_ci(name, "q3d") || starts_with_ci(name, "pvr_") ||
        starts_with_ci(name, "pvr-") || starts_with_ci(name, "xclipse") ||
        starts_with_ci(name, "amdgpu") || starts_with(name, "WSI swapchain") ||
        strcmp(name, "gw-guest-owner") == 0 || starts_with(name, "Bamboo glibc") ||
        strcmp(name, "BambooSched") == 0 || strcmp(name, "vivo.PerfThread") == 0 ||
        starts_with(name, "binder:") || strcmp(name, "HeapTaskDaemon") == 0 ||
        strcmp(name, "FinalizerDaemon") == 0 || strcmp(name, "FinalizerWatchd") == 0 ||
        strcmp(name, "ReferenceQueueD") == 0 || strcmp(name, "Profile Saver") == 0 ||
        strcmp(name, "Jit thread pool") == 0) return BAMBOO_THREAD_EXEMPT;

    if (starts_with(name, "C2 CompilerThre") || starts_with(name, "C1 CompilerThre"))
        return BAMBOO_THREAD_COMPILER;

    if (starts_with(name, "G1 Conc#") || starts_with(name, "G1 Refine#") ||
        strcmp(name, "G1 Service") == 0 || starts_with(name, "ZWorker") ||
        starts_with(name, "ZDirector") || starts_with(name, "ZDriver"))
        return BAMBOO_THREAD_CONCURRENT_GC;

    if (starts_with(name, "Chunk Render") || starts_with(name, "Worker-Main-"))
        return BAMBOO_THREAD_BUILDER;

    if (starts_with(name, "IO-Worker-") ||
        strcmp(name, "Sweeper thread") == 0 ||
        is_mesa_queue(name, "zcq") || is_mesa_queue(name, "disk$")) return BAMBOO_THREAD_WORKER;

    return bamboo_mod_thread_role(name);
}

bool bamboo_game_switch(const char *environment, const char *property, bool fallback) {
    const char *value = getenv(environment);
    if (value) return strcmp(value, "1") == 0;
#ifdef __ANDROID__
    char configured[PROP_VALUE_MAX];
    if (property && __system_property_get(property, configured))
        return strcmp(configured, "1") == 0;
#else
    (void)property;
#endif
    return fallback;
}

typedef struct {
    pid_t tid;
    unsigned long long start;
    unsigned long long cpu_ticks;
    char name[16];
} Task;

typedef struct {
    unsigned long long run, wait;
    unsigned busy, calm, scene;
    int heat;
    bool sampled, contended;
} Pressure;

static atomic_int thermal_status;
static atomic_uint scene_revision;

void bamboo_thread_sched_thermal(int status) {
    atomic_store_explicit(&thermal_status, status, memory_order_relaxed);
}

typedef struct {
    Task task;
    // Temporary caps restore the role policy, not the policy before startup.
    cpu_set_t baseline;
    int baseline_nice, cap;
    bool moved, lowered, hot, candidate, uses_builders;
    cpu_set_t affinity;
    int nice_value;
    int64_t sample_ms;
    unsigned long long sched_run_ns, sched_wait_ns;
    unsigned streak, attempts_left;
    bool affinity_changed, nice_changed, restricted, ticks_only, has_schedstat, sched_valid, seen;
} ManagedTask;

static struct {
    pthread_mutex_t lock;
    pthread_cond_t wake;
    clockid_t wake_clock;
    int wake_error;
    pthread_t worker;
    bool started, stopping, pin_high, gc_non_prime, closed_loop;
    int nice_floor;
    Pressure pressure;
    pid_t render_tid;
    pid_t submitters[BAMBOO_ADPF_MAX_THREADS - 1];
    size_t submitter_count;
    atomic_uint revision;
} monitor = {.lock = PTHREAD_MUTEX_INITIALIZER};

static pthread_once_t wake_once = PTHREAD_ONCE_INIT;

static void init_wake(void) {
    pthread_condattr_t attr;
    if (pthread_condattr_init(&attr) == 0) {
        bool ready = pthread_condattr_setclock(&attr, CLOCK_MONOTONIC) == 0 &&
                     pthread_cond_init(&monitor.wake, &attr) == 0;
        pthread_condattr_destroy(&attr);

        if (ready) {
            monitor.wake_clock = CLOCK_MONOTONIC;
            return;
        }
    }

    monitor.wake_clock = CLOCK_REALTIME;
    monitor.wake_error = pthread_cond_init(&monitor.wake, NULL);
}

void bamboo_thread_sched_scene(unsigned scene) {
    pthread_once(&wake_once, init_wake);
    pthread_mutex_lock(&monitor.lock);
    unsigned previous = atomic_load(&scene_revision);

    // Include a generation so a quick reload or dimension switch discards stale samples.
    if ((scene & 8u) || (previous & 7u) != (scene & 7u)) {
        atomic_store(&scene_revision, ((previous & ~7u) + 8u) | (scene & 7u));
        if (!monitor.wake_error) pthread_cond_signal(&monitor.wake);
    }

    pthread_mutex_unlock(&monitor.lock);
}

static int64_t monotonic_ms(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) return 0;
    return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

// stat carries the same 15-byte comm as /proc/self/task/<tid>/comm, utime/stime, and start time.
// Remember the latter to distinguish a renamed task from a recycled TID.
static bool read_task(int task_directory, pid_t tid, Task *task) {
    char path[32], stat[1024];
    snprintf(path, sizeof(path), "%d/stat", (int)tid);
    int fd;
    do {
        fd = openat(task_directory, path, O_RDONLY | O_CLOEXEC);
    } while (fd < 0 && errno == EINTR);

    if (fd < 0) return false;

    ssize_t size;
    do {
        size = read(fd, stat, sizeof(stat) - 1);
    } while (size < 0 && errno == EINTR);

    close(fd);
    if (size <= 0) return false;

    stat[size] = 0;
    const char *first = strchr(stat, '('), *last = strrchr(stat, ')');
    if (!first || !last || last <= first || (size_t)(last - first - 1) >= sizeof(task->name))
        return false;

    const char *field = last + 2;
    unsigned long long utime = 0, stime = 0;

    for (int number = 3; number < 22; ++number) {
        if (number == 14) {
            utime = strtoull(field, NULL, 10);
        } else if (number == 15) {
            stime = strtoull(field, NULL, 10);
        }

        const char *space = strchr(field, ' ');
        if (!space) return false;

        field = space + 1;
    }

    char *end;
    const unsigned long long start = strtoull(field, &end, 10);
    if (end == field) return false;

    *task = (Task){.tid = tid, .start = start, .cpu_ticks = utime + stime};
    memcpy(task->name, first + 1, (size_t)(last - first - 1));

    return true;
}

// schedstat reports nanoseconds spent executing (field 1) and waiting on a runqueue (field 2).
static bool read_schedstat(int task_directory, pid_t tid,
                           unsigned long long *run_ns, unsigned long long *wait_ns) {
    char path[32], buffer[128];
    snprintf(path, sizeof(path), "%d/schedstat", (int)tid);
    int fd;
    do {
        fd = openat(task_directory, path, O_RDONLY | O_CLOEXEC);
    } while (fd < 0 && errno == EINTR);

    if (fd < 0) return false;

    ssize_t size;
    do {
        size = read(fd, buffer, sizeof(buffer) - 1);
    } while (size < 0 && errno == EINTR);

    close(fd);
    if (size <= 0) return false;

    buffer[size] = 0;
    char *end1 = NULL, *end2 = NULL;
    const unsigned long long run = strtoull(buffer, &end1, 10);
    if (end1 == buffer || *end1 != ' ') return false;

    const unsigned long long wait = strtoull(end1 + 1, &end2, 10);
    if (end2 == end1 + 1 || (*end2 != ' ' && *end2 != '\n' && *end2 != '\0')) return false;

    *run_ns = run;
    *wait_ns = wait;

    return true;
}

static bool restore_affinity(ManagedTask *entry) {
    if (entry->affinity_changed &&
        sched_setaffinity(entry->task.tid, sizeof(entry->affinity), &entry->affinity) == 0)
        entry->affinity_changed = false;

    return !entry->affinity_changed;
}

static bool release_cap(ManagedTask *entry) {
    const pid_t tid = entry->task.tid;
    if (entry->moved && !sched_setaffinity(tid, sizeof(entry->baseline), &entry->baseline))
        entry->moved = false;

    if (entry->lowered && !setpriority(PRIO_PROCESS, (id_t)tid, entry->baseline_nice))
        entry->lowered = false;

    if (entry->moved || entry->lowered) return false;

    entry->cap = 0;

    return true;
}

static bool restore_task(ManagedTask *entry) {
    if (!release_cap(entry)) return false;

    restore_affinity(entry);

    if (entry->nice_changed) {
        errno = 0;
        if (setpriority(PRIO_PROCESS, (id_t)entry->task.tid, entry->nice_value) == 0 ||
            errno == EACCES || errno == EPERM) {
            entry->nice_changed = false;
        }
    }

    return !entry->affinity_changed && !entry->nice_changed;
}

static double demand(int task_directory, ManagedTask *entry, const Task *task,
                     int64_t now_ms, long clk_tck) {
    const int64_t wall = now_ms - entry->sample_ms;
    if (clk_tck <= 0 || wall < 400) return -1;

    const unsigned long long ticks = task->cpu_ticks >= entry->task.cpu_ticks
        ? task->cpu_ticks - entry->task.cpu_ticks : 0;
    entry->task.cpu_ticks = task->cpu_ticks;
    entry->sample_ms = now_ms;

    // Ticks are a lower bound on demand, including when schedstat is unavailable.
    double load = 1000.0 * ticks / clk_tck / wall;
    unsigned long long run_ns = 0, wait_ns = 0;
    const bool read_ok = !entry->ticks_only &&
        read_schedstat(task_directory, task->tid, &run_ns, &wait_ns);
    const bool continuous = read_ok && entry->has_schedstat &&
        run_ns >= entry->sched_run_ns && wait_ns >= entry->sched_wait_ns &&
        (!ticks || run_ns > entry->sched_run_ns);

    if (continuous) {
        const double run = (double)(run_ns - entry->sched_run_ns);
        const double wait = (double)(wait_ns - entry->sched_wait_ns);
        load = (run + wait) / ((double)wall * 1000000.0);
    }

    // Do not count either side of a sampling gap as evidence of idleness.
    // Sustained failures still use ticks. A busy tick sample is sufficient
    // to restrict even if the cumulative counters have stalled or reset.
    const bool gap = !continuous && (entry->sched_valid ||
        (read_ok && !entry->has_schedstat && (run_ns || wait_ns)));
    entry->sched_valid = continuous;
    entry->has_schedstat = read_ok;
    entry->sched_run_ns = run_ns;
    entry->sched_wait_ns = wait_ns;

    return gap && (entry->restricted || entry->hot) ? -1 : load;
}

static void sample_builder(int task_directory, ManagedTask *entry, const Task *task,
                           const BambooCpuPools *pools, int64_t now_ms, long clk_tck) {
    if (!pools->split) return;

    double load = demand(task_directory, entry, task, now_ms, clk_tck);
    if (load < 0) {
        entry->streak = 0;
        return;
    }

    // Require two consecutive windows at >=25% of one CPU to restrict, <=10% to release.
    if (entry->restricted ? load > 0.10 : load < 0.25) {
        entry->streak = 0;
        return;
    }

    if (entry->streak < 2) ++entry->streak;
    if (entry->streak < 2) return;
    if (entry->restricted) {
        if (!restore_affinity(entry)) return;
    } else {
        cpu_set_t current;
        if (sched_getaffinity(task->tid, sizeof(current), &current) != 0 ||
            CPU_EQUAL(&current, &pools->background)) return;

        // An inherited render mask may be disjoint from the background pool.
        // Leave other explicitly constrained threads alone.
        if (!CPU_EQUAL(&current, &pools->allowed) && !CPU_EQUAL(&current, &pools->high) &&
            !CPU_EQUAL(&current, &pools->non_prime)) return;

        if (sched_setaffinity(task->tid, sizeof(current), &pools->background) != 0) return;

        entry->affinity = current;
        entry->affinity_changed = true;
    }

    entry->restricted = !entry->restricted;
    entry->streak = 0;
    SCHED_LOG("BAMBOO_THREAD_SCHED tid=%d comm=\"%s\" restricted=%d",
              (int)task->tid, task->name, entry->restricted);
}

static bool set_task_policy(ManagedTask *entry, const cpu_set_t *mask, int nice_value,
                            const BambooCpuPools *pools, const char *reason, bool negative_only) {
    const pid_t tid = entry->task.tid;
    int affinity_error = 0, nice_error = 0;

    if (pools->split && mask && CPU_COUNT(mask)) {
        cpu_set_t current;
        if (sched_getaffinity(tid, sizeof(current), &current) != 0) {
            affinity_error = errno;
        } else if (!CPU_EQUAL(mask, &current)) {
            if (!entry->affinity_changed) entry->affinity = current;
            if (sched_setaffinity(tid, sizeof(*mask), mask) == 0) {
                entry->affinity_changed = true;
            } else {
                affinity_error = errno;
            }
        }
    }

    errno = 0;
    const int current_nice = getpriority(PRIO_PROCESS, (id_t)tid);
    if (errno) {
        nice_error = errno;
    } else if ((negative_only && current_nice >= 0) || (nice_value < 0 &&
                                                        current_nice < nice_value)) {
        return !affinity_error;
    } else if (current_nice != nice_value) {
        if (!entry->nice_changed) entry->nice_value = current_nice;
        if (setpriority(PRIO_PROCESS, (id_t)tid, nice_value) == 0) {
            entry->nice_changed = true;
        } else if (nice_value < -8 && (errno == EACCES || errno == EPERM) &&
                   (current_nice == -8 || setpriority(PRIO_PROCESS, (id_t)tid, -8) == 0)) {
            nice_value = -8;
            if (current_nice != -8) entry->nice_changed = true;
        } else {
            nice_error = errno;
        }
    }

    SCHED_LOG("BAMBOO_THREAD_SCHED tid=%d comm=\"%s\" reason=%s nice=%d "
              "affinity_errno=%d nice_errno=%d",
              (int)tid, entry->task.name, reason, nice_value, affinity_error, nice_error);

    return !affinity_error && !nice_error;
}

// Worker-local. /proc stat starttime uses boot time in USER_HZ, including suspend.
// Matching the render policy is only evidence of inheritance, not proof of parentage.
typedef struct {
    unsigned long long since;
    int nice_value;
    int baseline_nice;
    bool owns_affinity, owns_priority;
} RenderPolicy;

static void refresh_render_policy(RenderPolicy *policy, pid_t render_tid,
                                  const BambooCpuPools *pools, long clk_tck) {
    if (!policy || (!policy->owns_affinity && !policy->owns_priority) || clk_tck <= 0) return;

    cpu_set_t current;
    errno = 0;
    const int nice_value = getpriority(PRIO_PROCESS, (id_t)render_tid);
    if (errno || nice_value > -8 ||
        sched_getaffinity(render_tid, sizeof(current), &current) ||
        !CPU_EQUAL(&current, policy->owns_affinity ? &pools->high : &pools->allowed)) {
        // Reacquiring the render mask starts a new inheritance window.
        policy->since = 0;
        policy->baseline_nice = 0;
        return;
    }

    if (!policy->since) {
        struct timespec now;
        if (clock_gettime(CLOCK_BOOTTIME, &now)) return;

        policy->since = (unsigned long long)now.tv_sec * clk_tck +
                        (unsigned long long)now.tv_nsec * clk_tck / 1000000000;
    }

    // Keep the observed Bamboo priority during a boost. Never infer intermediate values.
    if (nice_value == -10 || nice_value == -8) policy->baseline_nice = nice_value;

    policy->nice_value = nice_value;
}

// Java workers can reset their priority independently of their inherited CPU mask.
// A high mask alone is weak evidence. Limit this case to known worker comm names
// (truncated to 15 bytes). The actual render TID is classified before this check.
static bool known_render_child(const char *name) {
    return starts_with(name, "Netty Local IO ") ||
           (starts_with(name, "HttpClient-") && strstr(name, "-Se")) ||
           strcmp(name, "Signaling") == 0 || strcmp(name, "Batterynotifier") == 0 ||
           strcmp(name, "Sound engine") == 0 || strcmp(name, "Render thread") == 0;
}

static bool inherited_render_policy(const Task *task, const RenderPolicy *policy,
                                    const BambooCpuPools *pools) {
    if (!policy || !policy->since || task->start <= policy->since) return false;

    errno = 0;
    const int nice_value = getpriority(PRIO_PROCESS, (id_t)task->tid);
    if (errno || nice_value > 0) return false;

    // An unrestricted mask alone proves nothing. Only correct a known
    // child inheriting the exact priority we assigned, never its affinity.
    if (!policy->owns_affinity && (nice_value >= 0 || !known_render_child(task->name)))
        return false;

    if (nice_value == 0) {
        if (!known_render_child(task->name)) return false;
    } else if (nice_value != policy->nice_value && nice_value != policy->baseline_nice) {
        return false;
    }

    cpu_set_t current;

    return !sched_getaffinity(task->tid, sizeof(current), &current) &&
       CPU_EQUAL(&current, policy->owns_affinity ? &pools->high : &pools->allowed);
}

static const cpu_set_t *compiler_gc_mask(bool allow_wide, const BambooCpuPools *pools) {
    if (!allow_wide) return &pools->background;
    if (CPU_COUNT(&pools->non_prime)) return &pools->non_prime;
    if (pools->high_count >= 4) return &pools->allowed;

    return &pools->background;
}

static bool is_adpf_graphics_helper(const char *name) {
    return strcmp(name, "mali-event-hand") == 0 || strcmp(name, "mali-cpu-comman") == 0;
}

static void apply_policy(ManagedTask *entry, BambooThreadRole role, const BambooCpuPools *pools,
                         bool compiler_non_prime, RenderPolicy *policy, long clk_tck) {
    const cpu_set_t *mask = NULL;
    int nice_value = 0;
    const char *reason = "role";

    switch (role) {
        case BAMBOO_THREAD_RENDER:
            mask = monitor.pin_high ? &pools->high : NULL;
            nice_value = -10;
            break;
        case BAMBOO_THREAD_SUBMIT:
            mask = monitor.pin_high ? &pools->high : NULL;
            nice_value = -8;
            break;
        case BAMBOO_THREAD_SERVER:
        case BAMBOO_THREAD_NORMAL:
            mask = CPU_COUNT(&pools->non_prime) ? &pools->non_prime : &pools->allowed;
            nice_value = 0;
            break;
        case BAMBOO_THREAD_COMPILER:
            mask = compiler_gc_mask(compiler_non_prime, pools);
            nice_value = 10;
            break;
        case BAMBOO_THREAD_CONCURRENT_GC:
            mask = compiler_gc_mask(monitor.gc_non_prime, pools);
            nice_value = 10;
            break;
        case BAMBOO_THREAD_WORKER:
            mask = &pools->background;
            nice_value = 8;
            break;
        case BAMBOO_THREAD_BUILDER:
            if (bamboo_game_switch("BAMBOO_DISABLE_BUILDER_NICE", "debug.bamboo.disable_builder",
                                   false)) {
                entry->attempts_left = 0;
                return;
            }
            // A builder may predate the render policy. Drop foreground priority
            // without changing its initial CPU set or promoting background work.
            nice_value = 4;
            reason = "builder";
            break;
        case BAMBOO_THREAD_OTHER:
            // Never retry a heuristic match after the thread may have set its own policy.
            entry->attempts_left = 1;
            mask = policy && policy->owns_affinity ? &pools->allowed : NULL;
            nice_value = 0;
            reason = "sanitize";
            break;
        default: return;
    }

    // Bound retries for permanent permission errors.
    --entry->attempts_left;

    if (set_task_policy(entry, mask, nice_value, pools, reason, role == BAMBOO_THREAD_BUILDER ||
                        role == BAMBOO_THREAD_OTHER)) {
        entry->attempts_left = 0;

        if (role == BAMBOO_THREAD_RENDER && policy) {
            *policy = (RenderPolicy){.owns_affinity = entry->affinity_changed,
                                     .owns_priority = !monitor.pin_high && entry->nice_changed};
            refresh_render_policy(policy, entry->task.tid, pools, clk_tck);
        }
    }
}


static void update_pressure(Pressure *p, double queue, unsigned work, int heat) {
    const bool old = p->contended;

    // GPU-bound frames alone are not evidence of CPU contention.
    const bool busy = queue >= (heat >= 2 ? 0.06 : 0.08) || (work > 1000 && queue >= 0.04);
    const bool quiet = queue <= 0.04 && (work <= 1000 || queue <= 0.02);

    if (old) {
        p->calm = quiet ? p->calm + 1 : 0;
        if (p->calm >= 3) p->contended = false;
    } else {
        p->busy = busy ? p->busy + 1 : 0;
        if (p->busy >= 2) p->contended = true;
    }

    if (old != p->contended) p->busy = p->calm = 0;
    if (old != p->contended || heat != p->heat)
        SCHED_LOG("BAMBOO_THREAD_SCHED state=%s thermal=%d wait_permille=%d work_permille=%u",
                  p->contended ? "CONTENDED" : "CALM", heat, (int)(queue * 1000), work);

    p->heat = heat;
}

static void sample_pressure(int dir) {
    Pressure *p = &monitor.pressure;
    unsigned scene = atomic_load(&scene_revision);
    int heat = atomic_load_explicit(&thermal_status, memory_order_relaxed);
    unsigned work = bamboo_adpf_frame_pressure();

    if (scene != p->scene) {
        *p = (Pressure){.scene = scene, .heat = heat};
        SCHED_LOG("BAMBOO_THREAD_SCHED scene=%u state=CALM thermal=%d", scene & 7u, heat);
    }

    // StartupSignals.WORLD only. MENU, unknown and RELOADING are not gameplay.
    if ((scene & 7u) != 2u) {
        p->heat = heat;
        return;
    }

    unsigned long long run = 0, wait = 0;
    const bool ok = read_schedstat(dir, monitor.render_tid, &run, &wait);
    double ratio = 0;

    if (ok && p->sampled && run >= p->run && wait >= p->wait) {
        double delay = wait - p->wait;
        double total = (double)(run - p->run) + delay;

        // Short wakeups can have high delay ratios even on an idle renderer.
        if (total > 0 && (run - p->run >= 25000000 || work > 1000)) ratio = delay / total;
    }

    p->run = run;
    p->wait = wait;
    p->sampled = ok;
    update_pressure(p, ratio, work, heat);
}

static bool candidate(BambooThreadRole role, const char *name) {
    switch (role) {
        case BAMBOO_THREAD_BUILDER:
        case BAMBOO_THREAD_COMPILER:
        case BAMBOO_THREAD_CONCURRENT_GC: return true;
        case BAMBOO_THREAD_WORKER:
            return !is_mesa_queue(name, "zcq") && !is_mesa_queue(name, "disk$");
        case BAMBOO_THREAD_NORMAL:
            return bamboo_mod_thread_role(name) == BAMBOO_THREAD_NORMAL;
        case BAMBOO_THREAD_OTHER:
            return !starts_with(name, "Netty") && !starts_with(name, "Finalizer") &&
                !starts_with(name, "Reference Handl") && !starts_with(name, "Service Thread") &&
                !starts_with(name, "Monitor Deflati") && !starts_with(name, "Common-Cleaner") &&
                !starts_with(name, "Signal Dispatch") && !starts_with(name, "VsyncReceiver") &&
                !starts_with(name, "InsetsAnimation") &&
                !starts_with_ci(name, "audio") && !starts_with_ci(name, "aaudio") &&
                !starts_with_ci(name, "oboe") && !starts_with_ci(name, "openal") &&
                !starts_with(name, "Sound engine") && !starts_with(name, "gw-") &&
                !starts_with_ci(name, "binder") && !starts_with_ci(name, "hwbinder") &&
                !starts_with_ci(name, "mali") && !starts_with(name, "hwui") &&
                !starts_with(name, "Signal Catcher") && !starts_with(name, "JDWP") &&
                !starts_with(name, "Bamboo") && !starts_with(name, "Choreographer");
        default: return false;
    }
}

static int desired_cap(BambooThreadRole role, bool hot, const Pressure *p) {
    if ((p->scene & 7u) != 2u) return 0;
    if (role == BAMBOO_THREAD_OTHER && !hot) return 0;
    if (p->heat >= 3) return 10;
    if (role == BAMBOO_THREAD_COMPILER || role == BAMBOO_THREAD_CONCURRENT_GC)
        return (p->contended || p->heat >= 2) ? 10 : 0;

    if (!hot || !p->contended) return 0;
    if (role == BAMBOO_THREAD_BUILDER) return 8;
    if (role == BAMBOO_THREAD_OTHER || role == BAMBOO_THREAD_NORMAL) return 6;

    return 0;
}

static void adjust_cap(ManagedTask *e, int cap, const BambooCpuPools *pools,
                       const cpu_set_t *mask) {
    // JIT stays at nice 10 when thermal pressure changes its CPU pool.
    const bool builders = mask == &pools->builders;
    if (cap == e->cap && (!cap || e->uses_builders == builders)) return;

    const pid_t tid = e->task.tid;
    if (!cap) {
        if (!release_cap(e)) return;
    } else {
        if (!e->cap) {
            // Respect real-time priorities and private CPU masks.
            if (sched_getscheduler(tid) != SCHED_OTHER ||
                sched_getaffinity(tid, sizeof(e->baseline), &e->baseline)) return;

            if (!CPU_EQUAL(&e->baseline, &pools->allowed) &&
                !CPU_EQUAL(&e->baseline, &pools->background) &&
                !CPU_EQUAL(&e->baseline, &pools->non_prime)) return;

            errno = 0;
            e->baseline_nice = getpriority(PRIO_PROCESS, (id_t)tid);
            if (errno || e->baseline_nice < 0) return;
        }

        if (pools->split) {
            cpu_set_t next;
            CPU_AND(&next, &e->baseline, mask);
            bool move = !CPU_EQUAL(&next, &e->baseline);
            if ((e->moved || move) && sched_setaffinity(tid, sizeof(next), &next)) return;

            e->moved = move;
        }

        // Android apps without sufficient RLIMIT_NICE cannot reverse a demotion.
        int target = cap > e->baseline_nice ? cap : e->baseline_nice;
        if (e->baseline_nice >= monitor.nice_floor && (e->lowered || target != e->baseline_nice)) {
            if (!setpriority(PRIO_PROCESS, (id_t)tid, target)) {
                e->lowered = target != e->baseline_nice;
            } else if (e->cap) {
                // The mask may already have changed. Restore both and retry next scan.
                release_cap(e);
                return;
            }
        }

        // On three clusters the builder pool can already be the compiler's baseline.
        if (!e->lowered && !e->moved) {
            e->cap = 0;
            return;
        }

        e->uses_builders = builders;
        e->cap = cap;
    }

    SCHED_LOG("BAMBOO_THREAD_SCHED tid=%d comm=%s cap=%d pool=%s lowered=%d",
              (int)tid, e->task.name, cap, !e->moved ? "baseline" :
              mask == &pools->builders ? "builders" : "background", e->lowered);
}

static void control_task(int dir, ManagedTask *entry, const Task *task, BambooThreadRole role,
                         const BambooCpuPools *pools, int64_t now_ms, long clk_tck) {
    if (!entry->candidate || entry->attempts_left) return;
    if (role == BAMBOO_THREAD_OTHER || role == BAMBOO_THREAD_BUILDER ||
        role == BAMBOO_THREAD_NORMAL) {
        const double load = demand(dir, entry, task, now_ms, clk_tck);
        if (load < 0 || (entry->hot ? load > 0.10 : load < 0.25)) {
            entry->streak = 0;
        } else if (++entry->streak >= 2) {
            entry->hot = !entry->hot;
            entry->streak = 0;
        }
    }

    int cap = desired_cap(role, entry->hot, &monitor.pressure);

    const bool partial = (role == BAMBOO_THREAD_BUILDER && cap < 10) ||
        (role == BAMBOO_THREAD_COMPILER && monitor.pressure.contended && monitor.pressure.heat < 2);
    adjust_cap(entry, cap, pools, partial ? &pools->builders : &pools->background);
}

static int compare_tid(const void *left, const void *right) {
    const pid_t a = *(const pid_t *)left, b = *(const pid_t *)right;
    return (a > b) - (a < b);
}

static void publish_submitters(const pid_t *tids, size_t count) {
    pthread_mutex_lock(&monitor.lock);

    if (monitor.submitter_count != count ||
        (count && memcmp(monitor.submitters, tids, count * sizeof(*tids)))) {
        if (count) memcpy(monitor.submitters, tids, count * sizeof(*tids));
        monitor.submitter_count = count;
        atomic_fetch_add_explicit(&monitor.revision, 1, memory_order_release);
    }

    pthread_mutex_unlock(&monitor.lock);
}

static void format_set(const cpu_set_t *mask, char *output, size_t capacity) {
    if (!capacity) return;

    size_t used = 0;
    output[0] = 0;

    for (int cpu = 0; cpu < CPU_SETSIZE && used < capacity - 1; ++cpu) {
        if (!CPU_ISSET(cpu, mask)) continue;

        const size_t remaining = capacity - used;
        const int wrote = snprintf(output + used, remaining, "%s%d", used ? "," : "", cpu);
        if (wrote < 0) break;

        used += (size_t)wrote < remaining ? (size_t)wrote : remaining - 1;
    }
}

static size_t scan_tasks(ManagedTask **tracked, size_t *tracked_count, size_t *capacity,
                         pid_t *submitters, const BambooCpuPools *pools, bool compiler_non_prime,
                         pid_t main_tid, long clk_tck, RenderPolicy *policy) {
    DIR *tasks = opendir("/proc/self/task");
    if (!tasks) return SIZE_MAX;

    // Sample before walking /proc so directory order cannot select a stale boost.
    if (monitor.render_tid > 0)
        refresh_render_policy(policy, monitor.render_tid, pools, clk_tck);

    if (monitor.closed_loop) sample_pressure(dirfd(tasks));

    const int64_t now_ms = monotonic_ms();
    for (size_t i = 0; i < *tracked_count; ++i) (*tracked)[i].seen = false;

    size_t submitter_count = 0;
    bool complete = true;

    for (;;) {
        errno = 0;
        struct dirent *item = readdir(tasks);
        if (!item) {
            if (errno) complete = false;
            break;
        }

        char *end;
        const long id = strtol(item->d_name, &end, 10);
        if (*end || id <= 0 || id > INT_MAX) continue;

        size_t index = 0;
        while (index < *tracked_count && (*tracked)[index].task.tid != id) ++index;

        Task task;

        // A failed stat is not evidence of thread exit. Keep the original
        // affinity and priority so a later scan or shutdown can restore them.
        if (!read_task(dirfd(tasks), (pid_t)id, &task)) {
            if (index < *tracked_count) complete = false;
            continue;
        }

        const bool is_render = task.tid == monitor.render_tid;
        const BambooThreadRole role = (!is_render && task.tid == main_tid)
            ? BAMBOO_THREAD_EXEMPT
            : bamboo_thread_role(task.name, is_render);

        if ((role == BAMBOO_THREAD_SUBMIT || is_adpf_graphics_helper(task.name)) &&
            submitter_count < BAMBOO_ADPF_MAX_THREADS - 1) {
            submitters[submitter_count++] = task.tid;
        }

        if (index < *tracked_count) {
            ManagedTask *entry = &(*tracked)[index];
            if (entry->task.start == task.start) {
                if (strcmp(entry->task.name, task.name) == 0) {
                    entry->seen = true;

                    if (monitor.closed_loop) {
                        control_task(dirfd(tasks), entry, &task, role, pools, now_ms, clk_tck);
                    } else if (role == BAMBOO_THREAD_BUILDER) {
                        sample_builder(dirfd(tasks), entry, &task, pools, now_ms, clk_tck);
                    }

                    if (entry->attempts_left)
                        apply_policy(entry, role, pools, compiler_non_prime, policy, clk_tck);

                    continue;
                }

                if (!restore_task(entry)) {
                    entry->seen = true;
                    continue;
                }
            }

            *entry = (*tracked)[--*tracked_count];
        }

        if (role == BAMBOO_THREAD_STW || role == BAMBOO_THREAD_EXEMPT) continue;

        const bool dynamic = monitor.closed_loop && candidate(role, task.name);
        const bool apply = role != BAMBOO_THREAD_OTHER ||
            inherited_render_policy(&task, policy, pools);
        if (!apply && !dynamic) continue;
        if (*tracked_count == *capacity) {
            const size_t next = *capacity ? 2 * *capacity : 32;
            ManagedTask *entries = realloc(*tracked, next * sizeof(*entries));
            if (!entries) continue;

            *tracked = entries;
            *capacity = next;
        }

        ManagedTask *entry = &(*tracked)[(*tracked_count)++];
        *entry = (ManagedTask){.task = task, .sample_ms = now_ms, .attempts_left = apply ? 3u : 0u,
                               .candidate = dynamic, .seen = true};

        if (role == BAMBOO_THREAD_BUILDER || dynamic) {
            entry->ticks_only = bamboo_game_switch("BAMBOO_BUILDER_TICKS_ONLY",
                                                   "debug.bamboo.builder_ticks", false);
            entry->has_schedstat = !entry->ticks_only && read_schedstat(dirfd(tasks), task.tid,
                                                  &entry->sched_run_ns, &entry->sched_wait_ns);
            entry->sched_valid = entry->has_schedstat;
        }

        if (apply) apply_policy(entry, role, pools, compiler_non_prime, policy, clk_tck);
        if (dynamic) control_task(dirfd(tasks), entry, &task, role, pools, now_ms, clk_tck);
    }

    closedir(tasks);
    if (!complete) return SIZE_MAX;
    for (size_t i = 0; i < *tracked_count;) {
        if ((*tracked)[i].seen) {
            ++i;
        } else {
            (*tracked)[i] = (*tracked)[--*tracked_count];
        }
    }

    qsort(submitters, submitter_count, sizeof(*submitters), compare_tid);

    return submitter_count;
}

static void *watch_tasks(void *unused) {
    (void)unused;
    pthread_setname_np(pthread_self(), "BambooSched");
    (void)setpriority(PRIO_PROCESS, 0, 12);
    const BambooCpuPools *pools = bamboo_cpu_pools();
    const bool legacy = bamboo_game_switch("BAMBOO_SCHED_LEGACY", "debug.bamboo.sched_legacy",
                                           false);
    monitor.closed_loop = !legacy &&
        bamboo_game_switch("BAMBOO_CLOSED_LOOP_SCHED", "debug.bamboo.closed_loop_sched", true);
    monitor.pressure = (Pressure){0};
    struct rlimit limit;
    monitor.nice_floor = getrlimit(RLIMIT_NICE, &limit) ? 20 :
        limit.rlim_cur >= 40 ? -20 : 20 - (int)limit.rlim_cur;
    monitor.pin_high = legacy || bamboo_game_switch("BAMBOO_RENDER_HIGH_AFFINITY",
                                                    "debug.bamboo.render_high_affinity", false);
    monitor.gc_non_prime = !legacy &&
        bamboo_game_switch("BAMBOO_GC_NON_PRIME", "debug.bamboo.gc_non_prime", true);

    // Preserve the old two-cluster partition for the same-package baseline.
    BambooCpuPools original = *pools;
    if (legacy && (unsigned)CPU_COUNT(&pools->prime) == pools->high_count) {
        CPU_ZERO(&original.prime);
        CPU_ZERO(&original.non_prime);
        pools = &original;
    }

    const bool wide_pool = CPU_COUNT(&pools->non_prime) || (!legacy && pools->high_count >= 4);
    const bool compiler_non_prime = wide_pool &&
        bamboo_game_switch("BAMBOO_C2_NON_PRIME", "debug.bamboo.c2_non_prime", true);
    const pid_t main_tid = getpid();
    const long clk_tck = sysconf(_SC_CLK_TCK);
    char bg[128], high[128], prime[128];

    format_set(&pools->background, bg, sizeof(bg));
    format_set(&pools->high, high, sizeof(high));
    format_set(&pools->prime, prime, sizeof(prime));
    SCHED_LOG("BAMBOO_THREAD_SCHED bg=%s high=%s prime=%s render_tid=%d c2_non_prime=%d "
              "pin_high=%d gc_non_prime=%d closed_loop=%d nice_floor=%d",
              bg, high, prime, (int)monitor.render_tid, compiler_non_prime, monitor.pin_high,
              monitor.gc_non_prime, monitor.closed_loop, monitor.nice_floor);

    ManagedTask *tracked = NULL;
    size_t tracked_count = 0, capacity = 0, previous_count = SIZE_MAX;
    pid_t previous[BAMBOO_ADPF_MAX_THREADS - 1];
    RenderPolicy policy = {0};
    const bool sanitize = pools->split &&
        !bamboo_game_switch("BAMBOO_DISABLE_INHERIT_CLEANUP", "debug.bamboo.disable_inherit",
            false);
    unsigned warmup_scans = 0;

    for (;;) {
        pid_t submitters[BAMBOO_ADPF_MAX_THREADS - 1];
        const size_t count = scan_tasks(&tracked, &tracked_count, &capacity, submitters,
                                        pools, compiler_non_prime, main_tid, clk_tck,
                                        sanitize ? &policy : NULL);

        // Wait for a stable list before changing the hint session on thread startup or teardown.
        if (count != SIZE_MAX) {
            if (count == previous_count &&
                !memcmp(previous, submitters, count * sizeof(*submitters))) {
                publish_submitters(submitters, count);
            }

            memcpy(previous, submitters, count * sizeof(*submitters));
            previous_count = count;
        } else {
            previous_count = SIZE_MAX;
        }

        pthread_mutex_lock(&monitor.lock);
        struct timespec until;
        clock_gettime(monitor.wake_clock, &until);

        // Scan faster during the first 6 seconds to catch newly spawned mod pools quickly.
        if (monitor.closed_loop || warmup_scans < 12) {
            if (!monitor.closed_loop) ++warmup_scans;

            until.tv_nsec += 500000000L;

            if (until.tv_nsec >= 1000000000L) {
                until.tv_sec += 1;
                until.tv_nsec -= 1000000000L;
            }
        } else {
            until.tv_sec += 2;
        }

        while (!monitor.stopping &&
               (!monitor.closed_loop || count == SIZE_MAX ||
                monitor.pressure.scene == atomic_load(&scene_revision)) &&
               pthread_cond_timedwait(&monitor.wake, &monitor.lock, &until) == 0) {}

        const bool stopping = monitor.stopping;
        pthread_mutex_unlock(&monitor.lock);
        if (stopping) break;
    }

    DIR *tasks = opendir("/proc/self/task");
    if (tasks) {
        for (size_t i = 0; i < tracked_count; ++i) {
            Task active;
            if (read_task(dirfd(tasks), tracked[i].task.tid, &active) &&
                active.start == tracked[i].task.start) {
                restore_task(&tracked[i]);
            }
        }

        closedir(tasks);
    }

    free(tracked);

    return NULL;
}

bool bamboo_thread_sched_start(pid_t render_tid) {
    if (bamboo_game_switch("BAMBOO_DISABLE_THREAD_SCHED", "debug.bamboo.disable_thread_sched",
                           false)) {
        SCHED_LOG("BAMBOO_THREAD_SCHED disabled=1 render_tid=%d", (int)render_tid);
        return false;
    }

    pthread_once(&wake_once, init_wake);

    if (monitor.wake_error) {
        SCHED_LOG("BAMBOO_THREAD_SCHED wake_errno=%d", monitor.wake_error);
        return false;
    }

    monitor.render_tid = render_tid;
    monitor.stopping = false;
    const int error = pthread_create(&monitor.worker, NULL, watch_tasks, NULL);
    monitor.started = error == 0;
    if (error) SCHED_LOG("BAMBOO_THREAD_SCHED start_errno=%d", error);

    return monitor.started;
}

void bamboo_thread_sched_stop(void) {
    if (!monitor.started) return;

    pthread_mutex_lock(&monitor.lock);
    monitor.stopping = true;
    pthread_cond_signal(&monitor.wake);
    pthread_mutex_unlock(&monitor.lock);
    pthread_join(monitor.worker, NULL);
    monitor.started = false;
    publish_submitters(NULL, 0);
}

unsigned bamboo_thread_sched_revision(void) {
    return atomic_load_explicit(&monitor.revision, memory_order_acquire);
}

size_t bamboo_thread_sched_submitters(pid_t *tids, size_t capacity) {
    pthread_mutex_lock(&monitor.lock);
    const size_t count = monitor.submitter_count < capacity ? monitor.submitter_count : capacity;
    memcpy(tids, monitor.submitters, count * sizeof(*tids));
    pthread_mutex_unlock(&monitor.lock);

    return count;
}
