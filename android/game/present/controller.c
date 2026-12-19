#include "controller.h"
#include "frame_rates.h"
#include "frame_timeline.h"
#include <stddef.h>
#include <android/trace.h>
#if BAMBOO_ANDROID_DEADLINE_PACING
#include "display_timeline.h"
#include <android/log.h>
#include <android/native_window.h>
#ifdef __ANDROID__
#include "../host/thread_sched.h"
#endif
#include <dlfcn.h>
#include <stdatomic.h>
#include <string.h>
#endif

#if BAMBOO_ANDROID_SWAPPY
void bamboo_swappy_init(struct ANativeActivity *activity);
void bamboo_swappy_shutdown(void);
#endif

#ifndef BAMBOO_ANDROID_FRAME_BASELINE
#define BAMBOO_ANDROID_FRAME_BASELINE ""
#endif

// The Android game host exposes one on-screen binding at a time. The interval
// belongs to the GLFW window and survives a Surface replacement.
static BambooPacingWindow *active;
static _Thread_local BambooFpsPacer limiter;
static _Thread_local bool deadline_frame;
static _Thread_local BambooFpsSlot completed_slot;

BambooFpsPacer *bamboo_pacing_limiter(void) {
    return &limiter;
}

void bamboo_pacing_vulkan_present(bool accepted, const BambooFpsSlot *slot) {
    completed_slot = (BambooFpsSlot){0};

    if (accepted) {
        bamboo_fps_present(&limiter, false, false, slot != NULL, slot);
    } else {
        limiter = (BambooFpsPacer){0};
    }
}

static _Thread_local BambooPacingWindow *offer;
static _Thread_local unsigned ceiling;
static _Thread_local bool handoff_offered;
static BambooDisplayTiming display;
static _Thread_local bool tracing_swap;
#if BAMBOO_ANDROID_DRAW_PACING
enum { DRAW_FPS = 90, DRAW_DISPLAY_MILLIHZ = 120000, DRAW_DISPLAY_TOLERANCE = 200 };
static struct {
    BambooPacingWindow *window;
    BambooDrawPacing pacing;
    BambooDrawPlan plan;
    int64_t started_ns, panel_ns;
    unsigned revision, epoch;
} draw;

static void reset_draw_pacing(void) {
    draw.window = NULL;
    draw.pacing = (BambooDrawPacing){0};
    draw.plan = (BambooDrawPlan){0};
    draw.started_ns = 0;
    ++draw.epoch;
    bamboo_frame_rates_invalidate_draw();
}

static bool draw_display_supported(BambooDisplayTiming mode) {
    return mode.physical_millihz >= DRAW_DISPLAY_MILLIHZ - DRAW_DISPLAY_TOLERANCE &&
           mode.physical_millihz <= DRAW_DISPLAY_MILLIHZ + DRAW_DISPLAY_TOLERANCE &&
           mode.effective_millihz >= DRAW_DISPLAY_MILLIHZ - DRAW_DISPLAY_TOLERANCE &&
           mode.effective_millihz <= DRAW_DISPLAY_MILLIHZ + DRAW_DISPLAY_TOLERANCE;
}
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
static BambooFrameSchedule schedule;
// Uncapped games and clients without a limiter hook both arrive without an
// offer. Only subscribe to display callbacks after a sustained surplus of
// submissions. This path never takes ownership of the game's limiter.
static struct {
    int64_t start_ns, last_ns;
    unsigned revision, intervals;
    bool active;
} surplus;

static void reset_surplus(void) {
    memset(&surplus, 0, sizeof(surplus));
}

static bool above_refresh(BambooDisplayTiming timing, int64_t panel_ns) {
    enum { SAMPLE_INTERVALS = 8 };
    const int64_t now = bamboo_monotonic_ns();
    if (now <= 0) {
        reset_surplus();
        return false;
    }

    if (surplus.revision != timing.revision || !surplus.start_ns || now <= surplus.last_ns ||
        now - surplus.last_ns >= 2 * panel_ns) {
        reset_surplus();
        surplus.revision = timing.revision;
        surplus.start_ns = now;
    } else if (++surplus.intervals == SAMPLE_INTERVALS) {
        // Half a refresh of hysteresis keeps small timing errors at 1:1
        // from toggling Choreographer on and off every few frames.
        const int64_t elapsed = now - surplus.start_ns;
        const int64_t span = SAMPLE_INTERVALS * panel_ns;
        if (elapsed < span - panel_ns / 2) surplus.active = true;
        if (elapsed > span + panel_ns / 2) surplus.active = false;

        surplus.start_ns = now;
        surplus.intervals = 0;
    }

    surplus.last_ns = now;

    return surplus.active;
}

