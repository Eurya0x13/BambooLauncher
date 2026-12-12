#include "thread_sched.h"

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
    if (a->max_khz != b->max_khz) return a->max_khz < b->max_khz ? -1 : 1;
    return a->id - b->id;
}

BambooCpuPools bamboo_cpu_partition(BambooCpu *cpus, size_t count) {
    BambooCpuPools pools = {.count = (unsigned)count};
    for (size_t i = 0; i < count; ++i) CPU_SET(cpus[i].id, &pools.allowed);
    if (count < 4) return pools;
    qsort(cpus, count, sizeof(*cpus), compare_cpu);
    if (!cpus[0].max_khz || cpus[0].max_khz == cpus[count - 1].max_khz) return pools;

    pools.split = true;
    pools.background_count = (unsigned)(count / 2);
    pools.high_count = (unsigned)(count - pools.background_count);
    for (size_t i = 0; i < count; ++i) {
        CPU_SET(cpus[i].id, i < pools.background_count ? &pools.background : &pools.high);
    }
    size_t highest = count - 1;
    while (highest && cpus[highest - 1].max_khz == cpus[count - 1].max_khz) --highest;
    const size_t fastest_count = count - highest;
    if (fastest_count < pools.high_count && fastest_count <= 2) {
        for (size_t i = highest; i < count; ++i) CPU_SET(cpus[i].id, &pools.prime);
        for (size_t i = 0; i < highest; ++i) CPU_SET(cpus[i].id, &pools.non_prime);
    }
    return pools;
}

static unsigned read_frequency(int cpu, const char *file) {
    char path[128];
    snprintf(path, sizeof(path), "/sys/devices/system/cpu/cpu%d/cpufreq/%s", cpu, file);
    FILE *frequency = fopen(path, "r");
    unsigned khz = 0;
    if (frequency) {
        if (fscanf(frequency, "%u", &khz) != 1) khz = 0;
        fclose(frequency);
    }
    return khz;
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
        unsigned frequency = read_frequency(cpu, "cpuinfo_max_freq");
        if (!frequency) frequency = read_frequency(cpu, "scaling_max_freq");
        cpus[count++] = (BambooCpu){cpu, frequency};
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

BambooThreadRole bamboo_thread_role(const char *name, bool actual_render_tid) {
    if (starts_with(name, "GC Thread#") || strcmp(name, "VM Thread") == 0 ||
        starts_with(name, "G1 Main Marker") || starts_with(name, "Safepoint")) return BAMBOO_THREAD_STW;
    if (actual_render_tid) return BAMBOO_THREAD_RENDER;
    if (strcmp(name, "mali-cmar-backe") == 0) return BAMBOO_THREAD_SUBMIT;
    if (strcmp(name, "Server thread") == 0) return BAMBOO_THREAD_SERVER;
    if (starts_with(name, "C2 CompilerThre") || starts_with(name, "C1 CompilerThre")) return BAMBOO_THREAD_COMPILER;
    if (starts_with(name, "G1 Conc#") || starts_with(name, "G1 Refine#") || starts_with(name, "ZWorker") ||
        starts_with(name, "ZDirector") || starts_with(name, "ZDriver")) return BAMBOO_THREAD_CONCURRENT_GC;
    if (starts_with(name, "Worker-Main-") || starts_with(name, "IO-Worker-") || starts_with(name, "ForkJoinPool") ||
        starts_with(name, "Chunk Render") || starts_with(name, "Sodium")) return BAMBOO_THREAD_WORKER;
    return BAMBOO_THREAD_OTHER;
}

bool bamboo_game_switch(const char *environment, const char *property, bool fallback) {
    const char *value = getenv(environment);
    if (value) return strcmp(value, "1") == 0;
#ifdef __ANDROID__
    char configured[PROP_VALUE_MAX];
    if (property && __system_property_get(property, configured)) return strcmp(configured, "1") == 0;
#else
    (void)property;
#endif
    return fallback;
}

typedef struct {
    pid_t tid;
    unsigned long long start;
    char name[16];
} Task;

typedef struct {
    Task task;
    cpu_set_t affinity;
    int nice_value;
    bool affinity_changed, nice_changed, seen;
} ManagedTask;

static struct {
    pthread_mutex_t lock;
    pthread_cond_t wake;
    pthread_t worker;
    bool started, stopping;
    pid_t render_tid;
    pid_t submitters[BAMBOO_ADPF_MAX_THREADS - 1];
    size_t submitter_count;
    atomic_uint revision;
} monitor = {.lock = PTHREAD_MUTEX_INITIALIZER, .wake = PTHREAD_COND_INITIALIZER};

// stat carries the same 15-byte comm as /proc/self/task/<tid>/comm and the start time.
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
    if (!first || !last || last <= first || (size_t)(last - first - 1) >= sizeof(task->name)) return false;
    const char *field = last + 2;
    for (int number = 3; number < 22; ++number) {
        const char *space = strchr(field, ' ');
        if (!space) return false;
        field = space + 1;
    }
    char *end;
    const unsigned long long start = strtoull(field, &end, 10);
    if (end == field) return false;
    *task = (Task){.tid = tid, .start = start};
    memcpy(task->name, first + 1, (size_t)(last - first - 1));
    return true;
}

