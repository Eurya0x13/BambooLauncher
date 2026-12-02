#include "internal.h"
#include "host.h"
#include "event_wait.h"
#include "frame_timeline.h"
#include "frame_rates.h"
#include "controller.h"
#include "startup.h"
#include "surface_lifecycle.h"
#include "touch.h"
#if BAMBOO_ANDROID_DRAW_PACING
#include <android/api-level.h>
#endif
#if BAMBOO_ANDROID_LEGACY_GL
#include "../lwjgl2/compat/compat.h"
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
#include "display_timeline.h"
#include "../probe/filament_pacing.h"
#include <android/trace.h>
#endif

#include <assert.h>
#include <android/keycodes.h>
#include <android/log.h>
#include <dlfcn.h>
#include <errno.h>
#include <jni.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define TAG "BambooGame"
#define NS_PER_SECOND INT64_C(1000000000)

static struct {
    pthread_mutex_t lock;
    pthread_cond_t changed;
    ANativeWindow *pending;
    int width, height;
    atomic_uint size_revision;
    BambooSurfaceLifecycle surface;
    bool focused;
    bool stopped;
    bool graphics_failed;
    unsigned generation;
    unsigned claimed_generation;
} host = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
    .changed = PTHREAD_COND_INITIALIZER,
};

static struct {
    pthread_mutex_t lock;
    BambooEventWait wait;
    TouchQueue pending;
    unsigned debug_presses;
    unsigned epoch;
    bool enabled;
    bool movement_available;
    bool text_window;
    unsigned editor_epoch;
    int keyboard_offset_y;
    int text_request, text_bottom;
    int tapped_y;
    int64_t last_editor_tap_ns;
    double density_scale;
} input_queue = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
    .density_scale = 1.0,
};

// The render thread owns the active GLFW window and EGL binding.
static _GLFWwindow *game_window;
static BambooWindowBinding egl_binding;
static bool first_swap;
static bool discard_pending_swap;
static bool retried_surface;
static bool reported_focus;
static bool reported_window_size;
static TouchGesture touch;
static TouchQueue render_events;
static unsigned input_epoch;
// The cursor mode changes on the render thread. Producers read this under input_queue.lock.
static unsigned movement_generation;
static bool legacy_zig_gl;
static void publish_movement_mode(bool available);

unsigned bamboo_startup_surface_revision(void) {
    return bamboo_surface_revision(&host.surface);
}

bool bamboo_startup_draw_revision(unsigned *revision) {
#if BAMBOO_ANDROID_VULKAN_QA
    if (!egl_binding.handle) return bamboo_sdl_vulkan_revision(revision);
#endif
    if (!_glfw.initialized || !egl_binding.handle || !game_window ||
        game_window != _glfwPlatformGetTls(&_glfw.contextSlot) || discard_pending_swap) return false;
    *revision = egl_binding.revision;
    return bamboo_surface_current(&host.surface, *revision);
}

#if BAMBOO_ANDROID_FILAMENT_PACING
static struct {
    BambooFilamentPacing pacing;
    int64_t work_started_ns, budget_ns, panel_ns;
    unsigned generation, revision;
    bool owned;
} game_filament;

static void cancel_game_filament(void) {
    if (game_filament.owned) bamboo_filament_cancel_frame();
    game_filament.pacing = (BambooFilamentPacing){0};
    game_filament.work_started_ns = 0;
    game_filament.budget_ns = 0;
}
#endif

typedef void (*PreeditCallback)(GLFWwindow *, int, unsigned int *, int, int *, int, int);
typedef void (*IMEStatusCallback)(GLFWwindow *);
typedef void (*PreeditCandidateCallback)(GLFWwindow *, int, int, int, int);

// LWJGL 3.4.1 exposes GLFW's IME extension. The Android game surface currently has
// no composition source, but callback registration and cursor rectangle state still work.
static struct {
    PreeditCallback preedit;
    IMEStatusCallback status;
    PreeditCandidateCallback candidate;
    int x, y, width, height;
} ime;

GLFWAPI PreeditCallback glfwSetPreeditCallback(GLFWwindow *window, PreeditCallback callback) {
    _GLFW_REQUIRE_INIT_OR_RETURN(NULL);
    PreeditCallback previous = ime.preedit;
    ime.preedit = callback;
    return previous;
}

GLFWAPI IMEStatusCallback glfwSetIMEStatusCallback(GLFWwindow *window, IMEStatusCallback callback) {
    _GLFW_REQUIRE_INIT_OR_RETURN(NULL);
    IMEStatusCallback previous = ime.status;
    ime.status = callback;
    return previous;
}

GLFWAPI PreeditCandidateCallback glfwSetPreeditCandidateCallback(GLFWwindow *window,
                                                                PreeditCandidateCallback callback) {
    _GLFW_REQUIRE_INIT_OR_RETURN(NULL);
    PreeditCandidateCallback previous = ime.candidate;
    ime.candidate = callback;
    return previous;
}

GLFWAPI void glfwSetPreeditCursorRectangle(GLFWwindow *window, int x, int y, int width, int height) {
    _GLFW_REQUIRE_INIT();
    ime.x = x;
    ime.y = y;
    ime.width = width;
    ime.height = height;
    if ((struct GLFWwindow *)game_window == window && height > 0 && y >= 0 && y <= INT_MAX - height)
        bamboo_text_input_area(y + height);
}

GLFWAPI void glfwGetPreeditCursorRectangle(GLFWwindow *window, int *x, int *y, int *width, int *height) {
    _GLFW_REQUIRE_INIT();
    if (x) *x = ime.x;
    if (y) *y = ime.y;
    if (width) *width = ime.width;
    if (height) *height = ime.height;
}

GLFWAPI void glfwResetPreeditText(GLFWwindow *window) {
    _GLFW_REQUIRE_INIT();
}

GLFWAPI unsigned int *glfwGetPreeditCandidate(GLFWwindow *window, int index, int *length) {
    if (length) *length = 0;
    _GLFW_REQUIRE_INIT_OR_RETURN(NULL);
    return NULL;
}

bool bamboo_surface_size(int *width, int *height) {
    pthread_mutex_lock(&host.lock);
    *width = host.width;
    *height = host.height;
    pthread_mutex_unlock(&host.lock);
    return *width > 0 && *height > 0;
}

bool bamboo_configure_mobilegl(const char *files) {
    char log_path[PATH_MAX];
    int length = snprintf(log_path, sizeof(log_path), "%s/mobilegl.log", files);
    if (length < 0 || length >= (int)sizeof(log_path) ||
        setenv("MOBILEGL_BACKEND_TYPE", "DirectGLES", 1) != 0 ||
        setenv("MOBILEGL_TRANSPORT", "monolith", 1) != 0 ||
        setenv("MOBILEGL_LOG_FILE_PATH", log_path, 1) != 0 ||
        unsetenv("MOBILEGL_ES_CONTEXT_IDENTITY") != 0) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to configure MobileGL");
        return false;
    }
    return true;
}

void bamboo_legacy_renderer(const char *library) {
    legacy_zig_gl = true;
    bamboo_present_start_native_hook(library, true);
}

const char *bamboo_glfw_egl_library(void) {
    return BAMBOO_MOBILEGL_LIBRARY;
}

#if BAMBOO_ANDROID_LEGACY_GL
static BambooLegacyGlProc legacy_zig_backend_proc(const char *name) {
    return (BambooLegacyGlProc)eglGetProcAddress(name);
}
#endif

static void reset_input(void) {
    input_queue.pending.count = 0;
    input_queue.debug_presses = 0;
    input_queue.wait.wake_delay_ns = 0;
    input_queue.epoch++;
    input_queue.editor_epoch++;
    input_queue.text_request = 0;
    input_queue.last_editor_tap_ns = 0;
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_requestDebugHud(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled) {
        input_queue.debug_presses++;
        bamboo_event_wake(&input_queue.wait);
    }
    pthread_mutex_unlock(&input_queue.lock);
}

// Lifecycle changes hold host.lock first. Motion events never wait on EGL presentation.
static void sync_input(bool reset) {
    pthread_mutex_lock(&input_queue.lock);
    input_queue.enabled = host.surface.resumed && host.focused && host.pending && !host.stopped;
    if (reset || !input_queue.enabled) {
        reset_input();
    }
    bamboo_event_wake(&input_queue.wait);
    pthread_mutex_unlock(&input_queue.lock);
}

static void enqueue_input(TouchEvent event) {
    if (!bamboo_touch_queue_push(&input_queue.pending, event)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to grow the touch input queue");
        reset_input();
    }
}