static struct {
    void *library;
    int32_t (*set_rate)(struct ANativeWindow *, float, int8_t);
    int32_t (*set_rate_strategy)(struct ANativeWindow *, float, int8_t, int8_t);
    unsigned generation, requested, applied;
    int64_t retry_after_ns;
    bool resolved, fixed_source;
} display_vote;
static atomic_uint published_display_vote;

static bool send_display_vote(struct ANativeWindow *surface, unsigned generation, unsigned rate) {
    if (!surface) return false;
    if (!display_vote.resolved) {
        // Prefer API 31+ change strategy (ALWAYS for non-zero votes), falling back to API 30.
        display_vote.set_rate_strategy = dlsym(RTLD_DEFAULT,
                                               "ANativeWindow_setFrameRateWithChangeStrategy");
        display_vote.set_rate = dlsym(RTLD_DEFAULT, "ANativeWindow_setFrameRate");

        if (!display_vote.set_rate_strategy && !display_vote.set_rate) {
            display_vote.library = dlopen("libnativewindow.so", RTLD_NOW | RTLD_LOCAL);

            if (display_vote.library) {
                display_vote.set_rate_strategy =
                    dlsym(display_vote.library, "ANativeWindow_setFrameRateWithChangeStrategy");
                display_vote.set_rate = dlsym(display_vote.library, "ANativeWindow_setFrameRate");
            }
        }
#ifdef __ANDROID__
        display_vote.fixed_source = bamboo_game_switch("BAMBOO_FIXED_SOURCE",
                                                       "debug.bamboo.fixed_source", true);
#else
        display_vote.fixed_source = true;
#endif
        display_vote.resolved = true;
    }

    if (!display_vote.set_rate_strategy && !display_vote.set_rate) return false;

    // API 31 strategy enum is availability-guarded even for dynamic calls.
    const int8_t strategy = rate ? 1 /* ALWAYS */ : 0 /* ONLY_IF_SEAMLESS */;
    int8_t compatibility = rate && display_vote.fixed_source
        ? ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_FIXED_SOURCE
        : ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT;
    int32_t result;

    for (;;) {
        result = display_vote.set_rate_strategy
            ? display_vote.set_rate_strategy(surface, rate / 1000.0f, compatibility, strategy)
            : display_vote.set_rate(surface, rate / 1000.0f, compatibility);
        if (!result || compatibility == ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT) break;

        compatibility = ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT;
    }

    __android_log_print(result == 0 ? ANDROID_LOG_INFO : ANDROID_LOG_WARN, "BambooGame",
        "BAMBOO_FRAME_RATE_VOTE generation=%u requested_millihz=%u result=%d compatibility=%d",
        generation, rate, result, compatibility);

    return result == 0;
}

// Keep the display at its peak refresh rate even when the game caps FPS.
// Lowering the physical panel mode hurts miss recovery (2x penalty at 60 Hz)
// and triggers broken vendor intermediate modes (e.g. 90 Hz locking to 60 Hz).
static unsigned desired_display_vote(const BambooPacingWindow *window, BambooDisplayTiming timing) {
    if (!window || !window->accepted || !window->binding_confirmed) return 0;
    if (window->interval != 0 && window->interval != 1) return 0;

    const int peak = timing.max_millihz > 0 ? timing.max_millihz : timing.physical_millihz;
    return peak > 0 ? (unsigned)peak : 0;
}

static void update_surface_vote(struct ANativeWindow *surface, unsigned generation, unsigned rate) {
    if (display_vote.generation != generation) {
        display_vote.generation = generation;
        display_vote.requested = display_vote.applied = 0;
        display_vote.retry_after_ns = 0;
    }

    atomic_store_explicit(&published_display_vote, rate, memory_order_release);

    if (display_vote.requested != rate) {
        display_vote.requested = rate;
        display_vote.retry_after_ns = 0;
    }

    if (display_vote.applied == rate || (display_vote.resolved && !display_vote.set_rate_strategy &&
                                         !display_vote.set_rate))
        return;

    if (display_vote.retry_after_ns && bamboo_monotonic_ns() < display_vote.retry_after_ns) return;

    if (send_display_vote(surface, generation, rate)) {
        display_vote.applied = rate;
        display_vote.retry_after_ns = 0;
    } else {
        display_vote.retry_after_ns = bamboo_monotonic_ns() + INT64_C(1000000000);

        // Retire the previous preference if Android rejects its replacement.
        if (rate && display_vote.applied && send_display_vote(surface, generation, 0))
            display_vote.applied = 0;
    }
}

