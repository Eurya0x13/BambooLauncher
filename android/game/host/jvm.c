#include "host.h"

#include <android/log.h>
#include <dlfcn.h>
#include <errno.h>
#include <jni.h>
#include <limits.h>
#include <malloc.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#define TAG "BambooGame"
#define TRIM_COOLDOWN_NS (INT64_C(15) * INT64_C(1000000000))
#define TRIM_SETTLE_STEPS 7
#define TRIM_CLEANER_STEPS 4
#define TRIM_PAGEOUT_DELAY_STEPS 10
#define TRIM_STEP_MS 50
#define PAGEOUT_MIN_VMA_BYTES (256u << 10)
#define PAGEOUT_SLICE_BYTES (4u << 20)
#define PAGEOUT_MAX_VMAS 512
#ifndef M_PURGE
#define M_PURGE (-101)
#endif
#ifndef MADV_PAGEOUT
#define MADV_PAGEOUT 21
#endif

static pthread_mutex_t active_vm_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t active_vm_cond = PTHREAD_COND_INITIALIZER;
static JavaVM *active_game_vm;
static bool active_vm_alive;
static unsigned active_vm_trimmers;
static int64_t last_trim_ns;
static atomic_bool game_in_background;

typedef struct {
    JavaVM *vm;
    bool force;
} GameTrimRequest;

static int64_t monotonic_ns(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
        return 0;
    }

    return (int64_t)now.tv_sec * INT64_C(1000000000) + now.tv_nsec;
}

static uint64_t process_rss_kb(void) {
    FILE *file = fopen("/proc/self/statm", "r");
    if (!file) {
        return 0;
    }

    unsigned long long size_pages = 0;
    unsigned long long resident_pages = 0;
    const int matched = fscanf(file, "%llu %llu", &size_pages, &resident_pages);
    fclose(file);

    if (matched != 2) {
        return 0;
    }

    const long page_size = sysconf(_SC_PAGESIZE);
    if (page_size <= 0) {
        return 0;
    }

    return (uint64_t)(resident_pages * (unsigned long long)(page_size / 1024));
}

static bool sleep_while_trim_valid(bool force, unsigned steps) {
    struct timespec delay = {.tv_sec = 0, .tv_nsec = TRIM_STEP_MS * INT64_C(1000000)};
    for (unsigned i = 0; i < steps; ++i) {
        if (!force && !atomic_load_explicit(&game_in_background, memory_order_acquire)) {
            return false;
        }

        nanosleep(&delay, NULL);
    }

    return force || atomic_load_explicit(&game_in_background, memory_order_acquire);
}

static void read_jvm_heap_mb(JNIEnv *env, uint64_t *committed_mb, uint64_t *used_mb) {
    *committed_mb = 0;
    *used_mb = 0;

    jclass runtime_cls = (*env)->FindClass(env, "java/lang/Runtime");
    jmethodID get_runtime = runtime_cls
        ? (*env)->GetStaticMethodID(env, runtime_cls, "getRuntime", "()Ljava/lang/Runtime;")
        : NULL;
    jmethodID total_mem =
        runtime_cls ? (*env)->GetMethodID(env, runtime_cls, "totalMemory", "()J") : NULL;
    jmethodID free_mem =
        runtime_cls ? (*env)->GetMethodID(env, runtime_cls, "freeMemory", "()J") : NULL;

    if (get_runtime && total_mem && free_mem) {
        jobject runtime = (*env)->CallStaticObjectMethod(env, runtime_cls, get_runtime);
        if (runtime) {
            const jlong total = (*env)->CallLongMethod(env, runtime, total_mem);
            const jlong free_bytes = (*env)->CallLongMethod(env, runtime, free_mem);
            if (!(*env)->ExceptionCheck(env) && total >= 0 && free_bytes >= 0) {
                *committed_mb = (uint64_t)total >> 20;
                *used_mb = (total > free_bytes ? (uint64_t)(total - free_bytes) : 0) >> 20;
            }
            (*env)->DeleteLocalRef(env, runtime);
        }
    }

    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
    }

    if (runtime_cls) {
        (*env)->DeleteLocalRef(env, runtime_cls);
    }
}

