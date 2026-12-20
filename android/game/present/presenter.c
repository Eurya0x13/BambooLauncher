#if (BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif

#include "presenter.h"
#include "../host/renderer.h"
#include "frame_rates.h"
#include "frame_timeline.h"
#include "performance_tuner.h"
#include "present_timing.h"
#if BAMBOO_ANDROID_FILAMENT_PACING
#include "../probe/filament_pacing.h"
#endif

#include <EGL/egl.h>
#include <android/log.h>
#include <inttypes.h>
#include <stddef.h>

#include <dlfcn.h>
#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
#include <EGL/eglext.h>
#include <android/native_window.h>
#include <time.h>
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
#include "controller.h"
#include "display_timeline.h"
#include <android/trace.h>
#include <string.h>
#endif

#define TAG "BambooGame"

static struct {
    struct ANativeWindow *window;
    unsigned generation;
    int interval, restore_interval;
    BambooDisplayTiming display;
    BambooPresentTiming target;
    BambooPresentMode mode;
    bool policy_changed;
    const char *policy_reason;
    const char *reported_backend, *reported_reason;
#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
    EGLDisplay native_display;
    EGLSurface native_surface;
    EGLContext native_context;
    bool timestamp_needs_reset;
#endif
#if BAMBOO_ANDROID_SWAPPY
    bool interval_overridden, zero_confirmed;
    uint64_t zero_revision;
    uint64_t swappy_target;
    const char *blocked;
#endif
#if BAMBOO_ANDROID_SWAPPY
    bool interval_checked, zero_supported;
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    unsigned binding;
    bool presentation_checked;
    PFNEGLPRESENTATIONTIMEANDROIDPROC set_target;
#endif
#if BAMBOO_ANDROID_DRAW_PACING
    bool draw_checked, draw_supported, draw_auto_rejected;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    bool filament_interval_checked, filament_zero_supported;
    bool filament_requested, filament_ready, filament_blocked, filament_overridden;
#endif
} presenter = {.interval = 1, .restore_interval = 1};

// A MobileGL swap outside the host's outer frame must stay on its original path.
static _Thread_local bool frame_open;
#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
static struct {
    bool dispatched;
#if BAMBOO_ANDROID_SWAPPY
    bool handled, paced, ok, skip_on_failure;
    EGLint error;
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    bool slot_selected;
#endif
#if BAMBOO_ANDROID_DRAW_PACING
    BambooDrawPlan draw_plan;
    int64_t draw_started_ns, draw_panel_ns;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    EGLint filament_error;
    bool filament_compatible;
#endif
} frame;
#endif

#if BAMBOO_ANDROID_FRAME_TIMELINE
typedef bool (*NativeFrameObserver)(void *, void *, void *, int, int64_t);
typedef void (*SetNativeFrameObserver)(NativeFrameObserver);
enum {
    MOBILEGL_PRESENT_BEGIN = 4,
    MOBILEGL_PRESENT_END = 5,
};
#if BAMBOO_ANDROID_SWAPPY
extern void SwappyGL_setBambooFrameObserver(NativeFrameObserver observer);
#endif

static void *observed_renderer;
static SetNativeFrameObserver set_renderer_observer;
static struct {
    BambooFrameTrace trace;
    int64_t target;
    bool returned;
    EGLint error;
} observation;

// Each binding supplies either its real window (MobileGL) or the native
// display/surface pair already selected by the Swappy hook.
static bool observe_native_frame(void *display, void *surface, void *window,
                                 int phase, int64_t value) {
    if (!frame_open) {
        return false;
    }

    if (phase == MOBILEGL_PRESENT_BEGIN) {
        return bamboo_frame_scope_begin("BAMBOO_FHOST_MGL_PRESENT");
    }

    if (phase == MOBILEGL_PRESENT_END) {
        bamboo_frame_scope_end(true);
        return false;
    }

    if (window) {
        if (window != presenter.window) {
            return false;
        }
    } else {
#if BAMBOO_ANDROID_SWAPPY
        if (display != presenter.native_display || surface != presenter.native_surface) {
            return false;
        }
#else
        return false;
#endif
    }

    if (phase == 3) {
        // Only the successful native presentation-time call supplies a target.
        observation.target = value;
        return false;
    }

    if (phase == 0) {
        observation.trace = bamboo_frame_begin(display, surface, presenter.generation);
#if !BAMBOO_ANDROID_SWAPPY && !BAMBOO_ANDROID_DEADLINE_PACING
        bamboo_frame_apply_verified_target(observation.trace);
#endif
        if (observation.target > 0) {
            bamboo_frame_target(observation.trace, observation.target, 0);
            observation.target = 0;
        }

        return observation.trace.sequence != 0;
    }

    const bool ok = phase == 1;
    observation.returned = true;
    observation.error = ok ? EGL_SUCCESS : (EGLint)value;
    bamboo_frame_end(observation.trace, ok, observation.error);
    observation.trace = (BambooFrameTrace){0};

    return false;
}

