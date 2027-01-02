#include "host/jvm_tuning.h"
#include "host/thread_sched.h"
#include "host/mods/thread_roles.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define LENGTH(a) (sizeof(a) / sizeof((a)[0]))

static unsigned bits(const cpu_set_t *mask) {
    unsigned result = 0;
    for (unsigned i = 0; i < 16; ++i) {
        if (CPU_ISSET(i, mask)) result |= 1u << i;
    }

    assert(__builtin_popcount(result) == CPU_COUNT(mask));
    return result;
}

static bool contains(const char *const *args, size_t count, const char *expected) {
    for (size_t i = 0; i < count; ++i) {
        if (strcmp(args[i], expected) == 0) return true;
    }

    return false;
}

static void check_pools(void) {
    static const struct {
        const char *name;
        unsigned frequencies[8];
        unsigned count, background, high, prime;
        const char *parallel, *workers;
    } cases[] = {
        {"4+4",       {1, 1, 1, 1, 2, 2, 2, 2}, 8, 0x0f, 0xf0, 0,    "4", "4"},
        {"4+3+1",     {1, 1, 1, 1, 2, 2, 2, 3}, 8, 0x0f, 0xf0, 0x80, "4", "4"},
        {"2+4+2",     {1, 1, 2, 2, 2, 2, 3, 3}, 8, 0x03, 0xfc, 0xc0, "4", "4"},
        {"2+5+1",     {1, 1, 2, 2, 2, 2, 2, 3}, 8, 0x03, 0xfc, 0x80, "4", "4"},
        {"3+4+1",     {1, 1, 1, 2, 2, 2, 2, 3}, 8, 0x07, 0xf8, 0x80, "4", "4"},
        {"4+2+2",     {1, 1, 1, 1, 2, 2, 3, 3}, 8, 0x0f, 0xf0, 0xc0, "4", "4"},
        {"6+2",       {1, 1, 1, 1, 1, 1, 2, 2}, 8, 0x3f, 0xc0, 0xc0, "2", "4"},
        {"uniform 8", {1, 1, 1, 1, 1, 1, 1, 1}, 8, 0,    0,    0,    "4", "4"},
        {"2 cores",   {1, 2},                   2, 0,    0,    0,    "2", "2"},
        {"4+2",       {1, 1, 1, 1, 2, 2},       6, 0x0f, 0x30, 0,    "2", "4"},
        {"2+2",       {1, 1, 2, 2},             4, 0x03, 0x0c, 0,    "2", "2"},
        {"3+1",       {1, 1, 1, 2},             4, 0,    0,    0,    "4", "2"},
        {"unknown",   {1, 0, 2, 2},             4, 0,    0,    0,    "4", "2"},
    };

    for (size_t i = 0; i < LENGTH(cases); ++i) {
        BambooCpu cpus[8];
        for (unsigned j = 0; j < cases[i].count; ++j) {
            cpus[cases[i].count - j - 1] = (BambooCpu){(int)j, cases[i].frequencies[j]};
        }

        const BambooCpuPools pools = bamboo_cpu_partition(cpus, cases[i].count);
        const unsigned all = (1u << cases[i].count) - 1;
        assert(bits(&pools.allowed) == all);
        assert(bits(&pools.background) == cases[i].background);
        assert(bits(&pools.high) == cases[i].high);
        assert(bits(&pools.prime) == cases[i].prime);
        assert(bits(&pools.non_prime) == (cases[i].prime ? all & ~cases[i].prime : 0));
        unsigned builders = cases[i].prime && cases[i].prime != cases[i].high
            ? all & ~cases[i].prime : all;

        if (cases[i].background && builders == all)
            builders &= ~(1u << (cases[i].count - 1));

        if (cases[i].high == 0xf0 && !cases[i].prime) builders = 0x3f;

        assert(bits(&pools.builders) == builders);
        assert(pools.split == (cases[i].background != 0));
        assert((bits(&pools.background) & bits(&pools.high)) == 0);
        const char *args[16] = {0};
        BambooJvmTuning storage;
        const size_t count = bamboo_jvm_append_defaults(args, 0, 0, LENGTH(args), &pools, &storage);
        char expected[48];

        snprintf(expected, sizeof(expected), "-XX:ParallelGCThreads=%s", cases[i].parallel);
        assert(contains(args, count, expected));
        snprintf(expected, sizeof(expected), "-Dmax.bg.threads=%s", cases[i].workers);
        assert(contains(args, count, expected));
        printf("CPU topology %s passed\n", cases[i].name);
    }

    BambooCpu mixed[] = {{0, 2}, {2, 1}, {4, 1}, {6, 2}, {7, 3}};
    const BambooCpuPools pools = bamboo_cpu_partition(mixed, LENGTH(mixed));
    assert(bits(&pools.background) == 0x14);
    assert(bits(&pools.high) == 0xc1);
    assert(bits(&pools.prime) == 0x80);
    assert(bits(&pools.non_prime) == 0x55);
}

