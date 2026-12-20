#include "display_timeline.h"

#if BAMBOO_ANDROID_FILAMENT_PACING
#include "../probe/filament_pacing.h"
#endif
#if BAMBOO_ANDROID_FRAME_REPLAY
#include "../probe/replay_begin_frame.h"
#endif
#include <android/api-level.h>
#include <android/choreographer.h>
#if BAMBOO_ANDROID_DEADLINE_PACING
#include <android/looper.h>
#include <stdatomic.h>
#endif
#if BAMBOO_ANDROID_FRAME_TIMELINE
#include <android/trace.h>
#include <inttypes.h>
#include <stdio.h>
#endif
#include <dlfcn.h>
#include <pthread.h>
#include <string.h>
#include <time.h>

enum { DISPLAY_SNAPSHOTS = 2, SLOTS_PER_SNAPSHOT = BAMBOO_DISPLAY_SLOTS / DISPLAY_SNAPSHOTS };

typedef struct {
    size_t count;
    BambooDisplaySlot slots[SLOTS_PER_SNAPSHOT];
} DisplaySnapshot;

// The looper publishes complete snapshots. A renderer that races the publisher can fall back.
static struct {
    pthread_mutex_t lock;
    size_t next;
    DisplaySnapshot recent[DISPLAY_SNAPSHOTS];
} candidates = {.lock = PTHREAD_MUTEX_INITIALIZER};

// Only the looper accesses this state. API 33 symbols stay optional on API 29–32.
static struct {
    AChoreographer *instance;
    void (*post)(AChoreographer *, AChoreographer_vsyncCallback, void *);
    size_t (*count)(const AChoreographerFrameCallbackData *);
    int64_t (*id)(const AChoreographerFrameCallbackData *, size_t);
    int64_t (*deadline)(const AChoreographerFrameCallbackData *, size_t);
    int64_t (*expected)(const AChoreographerFrameCallbackData *, size_t);
#if BAMBOO_ANDROID_FRAME_REPLAY || BAMBOO_ANDROID_FILAMENT_PACING
    int64_t (*frame_time)(const AChoreographerFrameCallbackData *);
    size_t (*preferred)(const AChoreographerFrameCallbackData *);
#endif
    bool symbols_loaded, foreground, observing, pending;
} choreographer;

#if BAMBOO_ANDROID_DEADLINE_PACING
static pthread_mutex_t looper_lock = PTHREAD_MUTEX_INITIALIZER;
static ALooper *display_looper;
static atomic_bool requested;

void bamboo_request_display_timeline(bool needed) {
    if (atomic_load_explicit(&requested, memory_order_relaxed) == needed) return;
    atomic_store_explicit(&requested, needed, memory_order_release);

    if (pthread_mutex_lock(&looper_lock) == 0) {
        if (display_looper) ALooper_wake(display_looper);
        pthread_mutex_unlock(&looper_lock);
    }
}
#endif

int64_t bamboo_monotonic_ns(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) return -1;
    return (int64_t)now.tv_sec * INT64_C(1000000000) + now.tv_nsec;
}

size_t bamboo_display_slots(BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS]) {
    if (pthread_mutex_lock(&candidates.lock) != 0) return 0;

    size_t count = 0;
    for (size_t i = 0; i < DISPLAY_SNAPSHOTS; ++i) {
        const DisplaySnapshot *batch = &candidates.recent[i];
        memcpy(slots + count, batch->slots, batch->count * sizeof(slots[0]));
        count += batch->count;
    }

    pthread_mutex_unlock(&candidates.lock);

    return count;
}

static bool needs_callback(void) {
    if (!choreographer.foreground) return false;
#if BAMBOO_ANDROID_FRAME_REPLAY || BAMBOO_ANDROID_FILAMENT_PACING
    return true;
#else
#if BAMBOO_ANDROID_FRAME_TIMELINE
    if (ATrace_isEnabled()) return true;
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    return atomic_load_explicit(&requested, memory_order_acquire);
#else
    return false;
#endif
#endif
}