static bool purge_lwjgl_jemalloc(void) {
    typedef int (*mallctl_fn)(const char *, void *, size_t *, void *, size_t);
    void *handle = dlopen("libbamboo_lwjgl_jemalloc.so", RTLD_NOLOAD | RTLD_NOW);
    mallctl_fn mallctl = (mallctl_fn)dlsym(handle ? handle : RTLD_DEFAULT, "je_mallctl");
    bool purged = false;
    if (mallctl) {
        // MALLCTL_ARENAS_ALL (4096) purges dirty and muzzy pages across every arena.
        purged = mallctl("arena.4096.purge", NULL, NULL, NULL, 0) == 0;
        (void)mallctl("arena.4096.decay", NULL, NULL, NULL, 0);
    }

    if (handle) {
        dlclose(handle);
    }

    return purged;
}

static void purge_guest_glibc(void) {
    typedef int (*malloc_trim_fn)(size_t);
    void *handle = dlopen("libguest_libc.so", RTLD_NOLOAD | RTLD_NOW);
    if (!handle) {
        return;
    }

    malloc_trim_fn trim = (malloc_trim_fn)dlsym(handle, "malloc_trim");
    if (trim) {
        (void)trim(0);
    }

    dlclose(handle);
}

typedef struct {
    uintptr_t start;
    uintptr_t end;
} VmaRange;

static bool is_pageout_candidate(const char *perms, const char *name, uintptr_t start,
                                 uintptr_t end, uintptr_t worker_sp) {
    if (strcmp(perms, "rw-p") != 0 || end <= start) {
        return false;
    }

    if ((end - start) < PAGEOUT_MIN_VMA_BYTES) {
        return false;
    }

    if (worker_sp >= start && worker_sp < end) {
        return false;
    }

    // Empty path covers HotSpot Java heap and anonymous native mmap arenas.
    if (name[0] == '\0') {
        return true;
    }

    if (strcmp(name, "[heap]") == 0 ||
        strncmp(name, "[anon:scudo:", 12) == 0 ||
        strncmp(name, "[anon:libc_malloc", 17) == 0 ||
        strncmp(name, "[anon:jemalloc", 14) == 0) {
        return true;
    }

    return false;
}

// Losslessly hint cold private anonymous memory (HotSpot heap + native arenas)
// into Android's ZRAM swap while in background. Never discards or mutates data.
static uint64_t pageout_background_memory(bool *supported) {
    *supported = true;
    if (!atomic_load_explicit(&game_in_background, memory_order_acquire)) {
        return 0;
    }

    FILE *maps = fopen("/proc/self/maps", "r");
    if (!maps) {
        return 0;
    }

    VmaRange *ranges = calloc(PAGEOUT_MAX_VMAS, sizeof(*ranges));
    if (!ranges) {
        fclose(maps);
        return 0;
    }

    const uintptr_t worker_sp = (uintptr_t)&maps;
    size_t count = 0;
    char line[512];

    while (count < PAGEOUT_MAX_VMAS && fgets(line, sizeof(line), maps)) {
        unsigned long long start = 0;
        unsigned long long end = 0;
        char perms[8] = {0};
        int path_offset = 0;

        if (sscanf(line, "%llx-%llx %7s %*s %*s %*s %n", &start, &end, perms, &path_offset) < 3) {
            continue;
        }

        const char *name = "";
        if (path_offset > 0 && (size_t)path_offset < sizeof(line)) {
            char *cursor = line + path_offset;
            while (*cursor == ' ' || *cursor == '\t') {
                cursor++;
            }

            size_t len = strlen(cursor);
            while (len > 0 && (cursor[len - 1] == '\n' || cursor[len - 1] == '\r')) {
                cursor[--len] = '\0';
            }

            name = cursor;
        }

        if (is_pageout_candidate(perms, name, (uintptr_t)start, (uintptr_t)end, worker_sp)) {
            ranges[count].start = (uintptr_t)start;
            ranges[count].end = (uintptr_t)end;
            count++;
        }
    }

    fclose(maps);

    uint64_t paged_bytes = 0;
    for (size_t i = 0; i < count; ++i) {
        uintptr_t cur = ranges[i].start;
        while (cur < ranges[i].end) {
            if (!atomic_load_explicit(&game_in_background, memory_order_acquire)) {
                free(ranges);
                return paged_bytes >> 20;
            }

            const size_t remaining = (size_t)(ranges[i].end - cur);
            const size_t slice = remaining > PAGEOUT_SLICE_BYTES ? PAGEOUT_SLICE_BYTES : remaining;
            if (madvise((void *)cur, slice, MADV_PAGEOUT) == 0) {
                paged_bytes += slice;
            } else if (errno == EINVAL) {
                *supported = false;
                free(ranges);
                return paged_bytes >> 20;
            }

            cur += slice;
        }
    }

    free(ranges);
    return paged_bytes >> 20;
}