static void enqueue_key(int key, TouchPhase phase) {
    enqueue_input((TouchEvent){.phase = phase, .key = key, .movement_generation = movement_generation});
    bamboo_event_wake(&input_queue.wait);
}

static int movement_key(jint android_key) {
    switch (android_key) {
        case AKEYCODE_W: return GLFW_KEY_W;
        case AKEYCODE_A: return GLFW_KEY_A;
        case AKEYCODE_S: return GLFW_KEY_S;
        case AKEYCODE_D: return GLFW_KEY_D;
        default: return GLFW_KEY_UNKNOWN;
    }
}

JNIEXPORT jboolean JNICALL Java_dev_bamboo_game_GameActivity_nativeMovementAvailable(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    bool available = input_queue.enabled && input_queue.movement_available;
    pthread_mutex_unlock(&input_queue.lock);
    return available ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeMovementKey(
        JNIEnv *env, jclass cls, jint android_key, jboolean pressed) {
    (void)env;
    (void)cls;
    int key = movement_key(android_key);
    if (key == GLFW_KEY_UNKNOWN) return;
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled && input_queue.movement_available) {
        enqueue_key(key, pressed ? INPUT_KEY_PRESS : INPUT_KEY_RELEASE);
    }
    pthread_mutex_unlock(&input_queue.lock);
}

enum {
    TEXT_INPUT_START = 1,
    TEXT_INPUT_AREA = 2,
    TEXT_INPUT_STOP = 3,
};

void bamboo_text_input_start(int bottom) {
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled && input_queue.text_window) {
        input_queue.text_request = TEXT_INPUT_START;
        input_queue.text_bottom = bottom;
    }
    pthread_mutex_unlock(&input_queue.lock);
}

void bamboo_text_input_area(int bottom) {
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled && input_queue.text_window && input_queue.text_bottom != bottom &&
        input_queue.text_request != TEXT_INPUT_STOP) {
        if (input_queue.text_request != TEXT_INPUT_START) input_queue.text_request = TEXT_INPUT_AREA;
        input_queue.text_bottom = bottom;
    }
    pthread_mutex_unlock(&input_queue.lock);
}

void bamboo_text_input_stop(void) {
    pthread_mutex_lock(&input_queue.lock);
    input_queue.text_request = TEXT_INPUT_STOP;
    input_queue.text_bottom = -1;
    pthread_mutex_unlock(&input_queue.lock);
}

static int64_t monotonic_ns(void) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) return 0;
    return now.tv_sec * NS_PER_SECOND + now.tv_nsec;
}

void bamboo_text_input_clicked(void) {
    const int64_t now = monotonic_ns();
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.last_editor_tap_ns > 0 && now >= input_queue.last_editor_tap_ns &&
        now - input_queue.last_editor_tap_ns <= INT64_C(250000000) && input_queue.enabled &&
        input_queue.text_window && !input_queue.movement_available) {
        // The widget has confirmed this click. Keep the physical touch row so
        // GUI scaling, optional widget transforms and letterboxing agree with input.
        input_queue.text_bottom = input_queue.tapped_y;
        input_queue.text_request = TEXT_INPUT_START;
    }
    input_queue.last_editor_tap_ns = 0;
    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameTextInput_takeRequest(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    jlong request = ((jlong)input_queue.text_request << 32) | (uint32_t)input_queue.text_bottom;
    input_queue.text_request = 0;
    pthread_mutex_unlock(&input_queue.lock);
    return request;
}

// The UI thread only enqueues edits. Touches and edits reach MC on its event thread in order.
JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameTextInput_begin(JNIEnv *env, jclass cls, jboolean open_chat) {
    (void)env;
    (void)cls;
    jlong ticket = 0;
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled && input_queue.text_window) {
        if (input_queue.movement_available) {
            if (open_chat) {
                enqueue_key(GLFW_KEY_T, INPUT_KEY_TAP);
                ticket = -1;
            }
        } else {
            ticket = ++input_queue.editor_epoch;
        }
    }
    pthread_mutex_unlock(&input_queue.lock);
    return ticket;
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameTextInput_edit(
        JNIEnv *env, jclass cls, jlong ticket, jintArray characters, jint key, jint mods, jint count) {
    (void)cls;
    jsize length = characters ? (*env)->GetArrayLength(env, characters) : 0;
    jint *values = length ? (*env)->GetIntArrayElements(env, characters, NULL) : NULL;
    if (length && !values) return;
    pthread_mutex_lock(&input_queue.lock);
    if (ticket > 0 && ticket == input_queue.editor_epoch && input_queue.enabled &&
        input_queue.text_window && !input_queue.movement_available) {
        for (jsize i = 0; i < length; ++i)
            enqueue_input((TouchEvent){.phase = INPUT_CHARACTER, .key = values[i],
                                       .movement_generation = movement_generation});
        for (jint i = 0; key && i < count; ++i)
            enqueue_input((TouchEvent){.phase = INPUT_EDITOR_KEY, .key = key, .mods = mods,
                                       .movement_generation = movement_generation});
        bamboo_event_wake(&input_queue.wait);
    }
    pthread_mutex_unlock(&input_queue.lock);
    if (values) (*env)->ReleaseIntArrayElements(env, characters, values, JNI_ABORT);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameTextInput_setKeyboardOffset(JNIEnv *env, jclass cls, jint y) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.keyboard_offset_y != y) {
        input_queue.keyboard_offset_y = y;
        enqueue_input((TouchEvent){.phase = TOUCH_CANCEL});
        bamboo_event_wake(&input_queue.wait);
    }
    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeGameBack(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled) enqueue_key(GLFW_KEY_ESCAPE, INPUT_KEY_TAP);
    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeShowFrameRates(
        JNIEnv *env, jclass cls, jboolean visible) {
    (void)env;
    (void)cls;
    bamboo_frame_rates_show(visible == JNI_TRUE);
}

JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameActivity_nativeFrameRates(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    // FrameRateHud reads 16 bits per field in the order shown.
    const BambooFrameMetrics metrics = bamboo_frame_rates_snapshot();
    return (jlong)(((uint64_t)metrics.submit_fps << 32) |
                   ((uint64_t)metrics.present_fps << 16) | metrics.present_interval_tenths_ms);
}

// The size belongs to host.pending and is published with it under host.lock.
static void read_window_size(ANativeWindow *window) {
    int width = ANativeWindow_getWidth(window);
    int height = ANativeWindow_getHeight(window);
    if (width <= 0 || height <= 0) width = height = 0;
    if (host.width != width || host.height != height) {
        host.width = width;
        host.height = height;
        atomic_fetch_add_explicit(&host.size_revision, 1, memory_order_release);
    }
}

void bamboo_set_window(ANativeWindow *window) {
    pthread_mutex_lock(&host.lock);
    if (!window || host.pending == window) {
        pthread_mutex_unlock(&host.lock);
        return;
    }
    // NativeActivity sends TERM_WINDOW before publishing a replacement.
    assert(!host.pending && !host.claimed_generation);
    ANativeWindow_acquire(window);
    host.pending = window;
    read_window_size(window);
    host.generation++;
    bamboo_surface_invalidate(&host.surface);
    sync_input(true);
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_PUBLISHED generation=%u", host.generation);
    pthread_cond_broadcast(&host.changed);
    pthread_mutex_unlock(&host.lock);
}

void bamboo_resize_window(ANativeWindow *window) {
    pthread_mutex_lock(&host.lock);
    const bool current = window && host.pending == window;
    if (current) read_window_size(window);
    pthread_mutex_unlock(&host.lock);
    if (current) bamboo_wake_window_events();
}

void bamboo_retire_window(void) {
    pthread_mutex_lock(&host.lock);
    ANativeWindow *retiring = host.pending;
    if (!retiring) {
        pthread_mutex_unlock(&host.lock);
        return;
    }
    const unsigned retired = host.generation;
    host.pending = NULL;
    host.width = host.height = 0;
    host.generation++;
    bamboo_surface_invalidate(&host.surface);
    sync_input(true);
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_RETIRING generation=%u", retired);
    pthread_cond_broadcast(&host.changed);
    // NativeActivity has not finished TERM_WINDOW while this handler is waiting.
    // The render thread can finish its existing work but cannot claim this window again.
    while (host.claimed_generation == retired) {
        pthread_cond_wait(&host.changed, &host.lock);
    }
    ANativeWindow_release(retiring);
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_RETIRED generation=%u", retired);
    pthread_mutex_unlock(&host.lock);
}

