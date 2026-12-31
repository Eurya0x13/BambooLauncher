#include "host/input_dispatch.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>

enum { ESC = 256, F3 = 292 };
typedef struct {
    char kind;
    int code;
    double x;
} Record;
typedef struct {
    InputState state;
    Record calls[48];
    size_t count;
    bool close_menu_on_click, inside_button;
} Fixture;
static const InputSink sink;

static void record(Fixture *f, char kind, int code, double x) {
    assert(f->count < sizeof(f->calls) / sizeof(f->calls[0]));
    f->calls[f->count++] = (Record){kind, code, x};
}

static void key(void *w, int key, bool pressed, int mods) {
    record(w, pressed ? 'K' : 'k', key, mods);
}

static void button(void *w, int number, bool pressed) {
    Fixture *f = w;
    assert(!f->inside_button);
    f->inside_button = true;
    record(f, pressed ? 'B' : 'b', number, 0);

    if (f->close_menu_on_click && pressed)
        bamboo_input_cursor(&f->state, true, f->state.generation + 1);

    f->inside_button = false;
}

static void move(void *w, bool relative, double x, double y) {
    (void)y;
    record(w, relative ? 'R' : 'M', 0, x);
}

static void character(void *w, unsigned cp) {
    record(w, 'C', (int)cp, 0);
}

static void editor_tap(void *w, int y) {
    record(w, 'T', y, 0);
}

static void scroll(void *w, double x, double y) {
    record(w, 'S', (int)y, x);
}

static const InputSink sink = {key, button, move, character, editor_tap, scroll};

static void dispatch(Fixture *f, InputEvent *events, size_t count) {
    InputQueue queue = {.events = events, .count = count};
    bamboo_input_dispatch(&f->state, &sink, f, &queue, 1, -1);
}

static void expect(Fixture *f, size_t index, char kind, int code) {
    assert(index < f->count);
    assert(f->calls[index].kind == kind && f->calls[index].code == code);
}

static InputEvent finger(TouchPhase phase, double x, unsigned generation) {
    return (InputEvent){.type = INPUT_TOUCH, .generation = generation,
                        .touch = {.phase = phase, .id = 7, .x = x, .y = 3}};
}

static void ordered_burst(void) {
    Fixture f = {0};
    bamboo_input_cursor(&f.state, true, 1);
    InputQueue queue = {0};
    assert(bamboo_input_push(&queue, finger(TOUCH_DOWN, 0, 1)));

    for (int i = 1; i <= 512; i++)
        assert(bamboo_input_push(&queue, finger(TOUCH_MOVE, i, 1)));

    assert(bamboo_input_push(&queue, (InputEvent){.type = INPUT_KEY_TAP, .key.binding = ESC}));
    assert(bamboo_input_push(&queue, (InputEvent){.type = INPUT_KEY_TAP, .key.binding = F3}));
    assert(bamboo_input_push(&queue, finger(TOUCH_MOVE, 518, 1)));
    bamboo_input_dispatch(&f.state, &sink, &f, &queue, 1, -1);
    assert(f.count == 6);
    expect(&f, 0, 'R', 0);
    assert(f.calls[0].x == 512);
    expect(&f, 1, 'K', ESC);
    expect(&f, 2, 'k', ESC);
    expect(&f, 3, 'K', F3);
    expect(&f, 4, 'k', F3);
    expect(&f, 5, 'R', 0);
    assert(f.calls[5].x == 6);
    free(queue.events);
}

static void simultaneous_sources(void) {
    Fixture f = {0};
    bamboo_input_cursor(&f.state, true, 1);
    InputEvent events[] = {
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = -1},
        finger(TOUCH_DOWN, 2, 1),
        {.type = INPUT_MOUSE, .mouse.buttons = 3},
        {.type = INPUT_MOUSE, .mouse.buttons = 1},
        {.type = INPUT_MOUSE_CANCEL},
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = 'W'},
    };
    dispatch(&f, events, sizeof(events) / sizeof(*events));
    assert(f.count == 4);
    expect(&f, 0, 'B', 0);
    expect(&f, 1, 'B', 1);
    expect(&f, 2, 'b', 1);
    expect(&f, 3, 'K', 'W');
    bamboo_input_release(&f.state, &sink, &f);
    bamboo_input_release(&f.state, &sink, &f);
    assert(!f.state.gesture.active && f.count == 6);
    expect(&f, 4, 'k', 'W');
    expect(&f, 5, 'b', 0);
}