static void finish_trim_ref(void) {
    pthread_mutex_lock(&active_vm_lock);
    if (active_vm_trimmers > 0) {
        active_vm_trimmers--;
    }
    if (active_vm_trimmers == 0) {
        pthread_cond_broadcast(&active_vm_cond);
    }
    pthread_mutex_unlock(&active_vm_lock);
}

static void *game_trim_worker(void *arg) {
    GameTrimRequest *request = (GameTrimRequest *)arg;
    JavaVM *vm = request ? request->vm : NULL;
    const bool force = request && request->force;
    free(request);

    if (!sleep_while_trim_valid(force, TRIM_SETTLE_STEPS)) {
        finish_trim_ref();
        return NULL;
    }

    const uint64_t rss_before_kb = process_rss_kb();
    uint64_t heap_before_committed = 0;
    uint64_t heap_before_used = 0;
    uint64_t heap_after_committed = 0;
    uint64_t heap_after_used = 0;
    bool completed = false;
    JNIEnv *env = NULL;

    if (vm && (*vm)->AttachCurrentThreadAsDaemon(vm, &env, NULL) == JNI_OK && env) {
        read_jvm_heap_mb(env, &heap_before_committed, &heap_before_used);

        jclass system_cls = (*env)->FindClass(env, "java/lang/System");
        jmethodID gc_method =
            system_cls ? (*env)->GetStaticMethodID(env, system_cls, "gc", "()V") : NULL;
        jmethodID finalize_method = system_cls
            ? (*env)->GetStaticMethodID(env, system_cls, "runFinalization", "()V")
            : NULL;

        if (gc_method) {
            // Pass 1 reclaims unreachable objects and enqueues DirectByteBuffer cleaners.
            (*env)->CallStaticVoidMethod(env, system_cls, gc_method);
            if ((*env)->ExceptionCheck(env)) {
                (*env)->ExceptionClear(env);
            }

            if (sleep_while_trim_valid(force, TRIM_CLEANER_STEPS)) {
                if (finalize_method) {
                    (*env)->CallStaticVoidMethod(env, system_cls, finalize_method);
                    if ((*env)->ExceptionCheck(env)) {
                        (*env)->ExceptionClear(env);
                    }
                }

                // Pass 2 compacts after cleaners finish and uncommits free G1 regions.
                (*env)->CallStaticVoidMethod(env, system_cls, gc_method);
                if ((*env)->ExceptionCheck(env)) {
                    (*env)->ExceptionClear(env);
                }
                completed = true;
            }
        }

        if (system_cls) {
            (*env)->DeleteLocalRef(env, system_cls);
        }

        read_jvm_heap_mb(env, &heap_after_committed, &heap_after_used);
        (*vm)->DetachCurrentThread(vm);
    }

    finish_trim_ref();

    const bool jemalloc_purged = purge_lwjgl_jemalloc();
    purge_guest_glibc();
#if defined(__ANDROID__)
    mallopt(M_PURGE, 0);
#endif

    const uint64_t rss_after_gc_kb = process_rss_kb();
    bool pageout_supported = true;
    uint64_t paged_mb = 0;
    if (sleep_while_trim_valid(false, TRIM_PAGEOUT_DELAY_STEPS)) {
        paged_mb = pageout_background_memory(&pageout_supported);
    }

    const uint64_t rss_after_kb = process_rss_kb();
    const int64_t saved_kb = (int64_t)rss_before_kb - (int64_t)rss_after_kb;
    __android_log_print(
        ANDROID_LOG_INFO, TAG,
        "BAMBOO_GAME_TRIM completed=%d jemalloc=%d pageout=%d paged_mb=%llu "
        "rss_before_mb=%llu rss_gc_mb=%llu rss_after_mb=%llu saved_mb=%lld "
        "heap_committed_mb=%llu->%llu heap_used_mb=%llu->%llu",
        completed ? 1 : 0, jemalloc_purged ? 1 : 0, pageout_supported ? 1 : 0,
        (unsigned long long)paged_mb,
        (unsigned long long)(rss_before_kb >> 10), (unsigned long long)(rss_after_gc_kb >> 10),
        (unsigned long long)(rss_after_kb >> 10), (long long)(saved_kb / 1024),
        (unsigned long long)heap_before_committed, (unsigned long long)heap_after_committed,
        (unsigned long long)heap_before_used, (unsigned long long)heap_after_used);
    return NULL;
}

