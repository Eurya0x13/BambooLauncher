#include "game_trim.h"

#include <dlfcn.h>
#include <errno.h>
#include <inttypes.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>

#ifdef __ANDROID__
#include <android/log.h>
#include <malloc.h>
#define TRIM_LOG(...) __android_log_print(ANDROID_LOG_INFO, "BambooGame", __VA_ARGS__)
#else
#define TRIM_LOG(...) fprintf(stderr, __VA_ARGS__)
#endif

#ifndef MADV_PAGEOUT
#define MADV_PAGEOUT 21
#endif

enum {
    SETTLE_MS = 350,
    CLEANERS_MS = 200,
    PAGEOUT_DELAY_MS = 500,
    COOLDOWN_MS = 15000,
    PAGEOUT_SLICE = 4 << 20,
    PAGEOUT_MIN_VMA_BYTES = 256 << 10,
    PAGEOUT_MIN_UNNAMED_BYTES = 2 << 20,
    STACK_GUARD_MAX_BYTES = 64 << 10,
    GUARDED_STACK_MAX_BYTES = 16 << 20,
    PAGEOUT_MIN_RSS_KB = 256,
    PAGEOUT_MAX_VMAS = 1024,
};

static const uint64_t PAGEOUT_RESIDENT_LIMIT = UINT64_C(4096) << 20;

// Only hold this lock for state changes. No JVM, allocator or paging call may block ART.
static struct {
    pthread_mutex_t lock;
    pthread_cond_t idle;
    pthread_cond_t changed;
    JavaVM *vm;
    uint64_t generation;
    int64_t last_request_ms;
    bool hidden, running, pageout, timer_ready;
} trim = {.lock = PTHREAD_MUTEX_INITIALIZER, .idle = PTHREAD_COND_INITIALIZER};

