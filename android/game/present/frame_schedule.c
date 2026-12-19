#include "frame_schedule.h"

#include <stdlib.h>

static bool same_surface(BambooFrameSurface a, BambooFrameSurface b) {
    return a.generation == b.generation && a.binding == b.binding;
}

static int64_t tolerance(int64_t panel_ns) {
    return panel_ns < INT64_C(8000000) ? panel_ns / 8 : INT64_C(1000000);
}

static bool compatible(BambooCompositionForecast forecast, unsigned revision, int64_t panel_ns) {
    return forecast.revision == revision && forecast.period_ns > 0 &&
           llabs(forecast.period_ns - panel_ns) <= tolerance(panel_ns);
}

// Align the Choreographer candidate with the grid from a real EGL binding.
// A forecast cannot establish a deadline or token for an actual buffer.
static int64_t cutoff_for(BambooDisplaySlot slot, BambooCompositionForecast forecast,
                          int64_t slack) {
    if (forecast.deadline_ns <= 0 || forecast.latency_ns <= 0 ||
        forecast.deadline_ns > INT64_MAX - forecast.latency_ns ||
        slot.deadline_ns <= 0 || slot.present_ns <= slot.deadline_ns) {
        return 0;
    }

    const int64_t delta = slot.present_ns - forecast.deadline_ns - forecast.latency_ns;
    if (delta < -slack) {
        return 0;
    }

    const int64_t period = forecast.period_ns;
    int64_t error = delta % period;

    if (error > period / 2) {
        error -= period;
    }

    if (llabs(error) > slack) {
        return 0;
    }

    // error is the difference between candidate time and projected EGL time.
    const int64_t from_latency = slot.present_ns - forecast.latency_ns;
    if (error < 0 && from_latency > INT64_MAX + error) {
        return 0;
    }

    const int64_t deadline = from_latency - error;
    if (deadline <= 0 || llabs(slot.deadline_ns - deadline) > slack) {
        return 0;
    }

    return deadline < slot.deadline_ns ? deadline : slot.deadline_ns;
}

// Choreographer publishes an ordered batch of alternative timelines. Never
// measure across callbacks (their candidates overlap) or use a stale mode.
static int64_t panel_period(const BambooDisplaySlot *slots, size_t count, unsigned revision,
                            int64_t now, int64_t nominal, int64_t previous) {
    int64_t latest = 0;
    int64_t period = previous > 0 ? previous : nominal;

    for (size_t i = 1; i < count; ++i) {
        const BambooDisplaySlot a = slots[i - 1], b = slots[i];
        if (a.revision != revision || b.revision != revision || a.token < 0 || b.token < 0 ||
            a.observed_ns != b.observed_ns || b.observed_ns <= latest || b.observed_ns > now ||
            now - b.observed_ns > 2 * nominal || a.deadline_ns <= 0 ||
            b.deadline_ns <= a.deadline_ns || a.present_ns <= a.deadline_ns ||
            b.present_ns <= b.deadline_ns)
            continue;

        const int64_t delta = b.present_ns - a.present_ns;
        if (llabs(delta - nominal) > nominal / 10) continue;

        latest = b.observed_ns;
        period = delta;
    }

    return period;
}

