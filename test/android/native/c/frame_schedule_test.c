#include "present/frame_schedule.h"

#include <assert.h>
#include <stdlib.h>

#define MS(x) (INT64_C(x) * 1000000)

static const int64_t tick = INT64_C(8333333);
static const BambooDisplayTiming display = {.revision = 4, .physical_millihz = 120000,
    .effective_millihz = 120000};
static const BambooFrameSurface surface = {2, 3};

#define FORECAST(seen, deadline) ((BambooCompositionForecast){ \
    .observed_ns = (seen), .deadline_ns = (deadline), .period_ns = tick, .latency_ns = tick, \
    .revision = 4, \
})

static BambooDisplaySlot slot(int64_t id, int64_t seen, int64_t deadline) {
    return (BambooDisplaySlot){
        .token = id, .observed_ns = seen, .deadline_ns = deadline, .present_ns = deadline+tick,
            .revision = 4,
    };
}

static void test_gate_and_submission() {
    BambooFrameSchedule state = {0};
    const BambooCompositionForecast prior = FORECAST(MS(21), MS(30));
    const BambooDisplaySlot slots[] = {
        slot(6, MS(22), MS(30)+tick),
        slot(5, MS(22), MS(30)),
        slot(3, MS(24), MS(30)),
    };

    assert(bamboo_frame_schedule_choose(&state, surface, display, 0, 120000, MS(23), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_VSYNC);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, BAMBOO_FRAME_RATE_UNKNOWN,
                                        MS(23), MS(1), &prior, slots, 3) == BAMBOO_PLAN_NO_CONTEXT);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(23), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_SELECTED);
    assert(state.slot.token == 5 && state.vblanks == 1 && state.last_present_ns == 0);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24),
                                        &FORECAST(MS(24), MS(30))) == BAMBOO_PLAN_VERIFIED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(25),
                                        &FORECAST(MS(25), MS(30))) == BAMBOO_PLAN_NONE);
    bamboo_frame_schedule_finish(&state, false);
    assert(state.last_present_ns == 0);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(23), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24),
                                        &FORECAST(MS(24), MS(30))) == BAMBOO_PLAN_VERIFIED);
    bamboo_frame_schedule_finish(&state, true);
    assert(state.last_present_ns == slots[1].present_ns);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(25), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_SELECTED);
    assert(state.slot.token == 6);
}

static void test_exact_binding_and_deadline() {
    BambooFrameSchedule state = {0};
    const BambooDisplaySlot slot30 = slot(5, MS(22), MS(30));
    const BambooCompositionForecast prior = FORECAST(MS(21), MS(30));

    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(40), MS(1), &prior,
                                        &slot30, 1) == BAMBOO_PLAN_NO_FORECAST);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(23), MS(1), &prior,
                                        &slot30, 1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, (BambooFrameSurface){2, 4}, display.revision,
                                        MS(24), &FORECAST(MS(24),
                                            MS(30))) == BAMBOO_PLAN_SURFACE_CHANGED);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(23), MS(1), &prior,
                                        &slot30, 1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision+1, MS(24),
                                       &FORECAST(MS(24), MS(30))) == BAMBOO_PLAN_MODE_CHANGED);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(23), MS(1), &prior,
                                        &slot30, 1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(30),
                                        &FORECAST(MS(29), MS(30))) == BAMBOO_PLAN_TOO_LATE);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(23), MS(1), &prior,
                                        &slot30, 1) == BAMBOO_PLAN_SELECTED);
    BambooCompositionForecast changed = FORECAST(MS(24), MS(30)-tick);
    changed.latency_ns = 2*tick; // Same proposed present; the inferred deadline changed by a cycle.
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24), &changed)
           == BAMBOO_PLAN_FORECAST_CHANGED);
}

static void test_fixed_division_and_mode_reset() {
    BambooFrameSchedule state = {0};
    const BambooDisplaySlot slots[] = {slot(5, MS(22), MS(30)), slot(6, MS(22), MS(30)+tick),
                                       slot(7, MS(22), MS(30)+2*tick)};
    const BambooCompositionForecast prior = FORECAST(MS(21), MS(30));

    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 60000, MS(23), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_SELECTED);
    assert(state.vblanks == 2 && state.slot.token == 5);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24),
                                        &FORECAST(MS(24), MS(30))) == BAMBOO_PLAN_VERIFIED);
    bamboo_frame_schedule_finish(&state, true);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 60000, MS(25), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_SELECTED);
    assert(state.slot.token == 7);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 120000, MS(25), MS(1), &prior,
                                        slots, 3) == BAMBOO_PLAN_SELECTED);
    assert(state.vblanks == 1 && state.slot.token == 5);
}

static void test_low_rate_keeps_a_usable_forecast(void) {
    BambooFrameSchedule state = {0};
    const int64_t next_cutoff = MS(30) + 4 * tick;
    const BambooDisplaySlot candidate = slot(8, MS(53), next_cutoff);

    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 30000, MS(54), MS(1),
                                        &FORECAST(MS(21), MS(30)), &candidate,
                                        1) == BAMBOO_PLAN_SELECTED);
    assert(state.vblanks == 4);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(55),
                                       &FORECAST(MS(55), next_cutoff)) == BAMBOO_PLAN_VERIFIED);
}

