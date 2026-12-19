#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <android/log.h>
#include <jni.h>
#include <stdint.h>
#include <stdlib.h>
#include <time.h>

#include "../host/host.h"

static struct {
    JavaVM *vm;
    jclass type;
    jmethodID size;
    jmethodID cursor;
    jmethodID mouse_button;
    jmethodID scroll;
    jmethodID key;
    jmethodID character;
} input;

static GLFWwindow *window_from(jlong handle) {
    return (GLFWwindow *)(intptr_t)handle;
}

static jlong event_time(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
        return 0;
    }

    return (jlong)now.tv_sec * INT64_C(1000000000) + now.tv_nsec;
}

static JNIEnv *event_env(void) {
    if (!input.vm || !input.type) {
        return NULL;
    }

    JNIEnv *env = NULL;
    if ((*input.vm)->GetEnv(input.vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK ||
        (*env)->ExceptionCheck(env)) {
        return NULL;
    }

    return env;
}

static void size_callback(GLFWwindow *window, int width, int height) {
    (void)window;
    JNIEnv *env = event_env();
    if (env) (*env)->CallStaticVoidMethod(env, input.type, input.size, width, height);
}

static void cursor_callback(GLFWwindow *window, double x, double y) {
    (void)window;
    JNIEnv *env = event_env();
    if (env) {
        (*env)->CallStaticVoidMethod(env, input.type, input.cursor, x, y, event_time());
    }
}

static void mouse_callback(GLFWwindow *window, int button, int action, int modifiers) {
    (void)window;
    (void)modifiers;
    JNIEnv *env = event_env();
    if (env) {
        (*env)->CallStaticVoidMethod(env, input.type, input.mouse_button, button,
                                     (jboolean)(action != GLFW_RELEASE), event_time());
    }
}

static void scroll_callback(GLFWwindow *window, double x, double y) {
    (void)window;
    (void)x;
    JNIEnv *env = event_env();
    if (env) {
        (*env)->CallStaticVoidMethod(env, input.type, input.scroll, y, event_time());
    }
}

static void key_callback(GLFWwindow *window, int key, int scan_code, int action, int modifiers) {
    (void)window;
    (void)scan_code;
    (void)modifiers;
    JNIEnv *env = event_env();
    if (env) {
        (*env)->CallStaticVoidMethod(env, input.type, input.key, key,
                                     (jboolean)(action != GLFW_RELEASE),
                                     (jboolean)(action == GLFW_REPEAT), event_time());
    }
}

static void char_callback(GLFWwindow *window, unsigned int code_point) {
    (void)window;
    JNIEnv *env = event_env();
    if (env) {
        (*env)->CallStaticVoidMethod(env, input.type, input.character, (jint)code_point,
                                     event_time());
    }
}

static bool attach_input(JNIEnv *env, jclass type, GLFWwindow *window) {
    const struct {
        const char *name;
        const char *descriptor;
        jmethodID *method;
    } callbacks[] = {
        {"onWindowSize", "(II)V", &input.size},
        {"onCursor", "(DDJ)V", &input.cursor},
        {"onMouseButton", "(IZJ)V", &input.mouse_button},
        {"onScroll", "(DJ)V", &input.scroll},
        {"onKey", "(IZZJ)V", &input.key},
        {"onChar", "(IJ)V", &input.character},
    };

    for (size_t i = 0; i < sizeof(callbacks) / sizeof(callbacks[0]); i++) {
        *callbacks[i].method = (*env)->GetStaticMethodID(env, type, callbacks[i].name,
                                                         callbacks[i].descriptor);

        if (!*callbacks[i].method) {
            return false;
        }
    }

    if ((*env)->GetJavaVM(env, &input.vm) != JNI_OK) {
        return false;
    }

    if (input.type) {
        (*env)->DeleteGlobalRef(env, input.type);
        input.type = NULL;
    }

    input.type = (*env)->NewGlobalRef(env, type);

    if (!input.type) {
        return false;
    }

    glfwSetWindowSizeCallback(window, size_callback);
    glfwSetCursorPosCallback(window, cursor_callback);
    glfwSetMouseButtonCallback(window, mouse_callback);
    glfwSetScrollCallback(window, scroll_callback);
    glfwSetKeyCallback(window, key_callback);
    glfwSetCharCallback(window, char_callback);

    return true;
}

static void glfw_error(int code, const char *description) {
    __android_log_print(ANDROID_LOG_ERROR, "BambooGame", "LWJGL 2 GLFW error %d: %s", code,
                        description);
}

JNIEXPORT jintArray JNICALL Java_org_lwjgl_opengl_BambooWindow_getWindowSize(JNIEnv *env,
                                                                             jclass type) {
    (void)type;
    int width = 0, height = 0;
    if (!bamboo_surface_size(&width, &height)) {
        width = 0;
        height = 0;
    }

    const jint size[] = {width, height};
    jintArray result = (*env)->NewIntArray(env, 2);

    if (result) {
        (*env)->SetIntArrayRegion(env, result, 0, 2, size);
    }

    return result;
}

JNIEXPORT jlong JNICALL Java_org_lwjgl_opengl_BambooWindow_getProcessCpuTime(JNIEnv *env,
                                                                             jclass type) {
    (void)env;
    (void)type;
    struct timespec now;
    if (clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &now) != 0) {
        return -1;
    }

    return (jlong)now.tv_sec * INT64_C(1000000000) + now.tv_nsec;
}