static void update_display_vote(const BambooPacingWindow *window, unsigned rate) {
    update_surface_vote(window->surface, window->generation, rate);
}
#endif

void bamboo_pacing_start(struct ANativeActivity *activity, const char *renderer) {
    const bool hooked = bamboo_present_start_native_hook(renderer, false);
#if BAMBOO_ANDROID_SWAPPY
    if (hooked) bamboo_swappy_init(activity);
#else
    (void)activity;
    (void)hooked;
#endif
#if BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_present_start_frame_observers(renderer);
#endif
}

void bamboo_pacing_context_changed(void) {
    limiter = (BambooFpsPacer){0};
    completed_slot = (BambooFpsSlot){0};
    offer = NULL;
#if BAMBOO_ANDROID_DRAW_PACING
    reset_draw_pacing();
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    schedule = (BambooFrameSchedule){0};
    reset_surplus();
#endif
}

void bamboo_pacing_unbind(BambooPacingWindow *window) {
    if (!window || active != window) return;
#if BAMBOO_ANDROID_DEADLINE_PACING
    bamboo_request_display_timeline(false);
    display_vote.retry_after_ns = 0;
    update_display_vote(window, 0);
#endif
    bamboo_present_detach();
    window->surface = NULL;
    window->binding_confirmed = false;
    active = NULL;
    bamboo_pacing_context_changed();
}

void bamboo_pacing_stop(void) {
    bamboo_pacing_unbind(active);
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (display_vote.library) dlclose(display_vote.library);
    memset(&display_vote, 0, sizeof(display_vote));
    atomic_store_explicit(&published_display_vote, 0, memory_order_release);
#endif
#if BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_present_stop_frame_observers();
#endif
    bamboo_present_stop_native_hook();
#if BAMBOO_ANDROID_SWAPPY
    bamboo_swappy_shutdown();
#endif
    bamboo_frame_rates_stop();
}

void bamboo_pacing_bind(BambooPacingWindow *window, struct ANativeWindow *surface,
                        unsigned generation) {
    bamboo_pacing_unbind(active);
    active = window;
    window->surface = surface;
    window->generation = generation;
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (display_vote.generation != generation) {
        display_vote.generation = generation;
        display_vote.requested = display_vote.applied = 0;
        display_vote.retry_after_ns = 0;
    }
#endif
    if (!window->requested) window->interval = 1;

    window->binding_confirmed = false;
    bamboo_present_set_restore_interval(window->interval);
    display = bamboo_display_timing();
    bamboo_present_attach(surface, generation);
}

void bamboo_pacing_reapplied(BambooPacingWindow *window, bool accepted) {
    window->binding_confirmed = accepted;
    if (!window->requested && accepted) window->accepted = true;
}

void bamboo_pacing_interval(BambooPacingWindow *window, int interval, bool accepted) {
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (active == window && (!accepted || interval != 1)) reset_surplus();
#endif
#if BAMBOO_ANDROID_DRAW_PACING
    if (draw.window == window && (!accepted || interval != 1)) reset_draw_pacing();
#endif
    if (accepted) {
        window->interval = interval;
        window->binding_confirmed = true;
        if (active == window) bamboo_present_set_restore_interval(interval);
    } else if (!window->requested) {
        window->interval = 1;
    }

    window->requested = true;
    window->accepted = accepted;
}

void bamboo_pacing_offer(BambooPacingWindow *window, unsigned target_millihz, bool handoff) {
    offer = active == window ? window : NULL;
    ceiling = target_millihz;
    handoff_offered = handoff;
}

BambooDisplayTiming bamboo_pacing_display_timing(void) {
    if (bamboo_display_revision() != display.revision) display = bamboo_display_timing();
    return display;
}

unsigned bamboo_pacing_display_vote(void) {
#if BAMBOO_ANDROID_DEADLINE_PACING
    return atomic_load_explicit(&published_display_vote, memory_order_acquire);
#else
    return 0;
#endif
}