static void restore_task(const ManagedTask *entry) {
    if (entry->affinity_changed) {
        (void)sched_setaffinity(entry->task.tid, sizeof(entry->affinity), &entry->affinity);
    }
    if (entry->nice_changed) (void)setpriority(PRIO_PROCESS, (id_t)entry->task.tid, entry->nice_value);
}

static void apply_policy(ManagedTask *entry, BambooThreadRole role, const BambooCpuPools *pools,
                         bool compiler_non_prime) {
    const cpu_set_t *mask = NULL;
    int nice_value = 0;
    switch (role) {
        case BAMBOO_THREAD_RENDER: mask = &pools->high; nice_value = -8; break;
        case BAMBOO_THREAD_SUBMIT: mask = &pools->high; nice_value = -4; break;
        case BAMBOO_THREAD_SERVER: mask = &pools->non_prime; break;
        case BAMBOO_THREAD_COMPILER:
            mask = compiler_non_prime && starts_with(entry->task.name, "C2 CompilerThre") && CPU_COUNT(&pools->non_prime)
                ? &pools->non_prime : &pools->background;
            nice_value = 10;
            break;
        case BAMBOO_THREAD_CONCURRENT_GC: mask = &pools->background; nice_value = 10; break;
        case BAMBOO_THREAD_WORKER: mask = &pools->background; nice_value = 8; break;
        default: return;
    }
    const pid_t tid = entry->task.tid;
    int affinity_error = 0, nice_error = 0;
    if (pools->split && CPU_COUNT(mask)) {
        if (sched_getaffinity(tid, sizeof(entry->affinity), &entry->affinity) != 0) {
            affinity_error = errno;
        } else if (!CPU_EQUAL(mask, &entry->affinity)) {
            entry->affinity_changed = sched_setaffinity(tid, sizeof(*mask), mask) == 0;
            if (!entry->affinity_changed) affinity_error = errno;
        }
    }
    errno = 0;
    entry->nice_value = getpriority(PRIO_PROCESS, (id_t)tid);
    if (errno) {
        nice_error = errno;
    } else if (entry->nice_value != nice_value) {
        entry->nice_changed = setpriority(PRIO_PROCESS, (id_t)tid, nice_value) == 0;
        if (!entry->nice_changed) nice_error = errno;
    }
    SCHED_LOG("BAMBOO_THREAD_SCHED tid=%d comm=\"%s\" nice=%d affinity_errno=%d nice_errno=%d",
              (int)tid, entry->task.name, nice_value, affinity_error, nice_error);
}

static int compare_tid(const void *left, const void *right) {
    const pid_t a = *(const pid_t *)left, b = *(const pid_t *)right;
    return (a > b) - (a < b);
}