static void display_callback(const AChoreographerFrameCallbackData *data, void *unused) {
    (void)unused;
    choreographer.pending = false;
    if (!needs_callback()) return;

    const unsigned revision = bamboo_display_revision();
    const int64_t observed = bamboo_monotonic_ns();
    const size_t count = choreographer.count(data);
#if BAMBOO_ANDROID_FRAME_REPLAY
    if (choreographer.frame_time && choreographer.preferred) {
        const size_t preferred = choreographer.preferred(data);
        if (preferred < count) {
            bamboo_replay_publish_begin_frame((BambooReplayBeginFrame){
                .frame_time_ns = choreographer.frame_time(data), .observed_ns = observed,
                .deadline_ns = choreographer.deadline(data, preferred),
                .present_ns = choreographer.expected(data, preferred),
                .vsync_id = choreographer.id(data, preferred), .revision = revision,
            });
        }
    }
#endif
    DisplaySnapshot snapshot = {0};
#if BAMBOO_ANDROID_FILAMENT_PACING
    const size_t preferred_index = choreographer.preferred ? choreographer.preferred(data) : count;
    BambooDisplaySlot preferred_slot = {0};
#endif
#if BAMBOO_ANDROID_FRAME_TIMELINE
    const bool tracing = ATrace_isEnabled();
#endif
    for (size_t i = 0; i < count && snapshot.count < SLOTS_PER_SNAPSHOT; ++i) {
        const int64_t id = choreographer.id(data, i);
        const int64_t deadline = choreographer.deadline(data, i);
        const int64_t expected = choreographer.expected(data, i);

        if (id < 0 || deadline <= 0 || expected <= deadline) continue;

        snapshot.slots[snapshot.count++] = (BambooDisplaySlot){
            .observed_ns = observed, .deadline_ns = deadline, .present_ns = expected,
            .token = id, .revision = revision,
        };
#if BAMBOO_ANDROID_FILAMENT_PACING
        if (i == preferred_index) preferred_slot = snapshot.slots[snapshot.count - 1];
#endif
#if BAMBOO_ANDROID_FRAME_TIMELINE
        if (tracing) {
            char marker[128];
            snprintf(marker, sizeof(marker),
                     "BAMBOO_FVSYNC r=%u v=%" PRId64 " d=%" PRId64 " p=%" PRId64, revision, id,
                     deadline, expected);
            ATrace_beginSection(marker);
            ATrace_endSection();
        }
#endif
    }

    if (snapshot.count && revision == bamboo_display_revision()) {
#if BAMBOO_ANDROID_FILAMENT_PACING
        if (choreographer.frame_time && count <= SLOTS_PER_SNAPSHOT && preferred_index < count) {
            bamboo_filament_publish_timelines(choreographer.frame_time(data), preferred_slot,
                                             snapshot.slots, snapshot.count);
        }
#endif
        pthread_mutex_lock(&candidates.lock);
        candidates.recent[candidates.next] = snapshot;
        candidates.next = (candidates.next + 1) % DISPLAY_SNAPSHOTS;
        pthread_mutex_unlock(&candidates.lock);
    }

    bamboo_observe_display(true);
}

void bamboo_observe_display(bool foreground) {
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (pthread_mutex_lock(&looper_lock) == 0) {
        if (!display_looper) {
            ALooper *looper = ALooper_forThread();
            if (looper) {
                ALooper_acquire(looper);
                display_looper = looper;
            }
        }
        pthread_mutex_unlock(&looper_lock);
    }
#endif
    choreographer.foreground = foreground;
    const bool observing = needs_callback();
    if (!observing && choreographer.observing) {
#if BAMBOO_ANDROID_FRAME_REPLAY
        bamboo_replay_clear_begin_frame();
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
        bamboo_filament_clear_timelines();
#endif
        pthread_mutex_lock(&candidates.lock);
        memset(candidates.recent, 0, sizeof(candidates.recent));
        pthread_mutex_unlock(&candidates.lock);
    }

    choreographer.observing = observing;
    if (!observing || choreographer.pending) return;

    if (!choreographer.symbols_loaded) {
        choreographer.symbols_loaded = true;
        if (android_get_device_api_level() < 33) return;

        choreographer.post = dlsym(RTLD_DEFAULT, "AChoreographer_postVsyncCallback");
        choreographer.count = dlsym(RTLD_DEFAULT,
                                    "AChoreographerFrameCallbackData_getFrameTimelinesLength");
        choreographer.id = dlsym(RTLD_DEFAULT,
                                 "AChoreographerFrameCallbackData_getFrameTimelineVsyncId");
        choreographer.deadline = dlsym(RTLD_DEFAULT,
            "AChoreographerFrameCallbackData_getFrameTimelineDeadlineNanos");
        choreographer.expected = dlsym(RTLD_DEFAULT,
            "AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos");
#if BAMBOO_ANDROID_FRAME_REPLAY || BAMBOO_ANDROID_FILAMENT_PACING
        choreographer.frame_time = dlsym(RTLD_DEFAULT,
                                         "AChoreographerFrameCallbackData_getFrameTimeNanos");
        choreographer.preferred = dlsym(RTLD_DEFAULT,
            "AChoreographerFrameCallbackData_getPreferredFrameTimelineIndex");
#endif
    }

    if (!choreographer.instance && choreographer.post && choreographer.count && choreographer.id &&
        choreographer.deadline && choreographer.expected) {
        choreographer.instance = AChoreographer_getInstance();
    }

    if (choreographer.instance) {
        choreographer.pending = true;
        choreographer.post(choreographer.instance, display_callback, NULL);
    }
}

void bamboo_detach_display_timeline(void) {
    bamboo_observe_display(false);
    choreographer.instance = NULL;
    choreographer.pending = false;
    choreographer.observing = false;
    choreographer.foreground = false;
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (pthread_mutex_lock(&looper_lock) == 0) {
        ALooper *looper = display_looper;
        display_looper = NULL;
        pthread_mutex_unlock(&looper_lock);
        if (looper) ALooper_release(looper);
    }
#endif
}
