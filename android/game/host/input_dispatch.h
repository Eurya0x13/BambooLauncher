#ifndef BAMBOO_INPUT_DISPATCH_H
#define BAMBOO_INPUT_DISPATCH_H

#include "touch.h"
#include <GLFW/glfw3.h>

typedef enum {
    INPUT_TOUCH, INPUT_HOVER, INPUT_MOUSE, INPUT_MOUSE_CANCEL,
    INPUT_KEY_PRESS, INPUT_KEY_RELEASE, INPUT_KEY_TAP, INPUT_OPEN_CHAT,
    INPUT_PAD_PRESS, INPUT_PAD_RELEASE, INPUT_PAD_LOOK,
    INPUT_MENU_PAD_PRESS, INPUT_MENU_PAD_RELEASE,
    INPUT_EDITOR_KEY, INPUT_IME_CHARACTER, INPUT_CHARACTER,
    INPUT_EXTERNAL_DOWN, INPUT_EXTERNAL_UP, INPUT_SCROLL,
} InputType;

typedef struct {
    InputType type;
    unsigned generation;
    union {
        TouchEvent touch;
        struct { double x, y; unsigned buttons; } mouse;
        struct { double dx, dy; } look;
        struct { int binding, mods; } key;
        unsigned codepoint;
    };
} InputEvent;

typedef struct {
    InputEvent *events;
    size_t count, capacity;
} InputQueue;

// All callbacks run on the game's event thread. A callback may change the cursor mode.
typedef struct {
    void (*key)(void *window, int key, bool pressed, int mods);
    void (*button)(void *window, int button, bool pressed);
    void (*move)(void *window, bool relative, double x, double y);
    void (*character)(void *window, unsigned codepoint);
    void (*editor_tap)(void *window, int y);
    void (*scroll)(void *window, double x, double y);
} InputSink;

typedef struct {
    TouchGesture gesture;
    unsigned generation;
    bool captured, release_controls;
    uint8_t keys[GLFW_KEY_LAST + 1], buttons[GLFW_MOUSE_BUTTON_LAST + 1];
} InputState;

// A popup can outlive its Surface or a complete menu -> game -> menu
// transition. Zero means unavailable. Bit 0 identifies the displayed layout.
static inline uint64_t bamboo_pad_session(bool ready, unsigned epoch, unsigned generation,
                                          bool captured) {
    if (!ready) return 0;
    return ((uint64_t)epoch << 32) | ((generation & 0x3fffffffu) << 2) | 2u | captured;
}

bool bamboo_input_push(InputQueue *queue, InputEvent event);
void bamboo_input_keep_edits(InputQueue *queue);
void bamboo_input_cursor(InputState *state, bool captured, unsigned generation);
void bamboo_input_release(InputState *state, const InputSink *sink, void *window);
void bamboo_input_dispatch(InputState *state, const InputSink *sink, void *window,
                           const InputQueue *queue, double density, int64_t now_ns);

#endif