int bamboo_pacing_target_millihz(void) {
    const unsigned cap = limiter.reported_cap_millihz;
    if (cap) {
        const int peak = bamboo_pacing_display_timing().max_millihz;
        return peak > 0 && cap > (unsigned)peak ? peak : (int)cap;
    }

    const unsigned vote = bamboo_pacing_display_vote();
    if (vote && vote != BAMBOO_FRAME_RATE_UNKNOWN) return (int)vote;

    const BambooDisplayTiming timing = bamboo_pacing_display_timing();

    return timing.max_millihz > 0 ? timing.max_millihz : timing.physical_millihz;
}

void bamboo_pacing_vote_surface(struct ANativeWindow *surface, unsigned generation) {
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (!surface || active) return;
    const BambooDisplayTiming timing = bamboo_pacing_display_timing();
    const int peak = timing.max_millihz > 0 ? timing.max_millihz : timing.physical_millihz;
    update_surface_vote(surface, generation, peak > 0 ? (unsigned)peak : 0);
#else
    (void)surface;
    (void)generation;
#endif
}

void bamboo_pacing_reapply_surface_vote(void) {
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (!active) {
        display_vote.applied = 0;
        display_vote.retry_after_ns = 0;
    }
#endif
}

void bamboo_pacing_clear_surface_vote(struct ANativeWindow *surface, unsigned generation) {
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (!surface || active || display_vote.generation != generation) return;
    display_vote.retry_after_ns = 0;
    update_surface_vote(surface, generation, 0);
#else
    (void)surface;
    (void)generation;
#endif
}

#if BAMBOO_ANDROID_DRAW_PACING
bool bamboo_pacing_prepare_draw(BambooPacingWindow *window, int fps) {
    if (!window || window != active || fps != DRAW_FPS || window->interval != 1 ||
        !window->accepted || !window->binding_confirmed) {
        if (draw.window) reset_draw_pacing();
        return false;
    }

    const BambooDisplayTiming mode = bamboo_pacing_display_timing();
    if (!draw_display_supported(mode)) {
        if (draw.window) reset_draw_pacing();
        return false;
    }

    if (draw.window != window || draw.revision != mode.revision) {
        reset_draw_pacing();
        draw.window = window;
        draw.revision = mode.revision;
    }

    draw.plan = (BambooDrawPlan){0};
    draw.started_ns = 0;
    draw.panel_ns = INT64_C(1000000000000) / mode.physical_millihz;
    const BambooDrawFeedback feedback = bamboo_frame_rates_draw_feedback();
    bool waited = false;
    bool planned = false;

    if (feedback.budget_ns > 0) {
        BambooDrawPacing pacing = draw.pacing;
        BambooDrawPlan plan;
        const unsigned epoch = draw.epoch;

        bamboo_draw_note_present(&pacing, feedback, draw.panel_ns);
        const bool tracing = ATrace_isEnabled();
        if (tracing) ATrace_beginSection("BFP pre-draw wait");

        planned = bamboo_draw_wait(&pacing, INT64_C(1000000000) / DRAW_FPS, draw.panel_ns,
                                   mode.revision, feedback.budget_ns + BAMBOO_DRAW_GUARD_NS, &plan,
                                   &waited);
        if (tracing) ATrace_endSection();
        if (draw.epoch != epoch || bamboo_display_revision() != mode.revision) return waited;
        if (planned) {
            draw.pacing = pacing;
            draw.plan = plan;
        } else {
            draw.pacing = (BambooDrawPacing){0};
        }

        if ((planned || waited) && tracing) {
            ATrace_beginSection("BFP pre-draw owned");
            ATrace_endSection();
        }
    } else {
        draw.pacing = (BambooDrawPacing){0};
    }

    draw.started_ns = bamboo_monotonic_ns();

    return planned || waited;
}
#endif

// Use the average frame period, including fractional rates such as 90/120.
// A Surface vote is a request and may exceed the rate Android actually allows.
static int64_t work_budget_ns(BambooDisplayTiming timing, unsigned cap, int interval) {
    unsigned rate = cap == BAMBOO_FRAME_RATE_UNKNOWN ? 0 : cap;
    if (timing.effective_millihz > 0 && (!rate || (unsigned)timing.effective_millihz < rate))
        rate = (unsigned)timing.effective_millihz;

    int64_t budget = rate ? INT64_C(1000000000000) / rate : 0;
    if (timing.physical_millihz > 0) {
        const int64_t tick = INT64_C(1000000000000) / timing.physical_millihz;
        const int64_t period = interval > 1 && tick <= INT64_MAX / interval ? tick * interval
            : tick;
        if (!budget || period > budget) budget = period;
    }

    return budget;
}

