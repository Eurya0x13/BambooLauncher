#include "fps_pacer.h"

void bamboo_fps_present(BambooFpsPacer *p, bool owned, bool vsync, bool deadline,
                        const BambooFpsSlot *slot) {
    if (p->reported_cap_millihz && ++p->age >= 2) *p = (BambooFpsPacer){0};
    if (p->vsync != vsync || p->deadline != deadline) p->next_deadline_ns = 0;

    p->slot = (deadline && slot) ? *slot : (BambooFpsSlot){0};
    p->pending = true;
    p->owned = owned;
    p->vsync = vsync;
    p->deadline = deadline;
}

int64_t bamboo_fps_plan(BambooFpsPacer *p, int fps, BambooDisplayTiming mode, int64_t now) {
    if (fps <= 0 || fps >= 260) {
        *p = (BambooFpsPacer){0};
        return 0;
    }

    const unsigned rate = (unsigned)fps * 1000;
    const bool reset = p->reported_cap_millihz != rate || p->revision != mode.revision ||
        !p->next_deadline_ns;
    p->reported_cap_millihz = rate;
    p->age = 0;
    p->pending = false;
    p->revision = mode.revision;

    if (p->owned || (p->vsync && mode.effective_millihz > 0 &&
                     fps * 1000 >= mode.effective_millihz - 500)) {
        p->next_deadline_ns = 0;
        return 0;
    }

    if (reset) p->period_ns = INT64_C(1000000000) / fps;

    const BambooFpsSlot *slot = &p->slot;
    if (slot->cap_millihz == rate && slot->revision == mode.revision && slot->period_ns > 0) {
        const int64_t grid = slot->deadline_ns;
        if (grid > now - slot->period_ns && grid <= now + slot->period_ns) {
            p->period_ns = slot->period_ns;
            p->next_deadline_ns = grid + p->period_ns;

            // Only the wake moves. Never accumulate GPU lead in the phase
            // or carry it into a frame without a verified timestamp.
            const int64_t wake = grid - slot->advance_ns;

            return wake > now ? wake : 0;
        }
    }

    // Fractional presentation may alternate one and two ticks. Keep draw starts
    // on the game clock so a short tick still has a full frame of CPU budget.
    if (reset || now >= p->next_deadline_ns + p->period_ns) {
        p->next_deadline_ns = now + p->period_ns;
        return 0;
    }

    const int64_t wake = p->next_deadline_ns;
    p->next_deadline_ns += p->period_ns;

    return wake > now ? wake : 0;
}