BambooFramePlanResult bamboo_frame_schedule_choose(
    BambooFrameSchedule *state, BambooFrameSurface surface, BambooDisplayTiming mode,
    int vsync, unsigned ceiling_millihz, int64_t now, int64_t guard_ns,
        const BambooCompositionForecast *forecast,
    const BambooDisplaySlot *slots, size_t count) {
    state->pending = BAMBOO_PLAN_NONE;

    if (vsync != 1) {
        *state = (BambooFrameSchedule){0};
        return BAMBOO_PLAN_VSYNC;
    }

    if (!same_surface(state->surface, surface) || state->revision != mode.revision ||
        state->target_millihz != ceiling_millihz) {
        *state = (BambooFrameSchedule){
            .surface = surface, .revision = mode.revision, .target_millihz = ceiling_millihz,
        };
    }

    if (ceiling_millihz == BAMBOO_FRAME_RATE_UNKNOWN || now <= 0 || guard_ns < 0 ||
        mode.physical_millihz <= 0) {
        return BAMBOO_PLAN_NO_CONTEXT;
    }

    const BambooPresentTiming cadence = bamboo_deadline_timing(mode, ceiling_millihz);
    if (!cadence.period_ns) return BAMBOO_PLAN_CADENCE_UNSUPPORTED;

    state->vblanks = cadence.vblanks;
    const int64_t nominal = INT64_C(1000000000000) / mode.physical_millihz;
    const int64_t panel = forecast || !ceiling_millihz ? nominal
        : panel_period(slots, count, mode.revision, now, nominal, state->panel_ns);

    // A prior swap can supply the EGL grid for one frame plus one refresh.
    // The chosen slot still needs a recent callback and fresh EGL verification.
    const uint64_t max_forecast_age = cadence.period_ns + (uint64_t)panel;

    if (forecast && (forecast->observed_ns <= 0 || forecast->observed_ns > now ||
                     (uint64_t)(now - forecast->observed_ns) > max_forecast_age)) {
        return BAMBOO_PLAN_NO_FORECAST;
    }

    if (forecast && !compatible(*forecast, mode.revision, panel)) {
        return BAMBOO_PLAN_MODE_CHANGED;
    }

    const int64_t slack = tolerance(panel);
    const bool single = !forecast && !ceiling_millihz && cadence.vblanks == 1;
    const bool fractional = cadence.vblanks == 0;
    const int64_t refresh = forecast ? forecast->period_ns : panel;

    // Keep the requested ratio (e.g. four refreshes per three frames) on
    // non-nominal panels. The CPU and the EGL timestamp share this period.
    const int64_t target_period = fractional
        ? (int64_t)cadence.period_ns + (refresh - nominal) * mode.physical_millihz / ceiling_millihz
        : refresh * cadence.vblanks;
    const int64_t min_gap = fractional ? (target_period / panel) * panel : target_period;
    const int64_t desired_gap = target_period + state->cadence_error_ns;
    int64_t best_distance = INT64_MAX;
    int64_t first_ready = INT64_MAX;

    for (size_t i = 0; i < count; ++i) {
        const BambooDisplaySlot slot = slots[i];
        if (slot.revision != mode.revision || slot.token < 0 || slot.observed_ns <= 0 ||
            slot.observed_ns > now || now - slot.observed_ns > 2 * panel ||
            slot.deadline_ns <= 0 || slot.present_ns <= slot.deadline_ns) {
            continue;
        }

        // In the live path the game owns its clock. Bound composition queue depth
        // without rejecting the very next target slot of a multi-refresh cadence
        // (e.g. 60 FPS on 120 Hz) when a fast frame finishes >1 refresh early,
        // and without penalizing panels whose compositor pipeline exceeds 1 refresh.
        const int64_t pipeline = slot.present_ns - slot.deadline_ns;
        const int64_t extra_pipeline = pipeline > panel ? pipeline - panel : 0;
        int64_t horizon = 2 * panel;

        if (state->last_present_ns > 0 && target_period > panel) {
            horizon = target_period + panel;
        }

        if (!forecast && slot.present_ns - extra_pipeline - now > horizon) {
            continue;
        }

        const int64_t cutoff = forecast ? cutoff_for(slot, *forecast, slack) : slot.deadline_ns;
        if (cutoff < now || cutoff - now < guard_ns) {
            continue;
        }

        if (slot.present_ns < first_ready) first_ready = slot.present_ns;

        int64_t error = 0;
        if (!single && state->last_present_ns > 0) {
            const int64_t gap = slot.present_ns - state->last_present_ns;
            if (gap <= slack || gap < min_gap - slack) {
                continue;
            }

            if (fractional) error = desired_gap - gap;
        }

        const int64_t distance = llabs(error);

        // If the intended refresh was missed, let EGL submit immediately.
        // Moving the target farther out here would add BufferQueue latency.
        if (fractional && distance > panel / 2 + slack) continue;

        const bool fresher = slot.observed_ns > state->slot.observed_ns ||
            (slot.observed_ns == state->slot.observed_ns && slot.token < state->slot.token);
        const bool earlier = slot.present_ns < state->slot.present_ns ||
            (slot.present_ns == state->slot.present_ns && fresher);

        if (state->pending != BAMBOO_PLAN_SELECTED || distance < best_distance ||
            (distance == best_distance && earlier)) {
            state->pending = BAMBOO_PLAN_SELECTED;
            state->slot = slot;
            state->cutoff_ns = cutoff;
            state->panel_ns = panel;
            state->period_ns = target_period;
            state->guard_ns = guard_ns;
            state->selected_error_ns = error;
            best_distance = distance;
        }
    }

    if (state->pending != BAMBOO_PLAN_SELECTED) return BAMBOO_PLAN_NO_SLOT;
    if (single) {
        // Keep the earliest frame on automatic timing. Only separate two
        // submissions competing for that same open slot. Never build up a
        // chain of future timestamps from a previously deferred frame.
        const bool collision = state->automatic_timestamp && state->last_present_ns > 0 &&
            llabs(first_ready - state->last_present_ns) <= slack;
        state->automatic_timestamp = true;
        if (!collision) return state->pending;

        const BambooDisplaySlot first = state->slot;
        for (size_t i = 0; i < count; ++i) {
            const BambooDisplaySlot next = slots[i];
            if (next.revision != mode.revision || next.observed_ns != first.observed_ns ||
                next.token < 0 || next.token == first.token ||
                next.present_ns <= next.deadline_ns || next.deadline_ns <= first.deadline_ns ||
                llabs(next.deadline_ns - first.deadline_ns - panel) > slack ||
                llabs(next.present_ns - first.present_ns - panel) > slack ||
                next.present_ns - panel / 2 - now > 2 * panel)
                continue;

            // Verify against the FIRST cutoff. Once it passes, an automatic
            // submission already targets the next refresh.
            state->slot = next;
            state->automatic_timestamp = false;
            break;
        }

        return state->pending;
    }

    // For the first reachable refresh, keep normal compositor queue behavior.
    state->automatic_timestamp = fractional && state->slot.present_ns - first_ready < panel / 2;

    return state->pending;
}

