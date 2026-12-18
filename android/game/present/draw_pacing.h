#ifndef BAMBOO_DRAW_PACING_H
#define BAMBOO_DRAW_PACING_H

#include "frame_schedule.h"

#define BAMBOO_DRAW_GUARD_NS INT64_C(500000)

typedef struct {
    int64_t next_present_ns, last_target_ns, present_error_ns;
    uint64_t feedback_sequence;
} BambooDrawPacing;

typedef struct {
    BambooDisplaySlot slot;
    int64_t start_ns;
} BambooDrawPlan;

typedef struct {
    int64_t budget_ns, target_ns, actual_ns, gpu_tail_ns;
    uint64_t sequence;
} BambooDrawFeedback;

void bamboo_draw_note_present(BambooDrawPacing *state, BambooDrawFeedback feedback,
                              int64_t panel_ns);
bool bamboo_draw_wait(BambooDrawPacing *state, int64_t target_period_ns, int64_t panel_ns,
                      unsigned revision, int64_t budget_ns, BambooDrawPlan *plan, bool *waited);

static inline int64_t bamboo_draw_gpu_budget(int64_t previous, int64_t draw, int64_t swap,
                                             int64_t gpu) {
    const int64_t elapsed = (gpu > swap ? gpu : swap) - draw;
    if (draw <= 0 || gpu <= 0 || elapsed <= 0 || elapsed >= INT64_C(100000000)) return previous;
    return previous ? previous + (elapsed - previous) / 8 : elapsed;
}

#endif
