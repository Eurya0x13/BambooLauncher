#ifndef BAMBOO_SURFACE_LIFECYCLE_H
#define BAMBOO_SURFACE_LIFECYCLE_H

#include <stdbool.h>
#include <stdatomic.h>

typedef struct {
    // Threads publish state changes under the window lock. The render thread
    // can check this revision immediately before entering the driver.
    atomic_uint revision;
    bool resumed;
} BambooSurfaceLifecycle;

typedef enum {
    BAMBOO_SURFACE_WAIT,
    BAMBOO_SURFACE_ATTACH,
    BAMBOO_SURFACE_READY,
    BAMBOO_SURFACE_DETACH,
    BAMBOO_SURFACE_STOP,
} BambooSurfaceAction;

static inline unsigned bamboo_surface_revision(const BambooSurfaceLifecycle *surface) {
    return atomic_load_explicit(&surface->revision, memory_order_acquire);
}

static inline bool bamboo_surface_current(const BambooSurfaceLifecycle *surface,
                                          unsigned revision) {
    return bamboo_surface_revision(surface) == revision;
}

static inline void bamboo_surface_invalidate(BambooSurfaceLifecycle *surface) {
    atomic_fetch_add_explicit(&surface->revision, 1, memory_order_release);
}

static inline bool bamboo_surface_set_resumed(BambooSurfaceLifecycle *surface, bool resumed) {
    if (surface->resumed == resumed) return false;

    surface->resumed = resumed;
    if (!resumed) bamboo_surface_invalidate(surface);

    return true;
}

static inline BambooSurfaceAction bamboo_surface_action(const BambooSurfaceLifecycle *surface,
                                                        bool attached, unsigned revision,
                                                        bool available, bool stopped) {
    if (attached && (stopped || !bamboo_surface_current(surface, revision)))
        return BAMBOO_SURFACE_DETACH;

    if (stopped) return BAMBOO_SURFACE_STOP;
    if (!surface->resumed) return BAMBOO_SURFACE_WAIT;
    if (attached) return BAMBOO_SURFACE_READY;

    return available ? BAMBOO_SURFACE_ATTACH : BAMBOO_SURFACE_WAIT;
}

#endif