void bamboo_set_game_background(bool background) {
    atomic_store_explicit(&game_in_background, background, memory_order_release);
}

void bamboo_trim_game_memory(bool force) {
    if (!force && !atomic_load_explicit(&game_in_background, memory_order_acquire)) {
        return;
    }

    const int64_t now = monotonic_ns();
    JavaVM *vm = NULL;

    pthread_mutex_lock(&active_vm_lock);
    if (!active_vm_alive || !active_game_vm || active_vm_trimmers > 0 ||
        (last_trim_ns > 0 && now > last_trim_ns && (now - last_trim_ns) < TRIM_COOLDOWN_NS)) {
        pthread_mutex_unlock(&active_vm_lock);
        return;
    }

    vm = active_game_vm;
    active_vm_trimmers++;
    last_trim_ns = now;
    pthread_mutex_unlock(&active_vm_lock);

    GameTrimRequest *request = malloc(sizeof(*request));
    if (!request) {
        finish_trim_ref();
        return;
    }

    request->vm = vm;
    request->force = force;

    pthread_t thread;
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    const int err = pthread_create(&thread, &attr, game_trim_worker, request);
    pthread_attr_destroy(&attr);

    if (err != 0) {
        free(request);
        finish_trim_ref();
    }
}

#if defined(__aarch64__)
static const char java8_arch[] = "aarch64";
#else
#error Unsupported Android HotSpot ABI
#endif

static atomic_int jvm_exit_status_fd = -1;

static void report_jvm_exit(int code) {
    const int fd = atomic_load(&jvm_exit_status_fd);
    if (fd < 0) {
        return;
    }

    const int32_t status = code;
    ssize_t written;

    do {
        written = pwrite(fd, &status, sizeof(status), 0);
    } while (written < 0 && errno == EINTR);

    if (written != (ssize_t)sizeof(status)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to record JVM exit status %d", code);
        return;
    }

    __android_log_print(code == 0 ? ANDROID_LOG_INFO : ANDROID_LOG_ERROR, TAG,
                        "Game JVM requested exit %d", code);
}

static void *load_library(const char *directory, const char *relative) {
    char path[PATH_MAX];
    int length = snprintf(path, sizeof(path), "%s/%s", directory, relative);

    if (length < 0 || (size_t)length >= sizeof(path)) {
        return NULL;
    }

    void *handle = dlopen(path, RTLD_NOW | RTLD_GLOBAL);
    if (!handle) {
        const char *error = dlerror();
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Loading %s: %s", relative, error);
        fprintf(stderr, "Loading %s: %s\n", relative, error);
    }

    return handle;
}