void bamboo_set_resumed(bool resumed) {
    pthread_mutex_lock(&host.lock);
    if (bamboo_surface_set_resumed(&host.surface, resumed)) {
        sync_input(!resumed);
        __android_log_print(ANDROID_LOG_INFO, TAG, "Activity %s", resumed ? "resumed" : "paused");
        pthread_cond_broadcast(&host.changed);
    }
    pthread_mutex_unlock(&host.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeSurfacePaused(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    bamboo_set_resumed(false);
}

void bamboo_set_focus(bool focused) {
    pthread_mutex_lock(&host.lock);
    host.focused = focused;
    sync_input(!focused);
    __android_log_print(ANDROID_LOG_INFO, TAG, "Window focus %s", focused ? "gained" : "lost");
    pthread_mutex_unlock(&host.lock);
}

void bamboo_set_touch_density(int density) {
    pthread_mutex_lock(&input_queue.lock);
    input_queue.density_scale = density > 0 && density < 0xfffe ? density / 160.0 : 1.0;
    pthread_mutex_unlock(&input_queue.lock);
}

static void stop_window_locked(void) {
    if (host.stopped) return;
    host.stopped = true;
    bamboo_surface_invalidate(&host.surface);
    sync_input(true);
    pthread_cond_broadcast(&host.changed);
}

void bamboo_stop_window(void) {
    pthread_mutex_lock(&host.lock);
    stop_window_locked();
    pthread_mutex_unlock(&host.lock);
}

static void enqueue_pointer(AInputEvent *event, size_t index, TouchPhase phase) {
    enqueue_input((TouchEvent){
        .phase = phase,
        .id = AMotionEvent_getPointerId(event, index),
        .x = AMotionEvent_getX(event, index),
        .y = AMotionEvent_getY(event, index) + input_queue.keyboard_offset_y,
        .time_ns = AMotionEvent_getEventTime(event),
        .mouse = phase == TOUCH_HOVER || AMotionEvent_getToolType(event, index) == AMOTION_EVENT_TOOL_TYPE_MOUSE,
    });
}

int bamboo_on_input(AInputEvent *event) {
    if (AInputEvent_getType(event) == AINPUT_EVENT_TYPE_KEY) {
        const int key = AKeyEvent_getKeyCode(event);
        // Android and GameActivity dispatch Back after the IME has had a chance to consume it.
        if (key != AKEYCODE_ESCAPE) return 0;
        const int action = AKeyEvent_getAction(event);
        if (action != AKEY_EVENT_ACTION_DOWN && action != AKEY_EVENT_ACTION_UP) return 1;
        pthread_mutex_lock(&input_queue.lock);
        if (input_queue.enabled)
            enqueue_key(GLFW_KEY_ESCAPE, action == AKEY_EVENT_ACTION_DOWN ? INPUT_KEY_PRESS : INPUT_KEY_RELEASE);
        pthread_mutex_unlock(&input_queue.lock);
        return 1;
    }
    if (AInputEvent_getType(event) != AINPUT_EVENT_TYPE_MOTION ||
        !(AInputEvent_getSource(event) & AINPUT_SOURCE_CLASS_POINTER)) {
        return 0;
    }
    int raw = AMotionEvent_getAction(event);
    int action = raw & AMOTION_EVENT_ACTION_MASK;
    size_t pointers = AMotionEvent_getPointerCount(event);
    pthread_mutex_lock(&input_queue.lock);
    if (!input_queue.enabled) {
        pthread_mutex_unlock(&input_queue.lock);
        return 0;
    }
    int handled = 1;
    switch (action) {
        case AMOTION_EVENT_ACTION_DOWN:
        case AMOTION_EVENT_ACTION_POINTER_DOWN:
        case AMOTION_EVENT_ACTION_UP:
        case AMOTION_EVENT_ACTION_POINTER_UP: {
            size_t index = (raw & AMOTION_EVENT_ACTION_POINTER_INDEX_MASK) >> AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT;
            if (index < pointers) {
                if (action == AMOTION_EVENT_ACTION_DOWN) {
                    enqueue_input((TouchEvent){.phase = TOUCH_CANCEL});
                }
                bool down = action == AMOTION_EVENT_ACTION_DOWN || action == AMOTION_EVENT_ACTION_POINTER_DOWN;
                enqueue_pointer(event, index, down ? TOUCH_DOWN : TOUCH_UP);
            }
            break;
        }
        case AMOTION_EVENT_ACTION_MOVE: {
            size_t history_count = AMotionEvent_getHistorySize(event);
            for (size_t history = 0; history < history_count; history++) {
                int64_t time_ns = AMotionEvent_getHistoricalEventTime(event, history);
                for (size_t i = 0; i < pointers; i++) {
                    if (AMotionEvent_getToolType(event, i) != AMOTION_EVENT_TOOL_TYPE_MOUSE) {
                        enqueue_input((TouchEvent){
                            .phase = TOUCH_MOVE,
                            .id = AMotionEvent_getPointerId(event, i),
                            .x = AMotionEvent_getHistoricalX(event, i, history),
                            .y = AMotionEvent_getHistoricalY(event, i, history) + input_queue.keyboard_offset_y,
                            .time_ns = time_ns,
                        });
                    }
                }
            }
            for (size_t i = 0; i < pointers; i++) {
                enqueue_pointer(event, i, TOUCH_MOVE);
            }
            break;
        }
        case AMOTION_EVENT_ACTION_HOVER_MOVE:
            if (pointers > 0) {
                enqueue_pointer(event, 0, TOUCH_HOVER);
            }
            break;
        case AMOTION_EVENT_ACTION_CANCEL:
            enqueue_input((TouchEvent){.phase = TOUCH_CANCEL});
            break;
        default:
            handled = 0;
            break;
    }
    if (handled) {
        bamboo_event_wake(&input_queue.wait);
    }
    pthread_mutex_unlock(&input_queue.lock);
    return handled;
}

// Called with host.lock held. Both API backends may claim the one producer window.
static void claim_window_locked(BambooWindowBinding *binding) {
    assert(host.pending && !host.claimed_generation && !binding->handle);
    *binding = (BambooWindowBinding){
        .handle = host.pending,
        .generation = host.generation,
        .revision = bamboo_surface_revision(&host.surface),
    };
    host.claimed_generation = binding->generation;
    ANativeWindow_acquire(binding->handle);
}

static bool wait_window_locked(void) {
    while (!host.stopped && !host.claimed_generation && (!host.pending || !host.surface.resumed))
        pthread_cond_wait(&host.changed, &host.lock);
    return !host.stopped && !host.claimed_generation;
}

#if BAMBOO_ANDROID_VULKAN_QA
unsigned bamboo_window_size_revision(void) {
    return atomic_load_explicit(&host.size_revision, memory_order_acquire);
}

bool bamboo_window_await(void) {
    pthread_mutex_lock(&host.lock);
    const bool ready = wait_window_locked();
    pthread_mutex_unlock(&host.lock);
    return ready;
}
#endif

bool bamboo_window_acquire(BambooWindowBinding *binding) {
    pthread_mutex_lock(&host.lock);
    const bool ready = !binding->handle && wait_window_locked();
    if (ready) claim_window_locked(binding);
    pthread_mutex_unlock(&host.lock);
    return ready;
}

void bamboo_window_release(BambooWindowBinding *binding) {
    if (!binding->handle) return;
    ANativeWindow_release(binding->handle);
    binding->handle = NULL;
    pthread_mutex_lock(&host.lock);
    assert(host.claimed_generation == binding->generation);
    host.claimed_generation = 0;
    pthread_cond_broadcast(&host.changed);
    pthread_mutex_unlock(&host.lock);
}

bool bamboo_window_current(const BambooWindowBinding *binding) {
    return binding->handle && bamboo_surface_current(&host.surface, binding->revision);
}

bool bamboo_window_stopped(void) {
    pthread_mutex_lock(&host.lock);
    const bool stopped = host.stopped;
    pthread_mutex_unlock(&host.lock);
    return stopped;
}

static void claim_egl_window_locked(void) {
    if (egl_binding.generation != host.generation) retried_surface = false;
    claim_window_locked(&egl_binding);
}

static EGLNativeWindowType egl_native_window(_GLFWwindow *window) {
    (void)window;
    return (EGLNativeWindowType)egl_binding.handle;
}

static void detach_surface(_GLFWwindow *window) {
#if BAMBOO_ANDROID_FILAMENT_PACING
    cancel_game_filament();
#endif
    if (window->context.egl.surface) {
        bamboo_pacing_unbind(&window->null.pacing);
        if (window == _glfwPlatformGetTls(&_glfw.contextSlot)) {
            if (!eglMakeCurrent(_glfw.egl.display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT)) {
                __android_log_print(ANDROID_LOG_ERROR, TAG, "EGL unbind failed: 0x%x", eglGetError());
            }
#if BAMBOO_ANDROID_LEGACY_GL
            if (legacy_zig_gl) bambooLegacyGlBind(NULL, NULL);
#endif
        }
        if (!eglDestroySurface(_glfw.egl.display, window->context.egl.surface)) {
            __android_log_print(ANDROID_LOG_ERROR, TAG, "EGL surface destroy failed: 0x%x", eglGetError());
        }
        window->context.egl.surface = EGL_NO_SURFACE;
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_DETACHED generation=%u", egl_binding.generation);
    }
    bamboo_window_release(&egl_binding);
}

static void report_focus(_GLFWwindow *window, bool focused) {
    if (reported_focus != focused) {
        reported_focus = focused;
        _glfwInputWindowFocus(window, focused ? GLFW_TRUE : GLFW_FALSE);
    }
}

static GLFWbool window_focused(_GLFWwindow *window) {
    (void)window;
    pthread_mutex_lock(&host.lock);
    bool focused = host.focused && host.surface.resumed && host.pending && !host.stopped;
    pthread_mutex_unlock(&host.lock);
    return focused ? GLFW_TRUE : GLFW_FALSE;
}

static bool apply_swap_interval(int swap_interval, bool report, const char *reason, bool *confirmed) {
    const uint64_t revision = bamboo_present_interval_revision();
    const EGLBoolean accepted = eglSwapInterval(_glfw.egl.display, swap_interval);
    const EGLint error = accepted ? EGL_SUCCESS : eglGetError();
    *confirmed = accepted && bamboo_present_interval_confirmed(swap_interval, revision);
    if (report || !*confirmed) {
        __android_log_print(*confirmed ? ANDROID_LOG_INFO : ANDROID_LOG_WARN, TAG,
                            "BAMBOO_SWAP_INTERVAL generation=%u requested=%d accepted=%d error=0x%x reason=%s "
                            "native_confirmed=%d",
                            egl_binding.generation, swap_interval, accepted, error, reason, *confirmed);
    }
    return accepted != 0;
}

static void reapply_swap_interval(_GLFWwindow *window, const char *reason) {
    BambooPacingWindow *state = &window->null.pacing;
    bool confirmed;
    apply_swap_interval(state->interval, true, reason, &confirmed);
    bamboo_pacing_reapplied(state, confirmed);
}

#if BAMBOO_ANDROID_LEGACY_GL
static void fail_surface(unsigned failed_generation, EGLint error, const char *operation);
#endif

void bamboo_glfw_context_changed(_GLFWwindow *window) {
#if BAMBOO_ANDROID_LEGACY_GL
    if (legacy_zig_gl) {
        if (!window) {
            bambooLegacyGlBind(NULL, NULL);
        } else if (window == game_window &&
                   !bambooLegacyGlBind(window->context.egl.handle, legacy_zig_backend_proc)) {
            fail_surface(egl_binding.generation, EGL_BAD_CONTEXT, "legacy_gl_bind");
            return;
        }
    }
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
    cancel_game_filament();
    bamboo_present_invalidate_filament();
#endif
    bamboo_pacing_context_changed();
    // Event polling can rebuild the Surface while this thread has no context.
    // Apply its remembered interval after EGL successfully makes it current.
    if (window && window->null.pacing.surface && !window->null.pacing.binding_confirmed)
        reapply_swap_interval(window, "make_current");
}

static bool request_swap_interval(_GLFWwindow *window, int interval) {
    const BambooPacingWindow *state = &window->null.pacing;
    bool confirmed;
    const bool accepted = apply_swap_interval(interval, !state->requested || state->interval != interval, "game",
                                              &confirmed);
    bamboo_pacing_interval(&window->null.pacing, interval, accepted);
    bamboo_pacing_reapplied(&window->null.pacing, confirmed);
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (!confirmed || interval != 1) cancel_game_filament();
#endif
    return confirmed;
}

static void set_swap_interval(int interval) {
    request_swap_interval(_glfwPlatformGetTls(&_glfw.contextSlot), interval);
}

static void fail_surface(unsigned failed_generation, EGLint error, const char *operation) {
    __android_log_print(ANDROID_LOG_ERROR, TAG,
                        "BAMBOO_SURFACE_ERROR generation=%u operation=%s egl=0x%x",
                        failed_generation, operation, error);
    pthread_mutex_lock(&host.lock);
    host.graphics_failed = true;
    stop_window_locked();
    pthread_mutex_unlock(&host.lock);
}

static EGLint reattach_surface(_GLFWwindow *window) {
    EGLSurface surface = eglCreateWindowSurface(_glfw.egl.display, window->context.egl.config,
                                                (EGLNativeWindowType)egl_binding.handle, NULL);
    if (surface == EGL_NO_SURFACE) {
        return eglGetError();
    }
    // GLFW clears the context after its initial attribute probe. Preserve its logical binding.
    const bool current = window == _glfwPlatformGetTls(&_glfw.contextSlot);
    if (current) {
        if (!eglMakeCurrent(_glfw.egl.display, surface, surface, window->context.egl.handle)) {
            const EGLint error = eglGetError();
            eglDestroySurface(_glfw.egl.display, surface);
            return error;
        }
#if BAMBOO_ANDROID_LEGACY_GL
        if (legacy_zig_gl && !bambooLegacyGlBind(window->context.egl.handle, legacy_zig_backend_proc)) {
            eglMakeCurrent(_glfw.egl.display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
            eglDestroySurface(_glfw.egl.display, surface);
            return EGL_BAD_CONTEXT;
        }
#endif
    }
    window->context.egl.surface = surface;
    bamboo_pacing_bind(&window->null.pacing, egl_binding.handle, egl_binding.generation);
    if (current) reapply_swap_interval(window, "reattach");
    first_swap = true;
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_BOUND generation=%u reason=reattach", egl_binding.generation);
    return EGL_SUCCESS;
}

// Before returning to Java, keep its context bound to a live window or request a session exit.
// EGL operations can block in the driver. Only the claim, not host.lock, spans these operations.
static bool prepare_surface_inner(_GLFWwindow *window) {
    for (;;) {
        pthread_mutex_lock(&host.lock);
        switch (bamboo_surface_action(&host.surface, egl_binding.handle != NULL, egl_binding.revision,
                                      host.pending != NULL, host.stopped)) {
            case BAMBOO_SURFACE_DETACH:
                pthread_mutex_unlock(&host.lock);
                detach_surface(window);
                continue;
            case BAMBOO_SURFACE_STOP:
                pthread_mutex_unlock(&host.lock);
                window->shouldClose = GLFW_TRUE;
                return false;
            case BAMBOO_SURFACE_READY:
                pthread_mutex_unlock(&host.lock);
                return true;
            case BAMBOO_SURFACE_WAIT:
                pthread_cond_wait(&host.changed, &host.lock);
                pthread_mutex_unlock(&host.lock);
                continue;
            case BAMBOO_SURFACE_ATTACH:
                claim_egl_window_locked();
                pthread_mutex_unlock(&host.lock);
                break;
        }
        const EGLint error = reattach_surface(window);
        if (error != EGL_SUCCESS) {
            bamboo_window_release(&egl_binding);
            const bool replaced = !bamboo_surface_current(&host.surface, egl_binding.revision);
            if (!replaced || error == EGL_CONTEXT_LOST) {
                fail_surface(egl_binding.generation, error, "attach");
            }
        }
    }
}

static bool prepare_surface(_GLFWwindow *window) {
    const bool tracing = bamboo_frame_scope_begin("BAMBOO_FHOST_SURFACE");
    const bool ready = prepare_surface_inner(window);
    bamboo_frame_scope_end(tracing);
    return ready;
}

static const char *swap_buffers_inner(_GLFWwindow *window) {
    const unsigned drawn_revision = egl_binding.revision;
    const bool discard = discard_pending_swap;
    discard_pending_swap = false;
    if (!window_focused(window)) {
        report_focus(window, false);
#if BAMBOO_ANDROID_DRAW_PACING
        bamboo_pacing_prepare_draw(NULL, 0);
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
        if (game_filament.owned) cancel_game_filament();
#endif
    }
    if (!prepare_surface(window)) {
        bamboo_startup_swap(drawn_revision, false);
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
#endif
        bamboo_pacing_context_changed();
        return "no_surface";
    }
    if (discard || egl_binding.revision != drawn_revision) {
        bamboo_startup_swap(drawn_revision, false);
        // The old buffer was drawn before the rebind. The next frame draws on the new surface.
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_DISCARDED_SWAP generation=%u", egl_binding.generation);
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
#endif
        bamboo_pacing_context_changed();
        return "discarded";
    }
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (game_filament.owned && game_filament.revision != bamboo_display_revision()) cancel_game_filament();
#endif
    bamboo_pacing_begin(&window->null.pacing);
    // MobileGL exposes virtual EGL handles. Its native swap is observed inside the renderer.
    const bool tracing_egl = bamboo_frame_scope_begin("BAMBOO_FHOST_EGL bridge=mobilegl");
    const bool admitted = bamboo_surface_current(&host.surface, egl_binding.revision);
    const bool accepted = admitted && eglSwapBuffers(_glfw.egl.display, window->context.egl.surface) != 0;
    const EGLint outer_error = admitted && !accepted ? eglGetError() : EGL_SUCCESS;
    bamboo_frame_scope_end(tracing_egl);
    const BambooSwapResult result = bamboo_pacing_end(accepted, outer_error);
    bamboo_frame_rates_after_swap(admitted && result.status == BAMBOO_SWAP_OK);
    bamboo_startup_swap(drawn_revision, admitted && result.status == BAMBOO_SWAP_OK);
    if (!admitted) {
        bamboo_pacing_context_changed();
        prepare_surface(window);
        return "discarded";
    }
    if (result.status == BAMBOO_SWAP_OK) {
        if (first_swap) {
            first_swap = false;
            __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_FIRST_SWAP generation=%u", egl_binding.generation);
        }
        retried_surface = false;
    } else if (result.status == BAMBOO_SWAP_ERROR) {
        const EGLint error = result.error;
        const bool retired = !bamboo_surface_current(&host.surface, egl_binding.revision);
        if (retired && (error == EGL_BAD_SURFACE || error == EGL_BAD_NATIVE_WINDOW)) {
            detach_surface(window);
        } else if (!retried_surface && error == EGL_BAD_SURFACE) {
            retried_surface = true;
            __android_log_print(ANDROID_LOG_WARN, TAG, "Rebinding invalid EGL surface %u", egl_binding.generation);
            detach_surface(window);
        } else {
            fail_surface(egl_binding.generation, error, "swap");
        }
    }
    // Complete a retirement that arrived while the driver was swapping before Java draws again.
    prepare_surface(window);
    if (result.status == BAMBOO_SWAP_OK) {
        return "ok";
    }
    return result.status == BAMBOO_SWAP_ERROR ? "error" : "skipped";
}

// The render thread queries completion before deciding whether to run its own limiter.
GLFWAPI void bambooGlfwOfferFramePacing(GLFWwindow *handle, unsigned target_millihz) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    if (window && window == _glfwPlatformGetTls(&_glfw.contextSlot))
        bamboo_pacing_offer(&window->null.pacing, target_millihz, true);
}

GLFWAPI int bambooGlfwFrameWasPaced(GLFWwindow *handle) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    return window && window == _glfwPlatformGetTls(&_glfw.contextSlot) && window->null.pacing.paced;
}

JNIEXPORT void JNICALL Java_dev_bamboo_terrain_FrameLimiter_requestPacing(
    JNIEnv *env, jclass cls, jlong handle, jint fps, jboolean handoff) {
    _GLFWwindow *window = (_GLFWwindow *)(uintptr_t)handle;
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (game_filament.owned) handoff = JNI_FALSE;
#endif
    if (window && window == _glfwPlatformGetTls(&_glfw.contextSlot) && fps > 0 && fps < 260)
        bamboo_pacing_offer(&window->null.pacing, (unsigned)fps * 1000, handoff == JNI_TRUE);
}

JNIEXPORT jlong JNICALL Java_dev_bamboo_terrain_FrameLimiter_swapState(
    JNIEnv *env, jclass cls, jlong window) {
    if (!window) return 0; // ABI check at Java agent startup.
    const BambooDisplayTiming mode = bamboo_pacing_display_timing();
    const bool paced = bambooGlfwFrameWasPaced((GLFWwindow *)(uintptr_t)window);
    // High word is the mode revision; low word carries physical mHz and a wait receipt.
    return (jlong)(((uint64_t)mode.revision << 32) | ((uint64_t)mode.physical_millihz << 1) | paced);
}

#if BAMBOO_ANDROID_DRAW_PACING
JNIEXPORT jboolean JNICALL Java_dev_bamboo_terrain_FrameLimiter_supportsDraw(JNIEnv *env, jclass cls) {
    return android_get_device_api_level() >= 33 ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_dev_bamboo_terrain_FrameLimiter_prepareDraw(
    JNIEnv *env, jclass cls, jint fps) {
    _GLFWwindow *window = _glfwPlatformGetTls(&_glfw.contextSlot);
    const bool ready = window && window == game_window && egl_binding.handle && !discard_pending_swap &&
                       !window->shouldClose && window_focused(window);
    return bamboo_pacing_prepare_draw(ready ? &window->null.pacing : NULL, fps) ? JNI_TRUE : JNI_FALSE;
}
#endif

#if BAMBOO_ANDROID_FILAMENT_PACING
static bool filament_window_ready(_GLFWwindow *window) {
    return window && window == game_window && window == _glfwPlatformGetTls(&_glfw.contextSlot) &&
           egl_binding.handle && !discard_pending_swap && !window->shouldClose && window_focused(window) &&
           window->null.pacing.requested && window->null.pacing.accepted &&
           window->null.pacing.binding_confirmed && window->null.pacing.interval == 1;
}

JNIEXPORT jboolean JNICALL Java_dev_bamboo_terrain_FrameLimiter_prepareFilament(
    JNIEnv *env, jclass cls, jint fps) {
    // Java calls with zero before GLFW initialization to resolve the optional API.
    const bool verified = bamboo_present_request_filament();
    if (game_filament.owned) cancel_game_filament();
    game_filament.owned = false;
    game_filament.work_started_ns = 0;

    _GLFWwindow *window = game_window;
    if (fps != 60 || !filament_window_ready(window)) {
        cancel_game_filament();
        return JNI_FALSE;
    }
    const BambooDisplayTiming display = bamboo_pacing_display_timing();
    const unsigned rate = (unsigned)fps * 1000;
    const BambooPresentTiming cadence = bamboo_present_timing(display, 1, rate);
    if (display.physical_millihz <= 0 || cadence.vblanks != 2 ||
        !bamboo_present_matches_rate(display, cadence, rate)) {
        cancel_game_filament();
        return JNI_FALSE;
    }
    const int64_t panel_ns = (int64_t)(cadence.period_ns / cadence.vblanks);
    if (game_filament.generation != egl_binding.generation || game_filament.revision != display.revision) {
        cancel_game_filament();
        game_filament.generation = egl_binding.generation;
        game_filament.revision = display.revision;
    }
    game_filament.panel_ns = panel_ns;
    if (!verified || first_swap || !game_filament.budget_ns ||
        !bamboo_filament_has_panel_timelines(panel_ns, display.revision)) {
        // Seed the budget from the same pre-clear to swap boundary on ordinary frames.
        game_filament.pacing = (BambooFilamentPacing){0};
        game_filament.work_started_ns = bamboo_monotonic_ns();
        return JNI_FALSE;
    }

    const bool tracing = ATrace_isEnabled();
    if (tracing) ATrace_beginSection("BFP Minecraft filament prepare");
    BambooFilamentFrame frame;
    const bool staged = bamboo_filament_prepare_frame(&game_filament.pacing, NS_PER_SECOND / fps, panel_ns,
                                                        display.revision, game_filament.budget_ns, tracing, &frame);
    const bool valid = staged && filament_window_ready(window) && egl_binding.generation == game_filament.generation &&
                       bamboo_display_revision() == display.revision && bamboo_present_request_filament() &&
                       bamboo_filament_has_panel_timelines(panel_ns, display.revision);
    if (!valid) {
        bamboo_filament_cancel_frame();
        game_filament.pacing = (BambooFilamentPacing){0};
    }
    game_filament.owned = valid || frame.waited;
    if (game_filament.owned) {
        bamboo_pacing_offer(NULL, 0, false);
        if (tracing) {
            ATrace_beginSection("BFP Minecraft filament owned");
            ATrace_endSection();
        }
    }
    if (tracing) ATrace_endSection();
    game_filament.work_started_ns = bamboo_monotonic_ns();
    return game_filament.owned ? JNI_TRUE : JNI_FALSE;
}

static void update_filament_budget(void) {
    const int64_t start = game_filament.work_started_ns;
    game_filament.work_started_ns = 0;
    if (start <= 0 || game_filament.generation != egl_binding.generation ||
        game_filament.revision != bamboo_display_revision()) return;
    const int64_t now = bamboo_monotonic_ns();
    if (now < start) return;
    int64_t observed = now - start;
    if (observed < 100000) observed = 100000;
    if (observed > game_filament.panel_ns) observed = game_filament.panel_ns;
    if (game_filament.budget_ns) game_filament.budget_ns += (observed - game_filament.budget_ns) / 8;
    else game_filament.budget_ns = observed;
}
#endif

static const char *present_window(_GLFWwindow *window) {
    if (window != _glfwPlatformGetTls(&_glfw.contextSlot)) {
        bamboo_startup_swap(egl_binding.revision, false);
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
        game_filament.owned = false;
#endif
        _glfwInputError(GLFW_PLATFORM_ERROR, "The Android EGL context must be current to present a frame");
        return "error";
    }
#if BAMBOO_ANDROID_FILAMENT_PACING
    update_filament_budget();
    const bool filament_trace = game_filament.owned && ATrace_isEnabled();
    if (filament_trace) ATrace_beginSection("BFP Minecraft filament swap");
#endif
    window->null.pacing.paced = false;
    const bool tracing = bamboo_host_swap_begin(egl_binding.generation, window->null.pacing.interval);
    const char *result = swap_buffers_inner(window);
    bamboo_host_swap_end(tracing, egl_binding.generation, result);
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (game_filament.owned) {
        BambooFilamentFrame frame;
        if (!bamboo_filament_finish_frame(&game_filament.pacing, &frame)) {
            game_filament.pacing = (BambooFilamentPacing){0};
            if (filament_trace) {
                ATrace_beginSection("BFP Minecraft filament declined");
                ATrace_endSection();
            }
        }
        game_filament.owned = false;
    }
    if (filament_trace) ATrace_endSection();
#endif
    return result;
}

static void swap_buffers(_GLFWwindow *window) {
    (void)present_window(window);
}

#if BAMBOO_ANDROID_SDL3
// The GLFW internal EGL declarations only cover window surfaces.
enum { EGL_HEIGHT = 0x3056, EGL_WIDTH = 0x3057 };

void *bamboo_sdl_create_pbuffer(GLFWwindow *handle, int width, int height) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    EGLSurface (*create)(EGLDisplay, EGLConfig, const EGLint *) =
        (void *)_glfwPlatformGetModuleSymbol(_glfw.egl.handle, "eglCreatePbufferSurface");
    const EGLint attributes[] = {EGL_WIDTH, width, EGL_HEIGHT, height, EGL_NONE};
    if (!create) return EGL_NO_SURFACE;
    EGLSurface surface = create(_glfw.egl.display, window->context.egl.config, attributes);
    if (!surface) __android_log_print(ANDROID_LOG_ERROR, TAG, "SDL EGL pbuffer failed: 0x%x", eglGetError());
    return surface;
}

void bamboo_sdl_destroy_pbuffer(void *surface) {
    if (surface) eglDestroySurface(_glfw.egl.display, surface);
}

bool bamboo_sdl_bind_pbuffer(GLFWwindow *handle, void *surface) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    const EGLContext context = surface ? window->context.egl.handle : EGL_NO_CONTEXT;
    if (!eglMakeCurrent(_glfw.egl.display, surface, surface, context)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "SDL EGL context switch failed: 0x%x", eglGetError());
        return false;
    }
    // GLFW owns the Android surface binding. SDL can keep the same context on
    // a pbuffer while Android retires or replaces that window surface.
    _glfwPlatformSetTls(&_glfw.contextSlot, NULL);
    bamboo_glfw_context_changed(NULL);
    return true;
}

