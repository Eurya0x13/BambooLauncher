#ifndef BAMBOO_PRESENT_TIMING_H
#define BAMBOO_PRESENT_TIMING_H

#include <stdbool.h>
#include <stdint.h>

#define BAMBOO_FRAME_RATE_UNKNOWN UINT32_MAX

typedef struct {
    unsigned revision;
    int physical_millihz;
    int effective_millihz;
    int max_millihz;
} BambooDisplayTiming;

typedef struct {
    uint64_t period_ns;
    unsigned vblanks;
} BambooPresentTiming;

// The renderer can observe changes with one atomic read. Copy the coherent
// snapshot when the revision changes or when binding a new Surface.
unsigned bamboo_display_revision(void);
unsigned bamboo_display_geometry_revision(void);
BambooDisplayTiming bamboo_display_timing(void);

// An optional trusted FPS ceiling can narrow the fixed cadence. Zero means the
// game has supplied no ceiling. A non-positive interval disables host pacing.
BambooPresentTiming bamboo_present_timing(BambooDisplayTiming display, int interval,
                                          unsigned trusted_fps_millihz);
// For a single-interval pacing request, require a cadence close to the client's
// explicit target, or the app's display rate when the client supplies no cap.
bool bamboo_present_matches_rate(BambooDisplayTiming display, BambooPresentTiming timing,
                                 unsigned trusted_fps_millihz);
// The deadline backend can also place an explicit rate between refresh divisors.
// A positive period with zero vblanks means the spacing varies by frame.
BambooPresentTiming bamboo_deadline_timing(BambooDisplayTiming display, unsigned target_millihz);

#endif
