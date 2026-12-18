#ifndef BAMBOO_PRESENTER_H
#define BAMBOO_PRESENTER_H

#include "present_timing.h"
#include <stdbool.h>
#include <stdint.h>
#if BAMBOO_ANDROID_DRAW_PACING
#include "draw_pacing.h"
#endif

struct ANativeWindow;

typedef enum {
    BAMBOO_SWAP_OK,
    BAMBOO_SWAP_SKIPPED,
    BAMBOO_SWAP_ERROR,
} BambooSwapStatus;

typedef struct {
    BambooSwapStatus status;
    int error;
    bool paced;
} BambooSwapResult;

typedef enum {
    BAMBOO_PRESENT_EGL,
    BAMBOO_PRESENT_DEADLINE,
    BAMBOO_PRESENT_SWAPPY,
    BAMBOO_PRESENT_DRAW,
} BambooPresentMode;

// The render thread owns the binding, through the end of the outer EGL swap.
void bamboo_present_attach(struct ANativeWindow *window, unsigned generation);
void bamboo_present_detach(void);
void bamboo_present_set_restore_interval(int interval);
uint64_t bamboo_present_interval_revision(void);
bool bamboo_present_interval_confirmed(int interval, uint64_t previous_revision);
void bamboo_present_begin_frame(int interval, BambooDisplayTiming display,
                                BambooPresentTiming target, BambooPresentMode mode,
                                const char *system_reason);
BambooSwapResult bamboo_present_end_frame(bool outer_ok, int outer_error);

#if BAMBOO_ANDROID_DRAW_PACING
void bamboo_present_stage_draw(int64_t started_ns, BambooDrawPlan plan, int64_t panel_ns);
#endif

#if BAMBOO_ANDROID_FRAME_TIMELINE
void bamboo_present_start_frame_observers(const char *renderer_library);
void bamboo_present_stop_frame_observers(void);
#endif

bool bamboo_present_start_native_hook(const char *renderer_library, bool observe_only);
void bamboo_present_stop_native_hook(void);

#if BAMBOO_ANDROID_FILAMENT_PACING
// Opt-in renderer compatibility is established by a successful ordinary native swap.
bool bamboo_present_request_filament(void);
void bamboo_present_invalidate_filament(void);
#endif

#if BAMBOO_ANDROID_SWAPPY || BAMBOO_ANDROID_DEADLINE_PACING
// MobileGL supplies the actual EGL handles. Returning true consumes this swap.
bool bamboo_present_native_swap(void *display, void *surface, struct ANativeWindow *window,
                                bool full_frame, unsigned int *result);
#endif
#if BAMBOO_ANDROID_SWAPPY
bool bamboo_swappy_available(void);
bool bamboo_swappy_bind(struct ANativeWindow *window, uint64_t target_ns);
bool bamboo_swappy_set_target(uint64_t target_ns);
void bamboo_swappy_detach(void);
unsigned int bamboo_swappy_submit(void *display, void *surface, int *error);
#endif

#endif
