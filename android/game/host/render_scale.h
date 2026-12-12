#pragma once

#include <limits.h>
#include <stdint.h>

// Gestures, keyboard translation and relative look stay in physical view pixels.
// Convert only absolute GLFW coordinates and the inverse IME anchor.
static inline double bamboo_buffer_position(double value, int view, int buffer) {
    return view > 0 && buffer > 0 ? value * buffer / view : value;
}

static inline int bamboo_view_bottom(int bottom, int view, int buffer) {
    if (bottom <= 0 || view <= 0 || buffer <= 0) return bottom;
    int64_t result = ((int64_t)bottom * view + buffer - 1) / buffer;
    return result > INT_MAX ? INT_MAX : (int)result;
}
