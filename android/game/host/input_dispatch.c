#define GLFW_INCLUDE_NONE
#include "input_dispatch.h"

#include <stdlib.h>

bool bamboo_input_push(InputQueue *queue, InputEvent event) {
    if (queue->count == queue->capacity) {
        size_t capacity = queue->capacity ? queue->capacity * 2 : 128;
        if (capacity < queue->capacity || capacity > SIZE_MAX / sizeof(*queue->events)) {
            return false;
        }

        InputEvent *events = realloc(queue->events, capacity * sizeof(*events));
        if (!events) {
            return false;
        }

        queue->events = events;
        queue->capacity = capacity;
    }

    queue->events[queue->count++] = event;
    return true;
}

// A system popup can take focus between an IME commit and the next GLFW poll.
void bamboo_input_keep_edits(InputQueue *queue) {
    size_t kept = 0;
    for (size_t i = 0; i < queue->count; ++i) {
        const InputType type = queue->events[i].type;
        if (type == INPUT_EDITOR_KEY || type == INPUT_IME_CHARACTER)
            queue->events[kept++] = queue->events[i];
    }

    queue->count = kept;
}

// A GLFW button/key stays down until the last source lets go. Negative bindings
// denote mouse buttons (-1 = left). Update ownership before invoking client code.
enum { PAD = 1, DEVICE = 2, GESTURE = 4, SYNTHETIC = 8, EXTERNAL = 16 };

static void binding(InputState *state, const InputSink *sink, void *window, int code,
                    uint8_t source, bool down, int mods) {
    if (code < -1 - GLFW_MOUSE_BUTTON_LAST || code > GLFW_KEY_LAST) return;

    uint8_t *owners = code < 0 ? &state->buttons[-1 - code] : &state->keys[code];
    uint8_t before = *owners;
    *owners = down ? before | source : before & ~source;
    bool repeat = code >= 0 && (source == DEVICE || source == EXTERNAL) && down &&
        (before & source);
    if ((before != 0) == (*owners != 0) && !repeat) return;
    if (code < 0) {
        sink->button(window, -1 - code, down);
    } else {
        sink->key(window, code, down, mods);
    }
}

static void clear_bindings(InputState *state, const InputSink *sink, void *window,
                           uint8_t sources) {
    for (int i = 0; i <= GLFW_KEY_LAST; i++)
        if (state->keys[i] & sources) binding(state, sink, window, i, sources, false, 0);

    for (int i = 0; i <= GLFW_MOUSE_BUTTON_LAST; i++)
        if (state->buttons[i] & sources) binding(state, sink, window, -1 - i, sources, false, 0);
}

void bamboo_input_release(InputState *state, const InputSink *sink, void *window) {
    state->gesture = (TouchGesture){0};
    state->release_controls = false;
    clear_bindings(state, sink, window, UINT8_MAX);
}

void bamboo_input_cursor(InputState *state, bool captured, unsigned generation) {
    if (state->captured == captured) return;

    state->generation = generation;
    state->captured = captured;
    state->gesture = (TouchGesture){0};

    // setScreen unlocks the cursor before the new screen's event handlers exist.
    // Never call back into the client from glfwSetInputMode, even outside a poll.
    state->release_controls = true;
}

static void release_old_controls(InputState *state, const InputSink *sink, void *window) {
    if (state->release_controls) {
        state->release_controls = false;
        clear_bindings(state, sink, window, GESTURE | PAD | EXTERNAL);
    }
}

static void tap(InputState *state, const InputSink *sink, void *window, int key, int mods) {
    binding(state, sink, window, key, SYNTHETIC, true, mods);
    binding(state, sink, window, key, SYNTHETIC, false, mods);
}

static void apply_touch(InputState *state, const InputSink *sink, void *window,
                        TouchUpdate update) {
    unsigned generation = state->generation;
    if (update.button == TOUCH_BUTTON_PRESS) {
        // Drag starts at the initial touch position before the cursor moves.
        binding(state, sink, window, -1, GESTURE, true, 0);
        if (state->generation != generation) return;
    }

    if (update.moved) {
        sink->move(window, update.relative, update.x, update.y);
        if (state->generation != generation) return;
    }

    if (update.button == TOUCH_BUTTON_CLICK) {
        sink->editor_tap(window, (int)update.y);
        binding(state, sink, window, -1, GESTURE, true, 0);
    }

    if (update.button == TOUCH_BUTTON_RELEASE || update.button == TOUCH_BUTTON_CLICK)
        binding(state, sink, window, -1, GESTURE, false, 0);
}

static void flush_move(InputState *state, const InputSink *sink, void *window, TouchUpdate *move) {
    if (move->moved) {
        apply_touch(state, sink, window, *move);
        *move = (TouchUpdate){0};
    }
}

static void mouse_buttons(InputState *state, const InputSink *sink, void *window,
                          unsigned buttons) {
    for (int i = 0; i < 3; i++)
        binding(state, sink, window, -1 - i, DEVICE, (buttons & (1u << i)) != 0, 0);
}