static void cursor_change_inside_callback(void) {
    Fixture f = {.close_menu_on_click = true};
    InputEvent events[] = {
        finger(TOUCH_DOWN, 4, 0), finger(TOUCH_UP, 4, 0),
        {.type = INPUT_CHARACTER, .codepoint = 'x'},
        finger(TOUCH_DOWN, 300, 0), finger(TOUCH_MOVE, 400, 0),
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = 'D'},
    };
    dispatch(&f, events, sizeof(events) / sizeof(*events));
    assert(f.state.captured && !f.state.gesture.active && f.count == 6);
    expect(&f, 2, 'T', 3);
    expect(&f, 3, 'B', 0);
    expect(&f, 4, 'b', 0);
    expect(&f, 5, 'K', 'D');
    bamboo_input_cursor(&f.state, false, 2);
    dispatch(&f, events + 5, 1);
    assert(f.count == 7);
    expect(&f, 6, 'k', 'D');
}

static void editor_shortcut_and_repeat(void) {
    Fixture f = {0};
    InputEvent events[] = {
        {.type = INPUT_CHARACTER, .codepoint = 0x4e2d},
        {.type = INPUT_EDITOR_KEY, .key = {'A', GLFW_MOD_CONTROL}},
        {.type = INPUT_KEY_PRESS, .key.binding = ESC},
        {.type = INPUT_KEY_PRESS, .key.binding = ESC},
        {.type = INPUT_KEY_TAP, .key.binding = ESC},
        {.type = INPUT_KEY_RELEASE, .key.binding = ESC},
    };
    dispatch(&f, events, sizeof(events) / sizeof(*events));
    assert(f.count == 8);
    expect(&f, 0, 'C', 0x4e2d);
    expect(&f, 1, 'K', GLFW_KEY_LEFT_CONTROL);
    expect(&f, 2, 'K', 'A');
    assert(f.calls[2].x == GLFW_MOD_CONTROL);
    expect(&f, 3, 'k', 'A');
    expect(&f, 4, 'k', GLFW_KEY_LEFT_CONTROL);
    expect(&f, 5, 'K', ESC);
    expect(&f, 6, 'K', ESC);
    expect(&f, 7, 'k', ESC);
}

static void pad_look_and_menu_assist(void) {
    Fixture f = {0};
    bamboo_input_cursor(&f.state, true, 1);
    InputEvent look_events[] = {
        {.type = INPUT_PAD_LOOK, .generation = 1, .look = {3.5, -1.0}},
        {.type = INPUT_PAD_LOOK, .generation = 1, .look = {6.5, 2.0}},
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = GLFW_KEY_LEFT_SHIFT},
        {.type = INPUT_PAD_LOOK, .generation = 1, .look = {4.0, 0.0}},
        {.type = INPUT_MENU_PAD_PRESS, .generation = 1, .key.binding = ESC},
    };
    dispatch(&f, look_events, sizeof(look_events) / sizeof(*look_events));
    assert(f.count == 3);
    expect(&f, 0, 'R', 0);
    assert(f.calls[0].x == 10.0);
    expect(&f, 1, 'K', GLFW_KEY_LEFT_SHIFT);
    expect(&f, 2, 'R', 0);
    assert(f.calls[2].x == 4.0);

    // Switching to menu auto-releases captured pad keys and allows menu assist bindings.
    bamboo_input_cursor(&f.state, false, 2);
    assert(f.count == 3);
    InputEvent menu_events[] = {
        {.type = INPUT_MENU_PAD_PRESS, .generation = 2, .key.binding = GLFW_KEY_LEFT_SHIFT},
        {.type = INPUT_PAD_LOOK, .generation = 2, .look = {9.0, 0.0}},
        {.type = INPUT_MENU_PAD_RELEASE, .generation = 2, .key.binding = GLFW_KEY_LEFT_SHIFT},
    };
    dispatch(&f, menu_events, sizeof(menu_events) / sizeof(*menu_events));
    assert(f.count == 6);
    expect(&f, 3, 'k', GLFW_KEY_LEFT_SHIFT);
    expect(&f, 4, 'K', GLFW_KEY_LEFT_SHIFT);
    expect(&f, 5, 'k', GLFW_KEY_LEFT_SHIFT);
}

static void background_and_resume(void) {
    uint64_t menu = bamboo_pad_session(true, 0, 0, false);
    uint64_t play = bamboo_pad_session(true, 0, 1, true);
    assert(menu && !(menu & 1) && (play & 1));
    assert(!bamboo_pad_session(false, 0, 1, true));
    assert(!bamboo_pad_session(false, 1, 2, false));
    assert(bamboo_pad_session(true, 0, 2, false) != menu);
    assert(bamboo_pad_session(true, 1, 0, false) != menu);
    assert(bamboo_pad_session(true, 1, 1, true) != play);

    Fixture f = {0};
    bamboo_input_cursor(&f.state, true, 1);
    InputEvent held[] = {
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = 'W'},
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = -1},
    };
    dispatch(&f, held, 2);
    bamboo_input_cursor(&f.state, false, 2);
    bamboo_input_release(&f.state, &sink, &f);
    assert(f.count == 4);
    expect(&f, 2, 'k', 'W');
    expect(&f, 3, 'b', 0);

    InputEvent menu_events[] = {
        {.type = INPUT_MENU_PAD_PRESS, .generation = 2, .key.binding = GLFW_KEY_LEFT_SHIFT},
        finger(TOUCH_DOWN, 10, 2),
    };
    dispatch(&f, menu_events, 2);
    assert(f.state.gesture.active);
    bamboo_input_release(&f.state, &sink, &f);
    assert(!f.state.gesture.active);
    expect(&f, f.count - 1, 'k', GLFW_KEY_LEFT_SHIFT);
    size_t released = f.count;
    bamboo_input_cursor(&f.state, true, 3);
    bamboo_input_cursor(&f.state, false, 4);
    dispatch(&f, menu_events, 2);
    assert(f.count == released && !f.state.gesture.active);
}

