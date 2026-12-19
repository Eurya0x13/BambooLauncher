#ifndef BAMBOO_STARTUP_STATE_H
#define BAMBOO_STARTUP_STATE_H

#include <stdbool.h>

typedef enum {
    BAMBOO_STARTUP_INACTIVE,
    BAMBOO_STARTUP_SURFACE,
    BAMBOO_STARTUP_JVM,
    BAMBOO_STARTUP_GAME,
    BAMBOO_STARTUP_MODS,
    BAMBOO_STARTUP_RESOURCES,
    BAMBOO_STARTUP_WAITING_FRAME,
    BAMBOO_STARTUP_READY,
    BAMBOO_STARTUP_SPLASH,
} BambooStartupStage;

typedef struct {
    BambooStartupStage stage;
    int completed, total;
} BambooStartupProgress;

typedef struct {
    BambooStartupProgress progress;
    bool plan_known, has_mods, has_resources;
    bool needs_game_frame;
    bool has_buffer;
    BambooStartupStage handoff;
    unsigned submitted_revision, buffer_revision;
} BambooStartupState;

typedef struct {
    bool begun, drawn;
    unsigned revision;
} BambooStartupDraw;

static inline void bamboo_startup_update(BambooStartupState *state, BambooStartupStage stage,
                                         int completed, int total) {
    if (!state->progress.stage || stage < state->progress.stage || stage >= BAMBOO_STARTUP_READY ||
        total < 0 || completed < 0 || completed > total) return;

    const bool construction_finished = stage == BAMBOO_STARTUP_MODS && !total &&
        state->progress.completed == state->progress.total;

    if (!construction_finished && stage == state->progress.stage && state->progress.total &&
        (total != state->progress.total || completed < state->progress.completed)) return;

    state->progress = (BambooStartupProgress){stage, completed, total};
    if (stage == BAMBOO_STARTUP_MODS) state->has_mods = true;
    if (stage == BAMBOO_STARTUP_RESOURCES) state->has_resources = true;
}

static inline int bamboo_startup_milestones(const BambooStartupState *state,
                                            BambooStartupStage stage) {
    return (stage >= BAMBOO_STARTUP_JVM) + (stage >= BAMBOO_STARTUP_GAME) +
        (state->has_mods && stage >= BAMBOO_STARTUP_RESOURCES) +
        (state->has_resources && stage >= BAMBOO_STARTUP_WAITING_FRAME) +
        (stage == BAMBOO_STARTUP_READY);
}

static inline bool bamboo_startup_submit(BambooStartupState *state, BambooStartupDraw *draw,
                                         unsigned revision, bool accepted) {
    const bool game_frame = draw->drawn && draw->revision == revision;
    *draw = (BambooStartupDraw){0};
    if (!accepted || state->progress.stage < BAMBOO_STARTUP_GAME) return false;

    state->has_buffer = true;
    state->buffer_revision = revision;
    if (state->needs_game_frame && !game_frame) return false;
    if (state->handoff && state->submitted_revision == revision) return false;

    state->handoff = game_frame ? BAMBOO_STARTUP_READY : BAMBOO_STARTUP_SPLASH;
    state->submitted_revision = revision;

    return true;
}

static inline BambooStartupProgress bamboo_startup_read(const BambooStartupState *state,
                                                        unsigned revision) {
    if (state->handoff && state->submitted_revision == revision) {
        return (BambooStartupProgress){.stage = state->handoff};
    }

    if (!state->needs_game_frame && state->has_buffer && state->buffer_revision == revision) {
        return (BambooStartupProgress){.stage = BAMBOO_STARTUP_SPLASH};
    }

    return state->progress;
}

static inline bool bamboo_startup_complete(BambooStartupState *state, unsigned revision,
                                          BambooStartupStage expected) {
    if ((expected != BAMBOO_STARTUP_READY && expected != BAMBOO_STARTUP_SPLASH) ||
        bamboo_startup_read(state, revision).stage != expected) return false;

    *state = (BambooStartupState){0};
    return true;
}

#endif
