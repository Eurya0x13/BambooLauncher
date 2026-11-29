#ifndef BAMBOO_STARTUP_H
#define BAMBOO_STARTUP_H

#include <jni.h>
#include <stdbool.h>

void bamboo_startup_stop(void);
void bamboo_startup_plan(bool mods, bool resources);
void bamboo_startup_enter_jvm(void);
bool bamboo_startup_register(JNIEnv *env);
void bamboo_startup_swap(unsigned revision, bool accepted);

// The UI may read the current revision. A guest draw comes from the current render binding.
unsigned bamboo_startup_surface_revision(void);
bool bamboo_startup_draw_revision(unsigned *revision);

#endif