void bamboo_present_start_frame_observers(const char *renderer_library) {
    observed_renderer = dlopen(renderer_library, RTLD_NOW | RTLD_LOCAL);

    if (observed_renderer) {
        const BambooRendererHooks *hooks = &bamboo_selected_gl()->hooks;
        if (hooks->observer) set_renderer_observer = dlsym(observed_renderer, hooks->observer);
        if (hooks->sample) bamboo_frame_set_work_sampler(dlsym(observed_renderer, hooks->sample));
    }

    if (set_renderer_observer) {
        set_renderer_observer(observe_native_frame);
    } else {
        __android_log_write(ANDROID_LOG_WARN, TAG, "BAMBOO_FRAME_OBSERVER renderer unavailable");
    }
#if BAMBOO_ANDROID_SWAPPY
    SwappyGL_setBambooFrameObserver(observe_native_frame);
#endif
}

void bamboo_present_stop_frame_observers(void) {
    bamboo_frame_set_work_sampler(NULL);
#if BAMBOO_ANDROID_SWAPPY
    SwappyGL_setBambooFrameObserver(NULL);
#endif
    if (set_renderer_observer) {
        set_renderer_observer(NULL);
        set_renderer_observer = NULL;
    }

    if (observed_renderer) {
        dlclose(observed_renderer);
        observed_renderer = NULL;
    }
}
#endif

typedef bool (*WindowSwapHook)(EGLDisplay, EGLSurface, struct ANativeWindow *, bool, EGLBoolean *);
typedef void (*SwapIntervalObserver)(EGLDisplay, EGLSurface, EGLint, EGLBoolean);
static void (*set_native_hook)(WindowSwapHook);
static void (*set_interval_observer)(SwapIntervalObserver);
static void *hooked_renderer;

static _Thread_local struct {
    EGLDisplay display;
    EGLSurface surface;
    EGLint interval;
    bool accepted;
    uint64_t revision;
} native_interval;

static void observe_interval(EGLDisplay display, EGLSurface surface, EGLint interval,
                             EGLBoolean accepted) {
    native_interval.display = display;
    native_interval.surface = surface;
    native_interval.interval = interval;
    native_interval.accepted = accepted == EGL_TRUE && surface != EGL_NO_SURFACE;
    ++native_interval.revision;
}

uint64_t bamboo_present_interval_revision(void) {
    return native_interval.revision;
}

bool bamboo_present_interval_confirmed(int interval, uint64_t previous_revision) {
    return !bamboo_selected_gl()->hooks.interval || (set_interval_observer &&
       (native_interval.revision != previous_revision && native_interval.accepted &&
           native_interval.interval == interval));
}

static bool observe_swap(EGLDisplay display, EGLSurface surface, struct ANativeWindow *window,
                         bool full_frame, EGLBoolean *result) {
    (void)full_frame;
    (void)result;

    if (frame_open && window == presenter.window)
        bamboo_frame_rates_before_swap(display, surface, false);

    return false;
}

bool bamboo_present_start_native_hook(const char *renderer_library, bool observe_only) {
    hooked_renderer = dlopen(renderer_library, RTLD_NOW | RTLD_LOCAL);

    if (hooked_renderer) {
        const BambooRendererHooks *hooks = &bamboo_selected_gl()->hooks;
        if (hooks->swap) set_native_hook = dlsym(hooked_renderer, hooks->swap);
        if (hooks->interval) set_interval_observer = dlsym(hooked_renderer, hooks->interval);
    }

    // A virtual EGL interval cannot prove the native binding was updated.
    if (bamboo_selected_gl()->hooks.interval && !set_interval_observer) set_native_hook = NULL;
    if (set_interval_observer) set_interval_observer(observe_interval);
    if (set_native_hook) {
#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
        set_native_hook(observe_only ? observe_swap : bamboo_present_native_swap);
#else
        (void)observe_only;
        set_native_hook(observe_swap);
#endif
    }
#if BAMBOO_ANDROID_SWAPPY
    if (!set_native_hook && !observe_only) {
        __android_log_print(ANDROID_LOG_WARN, TAG,
                            "Swappy renderer has no native window swap hook");
    }
#endif
    return set_native_hook != NULL;
}

void bamboo_present_stop_native_hook(void) {
    if (set_native_hook) set_native_hook(NULL);
    if (set_interval_observer) set_interval_observer(NULL);
    if (hooked_renderer) dlclose(hooked_renderer);

    set_native_hook = NULL;
    set_interval_observer = NULL;
    hooked_renderer = NULL;
}

static void report_route(const char *backend, const char *reason) {
    if (backend == presenter.reported_backend && reason == presenter.reported_reason &&
        !presenter.policy_changed) {
        return;
    }

    __android_log_print(ANDROID_LOG_INFO, TAG,
                        "BAMBOO_PRESENT_STATE generation=%u backend=%s reason=%s interval=%d "
                        "target_ns=%" PRIu64 " vblanks=%u physical_millihz=%d effective_millihz=%d",
                        presenter.generation, backend, reason, presenter.interval,
                        presenter.target.period_ns, presenter.target.vblanks,
                        presenter.display.physical_millihz, presenter.display.effective_millihz);
    presenter.reported_backend = backend;
    presenter.reported_reason = reason;
    presenter.policy_changed = false;
}