static bool fill_arguments(JNIEnv *env, jobjectArray args, const char *const *values,
                           size_t count) {
    for (size_t index = 0; index < count; index++) {
        jstring value = (*env)->NewStringUTF(env, values[index]);
        if (!value) {
            return false;
        }

        (*env)->SetObjectArrayElement(env, args, (jsize)index, value);
        (*env)->DeleteLocalRef(env, value);

        if ((*env)->ExceptionCheck(env)) {
            return false;
        }
    }

    return true;
}

static int invoke_main(JNIEnv *env, const char *main_class, const char *const *game_args,
                       size_t game_count, bool (*before_main)(JNIEnv *)) {
    int result = 1;
    if ((*env)->PushLocalFrame(env, 8) != JNI_OK) {
        (*env)->ExceptionClear(env);
        return 1;
    }

    if (before_main && (!before_main(env) || (*env)->ExceptionCheck(env))) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Failed to prepare the JVM host");
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
        goto pop_frame;
    }

    jclass main = (*env)->FindClass(env, main_class);
    jclass string = main ? (*env)->FindClass(env, "java/lang/String") : NULL;
    jmethodID entry = string
        ? (*env)->GetStaticMethodID(env, main, "main", "([Ljava/lang/String;)V") : NULL;
    jobjectArray args = entry ? (*env)->NewObjectArray(env, (jsize)game_count, string, NULL) : NULL;

    if (args && fill_arguments(env, args, game_args, game_count)) {
        (*env)->CallStaticVoidMethod(env, main, entry, args);
        result = (*env)->ExceptionCheck(env) ? 1 : 0;
    }

    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
    }
pop_frame:
    (*env)->PopLocalFrame(env, NULL);
    return result;
}

#if BAMBOO_ANDROID_EMBEDDED_SESSION
static JavaVM *retained_vm;
static bool attempted_embedded_start;

static int detach_session(JavaVM *vm, int result) {
    if ((*vm)->DetachCurrentThread(vm) != JNI_OK) {
        retained_vm = NULL;
        return 1;
    }

    return result;
}
#endif

static int run_java(const char *home, const char *library_dir, const char *classpath,
                    const char *game_dir, const char *log_path,
                    const char *main_class, const char *const *java_args, size_t java_count,
                    const char *const *game_args, size_t game_count,
                    bool (*before_main)(JNIEnv *), void (*after_main)(JNIEnv *),
                    bool destroy_vm, int exit_status_fd, bool embedded) {
    if (java_count > BAMBOO_MAX_JAVA_ARGS || game_count > BAMBOO_MAX_GAME_ARGS ||
        (!embedded && (chdir(game_dir) != 0 || setenv("JAVA_HOME", home, 1) != 0 ||
                       setenv("HOME", game_dir, 1) != 0))) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid JVM launch configuration");
        return 1;
    }

    // An empty path keeps the caller's captured stdout and stderr.
    if (!embedded && (!log_path || *log_path) &&
        (!freopen(log_path ? log_path : "java-output.log", log_path ? "a" : "w", stderr) ||
         dup2(STDERR_FILENO, STDOUT_FILENO) < 0)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to open the JVM log");
        return 1;
    }

    char lib[PATH_MAX], java8_lib[PATH_MAX], rt_jar[PATH_MAX];
    if (snprintf(lib, sizeof(lib), "%s/lib", home) >= (int)sizeof(lib) ||
        snprintf(java8_lib, sizeof(java8_lib), "%s/lib/%s", home,
            java8_arch) >= (int)sizeof(java8_lib) ||
        snprintf(rt_jar, sizeof(rt_jar), "%s/lib/rt.jar", home) >= (int)sizeof(rt_jar)) {
        return 1;
    }

    const bool java8 = access(rt_jar, R_OK) == 0;
    const char *boot = java8 ? java8_lib : lib;
    JavaVM *vm = NULL;
    JNIEnv *env = NULL;
    int result = 1;
    char *properties[6] = {};
    char *user_dir = NULL;