static void check_mod_roles(void) {
    static const struct { const char *name; BambooThreadRole role; } cases[] = {
        {"Sodium Chunk", BAMBOO_THREAD_BUILDER},
        {"DH-Chunk Update", BAMBOO_THREAD_NORMAL}, {"DH-Render Loade", BAMBOO_THREAD_NORMAL},
        {"DH-LOD Builder ", BAMBOO_THREAD_BUILDER}, {"DH-Update Propa", BAMBOO_THREAD_OTHER},
        {"C2ME worker #1", BAMBOO_THREAD_BUILDER}, {"Chunky-Worker-1", BAMBOO_THREAD_BUILDER},
        {"DH-ClientTickTi", BAMBOO_THREAD_OTHER}, {"DH-GLBuffer Cle", BAMBOO_THREAD_OTHER},
        {"C2ME network", BAMBOO_THREAD_OTHER}, {"Sodium Monitor", BAMBOO_THREAD_OTHER},
        {"Chunky-Monitor", BAMBOO_THREAD_OTHER}, {"DH-Render Load", BAMBOO_THREAD_OTHER},
        {"DH-Chunk UpdateX", BAMBOO_THREAD_OTHER}, {"Unrelated", BAMBOO_THREAD_OTHER},
    };

    for (size_t i = 0; i < LENGTH(cases); ++i) {
        const char *name = cases[i].name;
        assert(bamboo_mod_thread_role(name) == cases[i].role);
        assert(bamboo_thread_role(name, false) == cases[i].role);
        assert(bamboo_thread_role(name, true) == BAMBOO_THREAD_RENDER);
    }

    assert(bamboo_mod_thread_role("Worker-Main-1") == BAMBOO_THREAD_OTHER);
    assert(bamboo_mod_thread_role("Chunk Renderer") == BAMBOO_THREAD_OTHER);
}

static void check_roles(void) {
    static const struct { const char *name; BambooThreadRole role; } expected[] = {
        {"C2 CompilerThre", BAMBOO_THREAD_COMPILER}, {"C1 CompilerThre", BAMBOO_THREAD_COMPILER},
        {"mali-cmar-backe", BAMBOO_THREAD_SUBMIT}, {"mali-utility-wo", BAMBOO_THREAD_NORMAL},
        {"dev.bambo:zfq0", BAMBOO_THREAD_SUBMIT}, {"dev.bamb:gdrv0", BAMBOO_THREAD_SUBMIT},
        {"dev.bamboo:gl0", BAMBOO_THREAD_SUBMIT}, {"zfq0", BAMBOO_THREAD_SUBMIT},
        {"dev.bamb:zcfq0", BAMBOO_THREAD_NORMAL}, {"dev.bamb:shlo0", BAMBOO_THREAD_NORMAL},
        {"dev.bambo:zcq0", BAMBOO_THREAD_WORKER}, {"dev.bam:disk$0", BAMBOO_THREAD_WORKER},
        {"o.launcher:game", BAMBOO_THREAD_OTHER}, {"gl_worker", BAMBOO_THREAD_OTHER},
        {"mali-cmar-back", BAMBOO_THREAD_OTHER}, {"Render thread", BAMBOO_THREAD_OTHER},
        {"Server thread", BAMBOO_THREAD_SERVER}, {"Worker-Main-1", BAMBOO_THREAD_BUILDER},
        {"IO-Worker-1", BAMBOO_THREAD_WORKER}, {"ForkJoinPool.co", BAMBOO_THREAD_OTHER},
        {"onPool-worker-3", BAMBOO_THREAD_OTHER},
        {"Chunk Renderer", BAMBOO_THREAD_BUILDER},
        {"Signal Catcher", BAMBOO_THREAD_OTHER}, {"hwuiTask0", BAMBOO_THREAD_OTHER},
        {"Sound engine", BAMBOO_THREAD_OTHER}, {"Netty Server IO", BAMBOO_THREAD_OTHER},
        {"Sweeper thread", BAMBOO_THREAD_WORKER},
        {"GC Thread#0", BAMBOO_THREAD_STW}, {"VM Thread", BAMBOO_THREAD_STW},
        {"G1 Main Marker", BAMBOO_THREAD_STW}, {"Safepoint Threa", BAMBOO_THREAD_STW},
        {"G1 Conc#0", BAMBOO_THREAD_CONCURRENT_GC}, {"G1 Refine#1", BAMBOO_THREAD_CONCURRENT_GC},
        {"G1 Service", BAMBOO_THREAD_CONCURRENT_GC},
        {"ZWorker#0", BAMBOO_THREAD_CONCURRENT_GC}, {"ZDirector", BAMBOO_THREAD_CONCURRENT_GC},
        {"ZDriver", BAMBOO_THREAD_CONCURRENT_GC},
        {"AudioTrack", BAMBOO_THREAD_EXEMPT}, {"RenderThread", BAMBOO_THREAD_EXEMPT},
        {"GPU completion", BAMBOO_THREAD_EXEMPT}, {"HWC release", BAMBOO_THREAD_EXEMPT},
        {"gw-guest-owner", BAMBOO_THREAD_EXEMPT}, {"Bamboo glibc ow", BAMBOO_THREAD_EXEMPT},
        {"binder:21068_1", BAMBOO_THREAD_EXEMPT}, {"mali-mem-purge", BAMBOO_THREAD_EXEMPT},
        {"AdrenoWorker", BAMBOO_THREAD_EXEMPT}, {"kgsl-3d0", BAMBOO_THREAD_EXEMPT},
        {"esx-worker", BAMBOO_THREAD_EXEMPT}, {"qgl_async", BAMBOO_THREAD_EXEMPT},
        {"gsl-driver", BAMBOO_THREAD_EXEMPT}, {"pvr_workqueue", BAMBOO_THREAD_EXEMPT},
        {"WSI swapchain q", BAMBOO_THREAD_EXEMPT},
    };

    for (size_t i = 0; i < LENGTH(expected); ++i) {
        assert(bamboo_thread_role(expected[i].name, false) == expected[i].role);
    }

    assert(bamboo_thread_role("BambooRender", true) == BAMBOO_THREAD_RENDER);
    assert(bamboo_thread_role("GC Thread#0", true) == BAMBOO_THREAD_STW);
}

