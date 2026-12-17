#ifndef BAMBOO_GAME_HOST_H
#define BAMBOO_GAME_HOST_H

#include <android/input.h>
#include <android/native_activity.h>
#include <android/native_window.h>
#include <stdbool.h>
#include <stddef.h>

#define BAMBOO_MOBILEGL_LIBRARY "libMobileGL.so"
#define BAMBOO_ZINK_LIBRARY "libEGL_bamboo_zink.so"
const char *bamboo_glfw_egl_library(void);
void bamboo_use_zink(bool enabled);

void bamboo_set_window(ANativeWindow *window);
void bamboo_resize_window(ANativeWindow *window);
void bamboo_retire_window(void);
void bamboo_set_resumed(bool resumed);
void bamboo_set_focus(bool focused);
void bamboo_set_touch_density(int density);
void bamboo_wake_window_events(void);
void bamboo_window_register_limiter(JNIEnv *env);
void bamboo_stop_window(void);
bool bamboo_finish_window(void);
bool bamboo_surface_size(int *width, int *height);

typedef struct {
    ANativeWindow *handle;
    unsigned generation;
    unsigned revision;
} BambooWindowBinding;

// One render thread owns the binding. Destroy the API surface before releasing it.
bool bamboo_window_acquire(BambooWindowBinding *binding);
void bamboo_window_release(BambooWindowBinding *binding);
bool bamboo_window_current(const BambooWindowBinding *binding);
bool bamboo_window_stopped(void);
#if BAMBOO_ANDROID_VULKAN_GAME
bool bamboo_window_await(void);
unsigned bamboo_window_size_revision(void);
void bamboo_window_sync_frame_rate(bool reapply);
bool bamboo_sdl_vulkan_surface_stale(void);
bool bamboo_sdl_vulkan_revision(unsigned *revision);
void bamboo_sdl_release_vulkan_window(void);
#endif

// Geometry is in game-window pixels. A negative bottom means no reported area.
void bamboo_text_input_start(int bottom);
void bamboo_text_input_area(int bottom);
void bamboo_text_input_stop(void);
void bamboo_text_input_clicked(void);

struct GLFWwindow;
struct SDL_Window;
bool bamboo_sdl_prepare(void);
void *bamboo_sdl_create_pbuffer(struct GLFWwindow *window, int width, int height);
void bamboo_sdl_destroy_pbuffer(void *surface);
bool bamboo_sdl_bind_pbuffer(struct GLFWwindow *window, void *surface);
bool bamboo_sdl_bind_window(struct GLFWwindow *window);
bool bamboo_sdl_swap_pbuffer(void *surface);
bool bamboo_sdl_set_swap_interval(struct GLFWwindow *window, int interval);
bool bamboo_sdl_get_swap_interval(struct GLFWwindow *window, int *interval);
bool bamboo_sdl_swap_window(struct GLFWwindow *window);
bool bamboo_sdl_vulkan_surface_current(struct SDL_Window *window, unsigned *generation);

typedef struct {
    int id;
    int width, height;
    int refresh_millihz;
} BambooDisplayMode;

// Copy one coherent snapshot and return the total number of modes available.
// Dimensions are in the Activity display's current coordinate orientation.
size_t bamboo_display_modes(BambooDisplayMode *modes, size_t capacity, BambooDisplayMode *active);

bool bamboo_configure_mobilegl(const char *files);
void bamboo_legacy_renderer(const char *library);
typedef struct {
    const char *external_dir;
    const char *backend;
    const char *lwjgl;
    const char *vulkan_driver;
    const char *renderer_library;
    const char *gl_vendor;
    const char *gl_renderer;
    const char *gl_version;
    const char *soc_manufacturer;
    const char *soc_model;
    const char *device_model;
} BambooRuntimeEnv;
void bamboo_runtime_env_record(const BambooRuntimeEnv *env);
void bamboo_runtime_env_handoff(bool native_vulkan);
bool bamboo_zink_present_hook_active(void);
unsigned bamboo_zink_frame_cap(void);
#if BAMBOO_ANDROID_SWAPPY
void bamboo_swappy_init(ANativeActivity *activity);
void bamboo_swappy_shutdown(void);
#endif
int bamboo_on_input(AInputEvent *event);
int bamboo_launch(ANativeActivity *activity);

#define BAMBOO_MAX_JAVA_ARGS 256
#define BAMBOO_MAX_GAME_ARGS 512

int bamboo_run_java(const char *home, const char *library_dir, const char *classpath,
                    const char *game_dir, const char *log_path,
                    const char *main_class, const char *const *java_args, size_t java_count,
                    const char *const *game_args, size_t game_count,
                    bool (*before_main)(JNIEnv *), void (*after_main)(JNIEnv *),
                    bool destroy_vm, int exit_status_fd);

#if BAMBOO_ANDROID_EMBEDDED_SESSION
bool bamboo_reset_window_session(void);
int bamboo_run_embedded_session(const char *home, const char *libraries, const char *jar,
                               const char *directory, bool (*prepare)(JNIEnv *));
#endif

#endif