static void editor_key(InputState *state, const InputSink *sink, void *window, int key, int mods) {
    // The game queries modifier state as well as the modifier mask supplied with the GLFW callback.
    if (mods & GLFW_MOD_SHIFT)
        binding(state, sink, window, GLFW_KEY_LEFT_SHIFT, SYNTHETIC, true, mods);

    if (mods & GLFW_MOD_CONTROL)
        binding(state, sink, window, GLFW_KEY_LEFT_CONTROL, SYNTHETIC, true, mods);

    tap(state, sink, window, key, mods);

    if (mods & GLFW_MOD_CONTROL)
        binding(state, sink, window, GLFW_KEY_LEFT_CONTROL, SYNTHETIC, false, 0);

    if (mods & GLFW_MOD_SHIFT)
        binding(state, sink, window, GLFW_KEY_LEFT_SHIFT, SYNTHETIC, false, 0);
}

void bamboo_input_dispatch(InputState *state, const InputSink *sink, void *window,
                           const InputQueue *queue, double density, int64_t now_ns) {
    TouchUpdate move = {0};
    for (size_t i = 0; i < queue->count; i++) {
        const InputEvent *event = &queue->events[i];
        if ((event->type != INPUT_TOUCH || event->touch.phase != TOUCH_MOVE) &&
            event->type != INPUT_PAD_LOOK)
            flush_move(state, sink, window, &move);

        release_old_controls(state, sink, window);

        switch (event->type) {
        case INPUT_TOUCH: {
            if (event->generation != state->generation) break;

            TouchUpdate held = bamboo_touch_before_event(&state->gesture, &event->touch,
                                                         state->captured);

            if (held.button != TOUCH_BUTTON_NONE) {
                flush_move(state, sink, window, &move);
                if (event->generation != state->generation) break;

                apply_touch(state, sink, window, held);
                if (event->generation != state->generation) break;
            }

            double slop = (state->captured ? 2.0 : 4.0) * density;
            TouchUpdate update = bamboo_touch_update(&state->gesture, &event->touch,
                                                     state->captured, slop);

            if (event->touch.phase != TOUCH_MOVE || !bamboo_touch_coalesce_move(&move, update)) {
                flush_move(state, sink, window, &move);
                if (event->generation == state->generation)
                    apply_touch(state, sink, window, update);
            }

            break;
        }
        case INPUT_HOVER:
            if (!state->gesture.active) sink->move(window, false, event->mouse.x, event->mouse.y);
            break;
        case INPUT_MOUSE:
            if (!state->gesture.active) sink->move(window, false, event->mouse.x, event->mouse.y);
            mouse_buttons(state, sink, window, event->mouse.buttons);
            break;
        case INPUT_MOUSE_CANCEL:
            mouse_buttons(state, sink, window, 0);
            break;
        case INPUT_EXTERNAL_DOWN:
        case INPUT_EXTERNAL_UP:
            if (event->generation != state->generation) break;
            binding(state, sink, window, event->key.binding, EXTERNAL,
                    event->type == INPUT_EXTERNAL_DOWN, event->key.mods);
            break;
        case INPUT_SCROLL:
            if (event->generation == state->generation)
                sink->scroll(window, event->look.dx, event->look.dy);
            break;
        case INPUT_KEY_PRESS:
        case INPUT_KEY_RELEASE:
            binding(state, sink, window, event->key.binding, DEVICE, event->type == INPUT_KEY_PRESS,
                    0);
            break;
        case INPUT_KEY_TAP:
            tap(state, sink, window, event->key.binding, 0);
            break;
        case INPUT_OPEN_CHAT:
            if (state->captured && event->generation == state->generation)
                tap(state, sink, window, GLFW_KEY_T, 0);
            break;
        case INPUT_PAD_PRESS:
        case INPUT_PAD_RELEASE:
            if (state->captured && event->generation == state->generation)
                binding(state, sink, window, event->key.binding, PAD,
                        event->type == INPUT_PAD_PRESS, 0);
            break;
        case INPUT_PAD_LOOK:
            if (state->captured && event->generation == state->generation &&
                (event->look.dx != 0.0 || event->look.dy != 0.0)) {
                TouchUpdate delta = {.moved = true, .relative = true, .x = event->look.dx,
                    .y = event->look.dy};

                if (!bamboo_touch_coalesce_move(&move, delta)) {
                    flush_move(state, sink, window, &move);
                    if (event->generation == state->generation)
                        apply_touch(state, sink, window, delta);
                }
            }
            break;
        case INPUT_MENU_PAD_PRESS:
        case INPUT_MENU_PAD_RELEASE:
            if (!state->captured && event->generation == state->generation)
                binding(state, sink, window, event->key.binding, PAD,
                        event->type == INPUT_MENU_PAD_PRESS, 0);
            break;
        case INPUT_EDITOR_KEY:
            if (!state->captured && event->generation == state->generation)
                editor_key(state, sink, window, event->key.binding, event->key.mods);
            break;
        case INPUT_IME_CHARACTER:
        case INPUT_CHARACTER:
            if (!state->captured && event->generation == state->generation)
                sink->character(window, event->codepoint);
            break;
        }
    }

    flush_move(state, sink, window, &move);
    if (now_ns >= 0) apply_touch(state, sink, window, bamboo_touch_hold(&state->gesture, now_ns));

    release_old_controls(state, sink, window);
}
