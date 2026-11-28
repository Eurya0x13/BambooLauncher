#include "host/touch.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>

static TouchEvent sample(TouchPhase phase, int id, double x, double y, int milliseconds) {
    return (TouchEvent){.phase = phase, .id = id, .x = x, .y = y,
                        .time_ns = (int64_t)milliseconds * INT64_C(1000000)};
}

static TouchUpdate input(TouchGesture *gesture, TouchPhase phase, int id,
                         double x, double y, int milliseconds, bool looking) {
    TouchEvent event = sample(phase, id, x, y, milliseconds);
    return bamboo_touch_update(gesture, &event, looking, looking ? 2.0 : 4.0);
}

static void test_move_burst(void) {
    TouchQueue queue = {0};
    size_t moves = 512;
    assert(bamboo_touch_queue_push(&queue, sample(TOUCH_DOWN, 4, 100, 200, 1000)));
    for (size_t i = 1; i <= moves; i++) {
        assert(bamboo_touch_queue_push(&queue,
               sample(TOUCH_MOVE, 4, 100 + i * .25, 200 - i * .125, 1000 + (int)i)));
    }
    assert(bamboo_touch_queue_push(&queue, sample(TOUCH_UP, 4, 228, 136, 1520)));
    assert(bamboo_touch_queue_push(&queue, sample(TOUCH_CANCEL, 0, 0, 0, 1521)));
    assert(bamboo_touch_queue_push(&queue, sample(TOUCH_DOWN, 4, 10, 20, 1522)));
    assert(queue.count == moves + 4 && queue.events[0].phase == TOUCH_DOWN);

    TouchGesture gesture = {0};
    TouchUpdate pending = {0};
    assert(!bamboo_touch_update(&gesture, &queue.events[0], true, 2).moved);
    for (size_t i = 1; i <= moves; i++) {
        assert(queue.events[i].phase == TOUCH_MOVE);
        TouchUpdate held = bamboo_touch_before_event(&gesture, &queue.events[i], true);
        assert(held.button == TOUCH_BUTTON_NONE);
        TouchUpdate update = bamboo_touch_update(&gesture, &queue.events[i], true, 2);
        assert(bamboo_touch_coalesce_move(&pending, update));
    }
    assert(gesture.active && pending.moved && pending.relative);
    assert(pending.x == 128 && pending.y == -64);
    TouchEvent *edges = &queue.events[moves + 1];
    assert(edges[0].phase == TOUCH_UP && edges[0].time_ns == INT64_C(1520000000));
    assert(edges[1].phase == TOUCH_CANCEL && edges[2].phase == TOUCH_DOWN);
    assert(bamboo_touch_update(&gesture, &edges[0], true, 2).button == TOUCH_BUTTON_NONE);
    assert(!gesture.active);
    assert(bamboo_touch_update(&gesture, &edges[1], true, 2).button == TOUCH_BUTTON_NONE);
    assert(!bamboo_touch_update(&gesture, &edges[2], true, 2).moved);
    free(queue.events);
}

static void test_queued_long_press(void) {
    TouchGesture gesture = {0};
    for (int duration = 349; duration <= 350; duration++) {
        input(&gesture, TOUCH_DOWN, 8, 500, 250, 1000, false);
        assert(bamboo_touch_hold(&gesture, INT64_C(1320000000)).button == TOUCH_BUTTON_NONE);
        TouchEvent up = sample(TOUCH_UP, 8, 501, 251, 1000 + duration);
        TouchUpdate held = bamboo_touch_before_event(&gesture, &up, false);
        TouchUpdate released = bamboo_touch_update(&gesture, &up, false, 4);
        assert(held.button == (duration < 350 ? TOUCH_BUTTON_NONE : TOUCH_BUTTON_PRESS));
        assert(released.button == (duration < 350 ? TOUCH_BUTTON_CLICK : TOUCH_BUTTON_RELEASE));
        assert(!gesture.active && !gesture.button_down);
    }

    input(&gesture, TOUCH_DOWN, 8, 500, 250, 2000, false);
    TouchEvent other = sample(TOUCH_UP, 9, 501, 251, 2360);
    assert(bamboo_touch_before_event(&gesture, &other, false).button == TOUCH_BUTTON_NONE);
    TouchEvent cancel = sample(TOUCH_CANCEL, 8, 501, 251, 2360);
    assert(bamboo_touch_before_event(&gesture, &cancel, false).button == TOUCH_BUTTON_NONE);
    assert(bamboo_touch_update(&gesture, &cancel, false, 4).button == TOUCH_BUTTON_NONE);

    input(&gesture, TOUCH_DOWN, 8, 500, 250, 3000, false);
    TouchEvent move = sample(TOUCH_MOVE, 8, 501, 251, 3360);
    assert(bamboo_touch_before_event(&gesture, &move, true).button == TOUCH_BUTTON_NONE);
    assert(bamboo_touch_before_event(&gesture, &move, false).button == TOUCH_BUTTON_PRESS);
    TouchUpdate pending = {0};
    assert(bamboo_touch_coalesce_move(&pending, bamboo_touch_update(&gesture, &move, false, 4)));
    assert(bamboo_touch_coalesce_move(&pending, input(&gesture, TOUCH_MOVE, 8, 520, 260, 3370, false)));
    assert(pending.moved && !pending.relative && pending.x == 520 && pending.y == 260);
    assert(bamboo_touch_cancel(&gesture).button == TOUCH_BUTTON_RELEASE);

    input(&gesture, TOUCH_DOWN, 8, 500, 250, 4000, false);
    TouchUpdate drag = input(&gesture, TOUCH_MOVE, 8, 510, 250, 4010, false);
    assert(drag.button == TOUCH_BUTTON_PRESS && !bamboo_touch_coalesce_move(&pending, drag));
    assert(bamboo_touch_coalesce_move(&pending, input(&gesture, TOUCH_MOVE, 8, 500, 250, 4020, false)));
    assert(input(&gesture, TOUCH_UP, 8, 500, 250, 4030, false).button == TOUCH_BUTTON_RELEASE);
}