#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_FILAMENT_PACING
// EGL silently clamps the requested interval to the config's supported range.
static bool supports_zero(EGLDisplay display, EGLSurface surface, bool require_interval_one) {
    EGLint id, count, minimum, maximum;
    EGLConfig config;
    if (!eglQuerySurface(display, surface, EGL_CONFIG_ID, &id)) return false;

    const EGLint attrs[] = {EGL_CONFIG_ID, id, EGL_NONE};

    return eglChooseConfig(display, attrs, &config, 1, &count) && count == 1 &&
       eglGetConfigAttrib(display, config, EGL_MIN_SWAP_INTERVAL, &minimum) && minimum == 0 &&
        (!require_interval_one ||
            (eglGetConfigAttrib(display, config, EGL_MAX_SWAP_INTERVAL, &maximum) && maximum >= 1));
}
#endif

#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
typedef enum {
    TIMESTAMP_RESTORE_FAILED,
    TIMESTAMP_RESTORE_AUTO,
    TIMESTAMP_RESTORE_IMMEDIATE,
} TimestampRestore;

static TimestampRestore restore_presentation_time(EGLDisplay display, EGLSurface surface,
                                                   PFNEGLPRESENTATIONTIMEANDROIDPROC set_target) {
    if (!set_target) return TIMESTAMP_RESTORE_FAILED;

    // AOSP's NATIVE_WINDOW_TIMESTAMP_AUTO restores automatic timestamps on this window.
    if (set_target(display, surface, INT64_MIN)) return TIMESTAMP_RESTORE_AUTO;

    (void)eglGetError();
    struct timespec clock;
    if (clock_gettime(CLOCK_MONOTONIC, &clock) != 0) return TIMESTAMP_RESTORE_FAILED;

    const int64_t now = (int64_t)clock.tv_sec * INT64_C(1000000000) + clock.tv_nsec;

    return now > 0 && set_target(display, surface, now) ? TIMESTAMP_RESTORE_IMMEDIATE
       : TIMESTAMP_RESTORE_FAILED;
}

static bool restore_pending_timestamp(void) {
    if (!presenter.timestamp_needs_reset) return true;

    presenter.timestamp_needs_reset = false;
    // A rejected new target can disable further targeting on this binding.
    // Resolve the setter independently so the preceding timestamp can still be cleared.
#if BAMBOO_ANDROID_DEADLINE_PACING
    const PFNEGLPRESENTATIONTIMEANDROIDPROC set_target = presenter.set_target
        ? presenter.set_target
        : (PFNEGLPRESENTATIONTIMEANDROIDPROC)eglGetProcAddress("eglPresentationTimeANDROID");
#else
    const PFNEGLPRESENTATIONTIMEANDROIDPROC set_target =
        (PFNEGLPRESENTATIONTIMEANDROIDPROC)eglGetProcAddress("eglPresentationTimeANDROID");
#endif
    const TimestampRestore restore = restore_presentation_time(presenter.native_display,
        presenter.native_surface, set_target);

    if (restore == TIMESTAMP_RESTORE_FAILED) {
        __android_log_print(ANDROID_LOG_WARN, TAG,
                            "Unable to restore EGL presentation timestamp generation=%u egl=0x%x",
                            presenter.generation, eglGetError());
    }

    return restore == TIMESTAMP_RESTORE_AUTO;
}
#endif

#if BAMBOO_ANDROID_SWAPPY
static void release_swappy(void) {
    if (presenter.swappy_target) {
        bamboo_swappy_detach();
        presenter.swappy_target = 0;
    }
}

static bool restore_interval(void) {
    if (!presenter.interval_overridden) return true;
    if (!eglSwapInterval(presenter.native_display, presenter.restore_interval)) return false;

    presenter.interval_overridden = false;
    presenter.zero_confirmed = false;

    return true;
}

static const char *swappy_fallback_reason(bool full_frame) {
    if (!bamboo_swappy_available()) return "swappy_unavailable";
    if (presenter.blocked) return presenter.blocked;
    if (!full_frame) return "partial_damage";
    if (!presenter.target.period_ns) return "display_timing_unavailable";

    return NULL;
}

static bool restore_system_interval(EGLBoolean *result) {
    release_swappy();
    if (restore_interval()) return true;

    frame.handled = true;
    frame.error = eglGetError();
    *result = EGL_FALSE;

    return false;
}

static bool use_system_egl(const char *reason, EGLBoolean *result) {
    if (!restore_system_interval(result)) return true;

    restore_pending_timestamp();
    report_route("system-egl", reason);

    // Leave all damage rectangles and the ordinary swap with MobileGL.
    return false;
}

