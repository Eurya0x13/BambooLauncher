#ifndef BAMBOO_GAME_TOUCH_H
#define BAMBOO_GAME_TOUCH_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef enum {
    TOUCH_DOWN,
    TOUCH_MOVE,
    TOUCH_UP,
    TOUCH_CANCEL,
} TouchPhase;

typedef struct {
    TouchPhase phase;
    int32_t id;
    double x;
    double y;
    int64_t time_ns;
} TouchEvent;

typedef struct {
    bool active;
    bool looking;
    bool dragged;
    bool button_down;
    int32_t id;
    double x;
    double y;
    int64_t start_ns;
} TouchGesture;

typedef enum {
    TOUCH_BUTTON_NONE,
    TOUCH_BUTTON_PRESS,
    TOUCH_BUTTON_RELEASE,
    TOUCH_BUTTON_CLICK,
} TouchButton;

typedef struct {
    bool moved;
    bool relative;
    double x;
    double y;
    TouchButton button;
} TouchUpdate;

TouchUpdate bamboo_touch_cancel(TouchGesture *gesture);
int64_t bamboo_touch_hold_deadline_ns(const TouchGesture *gesture);
TouchUpdate bamboo_touch_hold(TouchGesture *gesture, int64_t now_ns);
TouchUpdate bamboo_touch_before_event(TouchGesture *gesture, const TouchEvent *event, bool looking);
TouchUpdate bamboo_touch_update(TouchGesture *gesture, const TouchEvent *event,
                                bool looking, double slop);
bool bamboo_touch_coalesce_move(TouchUpdate *pending, TouchUpdate update);

#endif
