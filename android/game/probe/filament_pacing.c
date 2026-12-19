/*
 * Timing policy adapted from Filament v1.81.0 FramePacer.
 * Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 * https://github.com/google/filament/blob/v1.81.0/filament/src/details/FramePacer.cpp
 *
 * This C adaptation uses one fresh Android callback per draw, an estimated
 * workload budget, and the actual EGL submit boundary. It does not use Filament's
 * renderer, GPU fence tracker, or optional extra frames.
 */
#include "filament_pacing.h"

#include "display_timeline.h"
#include "host.h"

#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <android/trace.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>

static const int64_t watchdog_ns = 250000000;
static const int64_t submit_guard_ns = 1000000;
static const int64_t phase_tolerance_ns = 100000;

typedef struct {
    int64_t frame_time_ns;
    BambooDisplaySlot preferred;
    size_t count;
    BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS];
} FrameTimelines;

typedef struct {
    BambooDisplaySlot slot;
    int64_t request_ns;
} PresentationTarget;

static struct {
    pthread_mutex_t lock;
    FrameTimelines latest;
    bool waiting;
} source = {.lock = PTHREAD_MUTEX_INITIALIZER};

static _Thread_local struct {
    BambooFilamentPacing state;
    BambooFilamentFrame frame;
    int64_t period_ns, panel_ns;
    bool active;
} pending;

void bamboo_filament_publish_timelines(int64_t frame_time_ns, BambooDisplaySlot preferred,
                                      const BambooDisplaySlot *slots, size_t count) {
    if (frame_time_ns <= 0 || preferred.observed_ns <= 0 ||
        preferred.deadline_ns <= frame_time_ns || preferred.present_ns <= preferred.deadline_ns ||
        !count || count > BAMBOO_DISPLAY_SLOTS)
        return;

    pthread_mutex_lock(&source.lock);

    if (preferred.revision != source.latest.preferred.revision ||
        frame_time_ns > source.latest.frame_time_ns) {
        source.latest.frame_time_ns = frame_time_ns;
        source.latest.preferred = preferred;
        source.latest.count = count;
        memcpy(source.latest.slots, slots, count * sizeof(*slots));
        if (source.waiting) bamboo_wake_window_events();
    }

    pthread_mutex_unlock(&source.lock);
}

void bamboo_filament_clear_timelines(void) {
    pthread_mutex_lock(&source.lock);
    source.latest.count = 0;
    source.latest.frame_time_ns = 0;
    if (source.waiting) bamboo_wake_window_events();

    pthread_mutex_unlock(&source.lock);
}

static int64_t measured_period(const FrameTimelines *timelines, int64_t panel_ns) {
    int64_t period = INT64_MAX;
    for (size_t i = 1; i < timelines->count; ++i) {
        const int64_t gap = timelines->slots[i].present_ns - timelines->slots[i - 1].present_ns;
        if (gap > 0 && gap >= panel_ns / 2 && gap < period) period = gap;
    }

    return period == INT64_MAX ? 0 : period;
}

static int64_t observed_period(const FrameTimelines *timelines, int64_t panel_ns) {
    const int64_t period = measured_period(timelines, panel_ns);
    return period > 0 ? period : panel_ns;
}

static int64_t target_step(int64_t requested, int64_t period) {
    if (requested <= period) return period;

    const int64_t multiple = (requested + period / 2) / period;
    const int64_t snapped = multiple * period;

    // Use Filament's 3% snap when it preserves the requested ceiling.
    return snapped >= requested && snapped - requested < snapped * 3 / 100 ? snapped : requested;
}

static bool fresh(const FrameTimelines *timelines, int64_t period, unsigned revision, int64_t now) {
    return timelines->count && timelines->preferred.revision == revision &&
       timelines->preferred.observed_ns <= now &&
        now - timelines->preferred.observed_ns <= 2 * period;
}

static bool has_live_timeline(const FrameTimelines *timelines, int64_t now) {
    for (size_t i = 0; i < timelines->count; ++i) {
        if (timelines->slots[i].deadline_ns > now) return true;
    }

    return false;
}

