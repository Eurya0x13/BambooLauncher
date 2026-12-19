#include "host.h"
#include "presenter.h"

#include <EGL/egl.h>
#include <android/api-level.h>
#include <android/log.h>
#include <android/trace.h>
#include <swappy/swappyGL.h>
#include <swappy/swappyGL_extra.h>

#define TAG "BambooGame"

static struct {
    uint64_t target_swap_interval_ns;
    bool initialized;
    bool bound;
} swappy;

bool bamboo_swappy_available(void) {
    return swappy.initialized;
}

bool bamboo_swappy_set_target(uint64_t target_ns) {
    if (!swappy.initialized || !target_ns) {
        return false;
    }

    if (target_ns != swappy.target_swap_interval_ns) {
        SwappyGL_setSwapIntervalNS(target_ns);
        swappy.target_swap_interval_ns = target_ns;
    }

    return true;
}

bool bamboo_swappy_bind(ANativeWindow *window, uint64_t target_ns) {
    if (!window || !bamboo_swappy_set_target(target_ns) || !SwappyGL_setWindow(window)) {
        return false;
    }

    swappy.bound = true;
    return true;
}

void bamboo_swappy_detach(void) {
    if (swappy.bound) {
        SwappyGL_setWindow(NULL);
        swappy.bound = false;
    }
}

EGLBoolean bamboo_swappy_submit(EGLDisplay display, EGLSurface surface, EGLint *error) {
    *error = EGL_SUCCESS;

    if (!swappy.bound) {
        return EGL_FALSE;
    }

    ATrace_beginSection("Bamboo Swappy swap");
    const EGLBoolean result = SwappyGL_swap(display, surface) ? EGL_TRUE : EGL_FALSE;
    if (result == EGL_FALSE) {
        // Read the system EGL error before detaching or restoring the interval.
        *error = eglGetError();
    }

    ATrace_endSection();

    return result;
}

static bool initialize_swappy(ANativeActivity *activity) {
    const int api = android_get_device_api_level();
    if (api < 31) {
        // Keep the existing Android 10/11 system-EGL fallback for this MVP.
        __android_log_print(ANDROID_LOG_INFO, TAG,
                            "Swappy disabled on Android API %d", api);
        return false;
    }

    // Use the Android Activity's ART VM. The Minecraft JVM is loaded separately.
    JNIEnv *env = NULL;
    jint status = (*activity->vm)->GetEnv(activity->vm, (void **)&env, JNI_VERSION_1_6);
    bool attached = status == JNI_EDETACHED;

    if (attached) {
        status = (*activity->vm)->AttachCurrentThread(activity->vm, &env, NULL);
    }

    if (status != JNI_OK) {
        __android_log_print(ANDROID_LOG_WARN, TAG, "Unable to attach to ART for Swappy: %d",
                            status);
        return false;
    }

    bool initialized = SwappyGL_init(env, activity->clazz);
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
        initialized = false;
    }

    const bool enabled = initialized && SwappyGL_isEnabled();
    if (!enabled) {
        SwappyGL_destroy();
    }

    if (attached) {
        (*activity->vm)->DetachCurrentThread(activity->vm);
    }

    return enabled;
}

void bamboo_swappy_init(ANativeActivity *activity) {
    swappy.initialized = initialize_swappy(activity);

    if (swappy.initialized) {
        SwappyGL_setAutoSwapInterval(false);
        SwappyGL_setAutoPipelineMode(false);
        SwappyGL_enableStats(false);
    } else {
        __android_log_print(ANDROID_LOG_WARN, TAG, "Swappy unavailable, using the native EGL swap");
    }
}

void bamboo_swappy_shutdown(void) {
    if (!swappy.initialized) return;

    bamboo_swappy_detach();
    SwappyGL_destroy();
    swappy.initialized = false;
    swappy.target_swap_interval_ns = 0;
}
