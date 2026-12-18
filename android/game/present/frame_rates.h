#ifndef BAMBOO_FRAME_RATES_H
#define BAMBOO_FRAME_RATES_H

#include <stdbool.h>
#include <stdint.h>

#include "draw_pacing.h"

// The swap thread supplies real Android EGL handles and confirms successful swaps.
bool bamboo_frame_rates_before_swap(void *display, void *surface, bool measure_draw);
void bamboo_frame_rates_after_swap(bool submitted);
void bamboo_frame_rates_detach(void);
void bamboo_frame_rates_stop(void);

void bamboo_frame_rates_stage_draw(int64_t started_ns, int64_t swap_ns, int64_t target_ns);
BambooDrawFeedback bamboo_frame_rates_draw_feedback(void);
void bamboo_frame_rates_invalidate_draw(void);

enum {
    BAMBOO_FRAME_METRIC_ESTIMATED = 0x8000,
    BAMBOO_FRAME_METRIC_UNAVAILABLE = UINT16_MAX,
};

typedef struct {
    uint16_t submit_fps;
    uint16_t present_fps;
    uint16_t present_interval_tenths_ms;
} BambooFrameMetrics;

// Each field uses the high bit for an estimate when its value is available.
void bamboo_frame_rates_show(bool visible);
BambooFrameMetrics bamboo_frame_rates_snapshot(void);
bool bamboo_frame_rates_uses_timestamps(void *display, void *surface);

// Vulkan supplies timings from its current swapchain on the render thread.
// An epoch of zero means the HUD is hidden.
uint64_t bamboo_frame_rates_hud_epoch(void);
void bamboo_frame_rates_record_vulkan(uint64_t epoch, const int64_t *present_ns, unsigned count,
                                      bool incomplete);
void bamboo_frame_rates_reset_hud(void);
// Last-resort present estimate used only when no compositor timestamps exist
// and presentation is known to be FIFO-paced (swap_interval >= 1).
void bamboo_frame_rates_set_fifo_fallback(bool fifo_active, int swap_interval, int refresh_millihz);

#endif
