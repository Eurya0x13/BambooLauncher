#ifndef BAMBOO_FRAME_SCHEDULE_H
#define BAMBOO_FRAME_SCHEDULE_H

#include "present_timing.h"
#include <stdbool.h>
#include <stddef.h>

typedef struct {
    int64_t observed_ns;
    int64_t deadline_ns;
    int64_t period_ns;
    int64_t latency_ns;
    unsigned revision;
} BambooCompositionForecast;

typedef struct {
    int64_t observed_ns;
    int64_t deadline_ns;
    int64_t present_ns;
    int64_t token;
    unsigned revision;
} BambooDisplaySlot;

typedef struct {
    unsigned generation;
    unsigned binding;
} BambooFrameSurface;

typedef enum {
    BAMBOO_PLAN_NONE,
    BAMBOO_PLAN_NO_CONTEXT,
    BAMBOO_PLAN_VSYNC,
    BAMBOO_PLAN_NO_FORECAST,
    BAMBOO_PLAN_MODE_CHANGED,
    BAMBOO_PLAN_NO_SLOT,
    BAMBOO_PLAN_SELECTED,
    BAMBOO_PLAN_SURFACE_CHANGED,
    BAMBOO_PLAN_FORECAST_CHANGED,
    BAMBOO_PLAN_TOO_LATE,
    BAMBOO_PLAN_VERIFIED,
    BAMBOO_PLAN_CADENCE_UNSUPPORTED,
} BambooFramePlanResult;

typedef struct {
    BambooFrameSurface surface;
    unsigned revision;
    unsigned target_millihz;
    unsigned vblanks;
    int64_t last_present_ns;
    int64_t cadence_error_ns;
    int64_t selected_error_ns;
    BambooDisplaySlot slot;
    int64_t cutoff_ns;
    int64_t guard_ns;
    int64_t panel_ns;
    BambooFramePlanResult pending;
    bool automatic_timestamp;
} BambooFrameSchedule;

#define BAMBOO_FRAME_RATE_UNKNOWN UINT32_MAX

// A known zero ceiling selects the display cadence. UNKNOWN means no handoff.
// The optional EGL forecast cross-checks the Android deadlines in QA builds.
BambooFramePlanResult bamboo_frame_schedule_choose(
    BambooFrameSchedule *state, BambooFrameSurface surface, BambooDisplayTiming mode,
    int vsync, unsigned ceiling_millihz, int64_t now, int64_t guard_ns, const BambooCompositionForecast *forecast,
    const BambooDisplaySlot *slots, size_t count);
BambooFramePlanResult bamboo_frame_schedule_verify(
    BambooFrameSchedule *state, BambooFrameSurface surface, unsigned revision,
    int64_t now, const BambooCompositionForecast *forecast);
void bamboo_frame_schedule_finish(BambooFrameSchedule *state, bool submitted);
const char *bamboo_frame_plan_name(BambooFramePlanResult stage);

#endif
