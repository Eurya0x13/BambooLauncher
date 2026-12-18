#ifndef BAMBOO_FPS_PACER_H
#define BAMBOO_FPS_PACER_H

#include "present_timing.h"

// Only integer multi-vblank schedules feed a cutoff back to the CPU clock.
typedef struct {
    int64_t deadline_ns, period_ns;
    unsigned revision, cap_millihz;
    int64_t advance_ns;
} BambooFpsSlot;

typedef struct {
    unsigned reported_cap_millihz, age, revision;
    int64_t next_deadline_ns, period_ns, last_wake_ns;
    BambooFpsSlot slot;
    bool pending, owned, vsync, deadline;
} BambooFpsPacer;

// A receipt belongs to one completed present on this render thread only.
void bamboo_fps_present(BambooFpsPacer *p, bool owned, bool vsync, bool deadline,
                        const BambooFpsSlot *slot);
int64_t bamboo_fps_plan(BambooFpsPacer *p, int fps, BambooDisplayTiming mode, int64_t now);

#endif