static bool swap_swappy(EGLDisplay display, EGLSurface surface, ANativeWindow *window,
                        bool full_frame, EGLBoolean *result) {
    const char *reason = swappy_fallback_reason(full_frame);
    if (reason) return use_system_egl(reason, result);
    if (!presenter.interval_checked) {
        presenter.zero_supported = supports_zero(display, surface, false);
        if (!presenter.zero_supported) (void)eglGetError();
        presenter.interval_checked = true;
    }

    if (!presenter.zero_supported) return use_system_egl("egl_interval_zero_unsupported", result);

    const uint64_t target = presenter.target.period_ns;
    if (!presenter.swappy_target) {
        // The previous deadline-paced frame may have left a timestamp on this surface.
        restore_pending_timestamp();

        if (!bamboo_swappy_bind(window, target)) {
            presenter.blocked = "swappy_bind_failed";
            return use_system_egl(presenter.blocked, result);
        }

        presenter.swappy_target = target;
    } else if (target != presenter.swappy_target) {
        if (!bamboo_swappy_set_target(target)) {
            presenter.blocked = "swappy_target_failed";
            return use_system_egl(presenter.blocked, result);
        }

        presenter.swappy_target = target;
    }

    // MobileGL reports every replay of the game's interval, including rebinds.
    // Older renderer builds still require a real interval-zero write per swap.
    if (!set_interval_observer || !presenter.zero_confirmed ||
        presenter.zero_revision != native_interval.revision) {
        if (!eglSwapInterval(display, 0)) {
            (void)eglGetError();
            presenter.blocked = "egl_interval_zero_failed";
            return use_system_egl(presenter.blocked, result);
        }

        presenter.zero_confirmed = true;
        presenter.zero_revision = native_interval.revision;
    }

    presenter.interval_overridden = true;
    presenter.timestamp_needs_reset = true;
    report_route("swappy", "exclusive_interval_zero");
    frame.handled = true;
    frame.paced = true;
    *result = bamboo_swappy_submit(display, surface, &frame.error);
    frame.ok = *result == EGL_TRUE;
#if BAMBOO_ANDROID_FRAME_TIMELINE
    if (!frame.ok && observation.returned && observation.error != EGL_SUCCESS) {
        // The opt-in native observer captured eglGetError() at the failing call.
        frame.error = observation.error;
    }
#endif
    if (!frame.ok) {
        presenter.blocked = "swappy_swap_failed";
        release_swappy();

        // The failed call may already have reached the driver. Take no second
        // swap on this frame, even when Swappy left no system EGL error.
        frame.skip_on_failure = frame.error == EGL_SUCCESS;
        __android_log_print(ANDROID_LOG_WARN, TAG,
                            "BAMBOO_PRESENT_SWAP_FAILED generation=%u backend=swappy "
                            "egl=0x%x next=system-egl",
                            presenter.generation, frame.error);
    }

    return true;
}
#endif

#if BAMBOO_ANDROID_DEADLINE_PACING
static bool has_extension(const char *extensions, const char *wanted) {
    const size_t length = strlen(wanted);
    for (const char *at = strstr(extensions, wanted); at; at = strstr(at + length, wanted)) {
        if ((at == extensions || at[-1] == ' ') && (at[length] == '\0' || at[length] == ' '))
            return true;
    }

    return false;
}

static bool presentation_available(EGLDisplay display) {
    if (!presenter.presentation_checked) {
        presenter.presentation_checked = true;
        presenter.set_target = NULL;
        const char *extensions = eglQueryString(display, EGL_EXTENSIONS);
        if (!extensions) {
            (void)eglGetError();
        } else if (has_extension(extensions, "EGL_ANDROID_presentation_time")) {
            presenter.set_target = (PFNEGLPRESENTATIONTIMEANDROIDPROC)eglGetProcAddress(
                "eglPresentationTimeANDROID");
        }
    }

    return presenter.set_target != NULL;
}

static bool use_composition_slot(EGLDisplay display, EGLSurface surface) {
    BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS];
    const size_t count = bamboo_display_slots(slots);
    if (!count || !presentation_available(display)) return false;
    if (!bamboo_pacing_select_slot(presenter.binding, slots, count)) return false;

    int64_t target;
    if (!bamboo_pacing_confirm_slot(presenter.binding, &target)) return false;
    if (!target) return restore_pending_timestamp();
    if (!presenter.set_target(display, surface, target)) {
        (void)eglGetError();
        presenter.set_target = NULL;
        return false;
    }

    presenter.timestamp_needs_reset = true;

    if (ATrace_isEnabled()) {
        ATrace_beginSection("BFP composition target");
        ATrace_endSection();
    }
#if BAMBOO_ANDROID_FRAME_TIMELINE
    observation.target = target;
#endif
    return true;
}
#endif

#if BAMBOO_ANDROID_DRAW_PACING
void bamboo_present_stage_draw(int64_t started_ns, BambooDrawPlan plan, int64_t panel_ns) {
    frame.draw_started_ns = started_ns;
    frame.draw_plan = plan;
    frame.draw_panel_ns = panel_ns;
}

static bool draw_swap_supported(EGLDisplay display, EGLSurface surface) {
    if (presenter.draw_checked) return presenter.draw_supported;

    presenter.draw_checked = true;
    presenter.draw_supported = false;
    presenter.draw_auto_rejected = false;
    if (!presentation_available(display)) return false;

    EGLint id, count, minimum, maximum;
    EGLConfig config;
    presenter.draw_supported = eglQuerySurface(display, surface, EGL_CONFIG_ID, &id) &&
        eglChooseConfig(display, (EGLint[]){EGL_CONFIG_ID, id, EGL_NONE}, &config, 1, &count) &&
        count == 1 && eglGetConfigAttrib(display, config, EGL_MIN_SWAP_INTERVAL, &minimum) &&
        minimum <= 1 && eglGetConfigAttrib(display, config, EGL_MAX_SWAP_INTERVAL, &maximum) &&
        maximum >= 1 && (set_interval_observer || eglSwapInterval(display, 1));
    if (!presenter.draw_supported) (void)eglGetError();

    return presenter.draw_supported;
}