static jintArray pack_display_modes(JNIEnv *env, const BambooDisplayMode *modes, size_t count) {
    BambooDisplayMode fallback;
    if (count == 0) {
        int width, height;
        if (bamboo_surface_size(&width, &height)) {
            fallback = (BambooDisplayMode){.width = width, .height = height};
            modes = &fallback;
            count = 1;
        }
    }

    jintArray result = (*env)->NewIntArray(env, (jsize)(count * 3));
    if (!result || count == 0) {
        return result;
    }

    jint *packed = (*env)->GetIntArrayElements(env, result, NULL);
    if (!packed) {
        return NULL;
    }

    for (size_t i = 0; i < count; i++) {
        packed[i * 3] = modes[i].width;
        packed[i * 3 + 1] = modes[i].height;
        packed[i * 3 + 2] = modes[i].refresh_millihz;
    }

    (*env)->ReleaseIntArrayElements(env, result, packed, 0);

    return result;
}

JNIEXPORT jintArray JNICALL Java_org_lwjgl_opengl_BambooWindow_getDisplayModes(JNIEnv *env,
                                                                               jclass type,
    jboolean current_only) {
    (void)type;

    if (current_only) {
        BambooDisplayMode active;
        size_t count = bamboo_display_modes(NULL, 0, &active);
        return pack_display_modes(env, &active, count > 0 ? 1 : 0);
    }

    BambooDisplayMode *modes = NULL;
    size_t capacity = 0;
    size_t count;

    while ((count = bamboo_display_modes(modes, capacity, NULL)) > capacity) {
        BambooDisplayMode *updated = realloc(modes, count * sizeof(*modes));
        if (!updated) {
            free(modes);
            jclass failure = (*env)->FindClass(env, "java/lang/OutOfMemoryError");
            if (failure) {
                (*env)->ThrowNew(env, failure, "Could not copy Android display modes");
            }

            return NULL;
        }

        modes = updated;
        capacity = count;
    }

    jintArray result = pack_display_modes(env, modes, count);
    free(modes);

    return result;
}