bool bamboo_filament_has_panel_timelines(int64_t panel_ns, unsigned revision) {
    pthread_mutex_lock(&source.lock);
    const FrameTimelines *timelines = &source.latest;
    const int64_t period = measured_period(timelines, panel_ns);
    const int64_t now = bamboo_monotonic_ns();
    const bool valid = period > 0 && llabs(period - panel_ns) <= panel_ns * 3 / 100 &&
                       fresh(timelines, period, revision, now) && has_live_timeline(timelines, now);

    pthread_mutex_unlock(&source.lock);

    return valid;
}

static PresentationTarget choose_target(const FrameTimelines *timelines, int64_t period,
                                        int64_t step, int64_t last_present, int64_t projection,
                                        int64_t now, int64_t render_budget) {
    PresentationTarget target = {0};
    int64_t closest = INT64_MAX;
    const int64_t preferred = timelines->preferred.present_ns;

    // At one frame per display beat, a late frame must not move the rest of the queue one beat
    // ahead.
    const int64_t extra_lead = step - period <= phase_tolerance_ns ? 0 : 2 * period;

    for (size_t i = 0; i < timelines->count; ++i) {
        const BambooDisplaySlot slot = timelines->slots[i];
        const int64_t lead = slot.deadline_ns - now;
        const int64_t gap = slot.present_ns - last_present;

        if (lead <= submit_guard_ns || lead - submit_guard_ns < render_budget ||
            slot.present_ns - preferred > extra_lead ||
            (last_present && (gap <= 0 || gap < step - phase_tolerance_ns))) continue;

        const int64_t distance = llabs(slot.present_ns - projection);
        if (distance >= closest) continue;

        const int64_t previous = i ? timelines->slots[i - 1].present_ns : slot.present_ns - period;
        const int64_t request = previous + (slot.present_ns - previous) / 2;
        if (previous <= 0 || request <= previous || request >= slot.present_ns) continue;

        target = (PresentationTarget){.slot = slot, .request_ns = request};
        closest = distance;
    }

    return target;
}

static bool prepare_from_latest(const FrameTimelines *timelines, BambooFilamentPacing state,
                                int64_t requested, int64_t panel_ns, unsigned revision,
                                int64_t now, int64_t render_budget) {
    const int64_t period = observed_period(timelines, panel_ns);
    if (!fresh(timelines, period, revision, now) || !has_live_timeline(timelines, now))
        return false;

    if (state.revision != revision) state = (BambooFilamentPacing){.revision = revision};

    const int64_t base = timelines->frame_time_ns;
    if (base <= state.last_frame_time_ns) return false;

    const int64_t step = target_step(requested, period);
    int64_t next = state.next_frame_time_ns;
    const bool reset = !next || llabs(step - state.step_ns) > phase_tolerance_ns ||
                       base - next >= step - phase_tolerance_ns || next - base >= 2 * step;

    if (reset) next = base;

    // Pick the closest live tick and discard overdue ticks after an overrun.
    if (llabs(base + period - next) < llabs(base - next)) return false;

    const BambooDisplaySlot preferred = timelines->preferred;
    int64_t projection = preferred.present_ns;

    if (!reset && !state.reanchor && state.last_present_ns >= base) {
        const int64_t relative = state.last_present_ns + step;
        if (relative - projection <= 2 * period) projection = relative;
    }

    const PresentationTarget plan = choose_target(timelines, period, step, state.last_present_ns,
                                                   projection, now, render_budget);
    pending.state = state;
    pending.state.last_frame_time_ns = base;
    pending.state.next_frame_time_ns = next + step;
    pending.state.step_ns = step;
    pending.frame = (BambooFilamentFrame){
        .frame_time_ns = base, .observed_ns = preferred.observed_ns,
            .preferred_deadline_ns = preferred.deadline_ns,
            .preferred_present_ns = preferred.present_ns,
            .planned_deadline_ns = plan.slot.deadline_ns,
            .planned_present_ns = plan.slot.present_ns,
            .planned_vsync_id = plan.request_ns ? plan.slot.token : -1, .submitted_vsync_id = -1,
    };

    return true;
}

