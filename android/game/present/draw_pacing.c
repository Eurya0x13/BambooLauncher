#include "draw_pacing.h"
#include "display_timeline.h"

#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <stdlib.h>

void bamboo_draw_note_present(BambooDrawPacing *state, BambooDrawFeedback feedback,
                              int64_t panel_ns) {
    if (feedback.sequence <= state->feedback_sequence || feedback.target_ns <= 0 ||
        feedback.actual_ns <= 0 || panel_ns <= 0) return;

    state->feedback_sequence = feedback.sequence;

    // Correct slot selection without shifting the frame-rate grid after a single miss.
    const int64_t limit = panel_ns / 2;
    int64_t error = feedback.actual_ns - feedback.target_ns;
    if (error > limit) error = limit;
    if (error < -limit) error = -limit;

    state->present_error_ns += (error - state->present_error_ns) / 4;
}

bool bamboo_draw_wait(BambooDrawPacing *state, int64_t target_period_ns, int64_t panel_ns,
                     unsigned revision, int64_t budget_ns, BambooDrawPlan *plan, bool *waited) {
    GLFWwindow *window = glfwGetCurrentContext();
    const int64_t entered = bamboo_monotonic_ns();

    if (!window || entered < 0 || budget_ns <= 0 || panel_ns <= 0 || target_period_ns <= 0)
        return false;

    const int64_t expires = entered + 3 * panel_ns;
    BambooDisplaySlot target = {0};

    while (glfwGetCurrentContext() == window && !glfwWindowShouldClose(window) &&
           glfwGetWindowAttrib(window, GLFW_FOCUSED) && bamboo_display_revision() == revision) {
        const int64_t now = bamboo_monotonic_ns();
        if (now < 0 || now >= expires) return false;
        if (target.deadline_ns <= now) {
            target = (BambooDisplaySlot){0};
            BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS];
            const size_t count = bamboo_display_slots(slots);
            const int64_t desired = state->next_present_ns - state->present_error_ns;
            int64_t distance = INT64_MAX;

            for (size_t i = 0; i < count; ++i) {
                const BambooDisplaySlot slot = slots[i];
                if (slot.revision != revision || slot.observed_ns > now ||
                    now - slot.observed_ns > 2 * panel_ns || slot.deadline_ns <= now ||
                    slot.present_ns - state->last_target_ns < panel_ns / 2) continue;

                if (state->next_present_ns ? slot.present_ns < desired - panel_ns / 2
                                          : slot.deadline_ns - now < budget_ns) continue;

                const int64_t error = llabs(slot.present_ns - desired);
                if (error < distance || (error == distance &&
                                         slot.present_ns < target.present_ns)) {
                    distance = error;
                    target = slot;
                }
            }
        }

        if (!target.deadline_ns) return false;

        const int64_t start = target.deadline_ns - budget_ns;
        if (start <= now) {
            // Keep one frame of cadence debt so a long frame can be followed
            // by a shorter interval when the renderer has room to recover.
            if (!state->next_present_ns) {
                state->next_present_ns = target.present_ns;
            } else if (state->next_present_ns < target.present_ns - target_period_ns) {
                state->next_present_ns = target.present_ns - target_period_ns;
            }

            state->next_present_ns += target_period_ns;
            state->last_target_ns = target.present_ns;
            *plan = (BambooDrawPlan){target, start};

            return true;
        }

        int64_t remaining = start - now;
        if (remaining > expires - now) remaining = expires - now;

        *waited = true;
        glfwWaitEventsTimeout((double)remaining / 1e9);
    }

    return false;
}
