#include "touch.h"

#include <stdlib.h>

#define LONG_PRESS_NS INT64_C(350000000)

bool bamboo_touch_queue_push(TouchQueue *queue, TouchEvent event) {
    if (queue->count == queue->capacity) {
        size_t capacity = queue->capacity ? queue->capacity * 2 : 128;
        if (capacity < queue->capacity || capacity > SIZE_MAX / sizeof(*queue->events)) {
            return false;
        }
        TouchEvent *events = realloc(queue->events, capacity * sizeof(*events));
        if (!events) {
            return false;
        }
        queue->events = events;
        queue->capacity = capacity;
    }
    queue->events[queue->count++] = event;
    return true;
}

TouchUpdate bamboo_touch_cancel(TouchGesture *gesture) {
    bool release = gesture->button_down;
    *gesture = (TouchGesture){0};
    return (TouchUpdate){.button = release ? TOUCH_BUTTON_RELEASE : TOUCH_BUTTON_NONE};
}

int64_t bamboo_touch_hold_deadline_ns(const TouchGesture *gesture) {
    if (!gesture->active || gesture->looking || gesture->button_down ||
        gesture->start_ns > INT64_MAX - LONG_PRESS_NS) {
        return -1;
    }
    return gesture->start_ns + LONG_PRESS_NS;
}

TouchUpdate bamboo_touch_hold(TouchGesture *gesture, int64_t now_ns) {
    int64_t deadline = bamboo_touch_hold_deadline_ns(gesture);
    if (deadline >= 0 && now_ns >= deadline) {
        gesture->button_down = true;
        return (TouchUpdate){.button = TOUCH_BUTTON_PRESS};
    }
    return (TouchUpdate){0};
}

TouchUpdate bamboo_touch_before_event(TouchGesture *gesture, const TouchEvent *event, bool looking) {
    if (!event->mouse && !looking && gesture->id == event->id &&
        (event->phase == TOUCH_MOVE || event->phase == TOUCH_UP)) {
        return bamboo_touch_hold(gesture, event->time_ns);
    }
    return (TouchUpdate){0};
}

TouchUpdate bamboo_touch_update(TouchGesture *gesture, const TouchEvent *event,
                                bool looking, double slop) {
    if (event->phase == TOUCH_CANCEL || (gesture->active && gesture->looking != looking)) {
        return bamboo_touch_cancel(gesture);
    }
    if (event->phase == TOUCH_DOWN) {
        if (gesture->active) {
            return (TouchUpdate){0};
        }
        *gesture = (TouchGesture){.active = true, .looking = looking, .id = event->id,
                                  .x = event->x, .y = event->y, .start_ns = event->time_ns};
        return (TouchUpdate){.moved = !looking, .x = event->x, .y = event->y};
    }
    if (!gesture->active || gesture->id != event->id) {
        return (TouchUpdate){0};
    }

    bool released = event->phase == TOUCH_UP;
    double dx = event->x - gesture->x;
    double dy = event->y - gesture->y;
    bool moved = gesture->dragged || dx * dx + dy * dy > slop * slop;
    gesture->active = !released;
    if (looking) {
        if (!moved) {
            return (TouchUpdate){0};
        }
        gesture->x = event->x;
        gesture->y = event->y;
        gesture->dragged = true;
        return (TouchUpdate){.moved = dx != 0 || dy != 0, .relative = true, .x = dx, .y = dy};
    }

    if (released) {
        TouchButton button = TOUCH_BUTTON_NONE;
        if (gesture->button_down) {
            button = TOUCH_BUTTON_RELEASE;
        } else if (!moved && event->time_ns >= gesture->start_ns &&
                   event->time_ns - gesture->start_ns < LONG_PRESS_NS) {
            button = TOUCH_BUTTON_CLICK;
        }
        gesture->button_down = false;
        return (TouchUpdate){.moved = true, .x = event->x, .y = event->y, .button = button};
    }
    if (!moved && !gesture->button_down) {
        return (TouchUpdate){0};
    }
    TouchButton button = gesture->button_down ? TOUCH_BUTTON_NONE : TOUCH_BUTTON_PRESS;
    gesture->button_down = true;
    gesture->dragged = moved;
    return (TouchUpdate){.moved = true, .x = event->x, .y = event->y, .button = button};
}

bool bamboo_touch_coalesce_move(TouchUpdate *pending, TouchUpdate update) {
    if (update.button != TOUCH_BUTTON_NONE) {
        return false;
    }
    if (!update.moved) {
        return true;
    }
    if (pending->moved && pending->relative != update.relative) {
        return false;
    }
    if (pending->moved && update.relative) {
        update.x += pending->x;
        update.y += pending->y;
    }
    *pending = update;
    return true;
}
