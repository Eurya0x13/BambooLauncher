#include "host.h"
#include "present_timing.h"

#include <android/log.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#define TAG "BambooGame"

static struct {
    pthread_mutex_t lock;
    BambooDisplayMode *modes;
    size_t count;
    BambooDisplayMode active;
    int id, rotation, refresh_millihz, max_millihz;
    atomic_uint revision, geometry_revision;
} display = {.lock = PTHREAD_MUTEX_INITIALIZER, .id = -1};

unsigned bamboo_display_geometry_revision(void) {
    return atomic_load_explicit(&display.geometry_revision, memory_order_acquire);
}

unsigned bamboo_display_revision(void) {
    return atomic_load_explicit(&display.revision, memory_order_acquire);
}

BambooDisplayTiming bamboo_display_timing(void) {
    pthread_mutex_lock(&display.lock);
    const BambooDisplayTiming timing = {
        .revision = atomic_load_explicit(&display.revision, memory_order_relaxed),
        .physical_millihz = display.active.refresh_millihz,
        .effective_millihz = display.refresh_millihz,
        .max_millihz = display.max_millihz,
    };
    pthread_mutex_unlock(&display.lock);
    return timing;
}

size_t bamboo_display_modes(BambooDisplayMode *modes, size_t capacity, BambooDisplayMode *active) {
    pthread_mutex_lock(&display.lock);
    const size_t count = display.count;
    if (active) {
        *active = display.active;
    }

    if (modes && capacity && count) {
        memcpy(modes, display.modes, (capacity < count ? capacity : count) * sizeof(*modes));
    }

    pthread_mutex_unlock(&display.lock);

    return count;
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeDisplayModes(JNIEnv *env, jclass cls,
                                                                            jint id, jint rotation,
                                                                            jint refresh_millihz,
                                                                            jintArray packed,
                                                                            jint active_id) {
    (void)cls;

    if (id < 0) {
        pthread_mutex_lock(&display.lock);
        BambooDisplayMode *old = display.modes;
        display.modes = NULL;
        display.count = 0;
        display.active = (BambooDisplayMode){0};
        display.id = -1;
        display.rotation = 0;
        display.refresh_millihz = 0;
        display.max_millihz = 0;

        if (old) {
            atomic_fetch_add_explicit(&display.geometry_revision, 1, memory_order_release);
            atomic_fetch_add_explicit(&display.revision, 1, memory_order_release);
        }

        pthread_mutex_unlock(&display.lock);

        if (old) {
            __android_log_write(ANDROID_LOG_INFO, TAG, "BAMBOO_DISPLAY_MODE unavailable");
        }

        free(old);

        return;
    }

    const jsize length = packed ? (*env)->GetArrayLength(env, packed) : 0;
    if (!length || length % 4 || rotation < 0 || rotation > 3) {
        return;
    }

    const size_t count = (size_t)length / 4;
    BambooDisplayMode *modes = calloc(count, sizeof(*modes));

    if (!modes) {
        __android_log_write(ANDROID_LOG_ERROR, TAG, "Unable to store Android display modes");
        return;
    }

    jint *values = (*env)->GetIntArrayElements(env, packed, NULL);
    if (!values) {
        free(modes);
        return;
    }

    BambooDisplayMode active = {0};
    size_t valid = 0;

    for (size_t i = 0; i < count; i++) {
        const jint *row = &values[i * 4];
        if (row[0] <= 0 || row[1] <= 0 || row[2] <= 0 || row[3] <= 0) {
            continue;
        }

        const bool sideways = (rotation & 1) != 0;
        BambooDisplayMode mode = {
            .id = row[0], .width = row[sideways ? 2 : 1], .height = row[sideways ? 1 : 2],
            .refresh_millihz = row[3],
        };
        modes[valid++] = mode;

        if (mode.id == active_id) {
            active = mode;
        }
    }

    (*env)->ReleaseIntArrayElements(env, packed, values, JNI_ABORT);

    if (!active.id) {
        free(modes);
        return;
    }

    int max_millihz = active.refresh_millihz;
    for (size_t i = 0; i < valid; i++) {
        if (modes[i].width == active.width && modes[i].height == active.height &&
            modes[i].refresh_millihz > max_millihz) {
            max_millihz = modes[i].refresh_millihz;
        }
    }

    pthread_mutex_lock(&display.lock);

    if (display.id == id && display.rotation == rotation &&
        display.refresh_millihz == refresh_millihz && display.max_millihz == max_millihz &&
        display.active.id == active.id && display.count == valid &&
        !memcmp(display.modes, modes, valid * sizeof(*modes))) {
        pthread_mutex_unlock(&display.lock);
        free(modes);
        return;
    }

    BambooDisplayMode *old = display.modes;

    // Refresh-only mode switches invalidate pacing predictions, not the
    // transform of an already usable identity swapchain.
    if (display.rotation != rotation || display.active.width != active.width ||
        display.active.height != active.height)
        atomic_fetch_add_explicit(&display.geometry_revision, 1, memory_order_release);

    display.modes = modes;
    display.count = valid;
    display.active = active;
    display.id = id;
    display.rotation = rotation;
    display.refresh_millihz = refresh_millihz;
    display.max_millihz = max_millihz;
    atomic_fetch_add_explicit(&display.revision, 1, memory_order_release);
    pthread_mutex_unlock(&display.lock);
    free(old);

    __android_log_print(ANDROID_LOG_INFO, TAG,
                        "BAMBOO_DISPLAY_MODE display=%d mode=%d size=%dx%d rotation=%d "
                        "physical_millihz=%d effective_millihz=%d supported=%zu",
                        id, active.id, active.width, active.height, rotation,
                        active.refresh_millihz, refresh_millihz, valid);
}
