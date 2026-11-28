#ifndef BAMBOO_EVENT_WAIT_H
#define BAMBOO_EVENT_WAIT_H

#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct {
    pthread_cond_t changed;
    bool initialized;
    atomic_bool pending;
    int64_t wake_delay_ns;
} BambooEventWait;

// Use the input queue's mutex for both calls. Waiting releases it while asleep
// and during the final deadline check, and returns with it held.
void bamboo_event_wake(BambooEventWait *wait);
int bamboo_event_wait(BambooEventWait *wait, pthread_mutex_t *lock,
                      int64_t deadline_ns, bool frame_timeout);

#endif
