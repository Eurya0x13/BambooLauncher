#include "jvm_tuning.h"

#include <stdio.h>
#include <string.h>

static unsigned clamp_threads(unsigned count) {
    if (count < 2) return 2;
    return count > 4 ? 4 : count;
}

static bool has_gc_choice(const char *const *options, size_t count) {
    const char *const selectors[] = {"UseG1GC", "UseZGC", "UseShenandoahGC", "UseSerialGC",
                                    "UseParallelGC", "UseEpsilonGC", "UseConcMarkSweepGC", "UseParallelOldGC"};
    for (size_t i = 0; i < count; ++i) {
        const char *arg = options[i];
        if (strncmp(arg, "-XX:+", 5) && strncmp(arg, "-XX:-", 5)) continue;
        for (size_t j = 0; j < sizeof(selectors) / sizeof(selectors[0]); ++j) {
            if (strcmp(arg + 5, selectors[j]) == 0) return true;
        }
    }
    return false;
}

static bool has_option(const char *const *options, size_t count, const char *value) {
    const size_t key_length = strcspn(value, "=");
    for (size_t i = 0; i < count; ++i) {
        if (strncmp(options[i], value, key_length) == 0 &&
            (options[i][key_length] == '=' || options[i][key_length] == 0)) return true;
    }
    return false;
}

size_t bamboo_jvm_append_defaults(const char **options, size_t user_count, size_t count, size_t capacity,
                                 const BambooCpuPools *pools, BambooJvmTuning *storage) {
    const unsigned high = pools->split ? pools->high_count : pools->count;
    const unsigned background = pools->split ? pools->background_count : pools->count / 2;
    snprintf(storage->parallel_gc, sizeof(storage->parallel_gc), "-XX:ParallelGCThreads=%u", clamp_threads(high));
    snprintf(storage->background_threads, sizeof(storage->background_threads), "-Dmax.bg.threads=%u",
             clamp_threads(background));
    const char *const defaults[] = {
        "-XX:+UseG1GC", "-XX:MaxGCPauseMillis=15", storage->parallel_gc, "-XX:ConcGCThreads=1",
        "-XX:InitiatingHeapOccupancyPercent=35", "-XX:G1ReservePercent=15",
        "-XX:CICompilerCount=2", "-XX:ReservedCodeCacheSize=128m", storage->background_threads,
    };
    const size_t first = has_gc_choice(options, user_count) ? 6 : 0;
    for (size_t i = first; i < sizeof(defaults) / sizeof(defaults[0]) && count < capacity; ++i) {
        if (!has_option(options, user_count, defaults[i])) options[count++] = defaults[i];
    }
    return count;
}
