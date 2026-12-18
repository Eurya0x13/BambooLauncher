#ifndef BAMBOO_FRAME_TIMELINE_H
#define BAMBOO_FRAME_TIMELINE_H

#include <stdbool.h>
#include <stdint.h>

typedef struct {
    uint64_t sequence;
} BambooFrameTrace;

#if BAMBOO_ANDROID_FRAME_TIMELINE
bool bamboo_frame_scope_begin(const char *name);
void bamboo_frame_scope_end(bool active);
// The renderer and the optional Minecraft probe both run on the game thread.
void bamboo_frame_set_work_sampler(void (*sample)(bool));
bool bamboo_host_swap_begin(unsigned generation, int interval);
void bamboo_host_pick_frame(unsigned generation, int accepted_swap_interval);
void bamboo_host_swap_end(bool active, unsigned generation, const char *result);

// The game render thread brackets one native EGL attempt. The caller saves the
// operation's EGL error immediately on failure and supplies it to end.
BambooFrameTrace bamboo_frame_begin(void *display, void *surface, unsigned generation);
void bamboo_frame_apply_verified_target(BambooFrameTrace trace);
// Pass an accepted presentation request and, when known, its matching deadline.
void bamboo_frame_target(BambooFrameTrace trace, int64_t desired_mono_ns, int64_t deadline_mono_ns);
void bamboo_frame_end(BambooFrameTrace trace, bool success, int egl_error);

#if BAMBOO_ANDROID_BALL_GAME
#include "draw_pacing.h"

typedef struct {
    int64_t target_ns, deadline_ns, requested_ns;
    bool applied;
} BambooBallPresentRequest;

void bamboo_frame_ball_draw_start(int64_t start_ns);
int64_t bamboo_frame_ball_render_budget(void);
// The caller brackets one GLFW swap with a request and then NULL.
void bamboo_frame_ball_set_present_request(BambooBallPresentRequest *request);
BambooDrawFeedback bamboo_frame_ball_present_feedback(void);
#endif

// Drop outstanding queries when retiring a Surface, before the next binding.
void bamboo_frame_detach(void);
#else
static inline bool bamboo_frame_scope_begin(const char *name) {
    (void)name;
    return false;
}

static inline void bamboo_frame_scope_end(bool active) {
    (void)active;
}

static inline bool bamboo_host_swap_begin(unsigned generation, int interval) {
    (void)generation;
    (void)interval;
    return false;
}

static inline void bamboo_host_swap_end(bool active, unsigned generation, const char *result) {
    (void)active;
    (void)generation;
    (void)result;
}

static inline BambooFrameTrace bamboo_frame_begin(void *display, void *surface,
                                                  unsigned generation) {
    (void)display;
    (void)surface;
    (void)generation;
    return (BambooFrameTrace){0};
}

static inline void bamboo_frame_end(BambooFrameTrace trace, bool success, int egl_error) {
    (void)trace;
    (void)success;
    (void)egl_error;
}

static inline void bamboo_frame_target(BambooFrameTrace trace, int64_t desired_mono_ns,
                                       int64_t deadline_mono_ns) {
    (void)trace;
    (void)desired_mono_ns;
    (void)deadline_mono_ns;
}

static inline void bamboo_frame_detach(void) {}
#endif

#endif