static void publish_submitters(const pid_t *tids, size_t count) {
    pthread_mutex_lock(&monitor.lock);
    if (monitor.submitter_count != count || (count && memcmp(monitor.submitters, tids, count * sizeof(*tids)))) {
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

static size_t scan_tasks(ManagedTask **tracked, size_t *tracked_count, size_t *capacity, pid_t *submitters,
                         const BambooCpuPools *pools, bool compiler_non_prime) {
    DIR *tasks = opendir("/proc/self/task");
    if (!tasks) return SIZE_MAX;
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
        const BambooThreadRole role = bamboo_thread_role(task.name, task.tid == monitor.render_tid);
        if (role == BAMBOO_THREAD_SUBMIT && submitter_count < BAMBOO_ADPF_MAX_THREADS - 1) {
            submitters[submitter_count++] = task.tid;
        }
        if (index < *tracked_count) {
            ManagedTask *entry = &(*tracked)[index];
            if (entry->task.start == task.start) {
                if (strcmp(entry->task.name, task.name) == 0) {
                    entry->seen = true;
                    continue;
                }
                restore_task(entry);
            }
            *entry = (*tracked)[--*tracked_count];
        }
        if (role == BAMBOO_THREAD_OTHER || role == BAMBOO_THREAD_STW) continue;
        if (*tracked_count == *capacity) {
            const size_t next = *capacity ? 2 * *capacity : 32;
            ManagedTask *entries = realloc(*tracked, next * sizeof(*entries));
            if (!entries) continue;
            *tracked = entries;
            *capacity = next;
        }
        ManagedTask *entry = &(*tracked)[(*tracked_count)++];
        *entry = (ManagedTask){.task = task, .seen = true};
        apply_policy(entry, role, pools, compiler_non_prime);
    }
    closedir(tasks);
    if (!complete) return SIZE_MAX;
    for (size_t i = 0; i < *tracked_count;) {
        if ((*tracked)[i].seen) ++i;
        else (*tracked)[i] = (*tracked)[--*tracked_count];
    }
    qsort(submitters, submitter_count, sizeof(*submitters), compare_tid);
    return submitter_count;
}

static void *watch_tasks(void *unused) {
    (void)unused;
    pthread_setname_np(pthread_self(), "BambooSched");
    (void)setpriority(PRIO_PROCESS, 0, 12);
    const BambooCpuPools *pools = bamboo_cpu_pools();
    const bool compiler_non_prime = CPU_COUNT(&pools->non_prime) &&
        bamboo_game_switch("BAMBOO_C2_NON_PRIME", "debug.bamboo.c2_non_prime", true);
    char bg[128], high[128], prime[128];
    format_set(&pools->background, bg, sizeof(bg));
    format_set(&pools->high, high, sizeof(high));
    format_set(&pools->prime, prime, sizeof(prime));
    SCHED_LOG("BAMBOO_THREAD_SCHED bg=%s high=%s prime=%s render_tid=%d c2_non_prime=%d",
              bg, high, prime, (int)monitor.render_tid, compiler_non_prime);

    ManagedTask *tracked = NULL;
    size_t tracked_count = 0, capacity = 0, previous_count = SIZE_MAX;
    pid_t previous[BAMBOO_ADPF_MAX_THREADS - 1];
    for (;;) {
        pid_t submitters[BAMBOO_ADPF_MAX_THREADS - 1];
        const size_t count = scan_tasks(&tracked, &tracked_count, &capacity, submitters, pools, compiler_non_prime);
        // Wait for a stable list before changing the hint session on thread startup or teardown.
        if (count != SIZE_MAX) {
            if (count == previous_count && !memcmp(previous, submitters, count * sizeof(*submitters))) {
                publish_submitters(submitters, count);
            }
            memcpy(previous, submitters, count * sizeof(*submitters));
            previous_count = count;
        } else {
            previous_count = SIZE_MAX;
        }
        pthread_mutex_lock(&monitor.lock);
        struct timespec until;
        clock_gettime(CLOCK_REALTIME, &until);
        until.tv_sec += 2;
        while (!monitor.stopping && pthread_cond_timedwait(&monitor.wake, &monitor.lock, &until) == 0) {}
        const bool stopping = monitor.stopping;
        pthread_mutex_unlock(&monitor.lock);
        if (stopping) break;
    }
    DIR *tasks = opendir("/proc/self/task");
    if (tasks) {
        for (size_t i = 0; i < tracked_count; ++i) {
            Task active;
            if (read_task(dirfd(tasks), tracked[i].task.tid, &active) && active.start == tracked[i].task.start) {
                restore_task(&tracked[i]);
            }
        }
        closedir(tasks);
    }
    free(tracked);
    return NULL;
}

bool bamboo_thread_sched_start(pid_t render_tid) {
    if (bamboo_game_switch("BAMBOO_DISABLE_THREAD_SCHED", "debug.bamboo.disable_thread_sched", false)) {
        SCHED_LOG("BAMBOO_THREAD_SCHED disabled=1 render_tid=%d", (int)render_tid);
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