bool bamboo_sdl_bind_window(GLFWwindow *handle) {
    if (!prepare_surface((_GLFWwindow *)handle)) return false;
    glfwMakeContextCurrent(handle);
    return glfwGetCurrentContext() == handle;
}

bool bamboo_sdl_swap_pbuffer(void *surface) {
    return surface && eglSwapBuffers(_glfw.egl.display, surface) != 0;
}

bool bamboo_sdl_set_swap_interval(GLFWwindow *handle, int interval) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    return window && window == _glfwPlatformGetTls(&_glfw.contextSlot) &&
           request_swap_interval(window, interval);
}

bool bamboo_sdl_get_swap_interval(GLFWwindow *handle, int *interval) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    if (!window || window != _glfwPlatformGetTls(&_glfw.contextSlot) ||
        !window->null.pacing.binding_confirmed) return false;
    *interval = window->null.pacing.interval;
    return true;
}

bool bamboo_sdl_swap_window(GLFWwindow *window) {
    const char *result = present_window((_GLFWwindow *)window);
    return strcmp(result, "error") != 0 && strcmp(result, "no_surface") != 0;
}
#endif

static GLFWbool create_window(_GLFWwindow *window, const _GLFWwndconfig *requested,
                              const _GLFWctxconfig *context, const _GLFWfbconfig *format) {
    pthread_mutex_lock(&host.lock);
    if (game_window || !wait_window_locked()) {
        pthread_mutex_unlock(&host.lock);
        _glfwInputError(GLFW_PLATFORM_ERROR, "The Android window is unavailable");
        return GLFW_FALSE;
    }
    const bool use_egl = context->client != GLFW_NO_API;
    if (use_egl) claim_egl_window_locked();
    _GLFWwndconfig size = *requested;
    if (!host.width) read_window_size(host.pending);
    if (host.width) {
        size.width = host.width;
        size.height = host.height;
    }
    size.xpos = 0;
    size.ypos = 0;
    pthread_mutex_unlock(&host.lock);

    _GLFWctxconfig egl = *context;
    egl.source = GLFW_EGL_CONTEXT_API;
    if (use_egl && legacy_zig_gl) {
        egl.client = GLFW_OPENGL_API;
        // The compatibility layer separates vertex attribute formats and VBO bindings.
        egl.major = 4;
        egl.minor = 3;
        egl.profile = GLFW_OPENGL_CORE_PROFILE;
        egl.forward = GLFW_FALSE;
    }
    if (use_egl) {
        if (!_glfwInitEGL()) {
            bamboo_window_release(&egl_binding);
            return GLFW_FALSE;
        }
        // Resolve core functions in the renderer providing this EGL context.
        _glfw.egl.KHR_get_all_proc_addresses = GLFW_TRUE;
    }
    if (!_glfwCreateWindowNull(window, &size, &egl, format)) {
        if (use_egl) detach_surface(window);
        return GLFW_FALSE;
    }
    window->null.width = size.width;
    window->null.height = size.height;
    reported_window_size = false;
    game_window = window;
    pthread_mutex_lock(&input_queue.lock);
    input_queue.text_window = true;
    pthread_mutex_unlock(&input_queue.lock);
    reported_focus = window_focused(window);
    if (!use_egl) return GLFW_TRUE;
#if BAMBOO_ANDROID_LEGACY_GL
    if (legacy_zig_gl) window->context.getProcAddress = bambooLegacyGlGetProcAddress;
#endif
    first_swap = true;
    discard_pending_swap = false;
    bamboo_pacing_bind(&window->null.pacing, egl_binding.handle, egl_binding.generation);
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_BOUND generation=%u reason=initial", egl_binding.generation);
    window->context.swapBuffers = swap_buffers;
    window->context.swapInterval = set_swap_interval;
    return prepare_surface(window) ? GLFW_TRUE : GLFW_FALSE;
}

