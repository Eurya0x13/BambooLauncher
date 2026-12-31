// Shared voxel field for stills and animation. Rust serializes calls and copies
// the active ranges before releasing the generator lock.
#include <bit>
#include <cmath>
#include <cstring>
#include <initializer_list>
#include <new>
#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#undef small
#else
#include <sys/mman.h>
#endif

namespace bamboo_island {
using uint32_t = unsigned;
double sin(double x) {
    x -= std::nearbyint(x / 6.28318530718) * 6.28318530718;
    if (x > 1.57079633)
        x = 3.141592654 - x;
    if (x < -1.57079633)
        x = -3.141592654 - x;
    double a = x * x;
    return x * (1 - a * (1. / 6 - a * (1. / 120 - a * (1. / 5040 - a / 362880))));
}
double cos(double x) {
    return sin(x + 1.57079632679);
}
constexpr int abs(int v) {
    return v < 0 ? -v : v;
}
constexpr float abs(float v) {
    return v < 0 ? -v : v;
}
inline float sqrtf(float x) {
    return std::sqrt(x);
}
inline float hypot(float a, float b) {
    return sqrtf(a * a + b * b);
}
template <typename T> T min(T a, T b) {
    return a < b ? a : b;
}
template <typename T> T max(T a, T b) {
    return a > b ? a : b;
}
template <typename T> T clamp(T v, T lo, T hi) {
    return min(max(lo, v), hi);
}
struct Trees {
    struct Point {
        int first, second;
    };
    Point data[144];
    int n = 0;
    void push_back(Point p) {
        if (n < 144)
            data[n++] = p;
    }
    Point *begin() {
        return data;
    }
    Point *end() {
        return data + n;
    }
};
#include "workspace.hh"
#include "ridge.hh"
#include "details.hh"
#include "fauna.hh"
#include "light.hh"
#include "mesh.hh"
} // namespace bamboo_island
