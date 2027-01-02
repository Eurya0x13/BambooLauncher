#include <assert.h>
#include <signal.h>
#include <unistd.h>

#include "host/game_trim.c"
#include "host/jvm_tuning.h"

static unsigned calls;
static int failure;
static bool cancel;

int __wrap_madvise(void *address, size_t length, int advice) {
    assert(advice == MADV_PAGEOUT);
    assert(length <= PAGEOUT_SLICE);
    assert((uintptr_t)address >= 0x10000000);
    assert((uintptr_t)address < 0x14000000 || (uintptr_t)address >= 0x20000000);
    calls++;
    if (cancel) bamboo_set_game_background(false);
    if (failure) {
        errno = failure;
        failure = 0;
        return -1;
    }
    return 0;
}

static void test_stack_guards(void) {
    char smaps[] =
        // glibc-worker logical thread storage and an unguarded allocation below 2 MiB.
        "10000000-10040000 rw-p 00000000 00:00 0\nRss: 256 kB\n"
        "11000000-111ff000 rw-p 00000000 00:00 0\nRss: 512 kB\n"
        // Borrowed GNU stack with a page on either side (4 KiB and 16 KiB).
        "11fff000-12000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "12000000-12200000 rw-p 00000000 00:00 0\nRss: 512 kB\n"
        "12200000-12201000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "12ffc000-13000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "13000000-13200000 rw-p 00000000 00:00 0\nRss: 256 kB\n"
        "13200000-13204000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        // An address gap, a larger reservation and a non-guard must not exclude buffers.
        "14000000-14200000 rw-p 00000000 00:00 0\nRss: 256 kB\n"
        "14fef000-15000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "15000000-15800000 rw-p 00000000 00:00 0\nRss: 512 kB\n"
        "15fff000-16000000 r--p 00000000 00:00 0\nRss: 4 kB\n"
        "16000000-16200000 rw-p 00000000 00:00 0\nRss: 256 kB\n"
        // Both guard and stack limits are inclusive. Large heaps remain eligible.
        "17ff0000-18000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "18000000-19000000 rw-p 00000000 00:00 0\nRss: 4096 kB\n"
        "1ffff000-20000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "20000000-24000000 rw-p 00000000 00:00 0\nRss: 8192 kB\n"
        "24000000-28000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        // The worker's own mapping stays excluded regardless of size.
        "30000000-32000000 rw-p 00000000 00:00 0\nRss: 512 kB\n"
        // Named allocators keep the 256 KiB floor, including directly after a guard.
        "3ffff000-40000000 ---p 00000000 00:00 0\nRss: 0 kB\n"
        "40000000-40040000 rw-p 00000000 00:00 0 [heap]\nRss: 256 kB\n"
        "41000000-41040000 rw-p 00000000 00:00 0 [anon:scudo:primary]\nRss: 256 kB\n"
        "42000000-42040000 rw-p 00000000 00:00 0 [anon:libc_malloc]\nRss: 256 kB\n"
        "43000000-43040000 rw-p 00000000 00:00 0 [anon:jemalloc]\nRss: 256 kB\n";
    FILE *stream = fmemopen(smaps, sizeof(smaps) - 1, "r");
    assert(stream);
    PageoutRange ranges[16];
    size_t count = collect_smaps_ranges(stream, ranges, 16, 0x30001000);
    fclose(stream);

    const uintptr_t expected[] = {
        0x14000000, 0x15000000, 0x16000000, 0x20000000,
        0x40000000, 0x41000000, 0x42000000, 0x43000000,
    };
    assert(count == sizeof(expected) / sizeof(expected[0]));
    for (size_t i = 0; i < count; ++i) {
        assert(ranges[i].start == expected[i]);
    }
}

static Advice advise_test_smaps(void) {
    char smaps[] =
        "10000000-10800000 rw-p 00000000 00:00 0\n"
        "Rss:                4096 kB\n"
        "10800000-11000000 rw-p 00000000 00:00 0\n"
        "Rss:                   0 kB\n"
        "12000000-12400000 rw-p 00000000 00:00 0 [heap]\n"
        "Rss:                2048 kB\n"
        "14000000-16000000 rw-p 00000000 00:00 0 [anon:stack_and_tls:42]\n"
        "Rss:                1024 kB\n"
        "16000000-18000000 rw-s 00000000 00:00 0 [anon:libc_malloc]\n"
        "Rss:                4096 kB\n"
        "18000000-1a000000 rw-p 00000000 00:00 0 /some/file\n"
        "Rss:                4096 kB\n"
        "1a000000-1c000000 rw-p 00000000 00:00 0 [anon:dalvik-main space]\n"
        "Rss:                4096 kB\n"
        "20000000-20200000 rw-p 00000000 00:00 0 [anon:scudo:primary]\n"
        "Rss:                1024 kB\n"
        "30000000-30800000 rw-p 00000000 00:00 0 [anon:libc_malloc]\n"
        "Rss:                3072 kB\n";
    FILE *stream = fmemopen(smaps, sizeof(smaps) - 1, "r");
    assert(stream);
    calls = 0;
    Advice result = advise_resident_smaps(stream, trim.generation);
    fclose(stream);
    return result;
}