static void prepare_draw_swap(EGLDisplay display, EGLSurface surface, bool sample_draw) {
    const char *reason = sample_draw ? "draw_feedback_pending" : "draw_feedback_unavailable";
    const int64_t swap_ns = bamboo_monotonic_ns();
    int64_t target_ns = 0;
    const BambooDisplaySlot slot = frame.draw_plan.slot;

    // A target between refreshes avoids sensitivity to small differences
    // in the app and SurfaceFlinger clocks.
    if (sample_draw && slot.present_ns > 0 && slot.revision == bamboo_display_revision() &&
        presenter.set_target) {
        const int64_t requested = slot.present_ns - frame.draw_panel_ns / 2;

        // Once the preceding composition deadline has passed, let BLAST retain
        // pending buffers on this layer instead of replacing them in one commit.
        const int64_t previous_deadline = slot.deadline_ns - frame.draw_panel_ns;
        bool automatic = false;

        if (!presenter.draw_auto_rejected && swap_ns >= previous_deadline + BAMBOO_DRAW_GUARD_NS) {
            automatic = restore_pending_timestamp();
            presenter.draw_auto_rejected = !automatic;
        }

        if (automatic || presenter.set_target(display, surface, requested)) {
            target_ns = slot.present_ns;
            presenter.timestamp_needs_reset = !automatic;
            reason = "draw_deadline";

            if (ATrace_isEnabled()) {
                ATrace_beginSection(automatic ? "BFP pre-draw auto" : "BFP pre-draw target");
                ATrace_endSection();
            }
        } else {
            (void)eglGetError();
            bamboo_frame_rates_invalidate_draw();
            presenter.draw_supported = false;
            sample_draw = false;
            reason = "draw_timestamp_rejected";
        }
    }

    if (!target_ns) restore_pending_timestamp();
    if (sample_draw) bamboo_frame_rates_stage_draw(frame.draw_started_ns, swap_ns, target_ns);

    report_route("system-egl", reason);
}
#endif

#if BAMBOO_ANDROID_FILAMENT_PACING
bool bamboo_present_request_filament(void) {
    presenter.filament_requested = true;
    return presenter.filament_ready && !presenter.filament_blocked;
}

void bamboo_present_invalidate_filament(void) {
    presenter.filament_ready = false;
}

static bool filament_supports_zero(EGLDisplay display, EGLSurface surface) {
    if (!presenter.filament_interval_checked) {
        presenter.filament_zero_supported = supports_zero(display, surface,
                                                          presenter.filament_requested);
        if (!presenter.filament_zero_supported) (void)eglGetError();
        presenter.filament_interval_checked = true;
    }

    return presenter.filament_zero_supported;
}

static void mark_minecraft_filament(const char *name) {
    if (ATrace_isEnabled()) {
        ATrace_beginSection(name);
        ATrace_endSection();
    }
}

static bool restore_filament(EGLDisplay display, EGLSurface surface) {
    if (!presenter.filament_overridden) return true;
    if (!eglSwapInterval(display, presenter.restore_interval) || !presentation_available(display))
        return false;

    const TimestampRestore restore = restore_presentation_time(display, surface,
                                                               presenter.set_target);
    if (restore == TIMESTAMP_RESTORE_FAILED) return false;
    if (restore == TIMESTAMP_RESTORE_IMMEDIATE) {
        mark_minecraft_filament("BFP Minecraft filament restore immediate");
    }

    presenter.timestamp_needs_reset = false;
    presenter.filament_overridden = false;
    mark_minecraft_filament("BFP Minecraft filament restore");

    return true;
}

static void mark_filament(const BambooFilamentFrame *pacing, const char *name) {
    if (pacing->tracing) {
        ATrace_beginSection(name);
        ATrace_endSection();
    }
}

static bool fail_filament_swap(const char *reason, EGLint error, EGLBoolean *result) {
    frame.filament_error = error == EGL_SUCCESS ? EGL_BAD_MATCH : error;
    __android_log_print(ANDROID_LOG_ERROR, TAG, "BFP filament failure reason=%s egl=0x%x",
                        reason, frame.filament_error);
    *result = EGL_FALSE;
    return true;
}

static bool decline_filament_swap(EGLDisplay display, EGLSurface surface, const char *reason,
                                  EGLint error, bool blocked, EGLBoolean *result) {
    if (!presenter.filament_requested) return fail_filament_swap(reason, error, result);

    bamboo_filament_cancel_frame();
    presenter.filament_ready = false;
    presenter.filament_blocked |= blocked;
    __android_log_print(ANDROID_LOG_WARN, TAG,
                        "BFP Minecraft filament hand-back reason=%s egl=0x%x", reason, error);

    if (!restore_filament(display, surface)) {
        const EGLint restore_error = eglGetError();

        return fail_filament_swap("restore_failed",
                                  restore_error == EGL_SUCCESS ? EGL_BAD_SURFACE : restore_error,
                                  result);
    }

    mark_minecraft_filament("BFP Minecraft filament native fallback");

    return false;
}