int64_t bamboo_pacing_begin(BambooPacingWindow *window) {
    // Previous reports can guide the presentation timestamp, but never
    // authorize Swappy to block on behalf of a future frame.
    const bool reported = active == window && !offer && limiter.reported_cap_millihz;
    if (reported) {
        ceiling = limiter.reported_cap_millihz;
        handoff_offered = false;
    }

    const bool offered = active == window && (offer == window || reported);
    const bool exclusive = offered && handoff_offered;
    const unsigned cap = offered ? ceiling : 0;

    offer = NULL;
    const BambooDisplayTiming timing = bamboo_pacing_display_timing();
    const char *reason = NULL;
    const bool confirmed = window->accepted && window->binding_confirmed;

    if (!confirmed) {
        reason = "interval_unconfirmed";
    } else if (window->interval == 0) {
        reason = "vsync_disabled";
    } else if (window->interval != 1) {
        reason = "interval_unsupported";
    } else if (!exclusive) {
        reason = "game_owns_limiter";
#if BAMBOO_ANDROID_DEADLINE_PACING
        if (reported && display.effective_millihz > (int)ceiling + 500) reason = NULL;
#endif
    }

    const int64_t budget = work_budget_ns(timing, cap, confirmed ? window->interval : 0);
#if BAMBOO_ANDROID_DRAW_PACING
    const bool prepared_draw = offered && ceiling == DRAW_FPS * 1000 && draw.window == window &&
        draw.started_ns > 0 && draw.revision == display.revision && confirmed &&
        window->interval == 1;
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (active == window) {
        update_display_vote(window, desired_display_vote(window, display));
    }
#endif
    BambooPresentTiming target = {0};
    BambooPresentMode mode = BAMBOO_PRESENT_EGL;

    if (!reason) {
#if BAMBOO_ANDROID_DEADLINE_PACING
        target = bamboo_deadline_timing(display, ceiling);
        if (display.physical_millihz <= 0) {
            reason = "display_timing_unavailable";
        } else if (!target.period_ns) {
            reason = "cadence_not_representable";
        }
#else
        target = bamboo_present_timing(display, window->interval, ceiling);
        if (!target.period_ns) {
            reason = "display_timing_unavailable";
        } else if (!bamboo_present_matches_rate(display, target, ceiling)) {
            reason = "cadence_not_representable";
        }
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_SWAPPY
        if (!reason && target.vblanks == 1 && !BAMBOO_ANDROID_FRAME_BASELINE[0]) {
            // The explicit 120 FPS offer and the rate match above identify
            // the validated 120 Hz single-refresh cadence.
#if BAMBOO_ANDROID_SWAPPY
            if (exclusive && ceiling == 120000 && display.physical_millihz > 0)
                mode = BAMBOO_PRESENT_SWAPPY;
#endif
            if (mode == BAMBOO_PRESENT_EGL) reason = "display_cadence";
        } else if (!reason) {
#if BAMBOO_ANDROID_DEADLINE_PACING
            mode = BAMBOO_PRESENT_DEADLINE;
#else
            mode = BAMBOO_PRESENT_SWAPPY;
#endif
        }
#endif
    }

    tracing_swap = ATrace_isEnabled();
    if (tracing_swap) ATrace_beginSection("BFP GLFW swap");
#if BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_host_pick_frame(window->generation, confirmed ? window->interval : -1);
#endif
#if BAMBOO_ANDROID_DRAW_PACING
    if (prepared_draw) {
        mode = BAMBOO_PRESENT_DRAW;
        target = bamboo_deadline_timing(display, DRAW_FPS * 1000);
        reason = NULL;
    }
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    const bool over_panel = ceiling != BAMBOO_FRAME_RATE_UNKNOWN &&
        ceiling > (unsigned)display.physical_millihz && !target.period_ns;
    const bool can_align = active == window && confirmed && window->interval == 1 &&
        display.physical_millihz > 0 && (!offered || (exclusive && (!ceiling || over_panel)));
    const BambooPresentTiming panel = can_align ? bamboo_deadline_timing(display, 0)
        : (BambooPresentTiming){0};
    if (panel.vblanks != 1) {
        reset_surplus();
    } else if (above_refresh(display, (int64_t)panel.period_ns)) {
        mode = BAMBOO_PRESENT_DEADLINE;
        target = panel;
        reason = NULL;
    }
    bamboo_request_display_timeline(mode == BAMBOO_PRESENT_DEADLINE || mode == BAMBOO_PRESENT_DRAW);
#endif
    completed_slot = (BambooFpsSlot){0};
    deadline_frame = mode == BAMBOO_PRESENT_DEADLINE && offered &&
        display.effective_millihz > (int)cap;
    bamboo_present_begin_frame(window->interval, display, target, mode, reason);
#if BAMBOO_ANDROID_DRAW_PACING
    if (prepared_draw) bamboo_present_stage_draw(draw.started_ns, draw.plan, draw.panel_ns);
    draw.started_ns = 0;
#endif
    return budget;
}