static void test_phase_change_can_reanchor(void) {
    BambooFrameSchedule state = {0};
    const BambooDisplaySlot initial = slot(5, MS(22), MS(30));
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 60000, MS(23), MS(1),
                                        &FORECAST(MS(21), MS(30)), &initial,
                                        1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24),
                                       &FORECAST(MS(24), MS(30))) == BAMBOO_PLAN_VERIFIED);
    bamboo_frame_schedule_finish(&state, true);

    const int64_t shifted_cutoff = MS(32) + 2 * tick;
    const BambooDisplaySlot shifted = slot(7, MS(41), shifted_cutoff);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 60000, MS(42), MS(1),
                                        &FORECAST(MS(40), shifted_cutoff), &shifted,
                                        1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(43),
                                       &FORECAST(MS(43), shifted_cutoff)) == BAMBOO_PLAN_VERIFIED);
    bamboo_frame_schedule_finish(&state, true);
    assert(state.last_present_ns == shifted.present_ns);
}

static void test_unsupported_cadence_leaves_the_game_in_control(void) {
    BambooFrameSchedule state = {0};
    const BambooDisplaySlot candidate = slot(5, MS(22), MS(30));
    const BambooDisplayTiming limited = {.revision = display.revision, .physical_millihz = 120000,
        .effective_millihz = 60000};

    assert(bamboo_frame_schedule_choose(&state, surface, limited, 1, 90000, MS(23), MS(1),
                                        &FORECAST(MS(21), MS(30)), &candidate,
                                        1) == BAMBOO_PLAN_CADENCE_UNSUPPORTED);
}

static void test_fractional_cadence(int refresh_millihz, unsigned cap, unsigned frames,
                                    unsigned refreshes) {
    BambooFrameSchedule state = {0};
    const BambooDisplayTiming mode = {.revision = 4, .physical_millihz = refresh_millihz,
        .effective_millihz = refresh_millihz};
    const int64_t panel = INT64_C(1000000000000) / refresh_millihz;
    const int64_t period = INT64_C(1000000000000) / cap;
    const int64_t anchor = MS(100);

    for (unsigned i = 0; i <= frames * 100; ++i) {
        const int64_t ideal = anchor + i * period;
        const int64_t now = ideal - 3 * panel / 2;
        const int64_t near = (ideal - anchor) / panel;
        BambooDisplaySlot slots[3];

        for (size_t j = 0; j < 3; ++j) {
            const int64_t index = near + 1 - (int64_t)j;
            const int64_t present = anchor + index * panel;
            slots[j] = (BambooDisplaySlot){now, present - panel / 2, present, index, mode.revision};
        }

        const int64_t last = state.last_present_ns;
        assert(bamboo_frame_schedule_choose(&state, surface, mode, 1, cap, now, MS(1), NULL, slots,
                                            3) == BAMBOO_PLAN_SELECTED);
        assert(state.vblanks == 0);
        assert(bamboo_frame_schedule_verify(&state, surface, mode.revision, now,
                                            NULL) == BAMBOO_PLAN_VERIFIED);
        bamboo_frame_schedule_finish(&state, true);
        assert(llabs(state.last_present_ns - ideal) <= panel / 2 + 1);

        if (i % frames == 0)
            assert(state.last_present_ns == anchor + (i / frames) * refreshes * panel);

        if (i) {
            const int64_t gap = state.last_present_ns - last;
            assert(gap == (refreshes / frames) * panel || gap == (refreshes / frames + 1) * panel);
        }
    }

    bamboo_frame_schedule_finish(&state, false);
    assert(state.last_present_ns == 0 && state.cadence_error_ns == 0);
}

static void test_fractional_miss_does_not_push_a_buffer_out(void) {
    BambooFrameSchedule state = {0};
    const BambooDisplaySlot first = slot(5, MS(22), MS(30));
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 90000, MS(23), MS(1), NULL,
                                        &first, 1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24),
                                        NULL) == BAMBOO_PLAN_VERIFIED);
    bamboo_frame_schedule_finish(&state, true);

    const int64_t now = first.present_ns + tick / 2;
    const BambooDisplaySlot late = slot(7, now, first.deadline_ns + 2 * tick);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 90000, now, MS(1), NULL, &late,
                                        1) == BAMBOO_PLAN_NO_SLOT);
    bamboo_frame_schedule_finish(&state, false);
    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 90000, now, MS(1), NULL, &late,
                                        1) == BAMBOO_PLAN_SELECTED);
}