static void test_advice(JavaVM *vm) {
    // Exercise the iterator without issuing real advice or starting an asynchronous trim.
    // Eligible VMAs (Rss >= 256 KiB):
    // 8 MiB anon + 4 MiB heap + 2 MiB scudo + 8 MiB malloc = 22 MiB.
    const uint64_t expected_attempted = UINT64_C(22) << 20;
    const uint64_t expected_resident = UINT64_C(10) << 20;
    trim.vm = vm;
    trim.hidden = true;
    Advice result = advise_test_smaps();
    assert(result.attempted == expected_attempted && result.advised == expected_attempted);
    assert(result.resident_bytes == expected_resident);
    failure = EAGAIN;
    result = advise_test_smaps();
    assert(result.errors == 1 && result.advised == (UINT64_C(14) << 20));
    failure = EINVAL;
    result = advise_test_smaps();
    assert(result.errors == 1 && result.attempted == PAGEOUT_SLICE && result.advised == 0);
    cancel = true;
    result = advise_test_smaps();
    assert(calls == 1 && result.advised == PAGEOUT_SLICE);
    result = advise_test_smaps();
    assert(!calls && !result.attempted);
    bamboo_game_trim_stop();
}

static void test_options(void) {
    const char *options[5] = {"-XX:+UseG1GC", NULL, NULL, NULL, "sentinel"};
    assert(bamboo_jvm_append_periodic_gc(options, 1, 4, "missing") == 1);
    FILE *file = fopen("release", "w");
    assert(file);
    fputs("JAVA_VERSION=\"1.8.0\"\n", file);
    fclose(file);
    assert(bamboo_jvm_append_periodic_gc(options, 1, 4, ".") == 1);
    file = fopen("release", "w");
    assert(file);
    fputs("JAVA_VERSION=\"17.0.19\"\n", file);
    fclose(file);
    assert(bamboo_jvm_append_periodic_gc(options, 1, 3, ".") == 1);
    assert(bamboo_jvm_append_periodic_gc(options, 1, 4, ".") == 4);
    assert(!strcmp(options[1], "-XX:G1PeriodicGCInterval=30000"));
    assert(!strcmp(options[4], "sentinel"));
    options[1] = "-XX:G1PeriodicGCInterval=0";
    assert(bamboo_jvm_append_periodic_gc(options, 2, 5, ".") == 2);
    options[1] = "-XX:-G1PeriodicGCInvokesConcurrent";
    assert(bamboo_jvm_append_periodic_gc(options, 2, 5, ".") == 2);
    options[0] = "-XX:+UseSerialGC";
    assert(bamboo_jvm_append_periodic_gc(options, 1, 4, ".") == 1);
    remove("release");
}

static void wait_idle(void) {
    pthread_mutex_lock(&trim.lock);
    while (trim.running) pthread_cond_wait(&trim.idle, &trim.lock);
    pthread_mutex_unlock(&trim.lock);
}

int main(void) {
    alarm(15);
    test_stack_guards();
    test_options();
    JavaVMOption options[] = {
        {"-XX:-UsePerfData", NULL}, {"-Xmx96m", NULL}, {"-XX:+UseG1GC", NULL},
        {"-Xcheck:jni", NULL}, {"-Djava.class.path=.", NULL}, {"-Xlog:gc", NULL},
    };
    JavaVMInitArgs args = {
        .version = JNI_VERSION_1_8,
        .nOptions = sizeof(options) / sizeof(options[0]),
        .options = options,
    };
    JavaVM *vm;
    JNIEnv *env;
    assert(JNI_CreateJavaVM(&vm, (void **)&env, &args) == JNI_OK);
    test_advice(vm);
    jclass cls = (*env)->FindClass(env, "TrimFinalizer");
    assert(cls);
    jmethodID prepare = (*env)->GetStaticMethodID(env, cls, "prepare", "()V");
    assert(prepare);
    (*env)->CallStaticVoidMethod(env, cls, prepare);
    assert(!(*env)->ExceptionCheck(env));

    bamboo_game_trim_start(vm, false);
    assert(!trim.running);
    bamboo_set_game_background(false);
    assert(!trim.running);
    bamboo_set_game_background(true);
    bamboo_set_game_background(false);
    wait_idle();
    assert(!trim.last_request_ms);
    bamboo_set_game_background(true);
    bamboo_set_game_background(false);
    bamboo_set_game_background(true);
    bamboo_set_game_background(true);
    wait_idle();
    assert(trim.last_request_ms > 0);
    assert(!current(trim.generation - 1));
    bamboo_set_game_background(false);
    bamboo_set_game_background(true);
    pthread_mutex_lock(&trim.lock);
    assert(trim.running);
    pthread_mutex_unlock(&trim.lock);
    bamboo_game_trim_stop();
    assert(!trim.running && !trim.vm);

    bamboo_set_game_background(true);
    assert(!trim.running);
    bamboo_game_trim_start(vm, false);
    wait_idle();
    assert(trim.last_request_ms > 0);
    bamboo_game_trim_stop();
    assert((*vm)->DestroyJavaVM(vm) == JNI_OK);
    puts("Game trim cancellation, lifecycle, paging and JVM options passed");
    return 0;
}