bool bamboo_finish_window(void) {
#if BAMBOO_ANDROID_VULKAN_QA
    // The renderer has exited. Unblock NativeActivity even if the guest failed during surface creation.
    bamboo_sdl_release_vulkan_window();
#endif
    if (game_window) {
        glfwDestroyWindow((GLFWwindow *)game_window);
    }
    pthread_mutex_lock(&host.lock);
    const bool failed = host.graphics_failed;
    pthread_mutex_unlock(&host.lock);
    return failed;
}

static void destroy_window(_GLFWwindow *window) {
    if (window == game_window && window->context.client != GLFW_NO_API) {
#if BAMBOO_ANDROID_LEGACY_GL
        if (legacy_zig_gl) bambooLegacyGlDestroy(window->context.egl.handle);
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
        game_filament.owned = false;
#endif
        bamboo_pacing_unbind(&window->null.pacing);
    }
    _glfwDestroyWindowNull(window);
    if (window == game_window) {
        publish_movement_mode(false);
        pthread_mutex_lock(&input_queue.lock);
        input_queue.text_window = false;
        reset_input();
        pthread_mutex_unlock(&input_queue.lock);
        game_window = NULL;
        memset(&ime, 0, sizeof(ime));
        touch = (TouchGesture){0};
        free(render_events.events);
        render_events = (TouchQueue){0};
        bamboo_window_release(&egl_binding);
    }
}

