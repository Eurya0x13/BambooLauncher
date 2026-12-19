#ifndef BAMBOO_GAME_THREAD_SCHED_H
#define BAMBOO_GAME_THREAD_SCHED_H

#include <sched.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

#define BAMBOO_ADPF_MAX_THREADS 32

typedef struct {
    int id;
    unsigned capacity;
} BambooCpu;

typedef struct {
    cpu_set_t allowed, background, high, prime, non_prime, builders;
    unsigned count, background_count, high_count;
    bool split;
} BambooCpuPools;

typedef enum {
    BAMBOO_THREAD_OTHER,
    BAMBOO_THREAD_RENDER,
    BAMBOO_THREAD_SUBMIT,
    BAMBOO_THREAD_SERVER,
    BAMBOO_THREAD_NORMAL,
    BAMBOO_THREAD_COMPILER,
    BAMBOO_THREAD_CONCURRENT_GC,
    BAMBOO_THREAD_WORKER,
    BAMBOO_THREAD_BUILDER,
    BAMBOO_THREAD_STW,
    BAMBOO_THREAD_EXEMPT,
} BambooThreadRole;

BambooCpuPools bamboo_cpu_partition(BambooCpu *cpus, size_t count);
const BambooCpuPools *bamboo_cpu_pools(void);
BambooThreadRole bamboo_thread_role(const char *name, bool actual_render_tid);
bool bamboo_game_switch(const char *environment, const char *property, bool fallback);

// The ADPF owner serializes start and stop. Snapshot readers never scan /proc.
bool bamboo_thread_sched_start(pid_t render_tid);
void bamboo_thread_sched_scene(unsigned scene);
void bamboo_thread_sched_thermal(int status);
void bamboo_thread_sched_stop(void);
unsigned bamboo_thread_sched_revision(void);
size_t bamboo_thread_sched_submitters(pid_t *tids, size_t capacity);

#endif