static bool filament_swap(BambooFilamentFrame *pacing, EGLDisplay display, EGLSurface surface,
                          EGLBoolean *result) {
    if (!filament_supports_zero(display, surface)) {
        return decline_filament_swap(display, surface, "zero_unsupported", EGL_BAD_MATCH, true,
                                     result);
    }

    if (!presentation_available(display)) {
        return decline_filament_swap(display, surface, "timestamp_unsupported", EGL_BAD_MATCH, true,
                                     result);
    }

    // MobileGL can reapply its requested interval when its native context is rebound.
    if (!eglSwapInterval(display, 0)) {
        return decline_filament_swap(display, surface, "zero_rejected", eglGetError(), true,
                                     result);
    }

    if (presenter.filament_requested) presenter.filament_overridden = true;

    pacing->native_zero = true;
    mark_filament(pacing, "BFP filament native zero");

#if BAMBOO_ANDROID_FRAME_TIMELINE
    const BambooFrameTrace trace = bamboo_frame_begin(display, surface, presenter.generation);
#endif
    if (!bamboo_filament_recheck_frame()) {
#if BAMBOO_ANDROID_FRAME_TIMELINE
        bamboo_frame_end(trace, false, EGL_BAD_MATCH);
#endif
        return decline_filament_swap(display, surface, "timeline_invalidated", EGL_BAD_MATCH, false,
                                     result);
    }

    if (!presenter.set_target(display, surface, pacing->requested_ns)) {
        const EGLint error = eglGetError();
#if BAMBOO_ANDROID_FRAME_TIMELINE
        bamboo_frame_end(trace, false, error);
#endif
        return decline_filament_swap(display, surface, "timestamp_rejected", error, true, result);
    }
#if BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_frame_target(trace, pacing->requested_ns, pacing->submitted_deadline_ns);
#endif
    // The verified full-frame path owns exactly one EGL attempt, even on failure.
    if (pacing->tracing) ATrace_beginSection("BFP filament native swap");

    *result = eglSwapBuffers(display, surface);
    if (pacing->tracing) ATrace_endSection();

    pacing->native_ok = *result == EGL_TRUE;
    const EGLint error = pacing->native_ok ? EGL_SUCCESS : eglGetError();
#if BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_frame_end(trace, pacing->native_ok, error);
#endif
    if (!pacing->native_ok) return fail_filament_swap("native_swap", error, result);

    mark_filament(pacing, pacing->fallback ? "BFP filament fallback" : "BFP filament target");
    report_route("system-egl", "filament");

    return true;
}
#endif

