#include "present/fps_pacer.h"
#include "present/frame_schedule.h"
#include <stdlib.h>
#include <assert.h>
#include <stdio.h>

static BambooDisplayTiming panel = {1, 120000, 120000, 120000};

static int64_t tick(BambooFpsPacer *p, int fps, int64_t now) {
    bamboo_fps_present(p, false, false, false, NULL);
    return bamboo_fps_plan(p, fps, panel, now);
}

// Feed real scheduling code successive callback snapshots, not preselected targets.
static void test_slot_aligned_cadence(int fps, int64_t tick, int64_t work) {
    BambooFpsPacer p = {0};
    BambooFrameSchedule schedule = {0};
    const BambooFrameSurface surface = {1, 1};
    const int64_t period = (tick * 120 + fps / 2) / fps;
    int64_t now = 10 * tick, anchor = 0;
    int64_t last = 0;

    for (int i = 0; i <= 120; ++i) {
        const int64_t submit = now + work;
        const int64_t first = submit / tick + 1;
        BambooDisplaySlot slots[6];

        for (int j = 0; j < 6; ++j) {
            const int64_t cutoff = (first + j) * tick;
            slots[j] = (BambooDisplaySlot){submit, cutoff, cutoff + tick, first + j,
                panel.revision};
        }

        assert(bamboo_frame_schedule_choose(&schedule, surface, panel, 1, fps * 1000, submit,
            1000000, NULL, slots, 6) == BAMBOO_PLAN_SELECTED);
        assert(bamboo_frame_schedule_verify(&schedule, surface, panel.revision, submit, NULL)
            == BAMBOO_PLAN_VERIFIED);
        bamboo_frame_schedule_finish(&schedule, true);
        assert(schedule.panel_ns == tick && schedule.period_ns == period);
        if (!i) anchor = schedule.cutoff_ns;
        if (last) {
            const int64_t gap = schedule.cutoff_ns - last;
            assert(gap == (120 / fps) * tick || gap == ((120 + fps - 1) / fps) * tick);
        }

        last = schedule.cutoff_ns;
        assert(llabs(last - (anchor + i * period)) <= tick / 2 + 120);

        if (!schedule.vblanks) {
            // Test fractional presentation rounding independently of the CPU clock.
            now = anchor + i * period;
            continue;
        }

        const BambooFpsSlot slot = {last, schedule.period_ns,
                                    schedule.revision, schedule.target_millihz, 0};
        bamboo_fps_present(&p, false, true, true, &slot);
        const int64_t done = submit + 500000;
        const int64_t wake = bamboo_fps_plan(&p, fps, panel, done);
        assert(wake == anchor + i * period);
        now = wake;
    }

    if (!schedule.vblanks) return;

    // A missing forecast must not change the period or re-anchor to swap return.
    bamboo_fps_present(&p, false, true, true, NULL);
    assert(bamboo_fps_plan(&p, fps, panel, now + work) == now + period);
    bamboo_fps_present(&p, false, false, false, NULL);
    assert(!bamboo_fps_plan(&p, fps, panel, now + period));
    assert(p.period_ns == INT64_C(1000000000) / fps);
}

int main(void) {
    BambooFpsPacer p = {0};
    const int64_t t = 1000000000, d = 1000000000 / 60;
    BambooFpsPacer late = {0};

    bamboo_fps_present(&late, false, true, true, NULL);
    assert(!bamboo_fps_plan(&late, 90, panel, t));
    int64_t now = t;
    for (int i = 1; i <= 180; ++i) {
        bamboo_fps_present(&late, false, true, true, NULL);
        now = bamboo_fps_plan(&late, 90, panel, now + 9000000);
        assert(now == t + i * INT64_C(11111111));
    }

    assert(llabs(now - t - INT64_C(2000000000)) < 100);
    bamboo_fps_present(&late, false, true, true, NULL);
    assert(!bamboo_fps_plan(&late, 90, panel, now + 13000000));
    assert(late.next_deadline_ns == now + 22222222);
    BambooFpsPacer gpu = {0};
    BambooFpsSlot slot = {t, d, 1, 60000, 3000000};
    bamboo_fps_present(&gpu, false, true, true, &slot);
    assert(bamboo_fps_plan(&gpu, 60, panel, t - 5000000) == t - 3000000);
    assert(gpu.next_deadline_ns == t + d);
    bamboo_fps_present(&gpu, false, true, true, NULL);
    assert(bamboo_fps_plan(&gpu, 60, panel, t) == t + d);
    assert(!tick(&p, 60, t));
    assert(!tick(&p, 60, t + d + 3000000));
    assert(tick(&p, 60, t + d + 5000000) == t + 2 * d);
    assert(!tick(&p, 60, t + 6 * d));
    assert(tick(&p, 60, t + 6 * d + 1) == t + 7 * d);
    assert(!tick(&p, 90, t + 8 * d));
    assert(p.reported_cap_millihz == 90000);
    bamboo_fps_present(&p, false, false, false, NULL);
    assert(p.reported_cap_millihz == 90000);
    bamboo_fps_present(&p, false, false, false, NULL);
    assert(!p.reported_cap_millihz && !p.next_deadline_ns);

    for (int i = 0; i < 3; i++) {
        bamboo_fps_present(&p, false, true, false, NULL);
        assert(!bamboo_fps_plan(&p, 120, panel, t));
        assert(!p.next_deadline_ns);
    }

    bamboo_fps_present(&p, true, false, false, NULL);
    assert(!bamboo_fps_plan(&p, 60, panel, t) && !p.next_deadline_ns);
    assert(!tick(&p, 120, t));
    assert(tick(&p, 120, t + 1) > t);
    panel.revision++;
    assert(!tick(&p, 120, t + 2));
    assert(!tick(&p, 260, t + 3) && !p.reported_cap_millihz);

    // Nominal 120.0 Hz (8.333 ms) and real OLED 117.7 Hz (8.49 ms) panels.
    test_slot_aligned_cadence(60, 8333333, 5000000);
    test_slot_aligned_cadence(60, 8490000, 5000000);
    test_slot_aligned_cadence(60, 8490000, 11000000);
    test_slot_aligned_cadence(90, 8333333, 5000000);
    test_slot_aligned_cadence(90, 8490000, 5000000);
    test_slot_aligned_cadence(45, 8490000, 5000000);
    test_slot_aligned_cadence(30, 8490000, 5000000);
    puts("FPS pacer passed");
}