BambooSwapResult bamboo_pacing_end(bool ok, int error) {
    const BambooSwapResult result = bamboo_present_end_frame(ok, error);
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (result.status != BAMBOO_SWAP_OK) reset_surplus();
#endif
    if (tracing_swap) ATrace_endSection();

    tracing_swap = false;
    if (active) active->paced = result.paced;
    if (active && result.status == BAMBOO_SWAP_OK) {
        const BambooFpsSlot *slot = completed_slot.deadline_ns > 0 ? &completed_slot : NULL;
        bamboo_fps_present(&limiter, result.paced,
            active->accepted && active->binding_confirmed && active->interval == 1,
            deadline_frame, slot);
    } else {
        limiter = (BambooFpsPacer){0};
    }

    completed_slot = (BambooFpsSlot){0};

    return result;
}

#if BAMBOO_ANDROID_DEADLINE_PACING
bool bamboo_pacing_select_slot(unsigned binding, const BambooDisplaySlot *slots, size_t count) {
    if (!active || !count) return false;

    const BambooFrameSurface surface = {active->generation, binding};

    // For surplus submissions observe the closest open deadline, even if
    // less than 1 ms remains. Skipping it could invent a collision.
    const int64_t guard_ns = surplus.active ? 0 : INT64_C(1000000);

    return bamboo_frame_schedule_choose(&schedule, surface, display, active->interval,
                                        surplus.active ? 0 : ceiling, bamboo_monotonic_ns(),
                                        guard_ns, NULL, slots, count) == BAMBOO_PLAN_SELECTED;
}

bool bamboo_pacing_confirm_slot(unsigned binding, int64_t *timestamp) {
    const BambooFrameSurface surface = {active->generation, binding};
    const BambooFramePlanResult result = bamboo_frame_schedule_verify(&schedule, surface,
        bamboo_display_revision(), bamboo_monotonic_ns(), NULL);
    if (result != BAMBOO_PLAN_VERIFIED) return false;
    if (schedule.automatic_timestamp) {
        *timestamp = 0;
        return true;
    }

    // SurfaceFlinger defers explicit timestamps at or after its expected present.
    // Place the threshold inside the selected interval so small differences between
    // the Choreographer and SF predictions stay on the intended refresh.
    const int64_t present = schedule.slot.present_ns;
    *timestamp = present - schedule.panel_ns / 2;

    return true;
}

void bamboo_pacing_complete_slot(bool submitted) {
    const bool verified = submitted && schedule.pending == BAMBOO_PLAN_VERIFIED;
    bamboo_frame_schedule_finish(&schedule, submitted);

    if (verified && schedule.vblanks >= 2 && schedule.slot.deadline_ns > 0 &&
        schedule.panel_ns > 0) {
        completed_slot = (BambooFpsSlot){
            .deadline_ns = schedule.cutoff_ns,
            .period_ns = schedule.period_ns,
            .revision = schedule.revision,
            .cap_millihz = schedule.target_millihz,
        };
#if BAMBOO_ANDROID_DRAW_PACING
        if (deadline_frame && !schedule.automatic_timestamp) {
            const int64_t tail = bamboo_frame_rates_draw_feedback().gpu_tail_ns;
            completed_slot.advance_ns = tail < schedule.panel_ns / 2 ? tail : schedule.panel_ns / 2;
        }
#endif
    } else {
        completed_slot = (BambooFpsSlot){0};
    }
}
#endif