static void test_single_refresh_collision(void) {
    const int rates[] = {60000, 90000, 120000, 144000, 165000};
    for (unsigned i = 0; i < sizeof rates / sizeof rates[0]; ++i) {
        BambooDisplayTiming mode = display;
        mode.physical_millihz = mode.effective_millihz = rates[i];
        const int64_t panel = INT64_C(1000000000000) / rates[i];
        const int64_t now = MS(50), cutoff = now + panel / 4;
        BambooDisplaySlot slots[] = {slot(6, now, cutoff + panel), slot(5, now, cutoff)};

        for (unsigned j = 0; j < 2; ++j) slots[j].present_ns = slots[j].deadline_ns + panel;

        BambooFrameSchedule state = {0};
        assert(bamboo_frame_schedule_choose(&state, surface, mode, 1, 0, now, 0, NULL, slots, 2)
            == BAMBOO_PLAN_SELECTED);
        assert(state.automatic_timestamp && state.slot.token == 5);
        assert(bamboo_frame_schedule_verify(&state, surface, mode.revision, now,
                                            NULL) == BAMBOO_PLAN_VERIFIED);
        bamboo_frame_schedule_finish(&state, true);
        const BambooFrameSchedule submitted = state;
        assert(bamboo_frame_schedule_choose(&state, surface, mode, 1, 0, now + 1, 0, NULL, slots, 2)
            == BAMBOO_PLAN_SELECTED);
        assert(!state.automatic_timestamp && state.slot.token == 6);
        assert(bamboo_frame_schedule_verify(&state, surface, mode.revision, cutoff + 1, NULL) ==
            BAMBOO_PLAN_TOO_LATE);
        bamboo_frame_schedule_finish(&state, false);
        assert(!state.last_present_ns);

        state = submitted;
        assert(bamboo_frame_schedule_choose(&state, (BambooFrameSurface){2, 4}, mode, 1, 0,
            now + 1, 0, NULL, slots, 2) == BAMBOO_PLAN_SELECTED);
        assert(state.automatic_timestamp);
        state = submitted;
        slots[0].deadline_ns += panel;
        slots[0].present_ns += panel;
        assert(bamboo_frame_schedule_choose(&state, surface, mode, 1, 0, now + 1, 0, NULL, slots, 2)
            == BAMBOO_PLAN_SELECTED);
        assert(state.automatic_timestamp && state.slot.token == 5);
    }
}

static void test_high_refresh(void) {
    BambooFrameSchedule state = {0};
    const struct { int millihz; unsigned cap, vblanks; } modes[] = {
        {144000, 144000, 1}, {144000, 72000, 2},
        {165000, 165000, 1}, {165000, 55000, 3},
    };

    for (unsigned i = 0; i < sizeof modes / sizeof modes[0]; ++i) {
        const BambooDisplayTiming mode = {.revision = i + 10, .physical_millihz = modes[i].millihz,
            .effective_millihz = modes[i].millihz};
        BambooDisplaySlot candidate = slot(5, MS(22), MS(26));
        candidate.present_ns = candidate.deadline_ns + INT64_C(1000000000000) / modes[i].millihz;
        candidate.revision = mode.revision;
        const BambooFramePlanResult result = bamboo_frame_schedule_choose(&state, surface, mode, 1,
            modes[i].cap, MS(23), MS(1), NULL, &candidate, 1);
        assert(state.vblanks == modes[i].vblanks);
        assert(result == BAMBOO_PLAN_SELECTED && state.last_present_ns == 0);
        assert(bamboo_frame_schedule_verify(&state, surface, mode.revision, MS(24),
                                            NULL) == BAMBOO_PLAN_VERIFIED);
        bamboo_frame_schedule_finish(&state, true);
    }
}

static void test_fast_frame_on_capped_cadence_keeps_slot(void) {
    BambooFrameSchedule state = {0};
    const int64_t d0 = MS(30);
    const BambooDisplaySlot first = slot(5, MS(22), d0);

    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 60000, MS(23), MS(1), NULL,
                                        &first, 1) == BAMBOO_PLAN_SELECTED);
    assert(bamboo_frame_schedule_verify(&state, surface, display.revision, MS(24),
                                        NULL) == BAMBOO_PLAN_VERIFIED);
    bamboo_frame_schedule_finish(&state, true);

    // A fast next frame finishes 10 ms before D2 (>1 panel early, still within the
    // 2-refresh 60 FPS horizon). It must keep slot D2 so eglPresentationTimeANDROID
    // holds it rather than falling back to NO_SLOT and bursting at 120 FPS.
    const int64_t d2 = d0 + 2 * tick;
    const int64_t now = d2 - MS(10);
    const BambooDisplaySlot next_slots[] = {slot(6, now, d0 + tick), slot(7, now, d2)};

    assert(bamboo_frame_schedule_choose(&state, surface, display, 1, 60000, now, MS(1), NULL,
                                        next_slots, 2) == BAMBOO_PLAN_SELECTED);
    assert(state.slot.token == 7);
}

int main(void) {
    test_gate_and_submission();
    test_exact_binding_and_deadline();
    test_fixed_division_and_mode_reset();
    test_low_rate_keeps_a_usable_forecast();
    test_phase_change_can_reanchor();
    test_unsupported_cadence_leaves_the_game_in_control();
    test_fractional_cadence(144000, 60000, 5, 12);
    test_fractional_cadence(165000, 60000, 4, 11);
    test_fractional_cadence(120000, 90000, 3, 4);
    test_fractional_miss_does_not_push_a_buffer_out();
    test_fast_frame_on_capped_cadence_keeps_slot();
    test_single_refresh_collision();
    test_high_refresh();
}