#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
bool bamboo_present_native_swap(EGLDisplay display, EGLSurface surface, ANativeWindow *window,
                                bool full_frame, EGLBoolean *result) {
    if (!frame_open || window != presenter.window) {
        return false;
    }

    if (frame.dispatched) {
#if BAMBOO_ANDROID_SWAPPY
        *result = frame.handled && frame.ok ? EGL_TRUE : EGL_FALSE;
#else
        *result = EGL_FALSE;
#endif
        return true;
    }

    frame.dispatched = true;
#if BAMBOO_ANDROID_FILAMENT_PACING
    BambooFilamentFrame *const filament = bamboo_filament_active_frame();
#endif
    const EGLContext context = eglGetCurrentContext();
    if (context == EGL_NO_CONTEXT || display != eglGetCurrentDisplay() ||
        surface != eglGetCurrentSurface(EGL_DRAW)) {
#if BAMBOO_ANDROID_DRAW_PACING
        presenter.draw_checked = false;
#endif
        bamboo_frame_rates_before_swap(display, surface, false);
#if BAMBOO_ANDROID_FILAMENT_PACING
        if (filament && !presenter.filament_requested) {
            return fail_filament_swap("context_mismatch", EGL_BAD_MATCH, result);
        }
        if (presenter.filament_requested) {
            presenter.filament_ready = false;

            if (filament) {
                bamboo_filament_cancel_frame();
                mark_minecraft_filament("BFP Minecraft filament native fallback");
            }

            if (presenter.filament_overridden) {
                return fail_filament_swap("restore_context_mismatch", EGL_BAD_SURFACE, result);
            }
        }
#endif
#if BAMBOO_ANDROID_SWAPPY
        release_swappy();
        presenter.zero_confirmed = false;
#endif
        report_route("system-egl", "context_mismatch");

        return false;
    }

    if (display != presenter.native_display || surface != presenter.native_surface ||
        context != presenter.native_context) {
#if BAMBOO_ANDROID_DRAW_PACING
        presenter.draw_checked = false;
        bamboo_frame_rates_invalidate_draw();
        frame.draw_plan = (BambooDrawPlan){0};
#endif
#if BAMBOO_ANDROID_SWAPPY
        release_swappy();
        presenter.blocked = NULL;
        presenter.zero_confirmed = false;
        presenter.interval_checked = false;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
        presenter.filament_interval_checked = false;
        presenter.filament_ready = false;
        presenter.filament_blocked = false;
        presenter.filament_overridden = false;
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
        presenter.binding++;
        presenter.presentation_checked = false;
#endif
        presenter.native_display = display;
        presenter.native_surface = surface;
        presenter.native_context = context;
    }

    const bool interval_unconfirmed = presenter.mode != BAMBOO_PRESENT_EGL &&
        set_interval_observer && (!native_interval.accepted ||
            native_interval.interval != presenter.interval || native_interval.display != display ||
            native_interval.surface != surface);
#if BAMBOO_ANDROID_DRAW_PACING
    const bool wants_draw = presenter.mode == BAMBOO_PRESENT_DRAW && frame.draw_started_ns > 0;
    if (presenter.policy_changed) bamboo_frame_rates_invalidate_draw();
    const BambooFpsPacer *pacer = bamboo_pacing_limiter();
    // Fractional cadences often use automatic timestamps. Only measure
    // post-swap GPU work for explicit, integer multi-refresh deadlines.
    const bool sample_tail = presenter.mode == BAMBOO_PRESENT_DEADLINE &&
        pacer->reported_cap_millihz && presenter.target.vblanks >= 2 && pacer->last_wake_ns > 0;
    const int64_t entered = sample_tail ? bamboo_monotonic_ns() : 0;
    const bool sample_draw =
                             bamboo_frame_rates_before_swap(display, surface,
                                 !interval_unconfirmed && (sample_tail || (wants_draw &&
                                     draw_swap_supported(display, surface))));
    if (sample_draw && sample_tail)
        bamboo_frame_rates_stage_draw(pacer->last_wake_ns, entered, 0);
#else
    bamboo_frame_rates_before_swap(display, surface, false);
#endif
    if (interval_unconfirmed) {
#if BAMBOO_ANDROID_SWAPPY
        return use_system_egl("native_interval_unconfirmed", result);
#else
        restore_pending_timestamp();
        report_route("system-egl", "native_interval_unconfirmed");
        return false;
#endif
    }
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (filament) {
        if (!full_frame || (presenter.filament_requested &&
                            (!presenter.filament_ready || presenter.interval != 1))) {
            return decline_filament_swap(display, surface, full_frame
                                         ? "binding_or_interval_changed" : "partial_damage",
                                         EGL_BAD_MATCH, false, result);
        }

        return filament_swap(filament, display, surface, result);
    }
    if (presenter.filament_requested) {
        if (!restore_filament(display, surface)) {
            const EGLint error = eglGetError();
            return fail_filament_swap("restore_failed",
                                      error == EGL_SUCCESS ? EGL_BAD_SURFACE : error, result);
        }

        if (full_frame && !presenter.filament_blocked) {
            frame.filament_compatible = filament_supports_zero(display, surface) &&
                presentation_available(display);
            if (!frame.filament_compatible) (void)eglGetError();
        }
    }
#endif
#if BAMBOO_ANDROID_SWAPPY
    if (presenter.mode == BAMBOO_PRESENT_SWAPPY)
        return swap_swappy(display, surface, window, full_frame, result);
    const bool leaving_swappy = presenter.interval_overridden;
    if (!restore_system_interval(result)) return true;
    if (leaving_swappy) restore_pending_timestamp();
#else
    (void)full_frame;
#endif
    const char *fallback = presenter.policy_reason;
#if BAMBOO_ANDROID_DRAW_PACING
    if (wants_draw) {
        prepare_draw_swap(display, surface, sample_draw);
        // MobileGL executes its ordinary native EGL submission with its damage region.
        return false;
    }
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    if (presenter.mode == BAMBOO_PRESENT_DEADLINE) {
        if (use_composition_slot(display, surface)) {
            frame.slot_selected = true;
            report_route("system-egl", presenter.target.vblanks == 1 ? "single_refresh" :
                presenter.target.vblanks ? "composition_deadline" : "fractional_deadline");
            return false;
        }

        if (!presenter.reported_backend || presenter.policy_changed)
            fallback = "deadline_unavailable";
    }
#endif
    restore_pending_timestamp();
    if (fallback) report_route("system-egl", fallback);

    return false;
}
#endif

void bamboo_present_set_restore_interval(int interval) {
    presenter.restore_interval = interval;
}

void bamboo_present_attach(struct ANativeWindow *window, unsigned generation) {
#if BAMBOO_ANDROID_SWAPPY
    presenter.blocked = NULL;
    presenter.interval_overridden = false;
    presenter.zero_confirmed = false;
    presenter.interval_checked = false;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    presenter.filament_interval_checked = false;
    presenter.filament_ready = false;
    presenter.filament_blocked = false;
    presenter.filament_overridden = false;
#endif
    presenter.window = window;
    presenter.generation = generation;
    presenter.reported_backend = NULL;
}

