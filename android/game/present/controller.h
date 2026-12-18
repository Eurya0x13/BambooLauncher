#ifndef BAMBOO_PACING_CONTROLLER_H
#define BAMBOO_PACING_CONTROLLER_H

#include "present_timing.h"
#include "presenter.h"
#include "fps_pacer.h"

BambooFpsPacer *bamboo_pacing_limiter(void);
void bamboo_pacing_vulkan_present(bool accepted, const BambooFpsSlot *slot);
#if BAMBOO_ANDROID_DEADLINE_PACING
#include "frame_schedule.h"
#endif

struct ANativeActivity;
typedef struct {
    // Last interval accepted by the renderer's EGL API, or EGL's initial default of 1.
    // MobileGL acknowledges its virtual state separately from the native driver's result.
    int interval;
    bool requested, accepted, binding_confirmed, paced;
    unsigned generation;
    struct ANativeWindow *surface;
} BambooPacingWindow;

void bamboo_pacing_start(struct ANativeActivity *activity, const char *renderer);
void bamboo_pacing_stop(void);
void bamboo_pacing_bind(BambooPacingWindow *window, struct ANativeWindow *surface,
                        unsigned generation);
void bamboo_pacing_unbind(BambooPacingWindow *window);
void bamboo_pacing_reapplied(BambooPacingWindow *window, bool accepted);
void bamboo_pacing_interval(BambooPacingWindow *window, int interval, bool accepted);
void bamboo_pacing_context_changed(void);
BambooDisplayTiming bamboo_pacing_display_timing(void);
unsigned bamboo_pacing_display_vote(void);
int bamboo_pacing_target_millihz(void);
// Always vote the peak display refresh rate on non-EGL surfaces (such as Vulkan swapchains)
// so FPS limiting paces on top of peak refresh granularity instead of downshifting panel modes.
void bamboo_pacing_vote_surface(struct ANativeWindow *surface, unsigned generation);
void bamboo_pacing_reapply_surface_vote(void);
void bamboo_pacing_clear_surface_vote(struct ANativeWindow *surface, unsigned generation);
// The requested cap is valid for this swap even when a pre-draw wait owns pacing.
// Zero selects the display cadence. Only a handoff allows the swap to wait.
void bamboo_pacing_offer(BambooPacingWindow *window, unsigned target_millihz, bool handoff);
// Returns the CPU work budget for this frame, independently of who owns
// the limiter. Zero means neither a cap nor display timing is available.
int64_t bamboo_pacing_begin(BambooPacingWindow *window);
BambooSwapResult bamboo_pacing_end(bool ok, int error);

#if BAMBOO_ANDROID_DRAW_PACING
// Returns ownership for this draw, including a wait interrupted by a lifecycle change.
bool bamboo_pacing_prepare_draw(BambooPacingWindow *window, int fps);
#endif

#if BAMBOO_ANDROID_DEADLINE_PACING
bool bamboo_pacing_select_slot(unsigned binding, const BambooDisplaySlot *slots, size_t count);
// A zero timestamp on a confirmed slot leaves this swap on automatic EGL timing.
bool bamboo_pacing_confirm_slot(unsigned binding, int64_t *timestamp);
void bamboo_pacing_complete_slot(bool submitted);
#endif
#endif