JNIEXPORT jlong JNICALL Java_org_lwjgl_opengl_BambooWindow_createWindow(JNIEnv *env, jclass type,
                                                                      jint width, jint height) {
    glfwSetErrorCallback(glfw_error);
    glfwInitHint(GLFW_PLATFORM, GLFW_PLATFORM_NULL);

    if (!glfwInit()) {
        return 0;
    }

    glfwDefaultWindowHints();
    glfwWindowHint(GLFW_CONTEXT_CREATION_API, GLFW_EGL_CONTEXT_API);
    glfwWindowHint(GLFW_CLIENT_API, GLFW_OPENGL_ES_API);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 2);
    GLFWwindow *window = glfwCreateWindow(width, height, "Minecraft", NULL, NULL);
    if (!window || !attach_input(env, type, window)) {
        glfwTerminate();
        return 0;
    }

    return (jlong)(intptr_t)window;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_destroyWindow(JNIEnv *env, jclass type,
                                                                        jlong handle) {
    (void)type;
    glfwDestroyWindow(window_from(handle));
    glfwTerminate();

    if (input.type) {
        (*env)->DeleteGlobalRef(env, input.type);
        input.type = NULL;
    }

    input.vm = NULL;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_pollEvents(JNIEnv *env, jclass type,
                                                                     jlong handle) {
    (void)env;
    (void)type;
    (void)handle;
    glfwPollEvents();
}

JNIEXPORT jboolean JNICALL Java_org_lwjgl_opengl_BambooWindow_shouldClose(JNIEnv *env, jclass type,
                                                                          jlong handle) {
    (void)env;
    (void)type;
    return (jboolean)glfwWindowShouldClose(window_from(handle));
}

JNIEXPORT jboolean JNICALL Java_org_lwjgl_opengl_BambooWindow_isActive(JNIEnv *env, jclass type,
                                                                       jlong handle) {
    (void)env;
    (void)type;
    return (jboolean)glfwGetWindowAttrib(window_from(handle), GLFW_FOCUSED);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_grabMouse(JNIEnv *env,
                                                                    jclass type, jlong handle,
                                                                    jboolean grabbed) {
    (void)env;
    (void)type;
    GLFWwindow *window = window_from(handle);
    glfwSetInputMode(window, GLFW_CURSOR, grabbed ? GLFW_CURSOR_DISABLED : GLFW_CURSOR_NORMAL);
    double x, y;
    glfwGetCursorPos(window, &x, &y);
    cursor_callback(window, x, y);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_setCursorPosition(JNIEnv *env,
                                                                            jclass type,
                                                                            jlong handle, jint x,
                                                                            jint y) {
    (void)env;
    (void)type;
    GLFWwindow *window = window_from(handle);
    int height;
    glfwGetWindowSize(window, NULL, &height);
    double top = (double)height - 1 - y;
    glfwSetCursorPos(window, x, top);
    cursor_callback(window, x, top);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_makeCurrent(JNIEnv *env, jclass type,
                                                                      jlong handle) {
    (void)env;
    (void)type;
    glfwMakeContextCurrent(window_from(handle));
}

JNIEXPORT jboolean JNICALL Java_org_lwjgl_opengl_BambooWindow_isCurrent(JNIEnv *env, jclass type,
                                                                        jlong handle) {
    (void)env;
    (void)type;
    return (jboolean)(glfwGetCurrentContext() == window_from(handle));
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_swapBuffers(JNIEnv *env, jclass type,
                                                                      jlong handle) {
    (void)env;
    (void)type;
    glfwSwapBuffers(window_from(handle));
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_BambooWindow_setSwapInterval(JNIEnv *env, jclass type,
                                                                          jint interval) {
    (void)env;
    (void)type;
    glfwSwapInterval(interval);
}

JNIEXPORT jint JNICALL Java_org_lwjgl_DefaultSysImplementation_getJNIVersion(JNIEnv *env,
                                                                             jobject self) {
    (void)env;
    (void)self;
    return 19;
}

bool extgl_Open(JNIEnv *env) {
    (void)env;
    // The Android game host owns the renderer and its lifetime.
    return true;
}

void extgl_Close(void) {
}

void *extgl_GetProcAddress(const char *name) {
    return (void *)glfwGetProcAddress(name);
}
