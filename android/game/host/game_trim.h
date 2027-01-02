#ifndef BAMBOO_GAME_TRIM_H
#define BAMBOO_GAME_TRIM_H

#include <jni.h>
#include <stdbool.h>

// Only the game host publishes a HotSpot VM. Visibility can arrive from ART before startup.
void bamboo_game_trim_start(JavaVM *vm, bool pageout);
void bamboo_set_game_background(bool background);
void bamboo_game_trim_stop(void);

#endif