// Android owns the native surface geometry. Desktop size hints cannot change it.
static void set_window_size(_GLFWwindow *window, int width, int height) {}

static void set_window_size_limits(_GLFWwindow *window, int min_width, int min_height,
                                   int max_width, int max_height) {}

static void set_window_aspect_ratio(_GLFWwindow *window, int numerator, int denominator) {}

static void set_window_monitor(_GLFWwindow *window, _GLFWmonitor *monitor, int x, int y,
                               int width, int height, int refresh_rate) {
    if (window->monitor == monitor) {
        return;
    }
    if (window->monitor) {
        _glfwInputMonitorWindow(window->monitor, NULL);
    }
    _glfwInputWindowMonitor(window, monitor);
    if (monitor) {
        _glfwInputMonitorWindow(monitor, window);
    }
}

static void update_window_size(_GLFWwindow *window, int width, int height) {
    if (width <= 0 || height <= 0) {
        return;
    }
    bool changed = width != window->null.width || height != window->null.height;
    if (changed) {
        window->null.width = width;
        window->null.height = height;
        _glfwInputFramebufferSize(window, width, height);
        _glfwInputWindowDamage(window);
    }
    // The client starts with the requested desktop size and learns the actual
    // coordinate space from this callback, even when the framebuffer is unchanged.
    if (window->callbacks.size && (changed || !reported_window_size)) {
        reported_window_size = true;
        _glfwInputWindowSize(window, width, height);
    }
}

