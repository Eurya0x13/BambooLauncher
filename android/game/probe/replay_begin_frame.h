#ifndef BAMBOO_REPLAY_BEGIN_FRAME_H
#define BAMBOO_REPLAY_BEGIN_FRAME_H

#include <stdbool.h>
#include <stdint.h>

typedef struct {
    int64_t last_frame_time_ns;
    unsigned revision;
} BambooReplayBeginState;

typedef struct {
    int64_t frame_time_ns;
    int64_t observed_ns;
    int64_t deadline_ns;
    int64_t present_ns;
    int64_t vsync_id;
    unsigned revision;
} BambooReplayBeginFrame;

// The render thread calls with its current window and one zero-initialized state per replay arm.
// A false return leaves the state and result untouched.
bool bamboo_replay_wait_begin_frame(BambooReplayBeginState *state, int64_t target_period_ns,
                                    int64_t panel_period_ns, unsigned revision,
                                    BambooReplayBeginFrame *result);

// Called by the NativeActivity looper for the platform-preferred timeline.
void bamboo_replay_publish_begin_frame(BambooReplayBeginFrame frame);
void bamboo_replay_clear_begin_frame(void);

#endif