#if BAMBOO_ANDROID_EMBEDDED_SESSION
    if (embedded && retained_vm) {
        vm = retained_vm;

        if ((*vm)->AttachCurrentThread(vm, &env, NULL) != JNI_OK) {
            return 1;
        }

        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SESSION_VM pid=%d vm=%p reused=1",
                            getpid(), (void *)vm);
        result = invoke_main(env, main_class, game_args, game_count, before_main);

        return detach_session(vm, result);
    }
    if (embedded && attempted_embedded_start) {
        return 1;
    }
#endif
    void *jvm = load_library(boot, "server/libjvm.so");

    if (!jvm) {
        return 1;
    }

    const char *required[] = {"libverify.so", "libjava.so", "libnet.so", "libnio.so"};
    for (size_t i = 0; i < sizeof(required) / sizeof(required[0]); i++) {
        if (!load_library(boot, required[i])) {
            return 1;
        }
    }

    // JNI starts HotSpot directly, so preload the bundled agent's launcher dependencies.
    for (size_t i = 0; i < java_count; i++) {
        if (strncmp(java_args[i], "-agentpath:", 11) == 0 &&
            strstr(java_args[i], "/libinstrument.so=")) {
            if (!load_library(boot, java8 ? "jli/libjli.so" : "libjli.so") ||
                (java8 && !load_library(boot, "libtinyiconv.so"))) {
                return 1;
            }

            break;
        }
    }

    typedef jint (*create_fn)(JavaVM **, void **, void *);
    create_fn create = (create_fn)dlsym(jvm, "JNI_CreateJavaVM");
    if (!create) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "JNI_CreateJavaVM is unavailable");
        return 1;
    }

    JavaVMOption options[10 + BAMBOO_MAX_JAVA_ARGS] = {};
    if (asprintf(&properties[0], "-Djava.home=%s", home) < 0 ||
        asprintf(&properties[1], "-Dsun.boot.library.path=%s", boot) < 0 ||
        asprintf(&properties[2], "-Djava.class.path=%s", classpath) < 0 ||
        asprintf(&properties[3], "-Djava.library.path=%s", library_dir) < 0 ||
        asprintf(&properties[4], "-Duser.home=%s", game_dir) < 0 ||
        asprintf(&properties[5], "-Djava.io.tmpdir=%s", game_dir) < 0) {
        goto cleanup;
    }

    for (size_t i = 0; i < 6; i++) {
        options[i].optionString = properties[i];
    }

    bool uses_g1 = false;
    bool has_periodic_gc = false;
    bool has_periodic_concurrent = false;
    bool has_periodic_load = false;
    for (size_t i = 0; i < java_count; i++) {
        options[i + 6].optionString = (char *)java_args[i];
        if (strcmp(java_args[i], "-XX:+UseG1GC") == 0) {
            uses_g1 = true;
        } else if (strncmp(java_args[i], "-XX:G1PeriodicGCInterval=", 25) == 0) {
            has_periodic_gc = true;
        } else if (strcmp(java_args[i], "-XX:+G1PeriodicGCInvokesConcurrent") == 0 ||
                   strcmp(java_args[i], "-XX:-G1PeriodicGCInvokesConcurrent") == 0) {
            has_periodic_concurrent = true;
        } else if (strncmp(java_args[i], "-XX:G1PeriodicGCSystemLoadThreshold=", 36) == 0) {
            has_periodic_load = true;
        }
    }

    jint option_count = (jint)(6 + java_count);
    if (!java8 && !embedded && uses_g1) {
        // JEP 346 (JDK 12+): uncommit idle G1 regions periodically when CPU load is low.
        if (!has_periodic_gc) {
            options[option_count++].optionString = "-XX:G1PeriodicGCInterval=30000";
        }
        if (!has_periodic_concurrent) {
            options[option_count++].optionString = "-XX:+G1PeriodicGCInvokesConcurrent";
        }
        if (!has_periodic_load) {
            options[option_count++].optionString = "-XX:G1PeriodicGCSystemLoadThreshold=0.5";
        }
    }
    if (embedded) {
        if (asprintf(&user_dir, "-Duser.dir=%s", game_dir) < 0) {
            goto cleanup;
        }

        options[option_count++].optionString = user_dir;
    } else if (exit_status_fd >= 0) {
        // HotSpot can terminate this process from System.exit before main returns.
        // Publish the code without waiting for the Activity or the render thread.
        atomic_store(&jvm_exit_status_fd, exit_status_fd);
        options[option_count++] = (JavaVMOption){"exit", (void *)report_jvm_exit};
    }

    JavaVMInitArgs init = {
        .version = JNI_VERSION_1_6,
        .nOptions = option_count,
        .options = options,
        .ignoreUnrecognized = JNI_FALSE,
    };
