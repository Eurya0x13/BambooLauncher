#include "startup_state.h"

#include <assert.h>

int main(void) {
    BambooStartupState state = {
        .progress.stage = BAMBOO_STARTUP_SURFACE, .has_mods = true, .has_resources = true,
    };
    BambooStartupDraw draw = {0};
    assert(!bamboo_startup_submit(&state, &draw, 1, true));
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_SURFACE) == 0);
    bamboo_startup_update(&state, BAMBOO_STARTUP_JVM, 0, 0);
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_JVM) == 1);
    bamboo_startup_update(&state, BAMBOO_STARTUP_GAME, 0, 0);
    state.needs_game_frame = true;

    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 0, 0);
    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 2, 3);
    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 1, 3);
    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 0, 0);
    assert(bamboo_startup_read(&state, 1).completed == 2);
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_MODS) == 2);
    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 3, 3);
    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 0, 0);
    assert(bamboo_startup_read(&state, 1).total == 0);
    bamboo_startup_update(&state, BAMBOO_STARTUP_RESOURCES, 500, 1000);
    bamboo_startup_update(&state, BAMBOO_STARTUP_RESOURCES, 2000, 1000);
    bamboo_startup_update(&state, BAMBOO_STARTUP_MODS, 1, 2);
    assert(bamboo_startup_read(&state, 1).stage == BAMBOO_STARTUP_RESOURCES);
    assert(bamboo_startup_read(&state, 1).completed == 500);
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_RESOURCES) == 3);
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_WAITING_FRAME) == 4);
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_READY) == 5);

    // Early splash, unfinished draw, and rejected swap cannot reveal the game.
    assert(!bamboo_startup_submit(&state, &draw, 1, true));
    draw = (BambooStartupDraw){.begun = true, .revision = 1};
    assert(!bamboo_startup_submit(&state, &draw, 1, true));
    draw = (BambooStartupDraw){.begun = true, .drawn = true, .revision = 1};
    assert(!bamboo_startup_submit(&state, &draw, 1, false));
    assert(!bamboo_startup_submit(&state, &draw, 1, true));

    draw = (BambooStartupDraw){.begun = true, .drawn = true, .revision = 1};
    assert(bamboo_startup_submit(&state, &draw, 1, true));
    assert(bamboo_startup_read(&state, 1).stage == BAMBOO_STARTUP_READY);
    assert(bamboo_startup_read(&state, 2).stage == BAMBOO_STARTUP_RESOURCES);
    assert(!bamboo_startup_complete(&state, 2, BAMBOO_STARTUP_READY));
    draw = (BambooStartupDraw){.begun = true, .drawn = true, .revision = 1};
    assert(!bamboo_startup_submit(&state, &draw, 2, true));
    draw = (BambooStartupDraw){.begun = true, .drawn = true, .revision = 2};
    assert(bamboo_startup_submit(&state, &draw, 2, true));
    assert(bamboo_startup_complete(&state, 2, BAMBOO_STARTUP_READY));
    assert(!bamboo_startup_complete(&state, 2, BAMBOO_STARTUP_READY));

    // Loading swaps remain covered, including after the Surface is replaced.
    state = (BambooStartupState){.progress.stage = BAMBOO_STARTUP_RESOURCES,
        .has_resources = true, .needs_game_frame = true};
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_RESOURCES) == 2);
    assert(bamboo_startup_milestones(&state, BAMBOO_STARTUP_READY) == 4);
    assert(!bamboo_startup_submit(&state, &draw, 2, true));
    assert(!bamboo_startup_submit(&state, &draw, 3, true));
    assert(bamboo_startup_read(&state, 3).stage == BAMBOO_STARTUP_RESOURCES);
    assert(!bamboo_startup_complete(&state, 3, BAMBOO_STARTUP_SPLASH));

    // A loader may report a prompt after it has already submitted a buffer and stopped drawing.
    state = (BambooStartupState){.progress.stage = BAMBOO_STARTUP_GAME, .needs_game_frame = true};
    assert(!bamboo_startup_submit(&state, &draw, 3, true));
    state.needs_game_frame = false;
    assert(!bamboo_startup_complete(&state, 2, BAMBOO_STARTUP_SPLASH));
    assert(bamboo_startup_complete(&state, 3, BAMBOO_STARTUP_SPLASH));

    // A client without a lifecycle adapter can show its own splash on a valid swap.
    state = (BambooStartupState){.progress.stage = BAMBOO_STARTUP_GAME};
    assert(bamboo_startup_submit(&state, &draw, 3, true));
    assert(bamboo_startup_read(&state, 3).stage == BAMBOO_STARTUP_SPLASH);
    assert(bamboo_startup_complete(&state, 3, BAMBOO_STARTUP_SPLASH));
    assert(bamboo_startup_read(&state, 3).stage == BAMBOO_STARTUP_INACTIVE);

    return 0;
}
