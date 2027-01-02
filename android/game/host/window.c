#include "internal.h"
#include "host.h"
#include "event_wait.h"
#include "frame_timeline.h"
#include "frame_rates.h"
#include "adpf.h"
#include "controller.h"
#include "startup.h"
#include "surface_lifecycle.h"
#include "input_dispatch.h"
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
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "render_scale.h"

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
    uint64_t scheduling_revision;
    unsigned generation;
    unsigned claimed_generation;
} host = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
    .changed = PTHREAD_COND_INITIALIZER,
};

static struct {
    pthread_mutex_t lock;
    BambooEventWait wait;
    InputQueue pending;
    unsigned epoch;
    bool enabled;
    bool controls_ready;
    bool panel_active;
    bool panel_escape;
    int32_t panel_escape_device;
    bool movement_available;
    bool text_window;
    unsigned editor_epoch;
    unsigned polled_editor_epoch;
    int keyboard_offset_y;
    int text_request, text_bottom;
    int tapped_y;
    int view_width, view_height, buffer_width, buffer_height;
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
static InputState input_state;
static const InputSink glfw_input;
static InputQueue render_events;
static unsigned input_epoch;
// The cursor mode changes on the render thread. Producers read this under input_queue.lock.
static unsigned movement_generation;
static bool legacy_zig_gl;
static unsigned publish_movement_mode(bool available);

unsigned bamboo_startup_surface_revision(void) {
    return bamboo_surface_revision(&host.surface);
}

bool bamboo_startup_draw_revision(unsigned *revision) {
#if BAMBOO_ANDROID_VULKAN_GAME
    if (!egl_binding.handle) return bamboo_sdl_vulkan_revision(revision);
#endif
    if (!_glfw.initialized || !egl_binding.handle || !game_window ||
        game_window != _glfwPlatformGetTls(&_glfw.contextSlot) || discard_pending_swap)
        return false;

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

GLFWAPI void glfwSetPreeditCursorRectangle(GLFWwindow *window, int x, int y, int width,
                                           int height) {
    _GLFW_REQUIRE_INIT();
    ime.x = x;
    ime.y = y;
    ime.width = width;
    ime.height = height;

    if ((struct GLFWwindow *)game_window == window && height > 0 && y >= 0 && y <= INT_MAX - height)
        bamboo_text_input_area(y + height);
}

GLFWAPI void glfwGetPreeditCursorRectangle(GLFWwindow *window, int *x, int *y, int *width,
                                           int *height) {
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

void bamboo_legacy_renderer(const char *library) {
    legacy_zig_gl = true;
    if (bamboo_selected_gl()->present == BAMBOO_NATIVE_EGL)
        bamboo_present_start_native_hook(library, true);
}

static bool uses_kopper(void) {
    return bamboo_selected_gl()->present == BAMBOO_KOPPER;
}

// Kopper may present on a different thread. Never read GLFW or render TLS there.
static atomic_uint zink_frame_cap;

unsigned bamboo_zink_frame_cap(void) {
    return atomic_load_explicit(&zink_frame_cap, memory_order_acquire);
}

#if BAMBOO_ANDROID_LEGACY_GL
static BambooLegacyGlProc legacy_zig_backend_proc(const char *name) {
    return (BambooLegacyGlProc)eglGetProcAddress(name);
}
#endif

enum {
    TEXT_INPUT_START = 1,
    TEXT_INPUT_AREA = 2,
    TEXT_INPUT_STOP = 3,
    TEXT_INPUT_RESTART = 4,
};

static void reset_input(bool keep_editor) {
    if (keep_editor) {
        bamboo_input_keep_edits(&input_queue.pending);
        if (input_queue.text_request != TEXT_INPUT_STOP) input_queue.text_request = 0;
    } else {
        input_queue.pending.count = 0;
        input_queue.editor_epoch++;
        input_queue.text_request = 0;
    }

    input_queue.wait.wake_delay_ns = 0;
    input_queue.epoch++;
    input_queue.controls_ready = false;
    input_queue.last_editor_tap_ns = 0;
}

// Lifecycle changes hold host.lock first. Motion events never wait on EGL presentation.
static void sync_input(bool reset) {
    pthread_mutex_lock(&input_queue.lock);
    const bool live = host.surface.resumed && host.pending && !host.stopped;
    input_queue.enabled = live && host.focused;

    if (reset || !input_queue.enabled) {
        // Only a focus change on the same resumed Surface keeps the editor ticket.
        reset_input(!reset && live && !input_queue.panel_active);
    }

    bamboo_event_wake(&input_queue.wait);
    pthread_mutex_unlock(&input_queue.lock);
}

// Producers hold input_queue.lock while assigning a generation and appending.
static void enqueue_input(InputEvent event) {
    event.generation = movement_generation;

    if (!bamboo_input_push(&input_queue.pending, event)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to grow the game input queue");
        reset_input(false);
    }

    // Overlay motion and menu touches must wake glfwWaitEvents just like keys.
    bamboo_event_wake(&input_queue.wait);
}

static void enqueue_key(int key, InputType type) {
    enqueue_input((InputEvent){.type = type, .key.binding = key});
}

// Keep GLFW focused while the popup owns input. Release any held game keys on
// the render thread before the next epoch accepts input from the new overlay.
JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativePanelActive(
        JNIEnv *env, jclass cls, jboolean active) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    input_queue.panel_active = active == JNI_TRUE;
    if (input_queue.panel_active) {
        reset_input(false);
        bamboo_event_wake(&input_queue.wait);
    }
    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeQuickKey(JNIEnv *env, jclass cls,
                                                                        jint key) {
    if (key != GLFW_KEY_F1 && key != GLFW_KEY_F2 && key != GLFW_KEY_F3 && key != GLFW_KEY_F5)
        return;

    pthread_mutex_lock(&input_queue.lock);
    if (input_queue.enabled) enqueue_key(key, INPUT_KEY_TAP);

    pthread_mutex_unlock(&input_queue.lock);
}

// Both the cursor grab and Surface/focus epoch identify the visible pad.
static jlong pad_session_locked(void) {
    return (jlong)bamboo_pad_session(input_queue.enabled && input_queue.controls_ready,
                                     input_queue.epoch, movement_generation,
                                     input_queue.movement_available);
}

JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameActivity_nativePadSession(JNIEnv *env,
                                                                           jclass cls) {
    pthread_mutex_lock(&input_queue.lock);
    jlong session = pad_session_locked();
    pthread_mutex_unlock(&input_queue.lock);
    return session;
}

static bool allowed_pad_binding(jint binding) {
    if (binding == -1 || binding == -2 || binding == -3) return true;
    if (binding == GLFW_KEY_SPACE || binding == GLFW_KEY_ESCAPE || binding == GLFW_KEY_ENTER ||
        binding == GLFW_KEY_TAB || binding == GLFW_KEY_BACKSPACE ||
        binding == GLFW_KEY_LEFT_SHIFT || binding == GLFW_KEY_LEFT_CONTROL ||
        binding == GLFW_KEY_LEFT_ALT) {
        return true;
    }

    if (binding >= GLFW_KEY_A && binding <= GLFW_KEY_Z) return true;
    if (binding >= GLFW_KEY_0 && binding <= GLFW_KEY_9) return true;
    if (binding >= GLFW_KEY_F1 && binding <= GLFW_KEY_F12) return true;

    return false;
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativePadInput(
        JNIEnv *env, jclass cls, jlong session, jint binding, jboolean pressed, jboolean menu) {
    (void)env;
    (void)cls;
    if (!allowed_pad_binding(binding)) return;

    pthread_mutex_lock(&input_queue.lock);

    if (session && session == pad_session_locked() && menu != input_queue.movement_available) {
        if (menu) {
            enqueue_key(binding, pressed ? INPUT_MENU_PAD_PRESS : INPUT_MENU_PAD_RELEASE);
        } else {
            enqueue_key(binding, pressed ? INPUT_PAD_PRESS : INPUT_PAD_RELEASE);
        }
    }

    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativePadLook(
        JNIEnv *env, jclass cls, jlong session, jdouble dx, jdouble dy) {
    (void)env;
    (void)cls;
    if (!isfinite(dx) || !isfinite(dy) || (dx == 0.0 && dy == 0.0)) return;

    pthread_mutex_lock(&input_queue.lock);

    if (session && session == pad_session_locked() && input_queue.movement_available) {
        enqueue_input((InputEvent){.type = INPUT_PAD_LOOK, .look = {.dx = dx, .dy = dy}});
    }

    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_ExternalInput_motion(
        JNIEnv *env, jclass cls, jlong session, jdouble dx, jdouble dy) {
    Java_dev_bamboo_game_GameActivity_nativePadLook(env, cls, session, dx, dy);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_ExternalInput_key(
        JNIEnv *env, jclass cls, jlong session, jint code, jboolean down, jint mods, jint cp) {
    (void)env;
    (void)cls;
    if (code < -3 || code > GLFW_KEY_LAST || !code) return;

    pthread_mutex_lock(&input_queue.lock);

    if (session && session == pad_session_locked()) {
        enqueue_input((InputEvent){.type = down ? INPUT_EXTERNAL_DOWN : INPUT_EXTERNAL_UP,
                                   .key = {.binding = code, .mods = mods}});

        if (down && cp > 0 && cp <= 0x10ffff && !input_queue.movement_available)
            enqueue_input((InputEvent){.type = INPUT_CHARACTER, .codepoint = (unsigned)cp});
    }

    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_ExternalInput_wheel(
        JNIEnv *env, jclass cls, jlong session, jdouble dx, jdouble dy) {
    (void)env;
    (void)cls;
    if (!isfinite(dx) || !isfinite(dy)) return;

    pthread_mutex_lock(&input_queue.lock);

    if (session && session == pad_session_locked()) {
        enqueue_input((InputEvent){.type = INPUT_SCROLL, .look = {.dx = dx, .dy = dy}});
    }

    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeMenuTouch(JNIEnv *env, jclass cls,
                                                                         jlong session, jint phase,
                                                                         jint id, jfloat x,
                                                                         jfloat y, jlong time_ns) {
    (void)env;
    (void)cls;
    if (phase < TOUCH_DOWN || phase > TOUCH_CANCEL) return;

    pthread_mutex_lock(&input_queue.lock);

    if (session && session == pad_session_locked() && !input_queue.movement_available) {
        enqueue_input((InputEvent){.type = INPUT_TOUCH, .touch = {
            .phase = (TouchPhase)phase,
            .id = id,
            .x = x,
            .y = y + input_queue.keyboard_offset_y,
            .time_ns = time_ns,
        }});
    }

    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeMenuMouse(
        JNIEnv *env, jclass cls, jlong session, jint kind, jfloat x, jfloat y, jint buttons) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);

    // A physical mouse can be released after the cursor changes modes.
    // Only a change of window/focus invalidates its button stream.
    if (session && input_queue.enabled &&
        (uint32_t)((uint64_t)session >> 32) == input_queue.epoch) {
        if (kind == 0) {
            enqueue_input((InputEvent){.type = INPUT_HOVER, .mouse = {
                .x = x, .y = y + input_queue.keyboard_offset_y,
            }});
        } else if (kind == 1) {
            enqueue_input((InputEvent){.type = INPUT_MOUSE, .mouse = {
                .x = x, .y = y + input_queue.keyboard_offset_y, .buttons = (unsigned)buttons,
            }});
        } else if (kind == 2) {
            enqueue_input((InputEvent){.type = INPUT_MOUSE_CANCEL});
        }
    }

    pthread_mutex_unlock(&input_queue.lock);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeViewport(
        JNIEnv *env, jclass cls, jint width, jint height, jint buffer_width, jint buffer_height) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    input_queue.view_width = width;
    input_queue.view_height = height;
    input_queue.buffer_width = buffer_width;
    input_queue.buffer_height = buffer_height;
    pthread_mutex_unlock(&input_queue.lock);
}

void bamboo_text_input_area(int bottom) {
    pthread_mutex_lock(&input_queue.lock);
    bottom = bamboo_view_bottom(bottom, input_queue.view_height, input_queue.buffer_height);

    if (input_queue.enabled && input_queue.text_window && input_queue.text_bottom != bottom &&
        input_queue.text_request != TEXT_INPUT_STOP) {
        if (input_queue.text_request != TEXT_INPUT_START)
            input_queue.text_request = TEXT_INPUT_AREA;
        input_queue.text_bottom = bottom;
    }

    pthread_mutex_unlock(&input_queue.lock);
}

void bamboo_text_input_stop(void) {
    pthread_mutex_lock(&input_queue.lock);
    input_queue.editor_epoch++;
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

JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameTextInput_takeRequest(
        JNIEnv *env, jclass cls, jlong ticket) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);
    // A stop or capture cycle can be followed by a fresh click between two UI polls.
    int kind = input_queue.text_request;
    if (ticket && ticket != input_queue.editor_epoch) {
        kind = kind == TEXT_INPUT_START ? TEXT_INPUT_RESTART : TEXT_INPUT_STOP;
    }
    jlong request = ((jlong)kind << 32) | (uint32_t)input_queue.text_bottom;
    input_queue.polled_editor_epoch = input_queue.editor_epoch;
    input_queue.text_request = 0;
    pthread_mutex_unlock(&input_queue.lock);

    return request;
}

// The UI thread only enqueues edits. Touches and edits reach MC on its event thread in order.
JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameTextInput_begin(JNIEnv *env, jclass cls,
                                                                 jboolean open_chat) {
    (void)env;
    (void)cls;
    jlong ticket = 0;
    pthread_mutex_lock(&input_queue.lock);

    // Only the explicit keyboard button starts independently of the UI thread's last poll.
    // A STOP or capture change after that poll must not turn an old click into a new ticket.
    bool current = open_chat || input_queue.polled_editor_epoch == input_queue.editor_epoch;
    if (current && input_queue.enabled && input_queue.text_window) {
        if (input_queue.movement_available) {
            if (open_chat) {
                enqueue_key(GLFW_KEY_T, INPUT_OPEN_CHAT);
                ticket = -1;
            }
        } else {
            ticket = ++input_queue.editor_epoch;
        }
    }

    pthread_mutex_unlock(&input_queue.lock);

    return ticket;
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameTextInput_edit(JNIEnv *env, jclass cls,
                                                               jlong ticket, jintArray characters,
                                                               jint key, jint mods, jint count) {
    (void)cls;
    jsize length = characters ? (*env)->GetArrayLength(env, characters) : 0;
    jint *values = length ? (*env)->GetIntArrayElements(env, characters, NULL) : NULL;
    if (length && !values) return;

    pthread_mutex_lock(&input_queue.lock);

    if (ticket > 0 && ticket == input_queue.editor_epoch && input_queue.enabled &&
        input_queue.text_window && !input_queue.movement_available &&
        input_queue.text_request != TEXT_INPUT_STOP) {
        for (jsize i = 0; i < length; ++i)
            enqueue_input((InputEvent){
                .type = INPUT_IME_CHARACTER, .codepoint = (unsigned)values[i]});

        for (jint i = 0; key && i < count; ++i)
            enqueue_input((InputEvent){.type = INPUT_EDITOR_KEY, .key = {key, mods}});
    }

    pthread_mutex_unlock(&input_queue.lock);
    if (values) (*env)->ReleaseIntArrayElements(env, characters, values, JNI_ABORT);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameTextInput_setKeyboardOffset(JNIEnv *env, jclass cls,
                                                                            jint y) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&input_queue.lock);

    if (input_queue.keyboard_offset_y != y) {
        input_queue.keyboard_offset_y = y;
        enqueue_input((InputEvent){.type = INPUT_TOUCH, .touch.phase = TOUCH_CANCEL});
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

static atomic_int fifo_fallback_interval;

static void sync_fifo_fallback_refresh(void) {
    const int interval = atomic_load_explicit(&fifo_fallback_interval, memory_order_acquire);
    if (interval < 1) {
        bamboo_frame_rates_set_fifo_fallback(false, 0, 0);
        return;
    }

    BambooDisplayMode active = {0};
    bamboo_display_modes(NULL, 0, &active);
    bamboo_frame_rates_set_fifo_fallback(active.refresh_millihz > 0, interval,
                                         active.refresh_millihz);
}

JNIEXPORT jlong JNICALL Java_dev_bamboo_game_GameActivity_nativeFrameRates(JNIEnv *env, jclass cls,
                                                                           jboolean world) {
    (void)env;
    (void)cls;
    sync_fifo_fallback_refresh();

    // FrameRateHud reads 16 bits per field in the order shown.
    const BambooFrameMetrics metrics = bamboo_frame_rates_snapshot();

    // Reuse the one-second HUD sample. Do not enable frame feedback just for advice.
    if (world && metrics.present_fps && metrics.present_fps < BAMBOO_FRAME_METRIC_ESTIMATED)
        fprintf(stderr, "Bamboo world fps: %u\n", (unsigned)metrics.present_fps);

    return (jlong)(((uint64_t)metrics.submit_fps << 32) |
                   ((uint64_t)metrics.present_fps << 16) | metrics.present_interval_tenths_ms);
}

JNIEXPORT jint JNICALL Java_dev_bamboo_game_GameActivity_nativeDisplayVoteMilliHz(JNIEnv *env,
                                                                                  jclass cls) {
    (void)env;
    (void)cls;
    return (jint)bamboo_pacing_display_vote();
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

static bool foreground_locked(void) {
    return host.focused && host.surface.resumed && host.pending && !host.stopped;
}

// Joining the scheduler and closing a platform hint session can block. Release
// the window lock first so the render thread can always retire its surface.
static void unlock_and_update_scheduling(void) {
    const bool foreground = foreground_locked();
    const uint64_t revision = ++host.scheduling_revision;
    pthread_mutex_unlock(&host.lock);
    bamboo_adpf_set_foreground(foreground, revision);
}

void bamboo_set_window(ANativeWindow *window) {
    pthread_mutex_lock(&host.lock);

    if (!window || host.pending == window) {
        pthread_mutex_unlock(&host.lock);
        return;
    }

    // NativeActivity sends TERM_WINDOW before publishing a replacement.
    assert(!host.pending && !host.claimed_generation);

    if (host.pending) {
        ANativeWindow_release(host.pending);
        host.pending = NULL;
    }

    ANativeWindow_acquire(window);
    host.pending = window;
    read_window_size(window);
    host.generation++;
    bamboo_surface_invalidate(&host.surface);
    sync_input(true);
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_PUBLISHED generation=%u",
                        host.generation);
    pthread_cond_broadcast(&host.changed);
    unlock_and_update_scheduling();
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
    unlock_and_update_scheduling();
    pthread_mutex_lock(&host.lock);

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

    unlock_and_update_scheduling();
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeSurfacePaused(JNIEnv *env,
                                                                             jclass cls) {
    (void)env;
    (void)cls;
    bamboo_set_resumed(false);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeBackgroundState(JNIEnv *env,
                                                                               jclass cls,
                                                                               jboolean bg) {
    (void)env;
    (void)cls;
    bamboo_set_game_background(bg == JNI_TRUE);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeTrimMemory(JNIEnv *env,
                                                                          jclass cls,
                                                                          jboolean force) {
    (void)env;
    (void)cls;
    bamboo_trim_game_memory(force == JNI_TRUE);
}

void bamboo_set_focus(bool focused) {
    pthread_mutex_lock(&host.lock);
    host.focused = focused;
    sync_input(false);
    __android_log_print(ANDROID_LOG_INFO, TAG, "Window focus %s", focused ? "gained" : "lost");
    unlock_and_update_scheduling();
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

#if BAMBOO_ANDROID_EMBEDDED_SESSION
bool bamboo_reset_window_session(void) {
    pthread_mutex_lock(&host.lock);
    const bool idle = !host.pending && !host.claimed_generation && !game_window;
    if (idle) {
        host.stopped = false;
        host.graphics_failed = false;
        host.focused = false;
        bamboo_surface_set_resumed(&host.surface, false);
        sync_input(true);
    }

    pthread_mutex_unlock(&host.lock);

    return idle;
}
#endif

void bamboo_stop_window(void) {
    pthread_mutex_lock(&host.lock);
    stop_window_locked();
    unlock_and_update_scheduling();
}

static void enqueue_pointer(AInputEvent *event, size_t index, TouchPhase phase) {
    enqueue_input((InputEvent){.type = INPUT_TOUCH, .touch = {
        .phase = phase,
        .id = AMotionEvent_getPointerId(event, index),
        .x = AMotionEvent_getX(event, index),
        .y = AMotionEvent_getY(event, index) + input_queue.keyboard_offset_y,
        .time_ns = AMotionEvent_getEventTime(event),
    }});
}

static bool enqueue_fingers(AInputEvent *event, int raw, int action, size_t pointers) {
    switch (action) {
        case AMOTION_EVENT_ACTION_DOWN:
        case AMOTION_EVENT_ACTION_POINTER_DOWN:
        case AMOTION_EVENT_ACTION_UP:
        case AMOTION_EVENT_ACTION_POINTER_UP: {
            size_t index = (raw & AMOTION_EVENT_ACTION_POINTER_INDEX_MASK)
                >> AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT;

            if (index < pointers) {
                if (action == AMOTION_EVENT_ACTION_DOWN) {
                    enqueue_input((InputEvent){.type = INPUT_TOUCH, .touch.phase = TOUCH_CANCEL});
                }

                bool down = action == AMOTION_EVENT_ACTION_DOWN ||
                    action == AMOTION_EVENT_ACTION_POINTER_DOWN;
                enqueue_pointer(event, index, down ? TOUCH_DOWN : TOUCH_UP);
            }

            return true;
        }
        case AMOTION_EVENT_ACTION_MOVE: {
            size_t history_count = AMotionEvent_getHistorySize(event);
            for (size_t history = 0; history < history_count; history++) {
                int64_t time_ns = AMotionEvent_getHistoricalEventTime(event, history);
                for (size_t i = 0; i < pointers; i++) {
                    enqueue_input((InputEvent){.type = INPUT_TOUCH, .touch = {
                        .phase = TOUCH_MOVE,.id = AMotionEvent_getPointerId(event, i),
                            .x = AMotionEvent_getHistoricalX(event, i, history),
                            .y = AMotionEvent_getHistoricalY(event, i,
                                history) + input_queue.keyboard_offset_y,.time_ns = time_ns,
                    }});
                }
            }

            for (size_t i = 0; i < pointers; i++) {
                enqueue_pointer(event, i, TOUCH_MOVE);
            }

            return true;
        }
        case AMOTION_EVENT_ACTION_HOVER_MOVE:
            if (pointers > 0) {
                enqueue_input((InputEvent){.type = INPUT_HOVER, .mouse = {
                    .x = AMotionEvent_getX(event, 0),
                    .y = AMotionEvent_getY(event, 0) + input_queue.keyboard_offset_y,
                }});
            }
            return true;
        case AMOTION_EVENT_ACTION_CANCEL:
            enqueue_input((InputEvent){.type = INPUT_TOUCH, .touch.phase = TOUCH_CANCEL});
            return true;
        default:
            return false;
    }
}

static bool enqueue_mouse(AInputEvent *event, int action, size_t pointers) {
    if (action == AMOTION_EVENT_ACTION_CANCEL) {
        enqueue_input((InputEvent){.type = INPUT_MOUSE_CANCEL});
        return true;
    }

    if (!pointers) return false;
    switch (action) {
        case AMOTION_EVENT_ACTION_DOWN:
        case AMOTION_EVENT_ACTION_UP:
        case AMOTION_EVENT_ACTION_MOVE:
        case AMOTION_EVENT_ACTION_HOVER_MOVE:
        case AMOTION_EVENT_ACTION_BUTTON_PRESS:
        case AMOTION_EVENT_ACTION_BUTTON_RELEASE:
            break;
        default:
            return false;
    }

    // Android primary, secondary and tertiary correspond to GLFW left, right and middle.
    unsigned buttons = (unsigned)AMotionEvent_getButtonState(event);
    if (action == AMOTION_EVENT_ACTION_UP) buttons = 0;
    if (!buttons && action == AMOTION_EVENT_ACTION_DOWN) buttons = AMOTION_EVENT_BUTTON_PRIMARY;

    enqueue_input((InputEvent){.type = INPUT_MOUSE, .mouse = {
        .x = AMotionEvent_getX(event, 0),
        .y = AMotionEvent_getY(event, 0) + input_queue.keyboard_offset_y,
        .buttons = buttons,
    }});

    return true;
}

int bamboo_on_input(AInputEvent *event) {
    if (AInputEvent_getType(event) == AINPUT_EVENT_TYPE_KEY) {
        const int key = AKeyEvent_getKeyCode(event);

        // Android and GameActivity dispatch Back after the IME has had a chance to consume it.
        if (key != AKEYCODE_ESCAPE) return 0;

        const int action = AKeyEvent_getAction(event);
        if (action != AKEY_EVENT_ACTION_DOWN && action != AKEY_EVENT_ACTION_UP) return 1;

        pthread_mutex_lock(&input_queue.lock);

        // Android can repeat a held Escape after another finger closed the panel.
        // Keep routing that press through GameActivity until its matching release.
        const int32_t device = AInputEvent_getDeviceId(event);
        if (action == AKEY_EVENT_ACTION_DOWN && AKeyEvent_getRepeatCount(event) == 0) {
            if (input_queue.panel_active || device == input_queue.panel_escape_device) {
                input_queue.panel_escape = input_queue.panel_active;
                input_queue.panel_escape_device = device;
            }
        }
        bool owned = input_queue.panel_escape && input_queue.panel_escape_device == device;
        if (owned && action == AKEY_EVENT_ACTION_UP) input_queue.panel_escape = false;
        if (input_queue.panel_active || owned) {
            pthread_mutex_unlock(&input_queue.lock);
            return 0;
        }
        if (input_queue.enabled)
            enqueue_key(GLFW_KEY_ESCAPE,
                        action == AKEY_EVENT_ACTION_DOWN ? INPUT_KEY_PRESS : INPUT_KEY_RELEASE);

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

    if (!input_queue.enabled || input_queue.panel_active) {
        pthread_mutex_unlock(&input_queue.lock);
        return 0;
    }

    bool mouse = (AInputEvent_getSource(event) & AINPUT_SOURCE_MOUSE) == AINPUT_SOURCE_MOUSE ||
                 (pointers && AMotionEvent_getToolType(event, 0) == AMOTION_EVENT_TOOL_TYPE_MOUSE);
    bool handled = mouse ? enqueue_mouse(event, action, pointers)
                         : enqueue_fingers(event, raw, action, pointers);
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

static ANativeWindow *external_vote_window;
static unsigned external_vote_generation;

#if BAMBOO_ANDROID_VULKAN_GAME
unsigned bamboo_window_size_revision(void) {
    return atomic_load_explicit(&host.size_revision, memory_order_acquire);
}

bool bamboo_window_await(void) {
    pthread_mutex_lock(&host.lock);
    const bool ready = wait_window_locked();
    pthread_mutex_unlock(&host.lock);
    return ready;
}

void bamboo_window_sync_frame_rate(bool reapply) {
    if (reapply) {
        bamboo_pacing_reapply_surface_vote();
        return;
    }

    if (external_vote_window) {
        bamboo_pacing_vote_surface(external_vote_window, external_vote_generation);
    }
}
#endif

bool bamboo_window_acquire(BambooWindowBinding *binding) {
    pthread_mutex_lock(&host.lock);
    const bool ready = !binding->handle && wait_window_locked();
    if (ready) claim_window_locked(binding);

    pthread_mutex_unlock(&host.lock);

    if (ready) {
        external_vote_window = binding->handle;
        external_vote_generation = binding->generation;
        bamboo_pacing_vote_surface(binding->handle, binding->generation);
    }

    return ready;
}

void bamboo_window_release(BambooWindowBinding *binding) {
    if (!binding->handle) return;
    if (binding->handle == external_vote_window &&
        binding->generation == external_vote_generation) {
        bamboo_pacing_clear_surface_vote(binding->handle, binding->generation);
        external_vote_window = NULL;
        external_vote_generation = 0;
    }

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
        if (uses_kopper()) atomic_store(&zink_frame_cap, 0);

        bamboo_pacing_unbind(&window->null.pacing);

        if (window == _glfwPlatformGetTls(&_glfw.contextSlot)) {
            if (!eglMakeCurrent(_glfw.egl.display, EGL_NO_SURFACE, EGL_NO_SURFACE,
                                EGL_NO_CONTEXT)) {
                __android_log_print(ANDROID_LOG_ERROR, TAG, "EGL unbind failed: 0x%x",
                                    eglGetError());
            }
#if BAMBOO_ANDROID_LEGACY_GL
            if (legacy_zig_gl) bambooLegacyGlBind(NULL, NULL);
#endif
        }

        if (!eglDestroySurface(_glfw.egl.display, window->context.egl.surface)) {
            __android_log_print(ANDROID_LOG_ERROR, TAG, "EGL surface destroy failed: 0x%x",
                                eglGetError());
        }

        window->context.egl.surface = EGL_NO_SURFACE;
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_DETACHED generation=%u",
                            egl_binding.generation);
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
    bool focused = foreground_locked();
    pthread_mutex_unlock(&host.lock);

    return focused ? GLFW_TRUE : GLFW_FALSE;
}

static bool apply_swap_interval(int swap_interval, bool report, const char *reason,
                                bool *confirmed) {
    const uint64_t revision = bamboo_present_interval_revision();
    const EGLBoolean accepted = eglSwapInterval(_glfw.egl.display, swap_interval);
    const EGLint error = accepted ? EGL_SUCCESS : eglGetError();

    *confirmed = accepted && bamboo_present_interval_confirmed(swap_interval, revision);
    atomic_store_explicit(&fifo_fallback_interval,
                          (accepted && swap_interval >= 1) ? swap_interval : 0,
                          memory_order_release);
    sync_fifo_fallback_refresh();

    if (report || !*confirmed) {
        __android_log_print(*confirmed ? ANDROID_LOG_INFO : ANDROID_LOG_WARN, TAG,
                            "BAMBOO_SWAP_INTERVAL generation=%u requested=%d accepted=%d error=0x%x"
                            " reason=%s native_confirmed=%d",
                            egl_binding.generation, swap_interval, accepted, error, reason,
                            *confirmed);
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
    const bool accepted = apply_swap_interval(interval,
                                              !state->requested || state->interval != interval,
                                              "game", &confirmed);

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
    fprintf(stderr, "Bamboo graphics error: %s egl=0x%x\n", operation, error);
    pthread_mutex_lock(&host.lock);
    host.graphics_failed = true;
    stop_window_locked();
    unlock_and_update_scheduling();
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
        if (legacy_zig_gl &&
            !bambooLegacyGlBind(window->context.egl.handle, legacy_zig_backend_proc)) {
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
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_BOUND generation=%u reason=reattach",
                        egl_binding.generation);

    return EGL_SUCCESS;
}

// Before returning to Java, keep its context bound to a live window or request a session exit.
// EGL operations can block in the driver. Only the claim, not host.lock, spans these operations.
static bool prepare_surface_inner(_GLFWwindow *window) {
    for (;;) {
        pthread_mutex_lock(&host.lock);

        switch (bamboo_surface_action(&host.surface, egl_binding.handle != NULL,
                                      egl_binding.revision, host.pending != NULL, host.stopped)) {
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
    const int64_t work_end_ns = monotonic_ns();
    const int64_t cpu_end_ns = bamboo_adpf_cpu_time();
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
        bamboo_adpf_reset_frame();

        return "no_surface";
    }

    if (discard || egl_binding.revision != drawn_revision) {
        bamboo_startup_swap(drawn_revision, false);

        // The old buffer was drawn before the rebind. The next frame draws on the new surface.
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_DISCARDED_SWAP generation=%u",
                            egl_binding.generation);
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
#endif
        bamboo_pacing_context_changed();
        bamboo_adpf_reset_frame();

        return "discarded";
    }
#if BAMBOO_ANDROID_FILAMENT_PACING
    if (game_filament.owned && game_filament.revision != bamboo_display_revision())
        cancel_game_filament();
#endif
    const int64_t budget_ns = bamboo_pacing_begin(&window->null.pacing);
    if (uses_kopper()) {
        const BambooPacingWindow *w = &window->null.pacing;
        const unsigned cap = w->accepted && w->binding_confirmed && w->interval == 1
            ? bamboo_pacing_limiter()->reported_cap_millihz : 0;
        atomic_store_explicit(&zink_frame_cap, cap, memory_order_release);
    }

    const bool tracing_egl = bamboo_frame_scope_begin(bamboo_selected_gl()->trace);
    const bool admitted = bamboo_surface_current(&host.surface, egl_binding.revision);
    const bool accepted = admitted &&
        eglSwapBuffers(_glfw.egl.display, window->context.egl.surface) != 0;
    const EGLint outer_error = admitted && !accepted ? eglGetError() : EGL_SUCCESS;

    bamboo_frame_scope_end(tracing_egl);
    const BambooSwapResult result = bamboo_pacing_end(accepted, outer_error);
    // Kopper may enqueue asynchronously. Only its Vulkan callback can
    // confirm this submission, including the first swap after a rebind.
    if (!uses_kopper())
        bamboo_frame_rates_after_swap(admitted && result.status == BAMBOO_SWAP_OK);

    bamboo_startup_swap(drawn_revision, admitted && result.status == BAMBOO_SWAP_OK);

    if (admitted && result.status == BAMBOO_SWAP_OK) {
        bamboo_adpf_frame_complete(budget_ns, work_end_ns, cpu_end_ns, window_focused(window));
    } else {
        bamboo_adpf_reset_frame();
    }

    if (!admitted) {
        bamboo_pacing_context_changed();
        prepare_surface(window);
        return "discarded";
    }

    if (result.status == BAMBOO_SWAP_OK) {
        if (first_swap) {
            first_swap = false;
            fprintf(stderr, "Bamboo graphics frame: %s %dx%d\n",
                    bamboo_selected_gl()->name, window->null.width, window->null.height);
            __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_FIRST_SWAP generation=%u",
                                egl_binding.generation);
        }

        retried_surface = false;
    } else if (result.status == BAMBOO_SWAP_ERROR) {
        const EGLint error = result.error;
        const bool retired = !bamboo_surface_current(&host.surface, egl_binding.revision);

        if (retired && (error == EGL_BAD_SURFACE || error == EGL_BAD_NATIVE_WINDOW)) {
            detach_surface(window);
        } else if (!retried_surface && error == EGL_BAD_SURFACE) {
            retried_surface = true;
            __android_log_print(ANDROID_LOG_WARN, TAG, "Rebinding invalid EGL surface %u",
                                egl_binding.generation);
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

#if BAMBOO_ANDROID_DRAW_PACING
JNIEXPORT jboolean JNICALL Java_dev_bamboo_terrain_FrameLimiter_prepareDraw(
    JNIEnv *env, jclass cls, jint fps) {
    _GLFWwindow *window = _glfwPlatformGetTls(&_glfw.contextSlot);
    const bool ready = window && window == game_window && egl_binding.handle &&
        !discard_pending_swap && !window->shouldClose && window_focused(window);

    return bamboo_pacing_prepare_draw(ready ? &window->null.pacing : NULL, fps) ? JNI_TRUE
       : JNI_FALSE;
}
#endif

#if BAMBOO_ANDROID_FILAMENT_PACING
static bool filament_window_ready(_GLFWwindow *window) {
    return window && window == game_window && window == _glfwPlatformGetTls(&_glfw.contextSlot) &&
       egl_binding.handle && !discard_pending_swap && !window->shouldClose &&
        window_focused(window) && window->null.pacing.requested && window->null.pacing.accepted &&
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
    if (game_filament.generation != egl_binding.generation ||
        game_filament.revision != display.revision) {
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
    const bool staged = bamboo_filament_prepare_frame(&game_filament.pacing, NS_PER_SECOND / fps,
                                                      panel_ns, display.revision,
                                                      game_filament.budget_ns, tracing, &frame);
    const bool valid = staged && filament_window_ready(window) &&
        egl_binding.generation == game_filament.generation &&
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
    if (game_filament.budget_ns) {
        game_filament.budget_ns += (observed - game_filament.budget_ns) / 8;
    } else {
        game_filament.budget_ns = observed;
    }
}
#endif

static const char *present_window(_GLFWwindow *window) {
    if (window != _glfwPlatformGetTls(&_glfw.contextSlot)) {
        bamboo_startup_swap(egl_binding.revision, false);
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
        game_filament.owned = false;
#endif
        _glfwInputError(GLFW_PLATFORM_ERROR,
                        "The Android EGL context must be current to present a frame");
        return "error";
    }
#if BAMBOO_ANDROID_FILAMENT_PACING
    update_filament_budget();
    const bool filament_trace = game_filament.owned && ATrace_isEnabled();
    if (filament_trace) ATrace_beginSection("BFP Minecraft filament swap");
#endif
    window->null.pacing.paced = false;
    const bool tracing = bamboo_host_swap_begin(egl_binding.generation,
                                                window->null.pacing.interval);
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
    if (!surface)
        __android_log_print(ANDROID_LOG_ERROR, TAG, "SDL EGL pbuffer failed: 0x%x", eglGetError());

    return surface;
}

void bamboo_sdl_destroy_pbuffer(void *surface) {
    if (surface) eglDestroySurface(_glfw.egl.display, surface);
}

bool bamboo_sdl_bind_pbuffer(GLFWwindow *handle, void *surface) {
    _GLFWwindow *window = (_GLFWwindow *)handle;
    const EGLContext context = surface ? window->context.egl.handle : EGL_NO_CONTEXT;

    if (!eglMakeCurrent(_glfw.egl.display, surface, surface, context)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "SDL EGL context switch failed: 0x%x",
                            eglGetError());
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
            fprintf(stderr, "Bamboo graphics error: EGL initialization\n");
            bamboo_window_release(&egl_binding);
            return GLFW_FALSE;
        }

        // Resolve core functions in the renderer providing this EGL context.
        _glfw.egl.KHR_get_all_proc_addresses = GLFW_TRUE;
    }

    if (!_glfwCreateWindowNull(window, &size, &egl, format)) {
        if (use_egl) {
            fprintf(stderr, "Bamboo graphics error: EGL window creation\n");
            detach_surface(window);
        }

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
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SURFACE_BOUND generation=%u reason=initial",
                        egl_binding.generation);
    window->context.swapBuffers = swap_buffers;
    window->context.swapInterval = set_swap_interval;

    return prepare_surface(window) ? GLFW_TRUE : GLFW_FALSE;
}

bool bamboo_finish_window(void) {
#if BAMBOO_ANDROID_VULKAN_GAME
    // The renderer has exited. Unblock NativeActivity even if the guest failed during surface
    // creation.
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
    if (window == game_window) bamboo_adpf_reset_session();
    if (window == game_window && window->context.client != GLFW_NO_API) {
#if BAMBOO_ANDROID_LEGACY_GL
        if (legacy_zig_gl) bambooLegacyGlDestroy(window->context.egl.handle);
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
        cancel_game_filament();
        game_filament.owned = false;
#endif
        if (uses_kopper()) atomic_store(&zink_frame_cap, 0);

        bamboo_pacing_unbind(&window->null.pacing);
    }

    _glfwDestroyWindowNull(window);

    if (window == game_window) {
        input_state = (InputState){.generation = publish_movement_mode(false)};
        pthread_mutex_lock(&input_queue.lock);
        input_queue.text_window = false;
        reset_input(false);
        pthread_mutex_unlock(&input_queue.lock);
        game_window = NULL;
        memset(&ime, 0, sizeof(ime));
        free(render_events.events);
        render_events = (InputQueue){0};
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

static unsigned publish_movement_mode(bool available) {
    pthread_mutex_lock(&input_queue.lock);

    if (input_queue.movement_available != available) {
        input_queue.editor_epoch++;
        // A pending click belongs to the old cursor mode, even if it changes back before poll.
        input_queue.last_editor_tap_ns = 0;
        if (input_queue.text_request != TEXT_INPUT_STOP) input_queue.text_request = 0;
        input_queue.movement_available = available;
        movement_generation++;
    }

    unsigned generation = movement_generation;
    pthread_mutex_unlock(&input_queue.lock);

    return generation;
}

static void set_cursor_mode(_GLFWwindow *window, int mode) {
    _glfwSetCursorModeNull(window, mode);
    if (window != game_window) return;

    const bool grabbed = mode == GLFW_CURSOR_DISABLED;
    unsigned generation = publish_movement_mode(grabbed);
    bamboo_input_cursor(&input_state, grabbed, generation);
}

static void input_key(void *target, int key, bool pressed, int mods) {
    _GLFWwindow *window = target;

    // GLFW also releases its held inputs when reporting focus loss.
    if (pressed || window->keys[key] == GLFW_PRESS)
        _glfwInputKey(window, key, 0, pressed ? GLFW_PRESS : GLFW_RELEASE, mods);
}

static void input_button(void *target, int button, bool pressed) {
    _GLFWwindow *window = target;
    if (pressed || window->mouseButtons[button] == GLFW_PRESS)
        _glfwInputMouseClick(window, button, pressed ? GLFW_PRESS : GLFW_RELEASE, 0);
}

static void input_move(void *target, bool relative, double x, double y) {
    _GLFWwindow *window = target;
    if (relative) {
        x += window->virtualCursorPosX;
        y += window->virtualCursorPosY;
    } else {
        pthread_mutex_lock(&input_queue.lock);
        x = bamboo_buffer_position(x, input_queue.view_width, input_queue.buffer_width);
        y = bamboo_buffer_position(y, input_queue.view_height, input_queue.buffer_height);
        pthread_mutex_unlock(&input_queue.lock);
        _glfwSetCursorPosNull(window, x, y);
    }

    _glfwInputCursorPos(window, x, y);
}

static void input_character(void *target, unsigned codepoint) {
    _glfwInputChar(target, codepoint, 0, GLFW_TRUE);
}

static void input_editor_tap(void *target, int y) {
    pthread_mutex_lock(&input_queue.lock);
    input_queue.last_editor_tap_ns = monotonic_ns();
    input_queue.tapped_y = y;
    pthread_mutex_unlock(&input_queue.lock);
}

static void input_scroll(void *target, double x, double y) {
    _glfwInputScroll(target, x, y);
}

static const InputSink glfw_input = {
    .scroll = input_scroll,
    .key = input_key, .button = input_button, .move = input_move,
    .character = input_character, .editor_tap = input_editor_tap,
};

static void poll_events_inner(void) {
    pthread_mutex_lock(&host.lock);
    const int width = host.width;
    const int height = host.height;
    bool stopped = host.stopped;
    const bool surface_changed = egl_binding.handle && !bamboo_window_current(&egl_binding);

    pthread_mutex_lock(&input_queue.lock);
    InputQueue events = {0};
    if (input_queue.enabled) {
        events = input_queue.pending;
        input_queue.pending = render_events;
        input_queue.pending.count = 0;
        render_events = events;
    }

    unsigned epoch = input_queue.epoch;
    double density_scale = input_queue.density_scale;
    bool focused = input_queue.enabled;
    bool publish_controls = focused && !input_queue.controls_ready;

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
        bamboo_input_release(&input_state, &glfw_input, window);

        if (window->context.client != GLFW_NO_API) {
            prepare_surface(window);
        } else if (!window->shouldClose) {
            _glfwInputWindowCloseRequest(window);
        }

        return;
    }

    report_focus(window, focused);

    if (epoch != input_epoch) {
        bamboo_input_release(&input_state, &glfw_input, window);
        input_epoch = epoch;
    }

    update_window_size(window, width, height);

    if (focused) {
        int64_t now_ns = have_time ? now.tv_sec * NS_PER_SECOND + now.tv_nsec : -1;
        bamboo_input_dispatch(&input_state, &glfw_input, window, &events, density_scale, now_ns);

        // Publish only after focus callbacks and old key releases have run.
        // A second pause during those callbacks invalidates this snapshot.
        if (publish_controls) {
            pthread_mutex_lock(&input_queue.lock);
            if (epoch == input_queue.epoch) input_queue.controls_ready = true;
            pthread_mutex_unlock(&input_queue.lock);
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
    int64_t hold_ns = bamboo_touch_hold_deadline_ns(&input_state.gesture);

    if (hold_ns >= 0 && (deadline_ns < 0 || hold_ns <= deadline_ns)) {
        deadline_ns = hold_ns;
        precise_timeout = false;
    }

    const bool tracing = bamboo_frame_scope_begin("BAMBOO_FHOST_WAIT");
    const int64_t wait_start_ns = monotonic_ns();
    const int64_t cpu_start_ns = bamboo_adpf_cpu_time();

    pthread_mutex_lock(&input_queue.lock);
    int error = (input_queue.enabled && input_state.release_controls) ? 0 :
        bamboo_event_wait(&input_queue.wait, &input_queue.lock, deadline_ns,
                          precise_timeout && input_queue.enabled);
    pthread_mutex_unlock(&input_queue.lock);
    const int64_t wait_end_ns = monotonic_ns();
    if (wait_start_ns > 0 && wait_end_ns > wait_start_ns) {
        bamboo_adpf_note_sleep(wait_end_ns - wait_start_ns, cpu_start_ns);
    }

    bamboo_frame_scope_end(tracing);

    if (error && error != ETIMEDOUT) {
        _glfwInputError(GLFW_PLATFORM_ERROR, "Android event wait failed: %s", strerror(error));
    }

    poll_events();
}

static void sleep_until_monotonic(int64_t deadline, int64_t now) {
    static _Thread_local int64_t margin = 100000;
    const int64_t alarm = deadline - margin;
    if (alarm > now) {
        const struct timespec until = {alarm / NS_PER_SECOND, alarm % NS_PER_SECOND};
        int rc;

        do {
            rc = clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &until, NULL);
        } while (rc == EINTR);

        if (rc) return;

        now = monotonic_ns();
        int64_t sample = now - alarm + 20000;
        if (sample > 300000) sample = 300000;

        margin += (sample - margin) / 8;
    }
    while (now < deadline) {
#if defined(__aarch64__)
        __asm__ volatile("yield");
#endif
        now = monotonic_ns();
    }
}

static jboolean limit_fps(JNIEnv *env, jclass cls, jint fps, jboolean poll, jboolean owned) {
    (void)env;
    (void)cls;
    BambooFpsPacer *p = bamboo_pacing_limiter();
    if (!window_focused(NULL) || fps <= 0 || fps >= 260) {
        *p = (BambooFpsPacer){0};
        return owned || fps <= 0;
    }
    if (!p->pending) return owned;
    const BambooDisplayTiming timing = bamboo_pacing_display_timing();
    static _Thread_local bool logged_slot, logged_tail;
    const bool has_slot = p->slot.deadline_ns > 0;
    const bool changed = p->reported_cap_millihz != (unsigned)fps * 1000 ||
        p->revision != timing.revision || (has_slot && !logged_slot);
    logged_slot = has_slot || (logged_slot && !changed);
    if (changed) logged_tail = false;
    if (!logged_tail && p->slot.advance_ns > 0) {
        logged_tail = true;
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_FPS_PACER advance_us=%lld",
            (long long)(p->slot.advance_ns / 1000));
    }
    p->owned |= owned;
    int64_t now = monotonic_ns();
    const int64_t deadline = bamboo_fps_plan(p, fps, timing, now);
    if (changed) {
        __android_log_print(ANDROID_LOG_INFO, TAG,
                            "BAMBOO_FPS_PACER fps=%d poll=%d effective=%d vsync=%d owned=%d "
                            "grid=%d slot=%d period_us=%lld",
                            fps, poll, timing.effective_millihz, p->vsync, p->owned,
                            p->next_deadline_ns != 0, has_slot, (long long)(p->period_ns / 1000));
    }
    while (now < deadline) {
        // Bound lifecycle latency even for very low idle caps.
        const int64_t until = deadline - now > 20000000 ? now + 20000000 : deadline;
        if (poll) {
            wait_for_events(until); // Accounts only the wait, not event dispatch.
        } else {
            const int64_t cpu = bamboo_adpf_cpu_time();
            const int64_t start = monotonic_ns();
            sleep_until_monotonic(until, start);
            bamboo_adpf_note_sleep(monotonic_ns() - start, cpu);
        }

        if (!window_focused(NULL) || bamboo_display_revision() != timing.revision ||
            !p->next_deadline_ns) {
            p->next_deadline_ns = 0;
            break;
        }

        now = monotonic_ns();
    }
    p->last_wake_ns = p->next_deadline_ns ? now : 0;
    return JNI_TRUE;
}

void bamboo_window_register_limiter(JNIEnv *env) {
    jclass cls = (*env)->FindClass(env, "dev/bamboo/terrain/FrameLimiter");
    if (cls) {
        const JNINativeMethod methods[] = {
            {"limit0", "(IZZ)Z", (void *)limit_fps},
            {"requestPacing", "(JIZ)V", (void *)Java_dev_bamboo_terrain_FrameLimiter_requestPacing},
#if BAMBOO_ANDROID_DRAW_PACING
            {"prepareDraw", "(I)Z", (void *)Java_dev_bamboo_terrain_FrameLimiter_prepareDraw},
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
            {"prepareFilament", "(I)Z",
                (void *)Java_dev_bamboo_terrain_FrameLimiter_prepareFilament},
#endif
        };
        jmethodID connected = (*env)->GetStaticMethodID(env, cls, "connected", "(ZZ)V");
        if (connected && (*env)->RegisterNatives(env, cls, methods,
                                                 sizeof(methods) / sizeof(methods[0])) == JNI_OK) {
            bool draw = false, filament = false;
#if BAMBOO_ANDROID_DRAW_PACING
            draw = android_get_device_api_level() >= 33;
#endif
#if BAMBOO_ANDROID_FILAMENT_PACING
            filament = true;
#endif
            (*env)->CallStaticVoidMethod(env, cls, connected, draw, filament);
        }
        (*env)->DeleteLocalRef(env, cls);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        __android_log_print(ANDROID_LOG_WARN, TAG, "BAMBOO_FPS_PACER original limiter");
    }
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
    if (!bamboo_display_modes(NULL, 0, &active) &&
        !bamboo_surface_size(&active.width, &active.height)) {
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

JNIEXPORT jstring JNICALL Java_dev_bamboo_game_SurfaceProbe_draw(JNIEnv *env, jclass cls,
                                                                 jint color, jboolean get_version) {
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