#if BAMBOO_ANDROID_EMBEDDED_SESSION
    if (embedded) {
        attempted_embedded_start = true;
    }
#endif
    jint status = create(&vm, (void **)&env, &init);
    if (status != JNI_OK) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "OpenJDK failed to initialize (%d)", status);
        fprintf(stderr, "OpenJDK failed to initialize (%d)\n", status);
        goto cleanup;
    }

    __android_log_print(ANDROID_LOG_INFO, TAG, "OpenJDK initialized");

    if (!embedded) {
        pthread_mutex_lock(&active_vm_lock);
        active_game_vm = vm;
        active_vm_alive = true;
        pthread_mutex_unlock(&active_vm_lock);
    }

#if BAMBOO_ANDROID_EMBEDDED_SESSION
    if (embedded) {
        retained_vm = vm;
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SESSION_VM pid=%d vm=%p reused=0",
                            getpid(), (void *)vm);
    }
#endif
    result = invoke_main(env, main_class, game_args, game_count, before_main);

    if (after_main) {
        after_main(env);

        if ((*env)->ExceptionCheck(env)) {
            (*env)->ExceptionDescribe(env);
            (*env)->ExceptionClear(env);
            result = 1;
        }
    }

    if (!embedded) {
        pthread_mutex_lock(&active_vm_lock);
        active_vm_alive = false;
        while (active_vm_trimmers > 0) {
            pthread_cond_wait(&active_vm_cond, &active_vm_lock);
        }
        active_game_vm = NULL;
        pthread_mutex_unlock(&active_vm_lock);
    }

    if (destroy_vm && (*vm)->DestroyJavaVM(vm) != JNI_OK) {
        result = 1;
    }
#if BAMBOO_ANDROID_EMBEDDED_SESSION
    if (embedded) {
        result = detach_session(vm, result);
    }
#endif

cleanup:
    free(user_dir);
    atomic_store(&jvm_exit_status_fd, -1);

    for (size_t i = 0; i < sizeof(properties) / sizeof(properties[0]); i++) {
        free(properties[i]);
    }

    return result;
}

int bamboo_run_java(const char *home, const char *library_dir, const char *classpath,
                    const char *game_dir, const char *log_path,
                    const char *main_class, const char *const *java_args, size_t java_count,
                    const char *const *game_args, size_t game_count,
                    bool (*before_main)(JNIEnv *), void (*after_main)(JNIEnv *),
                    bool destroy_vm, int exit_status_fd) {
    return run_java(home, library_dir, classpath, game_dir, log_path, main_class,
                    java_args, java_count, game_args, game_count, before_main, after_main,
                    destroy_vm, exit_status_fd, false);
}

#if BAMBOO_ANDROID_EMBEDDED_SESSION
int bamboo_run_embedded_session(const char *home, const char *libraries, const char *jar,
                               const char *directory, bool (*prepare)(JNIEnv *)) {
    const char *options[] = {"-Xmx192m", "-Xcheck:jni", "-XX:-UsePerfData", "-Xrs"};

    return run_java(home, libraries, jar, directory, "", "dev/bamboo/game/EmbeddedSession",
                    options, sizeof(options) / sizeof(*options), NULL, 0, prepare, NULL,
                    false, -1, true);
}
#endif