static bool cursor_grabbed(_GLFWwindow *window) {
    return glfwGetInputMode((GLFWwindow *)window, GLFW_CURSOR) == GLFW_CURSOR_DISABLED;
}

static void release_movement_keys(_GLFWwindow *window) {
    const int keys[] = {GLFW_KEY_W, GLFW_KEY_A, GLFW_KEY_S, GLFW_KEY_D};
    for (size_t i = 0; i < sizeof(keys) / sizeof(*keys); i++) {
        if (window->keys[keys[i]] == GLFW_PRESS) _glfwInputKey(window, keys[i], 0, GLFW_RELEASE, 0);
    }
}

static void publish_movement_mode(bool available) {
    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.movement_available != available) input_queue.editor_epoch++;
    input_queue.movement_available = available;
    movement_generation++;
    pthread_mutex_unlock(&input_queue.lock);
}

static void set_cursor_mode(_GLFWwindow *window, int mode) {
    _glfwSetCursorModeNull(window, mode);
    if (window != game_window) return;
    const bool grabbed = mode == GLFW_CURSOR_DISABLED;
    publish_movement_mode(grabbed);
    if (!grabbed) release_movement_keys(window);
}

static void apply_game_key(_GLFWwindow *window, const TouchEvent *event) {
    const int key = event->key;
    if (key != GLFW_KEY_ESCAPE &&
        (!cursor_grabbed(window) || event->movement_generation != movement_generation)) return;
    if (event->phase == INPUT_KEY_PRESS || event->phase == INPUT_KEY_TAP) {
        _glfwInputKey(window, key, 0, GLFW_PRESS, 0);
    }
    if (event->phase == INPUT_KEY_RELEASE || event->phase == INPUT_KEY_TAP) {
        _glfwInputKey(window, key, 0, GLFW_RELEASE, 0);
    }
}

static void apply_touch(_GLFWwindow *window, TouchUpdate update) {
    if (update.button == TOUCH_BUTTON_PRESS) {
        _glfwInputMouseClick(window, GLFW_MOUSE_BUTTON_LEFT, GLFW_PRESS, 0);
        // A menu can close and grab the cursor in its press callback.
        if (cursor_grabbed(window)) {
            return;
        }
    }
    if (update.moved) {
        if (update.relative) {
            _glfwInputCursorPos(window, window->virtualCursorPosX + update.x, window->virtualCursorPosY + update.y);
        } else {
            _glfwSetCursorPosNull(window, update.x, update.y);
            _glfwInputCursorPos(window, update.x, update.y);
        }
    }
    if (update.button == TOUCH_BUTTON_CLICK) {
        pthread_mutex_lock(&input_queue.lock);
        input_queue.last_editor_tap_ns = cursor_grabbed(window) ? 0 : monotonic_ns();
        input_queue.tapped_y = (int)update.y;
        pthread_mutex_unlock(&input_queue.lock);
        _glfwInputMouseClick(window, GLFW_MOUSE_BUTTON_LEFT, GLFW_PRESS, 0);
    }
    if ((update.button == TOUCH_BUTTON_RELEASE || update.button == TOUCH_BUTTON_CLICK) &&
        window->mouseButtons[GLFW_MOUSE_BUTTON_LEFT] == GLFW_PRESS) {
        _glfwInputMouseClick(window, GLFW_MOUSE_BUTTON_LEFT, GLFW_RELEASE, 0);
    }
}

static void flush_move(_GLFWwindow *window, TouchUpdate *move) {
    if (move->moved) {
        apply_touch(window, *move);
        *move = (TouchUpdate){0};
    }
}

static void poll_events_inner(void) {
    pthread_mutex_lock(&host.lock);
    const int width = host.width;
    const int height = host.height;
    bool stopped = host.stopped;
    const bool surface_changed = egl_binding.handle && !bamboo_window_current(&egl_binding);
    pthread_mutex_lock(&input_queue.lock);
    TouchQueue events = input_queue.pending;
    input_queue.pending = render_events;
    input_queue.pending.count = 0;
    render_events = events;
    unsigned debug_presses = input_queue.debug_presses;
    input_queue.debug_presses = 0;
    unsigned epoch = input_queue.epoch;
    double density_scale = input_queue.density_scale;
    bool focused = input_queue.enabled;
    // Consume the wakeup with the queue snapshot. Events arriving during
    // callbacks remain pending. After stop, any further wait returns immediately.
    atomic_store_explicit(&input_queue.wait.pending, stopped, memory_order_relaxed);
    pthread_mutex_unlock(&input_queue.lock);
    pthread_mutex_unlock(&host.lock);
    // Android input timestamps and CLOCK_MONOTONIC use the same time base.
    struct timespec now;
    bool have_time = focused && clock_gettime(CLOCK_MONOTONIC, &now) == 0;

    _GLFWwindow *window = game_window;
    if (!window) {
        return;
    }
    if (stopped) {
        apply_touch(window, bamboo_touch_cancel(&touch));
        release_movement_keys(window);
        if (window->context.client != GLFW_NO_API)
            prepare_surface(window);
        else if (!window->shouldClose)
            _glfwInputWindowCloseRequest(window);
        return;
    }
    report_focus(window, focused);
    if (!focused || epoch != input_epoch) {
        apply_touch(window, bamboo_touch_cancel(&touch));
        release_movement_keys(window);
        if (window->keys[GLFW_KEY_ESCAPE] == GLFW_PRESS) {
            _glfwInputKey(window, GLFW_KEY_ESCAPE, 0, GLFW_RELEASE, 0);
        }
        input_epoch = epoch;
    }
    update_window_size(window, width, height);
    for (unsigned i = 0; focused && i < debug_presses; i++) {
        _glfwInputKey(window, GLFW_KEY_F3, 0, GLFW_PRESS, 0);
        _glfwInputKey(window, GLFW_KEY_F3, 0, GLFW_RELEASE, 0);
    }
    TouchUpdate pending_move = {0};
    for (size_t i = 0; focused && i < events.count; i++) {
        const TouchEvent *event = &events.events[i];
        if (event->phase != TOUCH_MOVE || event->mouse) {
            flush_move(window, &pending_move);
        }
        if (event->phase == INPUT_CHARACTER || event->phase == INPUT_EDITOR_KEY) {
            if (cursor_grabbed(window) || event->movement_generation != movement_generation) continue;
            if (event->phase == INPUT_CHARACTER) {
                _glfwInputChar(window, (unsigned)event->key, 0, GLFW_TRUE);
            } else {
                // MC also queries the physical modifier state while handling shortcuts.
                if (event->mods & GLFW_MOD_SHIFT) _glfwInputKey(window, GLFW_KEY_LEFT_SHIFT, 0, GLFW_PRESS, event->mods);
                if (event->mods & GLFW_MOD_CONTROL) _glfwInputKey(window, GLFW_KEY_LEFT_CONTROL, 0, GLFW_PRESS, event->mods);
                _glfwInputKey(window, event->key, 0, GLFW_PRESS, event->mods);
                _glfwInputKey(window, event->key, 0, GLFW_RELEASE, event->mods);
                if (event->mods & GLFW_MOD_CONTROL) _glfwInputKey(window, GLFW_KEY_LEFT_CONTROL, 0, GLFW_RELEASE, 0);
                if (event->mods & GLFW_MOD_SHIFT) _glfwInputKey(window, GLFW_KEY_LEFT_SHIFT, 0, GLFW_RELEASE, 0);
            }
            continue;
        }
        if (event->key) {
            apply_game_key(window, event);
            continue;
        }
        if (event->mouse && !touch.active) {
            apply_touch(window, (TouchUpdate){.moved = true, .x = event->x, .y = event->y});
            if (event->phase == TOUCH_DOWN) {
                _glfwInputMouseClick(window, GLFW_MOUSE_BUTTON_LEFT, GLFW_PRESS, 0);
            } else if (event->phase == TOUCH_UP) {
                _glfwInputMouseClick(window, GLFW_MOUSE_BUTTON_LEFT, GLFW_RELEASE, 0);
            }
        } else if (!event->mouse) {
            bool looking = cursor_grabbed(window);
            TouchUpdate held = bamboo_touch_before_event(&touch, event, looking);
            if (held.button != TOUCH_BUTTON_NONE) {
                flush_move(window, &pending_move);
                apply_touch(window, held);
                looking = cursor_grabbed(window);
            }
            double slop = (looking ? 2.0 : 4.0) * density_scale;
            TouchUpdate update = bamboo_touch_update(&touch, event, looking, slop);
            // Check timing and drag thresholds against every sample before merging motion.
            if (event->phase != TOUCH_MOVE || !bamboo_touch_coalesce_move(&pending_move, update)) {
                flush_move(window, &pending_move);
                apply_touch(window, update);
            }
        }
    }
    flush_move(window, &pending_move);
    if (touch.active && touch.looking != cursor_grabbed(window)) {
        apply_touch(window, bamboo_touch_cancel(&touch));
    } else if (have_time && touch.active && !touch.looking && !touch.button_down) {
        int64_t now_ns = now.tv_sec * NS_PER_SECOND + now.tv_nsec;
        apply_touch(window, bamboo_touch_hold(&touch, now_ns));
        if (touch.active && cursor_grabbed(window)) {
            apply_touch(window, bamboo_touch_cancel(&touch));
        }
    }
    if (surface_changed) {
        const unsigned previous = egl_binding.revision;
        if (prepare_surface(window) && egl_binding.revision != previous) {
            // Minecraft also polls inside flipFrame, after drawing and before requesting a swap.
            discard_pending_swap = true;
        }
    }
}

