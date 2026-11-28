#ifndef BAMBOO_LWJGL_NATIVE_H
#define BAMBOO_LWJGL_NATIVE_H

#include <stdbool.h>
#include <stddef.h>

typedef struct {
    const char *packaged_name;
    const char *java_name;
} BambooLwjglLibrary;

typedef struct {
    const char *version;
    bool legacy;
    bool sdl;
    const BambooLwjglLibrary *libraries;
    size_t library_count;
} BambooLwjglProfile;

// A probe with one packaged profile can omit the version.
const BambooLwjglProfile *bamboo_lwjgl_profile(const char *version);

bool bamboo_lwjgl_stage(const BambooLwjglProfile *profile, const char *installed,
                       const char *aliases, char *error, size_t error_size);
void bamboo_lwjgl_unstage(const BambooLwjglProfile *profile, const char *aliases);

#endif
