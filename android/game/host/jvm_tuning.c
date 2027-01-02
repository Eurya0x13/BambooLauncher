#include "jvm_tuning.h"

#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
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

// Follow HotSpot's last-value rule. Leave malformed options for the VM to diagnose.
static uint64_t numeric_option(const char *const *options, size_t count, const char *prefix,
                               bool bytes) {
    const size_t length = strlen(prefix);
    for (size_t i = count; i > 0; --i) {
        if (strncmp(options[i - 1], prefix, length) != 0) continue;

        const char *value = options[i - 1] + length;
        if (*value < '0' || *value > '9') return 0;

        char *end;
        errno = 0;
        const uint64_t number = strtoull(value, &end, 10);
        if (errno) return 0;
        if (!*end) return number;
        if (!bytes || end[1]) return 0;

        unsigned shift;
        switch (*end) {
            case 'k':
            case 'K':
                shift = 10;
                break;
            case 'm':
            case 'M':
                shift = 20;
                break;
            case 'g':
            case 'G':
                shift = 30;
                break;
            default: return 0;
        }

        return number <= (UINT64_MAX >> shift) ? number << shift : 0;
    }

    return 0;
}

size_t bamboo_jvm_append_defaults(const char **options, size_t user_count,
                                  size_t count, size_t capacity, const BambooCpuPools *pools,
                                  BambooJvmTuning *storage) {
    const unsigned high = pools->split ? pools->high_count : pools->count;

    // Reserve capacity for the render and server threads independently of cluster size.
    const unsigned background = clamp_threads(pools->count > 2 ? pools->count - 2 : 2);

    // G1 requires ParallelGCThreads >= ConcGCThreads.
    const uint64_t concurrent = numeric_option(options, user_count, "-XX:ConcGCThreads=", false);
    unsigned parallel = clamp_threads(high);

    if (concurrent > parallel && concurrent <= UINT32_MAX) parallel = (unsigned)concurrent;

    snprintf(storage->parallel_gc, sizeof(storage->parallel_gc), "-XX:ParallelGCThreads=%u",
             parallel);
    snprintf(storage->background_threads, sizeof(storage->background_threads),
             "-Dmax.bg.threads=%u", background);
    const bool use_g1_defaults = !has_gc_choice(options, user_count);

    // A single user bound must keep the VM's matching default, even near the argument limit.
    const bool custom_ratio = has_option(options, user_count, "-XX:MinHeapFreeRatio") ||
                              has_option(options, user_count, "-XX:MaxHeapFreeRatio");

    // Let the VM size individually configured heaps. Otherwise even its own
    // default reservation can be smaller than the requested initial cache.
    const bool custom_heaps = has_option(options, user_count, "-XX:NonNMethodCodeHeapSize") ||
                              has_option(options, user_count, "-XX:ProfiledCodeHeapSize") ||
                              has_option(options, user_count, "-XX:NonProfiledCodeHeapSize");
    const uint64_t initial = numeric_option(options, user_count, "-XX:InitialCodeCacheSize=", true);
    const char *reservation = "-XX:ReservedCodeCacheSize=128m";

    if (initial > (128u << 20)) {
        snprintf(storage->reserved_cache, sizeof(storage->reserved_cache),
                 "-XX:ReservedCodeCacheSize=%" PRIu64, initial);
        reservation = storage->reserved_cache;
    }

    const char *const defaults[] = {
        use_g1_defaults ? "-XX:+UseG1GC" : NULL,
        use_g1_defaults ? "-XX:MaxGCPauseMillis=15" : NULL,
        use_g1_defaults ? storage->parallel_gc : NULL,
        use_g1_defaults ? "-XX:ConcGCThreads=1" : NULL,
        use_g1_defaults ? "-XX:InitiatingHeapOccupancyPercent=35" : NULL,
        use_g1_defaults ? "-XX:G1ReservePercent=15" : NULL,
        "-XX:SoftRefLRUPolicyMSPerMB=50",
        "-XX:CICompilerCount=2", custom_heaps ? NULL : reservation, storage->background_threads,
    };

    for (size_t i = 0; i < sizeof(defaults) / sizeof(defaults[0]) && count < capacity; ++i) {
        if (defaults[i] && !has_option(options, user_count, defaults[i]))
            options[count++] = defaults[i];
    }

    if (use_g1_defaults && !custom_ratio && count <= capacity && capacity - count >= 2) {
        options[count++] = "-XX:MinHeapFreeRatio=15";
        options[count++] = "-XX:MaxHeapFreeRatio=40";
    }
    return count;
}

// The installer, guest probes and embedded sessions do not use game tuning.
size_t bamboo_jvm_append_periodic_gc(const char **options, size_t count, size_t capacity,
                                     const char *home) {
    if (count > capacity || capacity - count < 3) return count;

    bool g1 = false;
    for (size_t i = 0; i < count; ++i) {
        if (strcmp(options[i], "-XX:+UseG1GC") == 0) g1 = true;
        if (strcmp(options[i], "-XX:-UseG1GC") == 0) g1 = false;
        if (strncmp(options[i], "-XX:G1PeriodicGC", sizeof("-XX:G1PeriodicGC") - 1) == 0 ||
            strcmp(options[i], "-XX:+G1PeriodicGCInvokesConcurrent") == 0 ||
            strcmp(options[i], "-XX:-G1PeriodicGCInvokesConcurrent") == 0) return count;
    }
    if (!g1) return count;

    char path[PATH_MAX];
    int len = snprintf(path, sizeof(path), "%s/release", home);
    if (len < 0 || (size_t)len >= sizeof(path)) return count;

    FILE *release = fopen(path, "r");
    if (!release) return count;
    unsigned major = 0;
    char line[256];
    while (fgets(line, sizeof(line), release)) {
        if (sscanf(line, "JAVA_VERSION=\"%u", &major) == 1) break;
    }
    fclose(release);

    if (major >= 12) {
        options[count++] = "-XX:G1PeriodicGCInterval=30000";
        options[count++] = "-XX:+G1PeriodicGCInvokesConcurrent";
        options[count++] = "-XX:G1PeriodicGCSystemLoadThreshold=0.5";
    }
    return count;
}