static void check_jvm_defaults(void) {
    BambooCpuPools pools = {.count = 8, .background_count = 4, .high_count = 4, .split = true};
    BambooJvmTuning storage;
    const char *args[16] = {"-XX:MaxGCPauseMillis=70", "-XX:ConcGCThreads=2",
        "-XX:G1ReservePercent=20", "-XX:CICompilerCount=4", "-Dmax.bg.threads=3",
        "-XX:-UsePerfData"};
    size_t count = bamboo_jvm_append_defaults(args, 5, 6, LENGTH(args), &pools, &storage);

    assert(count == 13);
    assert(contains(args, count, "-XX:+UseG1GC"));
    assert(contains(args, count, "-XX:ReservedCodeCacheSize=128m"));
    assert(contains(args, count, "-XX:InitiatingHeapOccupancyPercent=35"));
    assert(contains(args, count, "-XX:MinHeapFreeRatio=15"));
    assert(contains(args, count, "-XX:MaxHeapFreeRatio=40"));
    assert(contains(args, count, "-XX:SoftRefLRUPolicyMSPerMB=50"));
    assert(!contains(args, count, "-XX:MaxGCPauseMillis=15"));
    assert(!contains(args, count, "-XX:ConcGCThreads=1"));
    assert(!contains(args, count, "-XX:G1ReservePercent=15"));
    assert(!contains(args, count, "-XX:CICompilerCount=2"));
    assert(!contains(args, count, "-Dmax.bg.threads=4"));

    const char *free_ratio[16] = {
        "-XX:MinHeapFreeRatio=25", "-XX:MaxHeapFreeRatio=60", "-XX:SoftRefLRUPolicyMSPerMB=100",
    };
    count = bamboo_jvm_append_defaults(free_ratio, 3, 3, LENGTH(free_ratio), &pools, &storage);
    assert(contains(free_ratio, count, "-XX:MinHeapFreeRatio=25"));
    assert(contains(free_ratio, count, "-XX:MaxHeapFreeRatio=60"));
    assert(contains(free_ratio, count, "-XX:SoftRefLRUPolicyMSPerMB=100"));
    assert(!contains(free_ratio, count, "-XX:MinHeapFreeRatio=15"));
    assert(!contains(free_ratio, count, "-XX:MaxHeapFreeRatio=40"));
    assert(!contains(free_ratio, count, "-XX:SoftRefLRUPolicyMSPerMB=50"));

    const char *lower[16] = {"-XX:MinHeapFreeRatio=50"};
    count = bamboo_jvm_append_defaults(lower, 1, 1, LENGTH(lower), &pools, &storage);
    assert(!contains(lower, count, "-XX:MaxHeapFreeRatio=40"));
    const char *upper[16] = {"-XX:MaxHeapFreeRatio=65"};
    count = bamboo_jvm_append_defaults(upper, 1, 1, LENGTH(upper), &pools, &storage);
    assert(!contains(upper, count, "-XX:MinHeapFreeRatio=15"));

    const char *collectors[] = {"-XX:+UseG1GC", "-XX:+UseZGC", "-XX:+UseShenandoahGC",
        "-XX:+UseSerialGC", "-XX:+UseParallelGC", "-XX:+UseEpsilonGC", "-XX:-UseG1GC"};

    for (size_t i = 0; i < LENGTH(collectors); ++i) {
        const char *explicit_gc[8] = {collectors[i], "-XX:ReservedCodeCacheSize=160m"};
        count = bamboo_jvm_append_defaults(explicit_gc, 2, 2, LENGTH(explicit_gc), &pools,
                                           &storage);
        assert(count == 5);
        assert(strcmp(explicit_gc[0], collectors[i]) == 0);
        assert(strcmp(explicit_gc[2], "-XX:SoftRefLRUPolicyMSPerMB=50") == 0);
        assert(strcmp(explicit_gc[3], "-XX:CICompilerCount=2") == 0);
        assert(strcmp(explicit_gc[4], "-Dmax.bg.threads=4") == 0);
    }

    const char *bounded[] = {"-Dmax.bg.threads.extra=7", "-XX:+UseZGC", NULL, "sentinel"};
    assert(bamboo_jvm_append_defaults(bounded, 2, 2, 3, &pools, &storage) == 3);
    assert(strcmp(bounded[3], "sentinel") == 0);
    assert(bamboo_jvm_append_defaults(bounded, 3, 3, 3, &pools, &storage) == 3);

    const char *custom[16] = {"-XX:ConcGCThreads=6", "-XX:InitialCodeCacheSize=150m"};
    count = bamboo_jvm_append_defaults(custom, 2, 2, LENGTH(custom), &pools, &storage);
    assert(contains(custom, count, "-XX:ParallelGCThreads=6"));
    assert(contains(custom, count, "-XX:ReservedCodeCacheSize=157286400"));
    const char *small[16] = {"-XX:InitialCodeCacheSize=150M", "-XX:InitialCodeCacheSize=65536k"};
    count = bamboo_jvm_append_defaults(small, 2, 2, LENGTH(small), &pools, &storage);
    assert(contains(small, count, "-XX:ReservedCodeCacheSize=128m"));
    const char *pinned[16] = {"-XX:InitialCodeCacheSize=150M", "-XX:ReservedCodeCacheSize=256m"};
    count = bamboo_jvm_append_defaults(pinned, 2, 2, LENGTH(pinned), &pools, &storage);
    assert(contains(pinned, count, "-XX:ReservedCodeCacheSize=256m"));
    assert(!contains(pinned, count, "-XX:ReservedCodeCacheSize=157286400"));
    const char *overrides[16] = {"-XX:ConcGCThreads=6", "-XX:ConcGCThreads=2",
        "-XX:ProfiledCodeHeapSize=96m"};
    count = bamboo_jvm_append_defaults(overrides, 3, 3, LENGTH(overrides), &pools, &storage);
    assert(contains(overrides, count, "-XX:ParallelGCThreads=4"));
    assert(!contains(overrides, count, "-XX:ReservedCodeCacheSize=128m"));
    const char *explicit_pools[16] = {"-XX:ConcGCThreads=6", "-XX:ParallelGCThreads=8"};
    count = bamboo_jvm_append_defaults(explicit_pools, 2, 2, LENGTH(explicit_pools), &pools,
                                       &storage);
    assert(contains(explicit_pools, count, "-XX:ParallelGCThreads=8"));
    assert(!contains(explicit_pools, count, "-XX:ParallelGCThreads=6"));
}

unsigned bamboo_adpf_frame_pressure(void) {
    return 0;
}

int main(void) {
    check_pools();
    check_roles();

    // Dynamic exclusions must not reclassify ordinary threads for the static policy.
    assert(bamboo_thread_role("Netty Local IO", false) == BAMBOO_THREAD_OTHER);
    assert(bamboo_thread_role("Unknown Mod", false) == BAMBOO_THREAD_OTHER);
    check_mod_roles();
    check_jvm_defaults();
    assert(unsetenv("BAMBOO_TEST_SCHED_SWITCH") == 0);
    assert(bamboo_game_switch("BAMBOO_TEST_SCHED_SWITCH", NULL, true));
    assert(!bamboo_game_switch("BAMBOO_TEST_SCHED_SWITCH", NULL, false));
    assert(setenv("BAMBOO_TEST_SCHED_SWITCH", "0", 1) == 0);
    assert(!bamboo_game_switch("BAMBOO_TEST_SCHED_SWITCH", NULL, true));
    assert(setenv("BAMBOO_TEST_SCHED_SWITCH", "1", 1) == 0);
    assert(bamboo_game_switch("BAMBOO_TEST_SCHED_SWITCH", NULL, false));
    puts("Thread scheduling and JVM options passed");
}