static int64_t now_ms(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static bool current(uint64_t generation) {
    pthread_mutex_lock(&trim.lock);
    bool valid = trim.vm && trim.hidden && generation == trim.generation;
    pthread_mutex_unlock(&trim.lock);
    return valid;
}

static void init_timer(void) {
    pthread_condattr_t attr;
    if (pthread_condattr_init(&attr)) return;
    if (!pthread_condattr_setclock(&attr, CLOCK_MONOTONIC)) {
        trim.timer_ready = pthread_cond_init(&trim.changed, &attr) == 0;
    }
    pthread_condattr_destroy(&attr);
}

static bool wait_hidden(uint64_t generation, int64_t deadline) {
    struct timespec until = {
        .tv_sec = deadline / 1000,
        .tv_nsec = (deadline % 1000) * 1000000,
    };
    pthread_mutex_lock(&trim.lock);
    int status = 0;
    while (trim.vm && trim.hidden && generation == trim.generation && !status) {
        status = pthread_cond_timedwait(&trim.changed, &trim.lock, &until);
    }
    bool ready = status == ETIMEDOUT && trim.vm && trim.hidden && generation == trim.generation;
    pthread_mutex_unlock(&trim.lock);
    return ready;
}

typedef struct {
    int64_t rss_kb, swap_kb;
} Memory;

static Memory memory_snapshot(void) {
    Memory result = {-1, -1};
    FILE *file = fopen("/proc/self/status", "r");
    if (!file) return result;

    char line[256];
    while (fgets(line, sizeof(line), file)) {
        if (sscanf(line, "VmRSS: %" SCNd64, &result.rss_kb) == 1) continue;
        if (sscanf(line, "VmSwap: %" SCNd64, &result.swap_kb) == 1) break;
    }
    fclose(file);
    return result;
}

// Ask once. The VM can ignore explicit GC. Neither sleep nor finalization fences cleaners.
static bool request_gc(JavaVM *vm, uint64_t generation) {
    JNIEnv *env = NULL;
#ifdef __ANDROID__
    jint status = (*vm)->AttachCurrentThreadAsDaemon(vm, &env, NULL);
#else
    jint status = (*vm)->AttachCurrentThreadAsDaemon(vm, (void **)&env, NULL);
#endif
    if (status != JNI_OK) return false;

    bool requested = false;
    jclass system = (*env)->FindClass(env, "java/lang/System");
    if (system && !(*env)->ExceptionCheck(env)) {
        jmethodID gc = (*env)->GetStaticMethodID(env, system, "gc", "()V");
        if (gc && !(*env)->ExceptionCheck(env) && current(generation)) {
            (*env)->CallStaticVoidMethod(env, system, gc);
            requested = !(*env)->ExceptionCheck(env);
        }
    }
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    if (system) (*env)->DeleteLocalRef(env, system);
    (*vm)->DetachCurrentThread(vm);
    return requested;
}

static const char *purge_jemalloc(uint64_t generation) {
    // Never load an allocator just to purge it, or call guest libc from a Bionic thread.
    void *handle = dlopen("libbamboo_lwjgl_jemalloc.so", RTLD_NOLOAD | RTLD_NOW);
    if (!handle) return "absent";

    typedef int (*Mallctl)(const char *, void *, size_t *, void *, size_t);
    Mallctl mallctl = (Mallctl)dlsym(handle, "je_mallctl");
    const char *result = "unavailable";
    if (mallctl && current(generation)) {
        result = mallctl("arena.4096.purge", NULL, NULL, NULL, 0) == 0 ? "ok" : "failed";
    }
    dlclose(handle);
    return result;
}

typedef struct {
    uint64_t attempted, advised, resident_bytes;
    unsigned errors;
} Advice;

typedef struct {
    uintptr_t start, end;
    uint64_t rss_bytes;
} PageoutRange;

static bool pageout_mapping(const char *perms, const char *name, uintptr_t start, uintptr_t end,
                            uintptr_t worker_sp, bool follows_guard) {
    if (strcmp(perms, "rw-p") != 0 || end <= start || (end - start) < PAGEOUT_MIN_VMA_BYTES) {
        return false;
    }

    if (worker_sp >= start && worker_sp < end) {
        return false;
    }

    // A borrowed GNU stack has a 2 MiB writable span between guard pages.
    // Keep large anonymous heaps eligible even when a reservation precedes them.
    if (name[0] == '\0') {
        const uintptr_t size = end - start;
        return size >= PAGEOUT_MIN_UNNAMED_BYTES &&
               !(follows_guard && size <= GUARDED_STACK_MAX_BYTES);
    }

    return strcmp(name, "[heap]") == 0 ||
           strncmp(name, "[anon:scudo:", 12) == 0 ||
           strncmp(name, "[anon:libc_malloc", 17) == 0 ||
           strncmp(name, "[anon:jemalloc", 14) == 0;
}

static size_t collect_smaps_ranges(FILE *smaps, PageoutRange *ranges, size_t capacity,
                                   uintptr_t worker_sp) {
    size_t count = 0;
    uintptr_t cur_start = 0, cur_end = 0;
    uint64_t cur_rss_kb = 0;
    bool cur_candidate = false;
    bool cur_guard = false;
    char line[512];

    while (fgets(line, sizeof(line), smaps)) {
        uintptr_t start = 0, end = 0;
        char perms[8] = {0};
        int path_offset = 0;

        if (sscanf(line, "%" SCNxPTR "-%" SCNxPTR " %7s %*s %*s %*s %n",
                   &start, &end, perms, &path_offset) >= 3 && strlen(perms) == 4) {
            if (cur_candidate && cur_rss_kb >= PAGEOUT_MIN_RSS_KB && count < capacity) {
                ranges[count++] = (PageoutRange){cur_start, cur_end, cur_rss_kb << 10};
            }

            const char *name = "";
            if (path_offset > 0 && (size_t)path_offset < sizeof(line)) {
                char *cursor = line + path_offset;
                while (*cursor == ' ' || *cursor == '\t') cursor++;
                size_t len = strlen(cursor);
                while (len > 0 && (cursor[len - 1] == '\n' || cursor[len - 1] == '\r')) {
                    cursor[--len] = '\0';
                }
                name = cursor;
            }

            // Use the immediately preceding VMA, including nonresident mappings.
            const bool follows_guard = cur_guard && cur_end == start;
            cur_guard = strcmp(perms, "---p") == 0 && end > start &&
                        end - start <= STACK_GUARD_MAX_BYTES;
            cur_start = start;
            cur_end = end;
            cur_rss_kb = 0;
            cur_candidate = pageout_mapping(perms, name, start, end, worker_sp, follows_guard);
            continue;
        }

        if (cur_candidate) {
            uint64_t rss_kb = 0;
            if (sscanf(line, "Rss: %" SCNu64, &rss_kb) == 1) {
                cur_rss_kb = rss_kb;
            }
        }
    }

    if (cur_candidate && cur_rss_kb >= PAGEOUT_MIN_RSS_KB && count < capacity) {
        ranges[count++] = (PageoutRange){cur_start, cur_end, cur_rss_kb << 10};
    }

    return count;
}

// RSS filters nonresident mappings. The kernel decides which pages to reclaim.
static Advice advise_resident_smaps(FILE *smaps, uint64_t generation) {
    Advice result = {0};
    PageoutRange ranges[PAGEOUT_MAX_VMAS];
    const uintptr_t worker_sp = (uintptr_t)&ranges;
    const size_t count = collect_smaps_ranges(smaps, ranges, PAGEOUT_MAX_VMAS, worker_sp);

    for (size_t i = 0; i < count && result.resident_bytes < PAGEOUT_RESIDENT_LIMIT &&
                       current(generation);
         ++i) {
        uintptr_t start = ranges[i].start;
        const uintptr_t end = ranges[i].end;
        result.resident_bytes += ranges[i].rss_bytes;

        while (start < end && current(generation)) {
            size_t slice = (size_t)(end - start);
            if (slice > PAGEOUT_SLICE) slice = PAGEOUT_SLICE;

            result.attempted += slice;
            if (madvise((void *)start, slice, MADV_PAGEOUT) == 0) {
                result.advised += slice;
            } else {
                result.errors++;
                if (errno == ENOSYS || errno == EINVAL) return result;
                break;
            }
            start += slice;
        }
    }

    return result;
}

static void trim_once(JavaVM *vm, uint64_t generation, bool pageout) {
    Memory before = memory_snapshot();
    if (!current(generation)) return;
    bool requested = request_gc(vm, generation);
    if (requested) {
        pthread_mutex_lock(&trim.lock);
        trim.last_request_ms = now_ms();
        pthread_mutex_unlock(&trim.lock);
    }
    if (!wait_hidden(generation, now_ms() + CLEANERS_MS)) return;

    const char *jemalloc = purge_jemalloc(generation);
    if (!current(generation)) return;
    int purge = -1;
#ifdef __ANDROID__
    purge = mallopt(M_PURGE, 0);
#endif
    Memory after = memory_snapshot();
    TRIM_LOG("BAMBOO_GAME_TRIM gc_requested=%d jemalloc=%s bionic_purge=%d "
             "rss_kb=%" PRId64 "->%" PRId64 " swap_kb=%" PRId64 "->%" PRId64 "\n",
             requested, jemalloc, purge, before.rss_kb, after.rss_kb,
             before.swap_kb, after.swap_kb);

    if (!pageout || !wait_hidden(generation, now_ms() + PAGEOUT_DELAY_MS)) return;
    FILE *smaps = fopen("/proc/self/smaps", "r");
    if (!smaps) {
        TRIM_LOG("BAMBOO_GAME_PAGEOUT smaps_unavailable=%d\n", errno);
        return;
    }
    Memory prior = memory_snapshot();
    Advice advice = advise_resident_smaps(smaps, generation);
    fclose(smaps);
    Memory final = memory_snapshot();
    TRIM_LOG("BAMBOO_GAME_PAGEOUT resident_bytes=%" PRIu64 " attempted_bytes=%" PRIu64
             " advised_bytes=%" PRIu64 " errors=%u "
             "rss_kb=%" PRId64 "->%" PRId64 " swap_kb=%" PRId64 "->%" PRId64 "\n",
             advice.resident_bytes, advice.attempted, advice.advised, advice.errors,
             prior.rss_kb, final.rss_kb, prior.swap_kb, final.swap_kb);
}

static void *trim_worker(void *unused) {
    (void)unused;
    pthread_mutex_lock(&trim.lock);
    while (trim.vm && trim.hidden) {
        JavaVM *vm = trim.vm;
        uint64_t generation = trim.generation;
        bool pageout = trim.pageout;
        int64_t deadline = now_ms() + SETTLE_MS;
        if (trim.last_request_ms && deadline < trim.last_request_ms + COOLDOWN_MS) {
            deadline = trim.last_request_ms + COOLDOWN_MS;
        }
        pthread_mutex_unlock(&trim.lock);

        if (wait_hidden(generation, deadline)) trim_once(vm, generation, pageout);

        pthread_mutex_lock(&trim.lock);
        if (trim.generation == generation) break;
        // A new background interval can begin while the last worker is still detaching.
    }
    trim.running = false;
    pthread_cond_broadcast(&trim.idle);
    pthread_mutex_unlock(&trim.lock);
    return NULL;
}

static void schedule_locked(void) {
    if (!trim.timer_ready || !trim.vm || !trim.hidden || trim.running) return;
    pthread_t worker;
    int error = pthread_create(&worker, NULL, trim_worker, NULL);
    if (!error) {
        trim.running = true;
        pthread_detach(worker);
    } else {
        TRIM_LOG("BAMBOO_GAME_TRIM thread_error=%d\n", error);
    }
}

void bamboo_game_trim_start(JavaVM *vm, bool pageout) {
    pthread_mutex_lock(&trim.lock);
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    pthread_once(&once, init_timer);
    trim.vm = vm;
    trim.pageout = pageout;
    trim.last_request_ms = 0;
    schedule_locked();
    pthread_mutex_unlock(&trim.lock);
}

void bamboo_set_game_background(bool background) {
    pthread_mutex_lock(&trim.lock);
    if (trim.hidden != background) {
        trim.hidden = background;
        ++trim.generation;
        if (trim.running) pthread_cond_signal(&trim.changed);
        schedule_locked();
    }
    pthread_mutex_unlock(&trim.lock);
}

void bamboo_game_trim_stop(void) {
    pthread_mutex_lock(&trim.lock);
    trim.vm = NULL;
    trim.hidden = false;
    ++trim.generation;
    if (trim.running) pthread_cond_signal(&trim.changed);
    while (trim.running) pthread_cond_wait(&trim.idle, &trim.lock);
    pthread_mutex_unlock(&trim.lock);
}
