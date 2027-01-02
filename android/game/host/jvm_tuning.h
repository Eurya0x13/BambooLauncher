#ifndef BAMBOO_JVM_TUNING_H
#define BAMBOO_JVM_TUNING_H

#include "thread_sched.h"

typedef struct {
    char parallel_gc[48];
    char background_threads[32];
    char reserved_cache[48];
} BambooJvmTuning;

// Generated option strings remain in storage until JNI_CreateJavaVM returns.
size_t bamboo_jvm_append_defaults(const char **options, size_t user_count,
                                  size_t count, size_t capacity, const BambooCpuPools *pools,
                                  BambooJvmTuning *storage);

size_t bamboo_jvm_append_periodic_gc(const char **options, size_t count, size_t capacity,
                                     const char *home);

#endif
