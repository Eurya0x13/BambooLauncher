#include "performance_tuner.h"

#include <android/log.h>
#include <android/native_activity.h>
#include <inttypes.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <time.h>
#include <tuningfork/tuningfork.h>
#include <unistd.h>

#if BAMBOO_ANDROID_SWAPPY
#include <swappy/swappyGL_extra.h>
#endif

#define TAG "BambooGame"

enum {
    EGL_FRAME_INTERVAL = 1,
    PRESENT_SWAP_DURATION = 2,
};

static bool active;
static char output_path[PATH_MAX];
static uint64_t swap_started_ns;
static uint64_t previous_egl_swap_ns;

static uint64_t monotonic_ns(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
        return 0;
    }

    return (uint64_t)now.tv_sec * 1000000000 + (uint64_t)now.tv_nsec;
}

static void save_report(const char *json, size_t size) {
    FILE *file = fopen(output_path, "a");
    if (!file) {
        __android_log_print(ANDROID_LOG_WARN, TAG, "APT could not open its local report");
        return;
    }

    const bool written = fwrite(json, 1, size, file) == size && fputc('\n', file) != EOF;
    const int closed = fclose(file);
    __android_log_print(written && closed == 0 ? ANDROID_LOG_INFO : ANDROID_LOG_WARN, TAG,
                        "BAMBOO_APT_REPORT stored=%d bytes=%zu", written && closed == 0, size);
}

// The SDK exports its aggregate through save_report. Keep the HTTP uploader's
// persistent queue empty so the aggregate stays in the app-private directory.
static TuningFork_ErrorCode cache_get(uint64_t key, TuningFork_CProtobufSerialization *value,
                                      void *user_data) {
    (void)key;
    (void)value;
    (void)user_data;
    return TUNINGFORK_ERROR_NO_SUCH_KEY;
}

static TuningFork_ErrorCode cache_set(uint64_t key, const TuningFork_CProtobufSerialization *value,
                                      void *user_data) {
    (void)key;
    (void)value;
    (void)user_data;
    return TUNINGFORK_ERROR_OK;
}

static TuningFork_ErrorCode cache_remove(uint64_t key, void *user_data) {
    (void)key;
    (void)user_data;
    return TUNINGFORK_ERROR_OK;
}

static const TuningFork_Cache local_cache = {
    .get = cache_get,
    .set = cache_set,
    .remove = cache_remove,
};

void bamboo_performance_tuner_start(ANativeActivity *activity, bool swappy) {
    const int length = snprintf(output_path, sizeof(output_path),
                                "%s/performance-tuner-%ld-%" PRIu64 ".jsonl",
                                activity->internalDataPath, (long)getpid(), monotonic_ns());

    if (length < 0 || length >= (int)sizeof(output_path)) {
        __android_log_print(ANDROID_LOG_WARN, TAG, "APT report path is too long");
        return;
    }

    JNIEnv *env = NULL;
    jint status = (*activity->vm)->GetEnv(activity->vm, (void **)&env, JNI_VERSION_1_6);
    const bool attached = status == JNI_EDETACHED;

    if (attached) {
        status = (*activity->vm)->AttachCurrentThread(activity->vm, &env, NULL);
    }

    if (status != JNI_OK) {
        __android_log_print(ANDROID_LOG_WARN, TAG, "APT could not attach to ART: %d", status);
        return;
    }

    TuningFork_Settings settings = {
        .persistent_cache = &local_cache,
        .endpoint_uri_override = "http://127.0.0.1:9000/",
        .api_key = "bamboo-local",
        .disable_async_telemetry = true,
    };
#if BAMBOO_ANDROID_SWAPPY
    if (swappy) {
        settings.swappy_tracer_fn = SwappyGL_injectTracer;
        settings.swappy_version = Swappy_version();
    }
#else
    (void)swappy;
#endif
    TuningFork_ErrorCode result = TuningFork_init(&settings, env, activity->clazz);
    if (result == TUNINGFORK_ERROR_OK) {
        result = TuningFork_setUploadCallback(save_report);

        if (result != TUNINGFORK_ERROR_OK) {
            TuningFork_destroy();
        }
    }

    if (attached) {
        (*activity->vm)->DetachCurrentThread(activity->vm);
    }

    active = result == TUNINGFORK_ERROR_OK;
    __android_log_print(active ? ANDROID_LOG_INFO : ANDROID_LOG_WARN, TAG,
                        "BAMBOO_APT_INIT result=%d swappy_tracer=%d file=%s",
                        result, settings.swappy_tracer_fn != NULL, output_path);
}

void bamboo_performance_tuner_stop(void) {
    if (active) {
        active = false;
        TuningFork_destroy();
    }
}

void bamboo_performance_tuner_reset_interval(void) {
    previous_egl_swap_ns = 0;
}

void bamboo_performance_tuner_begin_swap(void) {
    if (active) {
        swap_started_ns = monotonic_ns();
    }
}

void bamboo_performance_tuner_end_swap(bool succeeded, bool swappy) {
    if (!active) {
        return;
    }

    const uint64_t finished_ns = succeeded ? monotonic_ns() : 0;
    if (finished_ns > swap_started_ns && swap_started_ns) {
        TuningFork_frameDeltaTimeNanos(PRESENT_SWAP_DURATION, finished_ns - swap_started_ns);
    }

    // Tuning Fork's Swappy tracer already records the paced interval.
    if (!swappy && finished_ns > previous_egl_swap_ns && previous_egl_swap_ns) {
        TuningFork_frameDeltaTimeNanos(EGL_FRAME_INTERVAL, finished_ns - previous_egl_swap_ns);
    }

    previous_egl_swap_ns = swappy ? 0 : finished_ns;
}