BambooFramePlanResult bamboo_frame_schedule_verify(
    BambooFrameSchedule *state, BambooFrameSurface surface, unsigned revision,
    int64_t now, const BambooCompositionForecast *forecast) {
    if (state->pending != BAMBOO_PLAN_SELECTED) {
        return BAMBOO_PLAN_NONE;
    }

    state->pending = BAMBOO_PLAN_NONE;

    if (!same_surface(state->surface, surface)) {
        return BAMBOO_PLAN_SURFACE_CHANGED;
    }

    if (revision != state->revision) {
        return BAMBOO_PLAN_MODE_CHANGED;
    }

    if (now <= 0 || (forecast && (forecast->observed_ns > now ||
                                  forecast->observed_ns < state->slot.observed_ns))) {
        return BAMBOO_PLAN_NO_FORECAST;
    }

    if (forecast && !compatible(*forecast, revision, state->panel_ns)) {
        return BAMBOO_PLAN_MODE_CHANGED;
    }

    const int64_t cutoff = forecast ? cutoff_for(state->slot, *forecast, tolerance(state->panel_ns))
        : state->cutoff_ns;

    if (!cutoff) {
        return BAMBOO_PLAN_FORECAST_CHANGED;
    }

    const int64_t earlier = cutoff < state->cutoff_ns ? cutoff : state->cutoff_ns;
    if (earlier < now || earlier - now < state->guard_ns) {
        return BAMBOO_PLAN_TOO_LATE;
    }

    state->cutoff_ns = earlier;
    state->pending = BAMBOO_PLAN_VERIFIED;

    return state->pending;
}

void bamboo_frame_schedule_finish(BambooFrameSchedule *state, bool submitted) {
    if (submitted && state->pending == BAMBOO_PLAN_VERIFIED) {
        state->last_present_ns = state->slot.present_ns;
        state->cadence_error_ns = state->selected_error_ns;
    } else {
        // There is no verified slot from which to carry the phase forward.
        state->last_present_ns = 0;
        state->cadence_error_ns = 0;
    }

    state->pending = BAMBOO_PLAN_NONE;
}

const char *bamboo_frame_plan_name(BambooFramePlanResult stage) {
    static const char *const names[] = {
        [BAMBOO_PLAN_NONE] = "none",
        [BAMBOO_PLAN_NO_CONTEXT] = "no_context",
        [BAMBOO_PLAN_VSYNC] = "vsync",
        [BAMBOO_PLAN_NO_FORECAST] = "no_forecast",
        [BAMBOO_PLAN_MODE_CHANGED] = "mode_changed",
        [BAMBOO_PLAN_NO_SLOT] = "no_slot",
        [BAMBOO_PLAN_SELECTED] = "selected",
        [BAMBOO_PLAN_SURFACE_CHANGED] = "surface_changed",
        [BAMBOO_PLAN_FORECAST_CHANGED] = "forecast_changed",
        [BAMBOO_PLAN_TOO_LATE] = "too_late",
        [BAMBOO_PLAN_VERIFIED] = "verified",
        [BAMBOO_PLAN_CADENCE_UNSUPPORTED] = "cadence_unsupported",
    };
    return names[stage];
}