static void poll_events(void) {
    const bool tracing = bamboo_frame_scope_begin("BAMBOO_FHOST_POLL");
    poll_events_inner();
    bamboo_frame_scope_end(tracing);
}

static void wait_for_events(int64_t deadline_ns) {
    // A GLFW timeout is a deadline supplied by the caller, independent of the game's FPS setting.
    bool precise_timeout = game_window && deadline_ns >= 0;
    int64_t hold_ns = bamboo_touch_hold_deadline_ns(&touch);
    if (hold_ns >= 0 && (deadline_ns < 0 || hold_ns <= deadline_ns)) {
        deadline_ns = hold_ns;
        precise_timeout = false;
    }

    const bool tracing = bamboo_frame_scope_begin("BAMBOO_FHOST_WAIT");
    pthread_mutex_lock(&input_queue.lock);
    int error = bamboo_event_wait(&input_queue.wait, &input_queue.lock, deadline_ns,
                                  precise_timeout && input_queue.enabled);
    pthread_mutex_unlock(&input_queue.lock);
    bamboo_frame_scope_end(tracing);

    if (error && error != ETIMEDOUT) {
        _glfwInputError(GLFW_PLATFORM_ERROR, "Android event wait failed: %s", strerror(error));
    }
    poll_events();
}

static void wait_events(void) {
    wait_for_events(-1);
}

static void wait_events_timeout(double seconds) {
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
        _glfwInputError(GLFW_PLATFORM_ERROR, "Android event clock failed: %s", strerror(errno));
        return;
    }
    int64_t now_ns = now.tv_sec * NS_PER_SECOND + now.tv_nsec;
    double duration_ns = seconds * NS_PER_SECOND;
    int64_t deadline_ns = duration_ns >= (double)(INT64_MAX - now_ns)
        ? INT64_MAX : now_ns + (int64_t)duration_ns;
    wait_for_events(deadline_ns);
}

void bamboo_wake_window_events(void) {
    pthread_mutex_lock(&input_queue.lock);
    bamboo_event_wake(&input_queue.wait);
    pthread_mutex_unlock(&input_queue.lock);
}

static GLFWvidmode video_mode(BambooDisplayMode mode) {
    return (GLFWvidmode){
        .width = mode.width, .height = mode.height, .redBits = 8, .greenBits = 8, .blueBits = 8,
        .refreshRate = (int)((mode.refresh_millihz + INT64_C(500)) / 1000),
    };
}

static GLFWbool get_video_mode(_GLFWmonitor *monitor, GLFWvidmode *mode) {
    (void)monitor;
    BambooDisplayMode active;
    if (!bamboo_display_modes(NULL, 0, &active) && !bamboo_surface_size(&active.width, &active.height)) {
        _glfwInputError(GLFW_PLATFORM_ERROR, "The Android display mode is unavailable");
        return GLFW_FALSE;
    }
    *mode = video_mode(active);
    return GLFW_TRUE;
}

static GLFWvidmode *get_video_modes(_GLFWmonitor *monitor, int *found) {
    *found = 0;
    BambooDisplayMode stack_modes[8];
    BambooDisplayMode *modes = stack_modes;
    size_t capacity = sizeof(stack_modes) / sizeof(*stack_modes);
    size_t count = bamboo_display_modes(modes, capacity, NULL);
    while (count > capacity) {
        if (modes != stack_modes) {
            _glfw_free(modes);
        }
        modes = _glfw_calloc(count, sizeof(*modes));
        if (!modes) {
            return NULL;
        }
        capacity = count;
        count = bamboo_display_modes(modes, capacity, NULL);
    }

    GLFWvidmode *result = _glfw_calloc(count ? count : 1, sizeof(*result));
    if (result && count) {
        for (size_t i = 0; i < count; i++) {
            result[i] = video_mode(modes[i]);
        }
        *found = (int)count;
    } else if (result) {
        if (get_video_mode(monitor, result)) {
            *found = 1;
        } else {
            _glfw_free(result);
            result = NULL;
        }
    }
    if (modes != stack_modes) {
        _glfw_free(modes);
    }
    return result;
}

static void get_monitor_workarea(_GLFWmonitor *monitor, int *x, int *y, int *width, int *height) {
    int w = 0;
    int h = 0;
    if (!bamboo_surface_size(&w, &h)) {
        GLFWvidmode mode;
        if (get_video_mode(monitor, &mode)) {
            w = mode.width;
            h = mode.height;
        }
    }
    if (x) *x = 0;
    if (y) *y = 0;
    if (width) *width = w;
    if (height) *height = h;
}

void bamboo_glfw_platform(_GLFWplatform *platform) {
    platform->getVideoMode = get_video_mode;
    platform->getVideoModes = get_video_modes;
    platform->getMonitorWorkarea = get_monitor_workarea;
    platform->getEGLNativeWindow = egl_native_window;
    platform->createWindow = create_window;
    platform->destroyWindow = destroy_window;
    platform->setWindowSize = set_window_size;
    platform->setWindowSizeLimits = set_window_size_limits;
    platform->setWindowAspectRatio = set_window_aspect_ratio;
    platform->setWindowMonitor = set_window_monitor;
    platform->setCursorMode = set_cursor_mode;
    platform->windowFocused = window_focused;
    platform->pollEvents = poll_events;
    platform->waitEvents = wait_events;
    platform->waitEventsTimeout = wait_events_timeout;
    platform->postEmptyEvent = bamboo_wake_window_events;
}

JNIEXPORT jstring JNICALL Java_dev_bamboo_game_SurfaceProbe_draw(JNIEnv *env, jclass cls, jint color, jboolean get_version) {
    (void)cls;
    typedef void (*ClearColor)(float, float, float, float);
    typedef void (*Clear)(unsigned int);
    typedef const char *(*GetString)(unsigned int);
    static ClearColor clear_color;
    static Clear clear;
    if (!clear_color) {
        clear_color = (ClearColor)eglGetProcAddress("glClearColor");
        clear = (Clear)eglGetProcAddress("glClear");
    }
    if (!clear_color || !clear) {
        return NULL;
    }
    clear_color(((color >> 16) & 255) / 255.0f, ((color >> 8) & 255) / 255.0f,
                (color & 255) / 255.0f, 1.0f);
    clear(0x00004000); // GL_COLOR_BUFFER_BIT
    if (!get_version) {
        return NULL;
    }
    GetString get_string = (GetString)eglGetProcAddress("glGetString");
    const char *version = get_string ? get_string(0x1F02) : NULL; // GL_VERSION
    return version ? (*env)->NewStringUTF(env, version) : NULL;
}