bool bamboo_filament_prepare_frame(BambooFilamentPacing *state, int64_t period_ns, int64_t panel_ns,
                                  unsigned revision, int64_t render_budget_ns, bool trace_wait,
                                  BambooFilamentFrame *frame) {
    frame->waited = false;
    GLFWwindow *window = glfwGetCurrentContext();
    const int64_t start = bamboo_monotonic_ns();

    if (!window || pending.active || start < 0 || period_ns <= 0 || panel_ns <= 0 ||
        render_budget_ns < 0)
        return false;

    const int64_t limit = start + watchdog_ns;
    bool ready = false, waited = false;

    pthread_mutex_lock(&source.lock);

    while (!glfwWindowShouldClose(window) && glfwGetWindowAttrib(window, GLFW_FOCUSED) &&
           bamboo_display_revision() == revision) {
        const int64_t now = bamboo_monotonic_ns();
        if (now < 0 || now >= limit) break;
        if (prepare_from_latest(&source.latest, *state, period_ns, panel_ns, revision, now,
                                render_budget_ns)) {
            ready = true;
            break;
        }

        source.waiting = true;
        pthread_mutex_unlock(&source.lock);
        if (!waited && trace_wait) ATrace_beginSection("BFR filament wait");

        waited = true;
        glfwWaitEventsTimeout((double)(limit - now) / 1000000000.0);
        pthread_mutex_lock(&source.lock);
    }

    source.waiting = false;
    pthread_mutex_unlock(&source.lock);

    if (waited && trace_wait) ATrace_endSection();
    if (!ready) {
        frame->waited = waited;
        return false;
    }

    pending.active = true;
    pending.period_ns = period_ns;
    pending.panel_ns = panel_ns;
    pending.frame.tracing = trace_wait;
    pending.frame.waited = waited;
    *frame = pending.frame;

    return true;
}

BambooFilamentFrame *bamboo_filament_active_frame(void) {
    return pending.active ? &pending.frame : NULL;
}

void bamboo_filament_cancel_frame(void) {
    pending.active = false;
}

bool bamboo_filament_recheck_frame(void) {
    if (!pending.active || bamboo_display_revision() != pending.state.revision) return false;

    PresentationTarget target = {0};
    BambooFilamentFrame *frame = &pending.frame;

    // At swap time, a racing callback is a reason to submit immediately.
    if (pthread_mutex_trylock(&source.lock) == 0) {
        const int64_t now = bamboo_monotonic_ns();
        const FrameTimelines *timelines = &source.latest;
        const int64_t period = observed_period(timelines, pending.panel_ns);

        if (fresh(timelines, period, pending.state.revision, now)) {
            const int64_t step = target_step(pending.period_ns, period);
            const int64_t projection = frame->planned_present_ns ? frame->planned_present_ns
                                                                 : timelines->preferred.present_ns;
            target = choose_target(timelines, period, step, pending.state.last_present_ns,
                                   projection, now, 0);
        }

        pthread_mutex_unlock(&source.lock);
    }

    // Write an explicit current timestamp on every fallback. Android's native
    // window can retain a previously requested timestamp across buffer swaps.
    if (!target.request_ns) {
        frame->requested_ns = bamboo_monotonic_ns();
        if (frame->requested_ns <= 0) return false;

        frame->fallback = true;
        return true;
    }

    frame->submitted_deadline_ns = target.slot.deadline_ns;
    frame->submitted_present_ns = target.slot.present_ns;
    frame->submitted_vsync_id = target.slot.token;
    frame->requested_ns = target.request_ns;
    frame->retargeted = frame->submitted_present_ns != frame->planned_present_ns;

    return true;
}

bool bamboo_filament_finish_frame(BambooFilamentPacing *state, BambooFilamentFrame *frame) {
    if (!pending.active) return false;

    pending.active = false;
    *frame = pending.frame;

    if (!frame->native_zero || !frame->requested_ns || !frame->native_ok || !frame->outer_ok)
        return false;

    *state = pending.state;
    state->reanchor = frame->fallback || frame->retargeted;
    if (!frame->fallback) state->last_present_ns = frame->submitted_present_ns;

    return true;
}
