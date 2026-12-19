#include "lwjgl_native.h"

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define ARRAY_LENGTH(array) (sizeof(array) / sizeof((array)[0]))

#include "lwjgl-natives.inc"

const BambooLwjglProfile *bamboo_lwjgl_profile(const char *version) {
    if (!version) {
        return ARRAY_LENGTH(lwjgl_profiles) == 1 ? &lwjgl_profiles[0] : NULL;
    }

    for (size_t i = 0; i < ARRAY_LENGTH(lwjgl_profiles); ++i) {
        if (strcmp(version, lwjgl_profiles[i].version) == 0) {
            return &lwjgl_profiles[i];
        }
    }

    return NULL;
}

static void remove_aliases(const BambooLwjglProfile *profile, int directory, size_t count) {
    for (size_t i = 0; i < count; ++i) {
        unlinkat(directory, profile->libraries[i].java_name, 0);
    }
}

static int readable_library(const char *path) {
    struct stat status;
    if (stat(path, &status) != 0) {
        return errno;
    }

    if (!S_ISREG(status.st_mode)) {
        return EINVAL;
    }

    return access(path, R_OK) == 0 ? 0 : errno;
}

bool bamboo_lwjgl_stage(const BambooLwjglProfile *profile, const char *installed,
                       const char *aliases, char *error, size_t error_size) {
    int directory = open(aliases, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    if (directory < 0) {
        snprintf(error, error_size, "Opening LWJGL %s native directory %s failed (%s)",
                 profile->version, aliases, strerror(errno));
        return false;
    }

    size_t staged = 0;
    for (; staged < profile->library_count; ++staged) {
        const BambooLwjglLibrary *library = &profile->libraries[staged];
        char file[PATH_MAX];
        int length = snprintf(file, sizeof(file), "%s/%s", installed, library->packaged_name);
        int status = length < 0 || (size_t)length >= sizeof(file) ? ENAMETOOLONG
            : readable_library(file);

        if (status != 0) {
            snprintf(error, error_size, "LWJGL %s requires %s in %s (%s)",
                     profile->version, library->packaged_name, installed, strerror(status));
            break;
        }

        if (symlinkat(file, directory, library->java_name) != 0) {
            snprintf(error, error_size, "Mapping LWJGL %s %s to %s failed (%s)",
                     profile->version, library->packaged_name, library->java_name, strerror(errno));
            break;
        }
    }

    const bool ready = staged == profile->library_count;
    if (!ready) {
        remove_aliases(profile, directory, staged);
    }

    close(directory);

    return ready;
}

void bamboo_lwjgl_unstage(const BambooLwjglProfile *profile, const char *aliases) {
    int directory = open(aliases, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    if (directory >= 0) {
        remove_aliases(profile, directory, profile->library_count);
        close(directory);
    }
}
