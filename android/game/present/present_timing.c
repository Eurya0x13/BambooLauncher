#include "present_timing.h"

#define MILLIHERTZ_NANOSECONDS UINT64_C(1000000000000)

static uint64_t ceil_div(uint64_t numerator, uint64_t denominator) {
    return (numerator + denominator - 1) / denominator;
}

BambooPresentTiming bamboo_present_timing(BambooDisplayTiming display, int interval,
                                          unsigned trusted_fps_millihz) {
    const int base = display.physical_millihz > 0 ? display.physical_millihz
        : display.effective_millihz;

    if (base <= 0 || interval <= 0) {
        return (BambooPresentTiming){0};
    }

    unsigned vblanks = (unsigned)interval;
    unsigned rate = trusted_fps_millihz;

    if (display.effective_millihz > 0 && (!rate || (unsigned)display.effective_millihz < rate))
        rate = (unsigned)display.effective_millihz;

    if (rate) {
        // The app's reported refresh and the client's nominal FPS may each
        // differ from the panel by the 1000/1001 convention or mHz rounding.
        const unsigned capped_vblanks = (unsigned)ceil_div(
            1000 * (2 * (uint64_t)base - 1), 1001 * (2 * (uint64_t)rate + 1));

        if (capped_vblanks > vblanks) {
            vblanks = capped_vblanks;
        }
    }

    const uint64_t tick_ns = MILLIHERTZ_NANOSECONDS / (unsigned)base;
    if (tick_ns > (uint64_t)INT64_MAX / vblanks) {
        return (BambooPresentTiming){0};
    }

    return (BambooPresentTiming){.period_ns = tick_ns * vblanks, .vblanks = vblanks};
}

bool bamboo_present_matches_rate(BambooDisplayTiming display, BambooPresentTiming timing,
                                 unsigned trusted_fps_millihz) {
    const int app_rate = display.effective_millihz > 0
        ? display.effective_millihz : display.physical_millihz;
    const unsigned requested = trusted_fps_millihz ? trusted_fps_millihz
        : app_rate > 0 ? (unsigned)app_rate : 0;
    if (!timing.period_ns || !requested) return false;

    const uint64_t actual = MILLIHERTZ_NANOSECONDS / timing.period_ns;
    const uint64_t difference = actual > requested ? actual - requested : requested - actual;

    return difference * 1000 <= (uint64_t)requested * 2;
}

BambooPresentTiming bamboo_deadline_timing(BambooDisplayTiming display, unsigned target_millihz) {
    if (display.physical_millihz <= 0) return (BambooPresentTiming){0};

    const BambooPresentTiming fixed = bamboo_present_timing(display, 1, target_millihz);
    if (bamboo_present_matches_rate(display, fixed, target_millihz)) return fixed;
    if (!target_millihz || target_millihz > (unsigned)display.physical_millihz ||
        (display.effective_millihz > 0 && target_millihz > (unsigned)display.effective_millihz)) {
        return (BambooPresentTiming){0};
    }

    return (BambooPresentTiming){.period_ns = MILLIHERTZ_NANOSECONDS / target_millihz};
}