void bamboo_present_detach(void) {
    if (!presenter.window) {
        return;
    }

    bamboo_frame_detach();
    bamboo_frame_rates_detach();
#if BAMBOO_ANDROID_PERFORMANCE_TUNER
    bamboo_performance_tuner_reset_interval();
#endif
#if BAMBOO_ANDROID_SWAPPY
    release_swappy();
    if (presenter.interval_overridden && eglGetCurrentDisplay() == presenter.native_display &&
        eglGetCurrentSurface(EGL_DRAW) == presenter.native_surface && !restore_interval()) {
        __android_log_print(ANDROID_LOG_WARN, TAG, "Unable to restore retiring EGL interval: 0x%x",
                            eglGetError());
    }
    presenter.interval_overridden = false;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (presenter.filament_overridden && eglGetCurrentContext() == presenter.native_context &&
        eglGetCurrentDisplay() == presenter.native_display &&
        eglGetCurrentSurface(EGL_DRAW) == presenter.native_surface &&
        !restore_filament(presenter.native_display, presenter.native_surface)) {
        __android_log_print(ANDROID_LOG_WARN, TAG,
                            "Unable to restore retiring Filament binding: 0x%x", eglGetError());
    }
    presenter.filament_overridden = false;
    presenter.filament_ready = false;
#endif
#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
    if (presenter.timestamp_needs_reset && eglGetCurrentDisplay() == presenter.native_display &&
        eglGetCurrentSurface(EGL_DRAW) == presenter.native_surface) {
        restore_pending_timestamp();
    }
    presenter.timestamp_needs_reset = false;
    presenter.native_context = EGL_NO_CONTEXT;
    presenter.native_display = EGL_NO_DISPLAY;
    presenter.native_surface = EGL_NO_SURFACE;
#endif
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_PRESENT_DETACHED generation=%u",
                        presenter.generation);
    presenter.window = NULL;
}

void bamboo_present_begin_frame(int interval, BambooDisplayTiming display,
                                BambooPresentTiming target, BambooPresentMode mode,
                                const char *reason) {
    presenter.policy_changed = presenter.interval != interval ||
        presenter.display.revision != display.revision ||
        presenter.target.period_ns != target.period_ns || presenter.mode != mode;
#if BAMBOO_ANDROID_SWAPPY
    if (presenter.interval != interval) presenter.blocked = NULL;
#endif
    presenter.interval = interval;
    presenter.display = display;
    presenter.target = target;
    presenter.mode = mode;
    presenter.policy_reason = reason;
#if BAMBOO_ANDROID_FRAME_TIMELINE
    observation.trace = (BambooFrameTrace){0};
    observation.target = 0;
    observation.returned = false;
    observation.error = EGL_SUCCESS;
#endif
#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
    frame.dispatched = false;
#endif
#if BAMBOO_ANDROID_SWAPPY
    frame.handled = false;
    frame.paced = false;
    frame.ok = false;
    frame.skip_on_failure = false;
    frame.error = EGL_SUCCESS;
#endif
#if BAMBOO_ANDROID_DEADLINE_PACING
    frame.slot_selected = false;
#endif
#if BAMBOO_ANDROID_DRAW_PACING
    frame.draw_started_ns = 0;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    frame.filament_error = EGL_SUCCESS;
    frame.filament_compatible = false;
#endif
    frame_open = true;
#if BAMBOO_ANDROID_PERFORMANCE_TUNER
    bamboo_performance_tuner_begin_swap();
#endif
}

BambooSwapResult bamboo_present_end_frame(bool outer_ok, int outer_error) {
    frame_open = false;
#if BAMBOO_ANDROID_DEADLINE_PACING
    bamboo_pacing_complete_slot(frame.slot_selected && outer_ok);
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    BambooFilamentFrame *const filament = bamboo_filament_active_frame();
    if (filament) {
        filament->outer_ok = outer_ok;
    }
    if (presenter.filament_requested) {
        presenter.filament_ready = outer_ok &&
            (filament ? filament->native_ok : frame.filament_compatible && presenter.set_target);
    }
    if (frame.filament_error != EGL_SUCCESS) {
        return (BambooSwapResult){.status = BAMBOO_SWAP_ERROR, .error = frame.filament_error};
    }
#endif
#if BAMBOO_ANDROID_PERFORMANCE_TUNER
#if BAMBOO_ANDROID_SWAPPY
    bamboo_performance_tuner_end_swap(outer_ok && (!frame.handled || frame.ok),
                                      frame.handled && frame.ok);
#else
    bamboo_performance_tuner_end_swap(outer_ok, false);
#endif
#endif
#if BAMBOO_ANDROID_SWAPPY
    if (frame.handled) {
        if (frame.skip_on_failure && outer_error != EGL_CONTEXT_LOST) {
            return (BambooSwapResult){.status = BAMBOO_SWAP_SKIPPED, .paced = frame.paced};
        }

        if (!frame.ok) {
            return (BambooSwapResult){
                .status = BAMBOO_SWAP_ERROR, .paced = frame.paced,
                .error = frame.error != EGL_SUCCESS ? frame.error : outer_error,
            };
        }
    }
    if (frame.paced)
        return (BambooSwapResult){.status = outer_ok ? BAMBOO_SWAP_OK : BAMBOO_SWAP_ERROR,
                                  .error = outer_error, .paced = true};
#endif
#if BAMBOO_ANDROID_SWAPPY
    if (!frame.dispatched) {
        report_route("system-egl",
                     bamboo_swappy_available() ? "renderer_bypass" : "swappy_unavailable");
    }
#elif BAMBOO_ANDROID_DEADLINE_PACING
    if (!frame.dispatched) report_route("system-egl", "renderer_bypass");
#else
    report_route("system-egl", "system_build");
#endif
    return (BambooSwapResult){
        .status = outer_ok ? BAMBOO_SWAP_OK : BAMBOO_SWAP_ERROR, .error = outer_error,
#if BAMBOO_ANDROID_FILAMENT_PACING
        .paced = presenter.filament_requested && filament && filament->native_ok && outer_ok,
#endif
    };
}