int main(void) {
    TouchGesture gesture = {0};
    TouchUpdate update = input(&gesture, TOUCH_DOWN, 4, 1800, 520, 0, true);
    assert(!update.moved && update.button == TOUCH_BUTTON_NONE);
    assert(!input(&gesture, TOUCH_MOVE, 4, 1801, 520, 20, true).moved);
    update = input(&gesture, TOUCH_MOVE, 4, 1803, 520, 40, true);
    assert(update.moved && update.relative && update.x == 3 && update.y == 0);

    // Pointer indices can change when another finger lands or lifts.
    assert(!input(&gesture, TOUCH_DOWN, 9, 75, 90, 45, true).moved);
    assert(!input(&gesture, TOUCH_MOVE, 9, 900, 90, 60, true).moved);
    assert(input(&gesture, TOUCH_UP, 9, 900, 90, 65, true).button == TOUCH_BUTTON_NONE);
    assert(input(&gesture, TOUCH_MOVE, 4, 1818, 520, 70, true).x == 15);
    update = input(&gesture, TOUCH_MOVE, 4, 1818.25, 519.5, 75, true);
    assert(update.moved && update.x == .25 && update.y == -.5);
    input(&gesture, TOUCH_MOVE, 4, 1800, 520, 80, true);
    assert(input(&gesture, TOUCH_UP, 4, 1800, 520, 90, true).button == TOUCH_BUTTON_NONE);

    // A new contact can be far from the previous one without moving the view.
    assert(!input(&gesture, TOUCH_DOWN, 4, 100, 730, 100, true).moved);
    update = input(&gesture, TOUCH_UP, 4, 101, 730, 160, true);
    assert(!update.moved && update.button == TOUCH_BUTTON_NONE);
    input(&gesture, TOUCH_DOWN, 4, 100, 730, 200, true);
    assert(bamboo_touch_hold(&gesture, INT64_C(590000000)).button == TOUCH_BUTTON_NONE);
    assert(input(&gesture, TOUCH_UP, 4, 100, 730, 600, true).button == TOUCH_BUTTON_NONE);

    update = input(&gesture, TOUCH_DOWN, 8, 500, 250, 700, false);
    assert(update.moved && !update.relative && update.x == 500 && update.button == TOUCH_BUTTON_NONE);
    assert(!input(&gesture, TOUCH_MOVE, 8, 501, 251, 710, false).moved);
    assert(input(&gesture, TOUCH_UP, 8, 501, 251, 720, false).button == TOUCH_BUTTON_CLICK);
    assert(input(&gesture, TOUCH_UP, 8, 501, 251, 721, false).button == TOUCH_BUTTON_NONE);

    input(&gesture, TOUCH_DOWN, 8, 500, 250, 730, false);
    update = input(&gesture, TOUCH_MOVE, 8, 540, 290, 740, false);
    assert(update.moved && !update.relative && update.x == 540 && update.y == 290);
    assert(update.button == TOUCH_BUTTON_PRESS);
    assert(input(&gesture, TOUCH_UP, 8, 540, 290, 750, false).button == TOUCH_BUTTON_RELEASE);

    input(&gesture, TOUCH_DOWN, 8, 500, 250, 800, false);
    assert(bamboo_touch_hold(&gesture, INT64_C(1149000000)).button == TOUCH_BUTTON_NONE);
    assert(bamboo_touch_hold(&gesture, INT64_C(1150000000)).button == TOUCH_BUTTON_PRESS);
    assert(bamboo_touch_hold(&gesture, INT64_C(1190000000)).button == TOUCH_BUTTON_NONE);
    update = input(&gesture, TOUCH_MOVE, 8, 502, 250, 1200, false);
    assert(update.moved && update.x == 502 && update.button == TOUCH_BUTTON_NONE);
    assert(input(&gesture, TOUCH_MOVE, 8, 560, 290, 1230, true).button == TOUCH_BUTTON_RELEASE);
    assert(input(&gesture, TOUCH_UP, 8, 560, 290, 1240, true).button == TOUCH_BUTTON_NONE);

    input(&gesture, TOUCH_DOWN, 8, 500, 250, 1300, false);
    input(&gesture, TOUCH_MOVE, 8, 520, 250, 1320, false);
    assert(bamboo_touch_cancel(&gesture).button == TOUCH_BUTTON_RELEASE);
    assert(!input(&gesture, TOUCH_MOVE, 8, 530, 250, 1340, false).moved);
    input(&gesture, TOUCH_DOWN, 8, 500, 250, 1400, true);
    assert(input(&gesture, TOUCH_CANCEL, 0, 0, 0, 1430, true).button == TOUCH_BUTTON_NONE);
    assert(input(&gesture, TOUCH_UP, 8, 500, 250, 1450, true).button == TOUCH_BUTTON_NONE);

    test_move_burst();
    test_queued_long_press();
    puts("Touch routing passed");
}
