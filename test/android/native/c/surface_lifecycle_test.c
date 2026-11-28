#include "host/surface_lifecycle.h"

#include <assert.h>

int main(void) {
    BambooSurfaceLifecycle surface = {0};
    assert(bamboo_surface_action(&surface, false, 0, true, false) == BAMBOO_SURFACE_WAIT);
    assert(bamboo_surface_set_resumed(&surface, true));
    assert(bamboo_surface_action(&surface, false, 0, false, false) == BAMBOO_SURFACE_WAIT);
    bamboo_surface_invalidate(&surface);
    assert(bamboo_surface_action(&surface, false, 0, true, false) == BAMBOO_SURFACE_ATTACH);

    unsigned drawn = bamboo_surface_revision(&surface);
    assert(bamboo_surface_action(&surface, true, drawn, true, false) == BAMBOO_SURFACE_READY);

    // Pause precedes NativeActivity's surface retirement callback.
    assert(bamboo_surface_set_resumed(&surface, false));
    assert(!bamboo_surface_current(&surface, drawn));
    assert(bamboo_surface_action(&surface, true, drawn, true, false) == BAMBOO_SURFACE_DETACH);
    assert(bamboo_surface_action(&surface, false, drawn, true, false) == BAMBOO_SURFACE_WAIT);
    const unsigned paused = bamboo_surface_revision(&surface);
    assert(!bamboo_surface_set_resumed(&surface, false));
    assert(bamboo_surface_current(&surface, paused));

    // A quick resume with the same Android window still invalidates its old frame.
    assert(bamboo_surface_set_resumed(&surface, true));
    assert(bamboo_surface_action(&surface, true, drawn, true, false) == BAMBOO_SURFACE_DETACH);
    assert(bamboo_surface_action(&surface, false, drawn, true, false) == BAMBOO_SURFACE_ATTACH);
    drawn = bamboo_surface_revision(&surface);
    assert(bamboo_surface_current(&surface, drawn));
    assert(bamboo_surface_action(&surface, true, drawn, true, false) == BAMBOO_SURFACE_READY);

    // Retirement prevents a prepared swap and waits for the replacement window.
    bamboo_surface_invalidate(&surface);
    assert(!bamboo_surface_current(&surface, drawn));
    assert(bamboo_surface_action(&surface, true, drawn, false, false) == BAMBOO_SURFACE_DETACH);
    assert(bamboo_surface_action(&surface, false, drawn, false, false) == BAMBOO_SURFACE_WAIT);
    bamboo_surface_invalidate(&surface);
    assert(bamboo_surface_action(&surface, false, drawn, true, false) == BAMBOO_SURFACE_ATTACH);

    drawn = bamboo_surface_revision(&surface);
    assert(bamboo_surface_action(&surface, true, drawn, true, true) == BAMBOO_SURFACE_DETACH);
    assert(bamboo_surface_action(&surface, false, drawn, true, true) == BAMBOO_SURFACE_STOP);
}
