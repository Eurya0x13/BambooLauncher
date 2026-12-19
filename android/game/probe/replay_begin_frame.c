#include "replay_begin_frame.h"

#include "display_timeline.h"
#include "host.h"

#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <pthread.h>

static const int64_t watchdog_ns = 250000000;

static struct {
    pthread_mutex_t lock;
    bool waiting;
    unsigned revision;
    int64_t last_frame_time_ns;
    int64_t cadence_threshold_ns;
    BambooReplayBeginFrame latest;
} gate = {.lock = PTHREAD_MUTEX_INITIALIZER};

static bool eligible(BambooReplayBeginFrame frame) {
    return frame.revision == gate.revision && frame.frame_time_ns > gate.last_frame_time_ns &&
       (!gate.last_frame_time_ns ||
           frame.frame_time_ns - gate.last_frame_time_ns > gate.cadence_threshold_ns);
}

void bamboo_replay_publish_begin_frame(BambooReplayBeginFrame frame) {
    if (frame.frame_time_ns <= 0 || frame.observed_ns <= 0 || frame.vsync_id < 0 ||
        frame.deadline_ns <= frame.observed_ns || frame.present_ns <= frame.deadline_ns) {
        return;
    }

    pthread_mutex_lock(&gate.lock);

    if (frame.revision != gate.latest.revision || frame.frame_time_ns > gate.latest.frame_time_ns) {
        // The next frame can still use a callback delivered while this frame was swapping.
        gate.latest = frame;
        if (gate.waiting && eligible(frame)) bamboo_wake_window_events();
    }

    pthread_mutex_unlock(&gate.lock);
}

void bamboo_replay_clear_begin_frame(void) {
    pthread_mutex_lock(&gate.lock);
    gate.latest = (BambooReplayBeginFrame){0};
    if (gate.waiting) bamboo_wake_window_events();

    pthread_mutex_unlock(&gate.lock);
}

bool bamboo_replay_wait_begin_frame(BambooReplayBeginState *state, int64_t target_period_ns,
                                    int64_t panel_period_ns, unsigned revision,
                                    BambooReplayBeginFrame *result) {
    GLFWwindow *window = glfwGetCurrentContext();
    const int64_t start_ns = bamboo_monotonic_ns();
    if (!window || start_ns < 0 || target_period_ns <= 0 || panel_period_ns <= 0) return false;

    const int64_t limit_ns = start_ns + watchdog_ns;
    bool accepted = false;
    pthread_mutex_lock(&gate.lock);
    gate.revision = revision;
    gate.last_frame_time_ns = state->revision == revision ? state->last_frame_time_ns : 0;

    // Chromium's cadence rule uses elapsed + vsync > requested + vsync / 2.
    gate.cadence_threshold_ns = target_period_ns - (panel_period_ns - panel_period_ns / 2);

    for (;;) {
        if (glfwWindowShouldClose(window) || !glfwGetWindowAttrib(window, GLFW_FOCUSED) ||
            bamboo_display_revision() != revision) {
            break;
        }

        const int64_t now_ns = bamboo_monotonic_ns();
        if (now_ns < 0 || now_ns >= limit_ns) break;

        const BambooReplayBeginFrame frame = gate.latest;
        if (eligible(frame) && frame.deadline_ns > now_ns) {
            *result = frame;
            state->revision = revision;
            state->last_frame_time_ns = frame.frame_time_ns;
            accepted = true;
            break;
        }

        gate.waiting = true;
        pthread_mutex_unlock(&gate.lock);
        glfwWaitEventsTimeout((double)(limit_ns - now_ns) / 1000000000.0);
        pthread_mutex_lock(&gate.lock);
    }

    gate.waiting = false;
    pthread_mutex_unlock(&gate.lock);

    return accepted;
}