static void external_input(void) {
    Fixture f = {0};
    InputEvent events[] = {
        {.type = INPUT_EXTERNAL_DOWN, .key = {'W', 2}},
        {.type = INPUT_MENU_PAD_PRESS, .key.binding = 'W'},
        {.type = INPUT_EXTERNAL_UP, .key.binding = 'W'},
        {.type = INPUT_SCROLL, .look = {0.5, -1}},
        {.type = INPUT_MENU_PAD_RELEASE, .key.binding = 'W'},
        {.type = INPUT_SCROLL, .generation = 1},
    };
    dispatch(&f, events, 6);
    assert(f.count == 3);
    expect(&f, 0, 'K', 'W');
    assert(f.calls[0].x == 2);
    expect(&f, 1, 'S', -1);
    expect(&f, 2, 'k', 'W');
}

static void external_capture_cycle(void) {
    Fixture f = {0};
    InputEvent down = {.type = INPUT_EXTERNAL_DOWN, .generation = 1, .key.binding = 'W'};
    bamboo_input_cursor(&f.state, true, 1);
    dispatch(&f, &down, 1);
    expect(&f, 0, 'K', 'W');
    bamboo_input_cursor(&f.state, false, 2);
    assert(f.count == 1);
    dispatch(&f, &down, 1);
    assert(f.count == 2);
    expect(&f, 1, 'k', 'W');

    down.generation = 2;
    dispatch(&f, &down, 1);
    expect(&f, 2, 'K', 'W');
    InputEvent up = {.type = INPUT_EXTERNAL_UP, .generation = 1, .key.binding = 'W'};
    dispatch(&f, &up, 1);
    assert(f.count == 3);
    up.generation = 2;
    dispatch(&f, &up, 1);
    expect(&f, 3, 'k', 'W');
    assert(f.count == 4);
}

static void inventory_transition(void) {
    Fixture f = {0};
    bamboo_input_cursor(&f.state, true, 1);
    InputEvent held[] = {
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = 'E'},
        {.type = INPUT_PAD_PRESS, .generation = 1, .key.binding = -1},
    };
    dispatch(&f, held, 2);
    bamboo_input_cursor(&f.state, false, 2);
    assert(f.count == 2); // No reentrant callback during screen initialization.
    dispatch(&f, NULL, 0);
    assert(f.count == 4);
    expect(&f, 2, 'k', 'E');
    expect(&f, 3, 'b', 0);
    dispatch(&f, NULL, 0);
    assert(f.count == 4);
}

static void focus_gap_keeps_only_edits(void) {
    Fixture f = {0};
    InputEvent events[] = {
        finger(TOUCH_DOWN, 70, 0),
        {.type = INPUT_IME_CHARACTER, .codepoint = 0x4e2d},
        {.type = INPUT_CHARACTER, .codepoint = 'x'},
        {.type = INPUT_PAD_PRESS, .key.binding = 'W'},
        {.type = INPUT_EDITOR_KEY, .key.binding = GLFW_KEY_LEFT},
        {.type = INPUT_IME_CHARACTER, .codepoint = 0x1f642},
    };
    InputQueue queue = {.events = events, .count = sizeof(events) / sizeof(events[0])};
    bamboo_input_keep_edits(&queue);
    bamboo_input_keep_edits(&queue);
    assert(queue.count == 3);
    dispatch(&f, events, queue.count);
    assert(f.count == 4);
    expect(&f, 0, 'C', 0x4e2d);
    expect(&f, 1, 'K', GLFW_KEY_LEFT);
    expect(&f, 2, 'k', GLFW_KEY_LEFT);
    expect(&f, 3, 'C', 0x1f642);

    bamboo_input_cursor(&f.state, true, 1);
    bamboo_input_cursor(&f.state, false, 2);
    dispatch(&f, events, queue.count);
    assert(f.count == 4);
}

int main(void) {
    external_capture_cycle();
    focus_gap_keeps_only_edits();
    inventory_transition();
    external_input();
    ordered_burst();
    simultaneous_sources();
    cursor_change_inside_callback();
    editor_shortcut_and_repeat();
    pad_look_and_menu_assist();
    background_and_resume();
    puts("GLFW input dispatch passed");
}
