#ifndef BAMBOO_FILAMENT_PACING_H
#define BAMBOO_FILAMENT_PACING_H

#include "frame_schedule.h"

typedef struct {
    int64_t last_frame_time_ns;
    int64_t next_frame_time_ns;
    int64_t last_present_ns;
    int64_t step_ns;
    unsigned revision;
    bool reanchor;
} BambooFilamentPacing;

typedef struct {
    int64_t frame_time_ns, observed_ns;
    int64_t preferred_deadline_ns, preferred_present_ns;
    int64_t planned_deadline_ns, planned_present_ns, planned_vsync_id;
    int64_t submitted_deadline_ns, submitted_present_ns, submitted_vsync_id;
    int64_t requested_ns;
    bool native_zero, fallback, retargeted, waited;
    bool tracing, native_ok, outer_ok;
} BambooFilamentFrame;

// Each arm owns zero-initialized state. A prepared frame authorizes one draw and swap.
// On failure, waited still reports whether the render thread entered the wait.
bool bamboo_filament_prepare_frame(BambooFilamentPacing *state, int64_t period_ns, int64_t panel_ns,
                                  unsigned revision, int64_t render_budget_ns, bool trace_wait,
                                  BambooFilamentFrame *frame);
bool bamboo_filament_finish_frame(BambooFilamentPacing *state, BambooFilamentFrame *frame);
void bamboo_filament_cancel_frame(void);
bool bamboo_filament_has_panel_timelines(int64_t panel_ns, unsigned revision);

// The NativeActivity looper supplies an entire callback and its original preferred slot.
void bamboo_filament_publish_timelines(int64_t frame_time_ns, BambooDisplaySlot preferred,
                                      const BambooDisplaySlot *slots, size_t count);
void bamboo_filament_clear_timelines(void);

// The real native swap uses these on the render thread.
BambooFilamentFrame *bamboo_filament_active_frame(void);
bool bamboo_filament_recheck_frame(void);

#endif
