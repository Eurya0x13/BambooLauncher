#include "SDL_internal.h"
#include "video/SDL_sysvideo.h"
#include "events/SDL_keyboard_c.h"
#include "events/SDL_mouse_c.h"
#include "events/SDL_windowevents_c.h"

#define SDL_MAIN_HANDLED
#include <SDL3/SDL_main.h>
#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <EGL/egl.h>

#include "../host/host.h"
#include <limits.h>

#ifdef SDL_VIDEO_VULKAN
#include "video/android/SDL_androidvulkan.h"
#include "../present/frame_rates.h"
#include <android/log.h>
#endif

typedef SDL_FunctionPointer (EGLAPIENTRYP BambooEglGetProcAddress)(const char *name);

struct SDL_WindowData {
    EGLSurface pbuffer;
#ifdef SDL_VIDEO_VULKAN
    GLFWwindow *vulkan_window;
#endif
    double mouse_x, mouse_y;
    bool mouse_position_known;
};

struct SDL_VideoData {
    GLFWwindow *context;
    SDL_Window *presented;
    SDL_Window *current;
    BambooEglGetProcAddress get_proc;
#ifdef SDL_VIDEO_VULKAN
    VkSurfaceKHR vulkan_surface;
    BambooWindowBinding vulkan_binding;
#endif
};

#ifdef SDL_VIDEO_VULKAN
static void release_vulkan_binding(struct SDL_VideoData *video) {
    if (!video->vulkan_binding.handle) return;
    bamboo_frame_rates_reset_hud();
    bamboo_window_release(&video->vulkan_binding);
}
#endif

bool bamboo_sdl_prepare(void) {
    SDL_SetMainReady();
    return SDL_SetAppMetadataProperty(SDL_PROP_APP_METADATA_NAME_STRING, "Bamboo Launcher") &&
           SDL_SetHintWithPriority(SDL_HINT_VIDEO_DRIVER, "bamboo", SDL_HINT_OVERRIDE);
}

static bool glfw_result(void) {
    const char *message = NULL;
    return glfwGetError(&message) == GLFW_NO_ERROR ||
           SDL_SetError("%s", message ? message : "Bamboo window operation failed");
}

static void resize(GLFWwindow *native, int width, int height) {
    SDL_Window *window = glfwGetWindowUserPointer(native);
    if (window) SDL_SendWindowEvent(window, SDL_EVENT_WINDOW_RESIZED, width, height);
}

static void focus(GLFWwindow *native, int focused) {
    SDL_Window *window = focused ? glfwGetWindowUserPointer(native) : NULL;
    SDL_SetMouseFocus(window);
    SDL_SetKeyboardFocus(window);
}

static void close_window(GLFWwindow *native) {
    SDL_Window *window = glfwGetWindowUserPointer(native);
    if (window) SDL_SendWindowEvent(window, SDL_EVENT_WINDOW_CLOSE_REQUESTED, 0, 0);
}

static void keyboard(GLFWwindow *native, int key, int scan, int action, int mods) {
    (void)native;
    (void)mods;
    SDL_Scancode code = SDL_SCANCODE_UNKNOWN;
    if (key >= GLFW_KEY_A && key <= GLFW_KEY_Z) {
        code = SDL_SCANCODE_A + key - GLFW_KEY_A;
    } else if (key >= GLFW_KEY_1 && key <= GLFW_KEY_9) {
        code = SDL_SCANCODE_1 + key - GLFW_KEY_1;
    } else if (key >= GLFW_KEY_F1 && key <= GLFW_KEY_F12) {
        code = SDL_SCANCODE_F1 + key - GLFW_KEY_F1;
    } else if (key == GLFW_KEY_0) {
        code = SDL_SCANCODE_0;
    } else if (key == GLFW_KEY_ESCAPE) {
        code = SDL_SCANCODE_ESCAPE;
    } else if (key == GLFW_KEY_SPACE) {
        code = SDL_SCANCODE_SPACE;
    } else if (key == GLFW_KEY_ENTER) {
        code = SDL_SCANCODE_RETURN;
    } else if (key == GLFW_KEY_TAB) {
        code = SDL_SCANCODE_TAB;
    } else if (key == GLFW_KEY_BACKSPACE) {
        code = SDL_SCANCODE_BACKSPACE;
    } else if (key == GLFW_KEY_DELETE) {
        code = SDL_SCANCODE_DELETE;
    } else if (key == GLFW_KEY_LEFT) {
        code = SDL_SCANCODE_LEFT;
    } else if (key == GLFW_KEY_RIGHT) {
        code = SDL_SCANCODE_RIGHT;
    } else if (key == GLFW_KEY_UP) {
        code = SDL_SCANCODE_UP;
    } else if (key == GLFW_KEY_DOWN) {
        code = SDL_SCANCODE_DOWN;
    } else if (key == GLFW_KEY_HOME) {
        code = SDL_SCANCODE_HOME;
    } else if (key == GLFW_KEY_END) {
        code = SDL_SCANCODE_END;
    } else if (key == GLFW_KEY_LEFT_CONTROL) {
        code = SDL_SCANCODE_LCTRL;
    } else if (key == GLFW_KEY_LEFT_SHIFT) {
        code = SDL_SCANCODE_LSHIFT;
    }

    if (code != SDL_SCANCODE_UNKNOWN)
        SDL_SendKeyboardKey(0, SDL_GLOBAL_KEYBOARD_ID, scan, code, action != GLFW_RELEASE);
}

static void character(GLFWwindow *native, unsigned int codepoint) {
    SDL_Window *window = glfwGetWindowUserPointer(native);
    if (!window || SDL_GetKeyboardFocus() != window) return;

    char text[5];
    *SDL_UCS4ToUTF8(codepoint, text) = '\0';
    SDL_SendKeyboardText(text);
}

static void cursor(GLFWwindow *native, double x, double y) {
    SDL_Window *window = glfwGetWindowUserPointer(native);
    if (!window) return;

    struct SDL_WindowData *data = window->internal;
    const bool relative = glfwGetInputMode(native, GLFW_CURSOR) == GLFW_CURSOR_DISABLED;

    if (!relative || data->mouse_position_known) {
        SDL_SendMouseMotion(0, window, SDL_GLOBAL_MOUSE_ID, relative,
            relative ? (float)(x - data->mouse_x) : (float)x,
            relative ? (float)(y - data->mouse_y) : (float)y);
    }

    data->mouse_x = x;
    data->mouse_y = y;
    data->mouse_position_known = true;
}

static void mouse_button(GLFWwindow *native, int button, int action, int mods) {
    (void)mods;
    const Uint8 buttons[] = {SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDL_BUTTON_MIDDLE};
    SDL_Window *window = glfwGetWindowUserPointer(native);

    if (window && button >= 0 && (size_t)button < SDL_arraysize(buttons)) {
        SDL_SendMouseButton(0, window, SDL_GLOBAL_MOUSE_ID, buttons[button], action == GLFW_PRESS);
    }
}

static void set_window_callbacks(GLFWwindow *native) {
    glfwSetWindowSizeCallback(native, resize);
    glfwSetWindowFocusCallback(native, focus);
    glfwSetWindowCloseCallback(native, close_window);
    glfwSetKeyCallback(native, keyboard);
    glfwSetCharCallback(native, character);
    glfwSetCursorPosCallback(native, cursor);
    glfwSetMouseButtonCallback(native, mouse_button);
}

static bool relative_mouse(bool enabled) {
    // SDL drives relative mode from keyboard focus. On focus loss mouse
    // focus is already NULL while SDL releases the old keyboard window.
    SDL_Window *window = SDL_GetKeyboardFocus();
    struct SDL_VideoData *video = SDL_GetVideoDevice()->internal;
    if (!window || window != video->presented) return true;

    GLFWwindow *native = video->context;
#ifdef SDL_VIDEO_VULKAN
    if (window->internal->vulkan_window) native = window->internal->vulkan_window;
#endif
    if (!native) return true;

    window->internal->mouse_position_known = false;
    glfwSetInputMode(native, GLFW_CURSOR, enabled ? GLFW_CURSOR_DISABLED : GLFW_CURSOR_NORMAL);

    return glfw_result();
}

static bool video_init(SDL_VideoDevice *device) {
    (void)device;

    if (!glfwInit()) {
        glfw_result();
        return false;
    }

    const GLFWvidmode *mode = glfwGetVideoMode(glfwGetPrimaryMonitor());
    if (!mode) {
        glfwTerminate();
        return SDL_SetError("Bamboo could not read Android display dimensions");
    }

    const SDL_DisplayMode display = {
        .format = SDL_PIXELFORMAT_RGBA8888,
        .w = mode->width, .h = mode->height,
        .pixel_density = 1.0f, .refresh_rate = (float)mode->refreshRate,
    };

    if (!SDL_AddBasicVideoDisplay(&display)) {
        glfwTerminate();
        return false;
    }

    SDL_GetMouse()->SetRelativeMouseMode = relative_mouse;

    return true;
}

static void video_quit(SDL_VideoDevice *device) {
    (void)device;
    SDL_GetMouse()->SetRelativeMouseMode = NULL;
    glfwTerminate();
#ifdef SDL_VIDEO_VULKAN
    release_vulkan_binding(device->internal);
#endif
}

static void pump_events(SDL_VideoDevice *device) {
    (void)device;
    glfwPollEvents();
}

#ifdef SDL_VIDEO_VULKAN
static bool create_vulkan_window(struct SDL_VideoData *video, SDL_Window *window,
                                 SDL_PropertiesID props) {
    if (video->presented)
        return SDL_SetError("Bamboo supports one onscreen SDL window");

    glfwDefaultWindowHints();
    glfwWindowHint(GLFW_CLIENT_API, GLFW_NO_API);
    glfwWindowHint(GLFW_VISIBLE, !(window->flags & SDL_WINDOW_HIDDEN));
    const char *title = SDL_GetStringProperty(props, SDL_PROP_WINDOW_CREATE_TITLE_STRING, "");
    GLFWwindow *native = glfwCreateWindow(window->w, window->h, title, NULL, NULL);

    if (!native) {
        glfw_result();
        return false;
    }

    window->internal->vulkan_window = native;
    video->presented = window;
    glfwSetWindowUserPointer(native, window);
    set_window_callbacks(native);
    focus(native, glfwGetWindowAttrib(native, GLFW_FOCUSED));

    return true;
}

static bool create_vulkan_surface(SDL_VideoDevice *device, SDL_Window *window,
                                  VkInstance instance, const VkAllocationCallbacks *allocator,
                                  VkSurfaceKHR *surface) {
    struct SDL_VideoData *video = device->internal;
    if (!window->internal->vulkan_window || video->vulkan_surface)
        return SDL_SetError("Bamboo requires an unbound Vulkan window");

    PFN_vkGetInstanceProcAddr get_proc =
        (PFN_vkGetInstanceProcAddr)device->vulkan_config.vkGetInstanceProcAddr;
    PFN_vkCreateAndroidSurfaceKHR create = get_proc
        ? (PFN_vkCreateAndroidSurfaceKHR)get_proc(instance, "vkCreateAndroidSurfaceKHR") : NULL;
    if (!create) return SDL_SetError("Enable VK_KHR_android_surface on the selected Vulkan loader");
    if (!bamboo_window_acquire(&video->vulkan_binding))
        return SDL_SetError("Android window unavailable for Vulkan");

    const VkAndroidSurfaceCreateInfoKHR info = {
        .sType = VK_STRUCTURE_TYPE_ANDROID_SURFACE_CREATE_INFO_KHR,
        .window = video->vulkan_binding.handle,
    };
    VkResult result = create(instance, &info, allocator, surface);

    if (result != VK_SUCCESS) {
        bamboo_window_release(&video->vulkan_binding);
        return SDL_SetError("vkCreateAndroidSurfaceKHR failed: %s",
                            SDL_Vulkan_GetResultString(result));
    }

    video->vulkan_surface = *surface;
    __android_log_print(ANDROID_LOG_INFO, "BambooGame",
                        "BAMBOO_VK_SURFACE_BOUND generation=%u revision=%u",
                        video->vulkan_binding.generation, video->vulkan_binding.revision);

    return true;
}

static void destroy_vulkan_surface(SDL_VideoDevice *device, VkInstance instance,
                                   VkSurfaceKHR surface, const VkAllocationCallbacks *allocator) {
    struct SDL_VideoData *video = device->internal;
    if (surface != video->vulkan_surface) return;

    SDL_Vulkan_DestroySurface_Internal(device->vulkan_config.vkGetInstanceProcAddr, instance,
                                       surface, allocator);
    video->vulkan_surface = VK_NULL_HANDLE;
    __android_log_print(ANDROID_LOG_INFO, "BambooGame",
                        "BAMBOO_VK_SURFACE_DETACHED generation=%u revision=%u",
                        video->vulkan_binding.generation, video->vulkan_binding.revision);
    release_vulkan_binding(video);
}

bool bamboo_sdl_vulkan_surface_current(SDL_Window *window, unsigned *generation) {
    SDL_VideoDevice *device = SDL_GetVideoDevice();
    if (!device || device->internal->presented != window || !device->internal->vulkan_surface)
        return false;

    const BambooWindowBinding *binding = &device->internal->vulkan_binding;
    if (generation) *generation = binding->generation;

    return bamboo_window_current(binding);
}

#if BAMBOO_ANDROID_VULKAN_GAME
bool bamboo_sdl_vulkan_surface_stale(void) {
    SDL_VideoDevice *device = SDL_GetVideoDevice();
    return device && device->internal->vulkan_surface &&
           !bamboo_window_current(&device->internal->vulkan_binding);
}

bool bamboo_sdl_vulkan_revision(unsigned *revision) {
    SDL_VideoDevice *device = SDL_GetVideoDevice();
    if (!device || !device->internal->vulkan_surface ||
        !bamboo_window_current(&device->internal->vulkan_binding)) return false;

    *revision = device->internal->vulkan_binding.revision;
    return true;
}

void bamboo_sdl_release_vulkan_window(void) {
    SDL_VideoDevice *device = SDL_GetVideoDevice();
    if (device) release_vulkan_binding(device->internal);
}
#endif
#endif

static bool create_window(SDL_VideoDevice *device, SDL_Window *window, SDL_PropertiesID props) {
    (void)device;
    (void)props;
    SDL_WindowFlags graphics = SDL_WINDOW_OPENGL;
#ifdef SDL_VIDEO_VULKAN
    graphics |= SDL_WINDOW_VULKAN;
#endif
    if (!(window->flags & graphics))
        return SDL_SetError("Bamboo SDL requires a graphics API window");

    window->internal = SDL_calloc(1, sizeof(*window->internal));
    if (!window->internal) return false;
#ifdef SDL_VIDEO_VULKAN
    if ((window->flags & SDL_WINDOW_VULKAN) &&
        !create_vulkan_window(device->internal, window, props)) {
        SDL_free(window->internal);
        window->internal = NULL;
        return false;
    }
#endif
    return true;
}

static void destroy_window(SDL_VideoDevice *device, SDL_Window *window) {
    struct SDL_VideoData *video = device->internal;
    if (!window->internal) return;
    if (video->current == window) {
        bamboo_sdl_bind_pbuffer(video->context, EGL_NO_SURFACE);
        video->current = NULL;
    }

    if (video->presented == window) {
        if (video->context) glfwSetWindowUserPointer(video->context, NULL);
        video->presented = NULL;
    }
#ifdef SDL_VIDEO_VULKAN
    if (window->internal->vulkan_window) glfwDestroyWindow(window->internal->vulkan_window);
#endif
    bamboo_sdl_destroy_pbuffer(window->internal->pbuffer);
    SDL_free(window->internal);
    window->internal = NULL;
}

static void window_pixels(SDL_VideoDevice *device, SDL_Window *window, int *width, int *height) {
    (void)device;

    if ((window->flags & SDL_WINDOW_HIDDEN) || !bamboo_surface_size(width, height)) {
        *width = window->w;
        *height = window->h;
    }
}

static bool load_gl(SDL_VideoDevice *device, const char *path) {
    const char *selected = bamboo_glfw_egl_library();
    const char *library = path ? path : selected;
    const char *base = SDL_strrchr(library, '/');

    if (SDL_strcmp(base ? base + 1 : library, selected) != 0)
        return SDL_SetError("Bamboo SDL requires %s", selected);

    SDL_SharedObject *handle = SDL_LoadObject(library);
    if (!handle) return false;

    device->internal->get_proc = (BambooEglGetProcAddress)SDL_LoadFunction(handle,
                                                                           "eglGetProcAddress");

    if (!device->internal->get_proc) {
        SDL_UnloadObject(handle);
        return false;
    }

    device->gl_config.dll_handle = handle;
    SDL_strlcpy(device->gl_config.driver_path, library, sizeof(device->gl_config.driver_path));

    return true;
}

static void unload_gl(SDL_VideoDevice *device) {
    SDL_UnloadObject(device->gl_config.dll_handle);
    device->gl_config.dll_handle = NULL;
    device->internal->get_proc = NULL;
}

static SDL_FunctionPointer gl_proc(SDL_VideoDevice *device, const char *name) {
    if (glfwGetCurrentContext()) return (SDL_FunctionPointer)glfwGetProcAddress(name);
    return device->internal->get_proc ? (SDL_FunctionPointer)device->internal->get_proc(name)
       : NULL;
}

static bool make_current(SDL_VideoDevice *device, SDL_Window *window, SDL_GLContext context) {
    struct SDL_VideoData *video = device->internal;
    if (!context) {
        if (video->context && !bamboo_sdl_bind_pbuffer(video->context, EGL_NO_SURFACE))
            return SDL_SetError("Bamboo could not release the OpenGL context");

        video->current = NULL;
        return true;
    }

    if (!window || (GLFWwindow *)context != video->context)
        return SDL_SetError("Invalid Bamboo OpenGL context");

    if (window->flags & SDL_WINDOW_HIDDEN) {
        if (!window->internal->pbuffer)
            window->internal->pbuffer = bamboo_sdl_create_pbuffer(video->context, window->w,
                                                                  window->h);

        if (!window->internal->pbuffer ||
            !bamboo_sdl_bind_pbuffer(video->context, window->internal->pbuffer))
            return SDL_SetError("Bamboo could not bind an offscreen EGL surface");
    } else {
        if (video->presented && video->presented != window)
            return SDL_SetError("Bamboo supports one onscreen SDL window");

        if (!bamboo_sdl_bind_window(video->context))
            return SDL_SetError("Bamboo could not bind the Android EGL surface");

        if (!video->presented) {
            video->presented = window;
            glfwSetWindowUserPointer(video->context, window);
            int width, height;
            if (bamboo_surface_size(&width, &height)) resize(video->context, width, height);

            focus(video->context, glfwGetWindowAttrib(video->context, GLFW_FOCUSED));
        }
    }

    video->current = window;

    return true;
}

static SDL_GLContext create_context(SDL_VideoDevice *device, SDL_Window *window) {
    struct SDL_VideoData *video = device->internal;
    if (video->context || device->gl_config.share_with_current_context ||
        device->gl_config.profile_mask == SDL_GL_CONTEXT_PROFILE_ES) {
        SDL_SetError("Bamboo SDL uses one desktop OpenGL context");
        return NULL;
    }

    glfwDefaultWindowHints();
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, device->gl_config.major_version);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, device->gl_config.minor_version);

    if (device->gl_config.profile_mask == SDL_GL_CONTEXT_PROFILE_CORE)
        glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);

    glfwWindowHint(GLFW_DEPTH_BITS, device->gl_config.depth_size);
    glfwWindowHint(GLFW_STENCIL_BITS, device->gl_config.stencil_size);
    GLFWwindow *native = glfwCreateWindow(window->w, window->h, window->title, NULL, NULL);
    if (!native) {
        glfw_result();
        return NULL;
    }

    video->context = native;

    if (!make_current(device, window, (SDL_GLContext)native)) {
        glfwDestroyWindow(native);
        video->context = NULL;
        return NULL;
    }

    set_window_callbacks(native);
    glfwPollEvents();

    return (SDL_GLContext)native;
}

static bool destroy_context(SDL_VideoDevice *device, SDL_GLContext context) {
    struct SDL_VideoData *video = device->internal;
    if ((GLFWwindow *)context != video->context)
        return SDL_SetError("Invalid Bamboo OpenGL context");

    if (!make_current(device, NULL, NULL)) return false;
    for (SDL_Window *window = device->windows; window; window = window->next) {
        if (!window->internal) continue;
        bamboo_sdl_destroy_pbuffer(window->internal->pbuffer);
        window->internal->pbuffer = EGL_NO_SURFACE;
    }

    glfwDestroyWindow(video->context);
    video->context = NULL;

    return true;
}

static bool set_interval(SDL_VideoDevice *device, int interval) {
    return bamboo_sdl_set_swap_interval(device->internal->context, interval) ||
           SDL_SetError("Bamboo could not set the EGL swap interval to %d", interval);
}

static bool get_interval(SDL_VideoDevice *device, int *interval) {
    return bamboo_sdl_get_swap_interval(device->internal->context, interval) ||
           SDL_SetError("Bamboo has no confirmed EGL swap interval");
}

static bool swap_window(SDL_VideoDevice *device, SDL_Window *window) {
    struct SDL_VideoData *video = device->internal;
    const bool swapped = glfwGetCurrentContext() == video->context
        ? bamboo_sdl_swap_window(video->context)
        : bamboo_sdl_swap_pbuffer(window->internal->pbuffer);

    return swapped ||
           SDL_SetError("Bamboo could not present the SDL window");
}

static int text_input_bottom(SDL_Window *window) {
    SDL_Rect rect = window->text_input_rect;
    return rect.y >= 0 && rect.h > 0 && rect.y <= INT_MAX - rect.h ? rect.y + rect.h : -1;
}

static bool start_text_input(SDL_VideoDevice *device, SDL_Window *window, SDL_PropertiesID props) {
    (void)device;
    (void)props;

    // SDL starts text input for autofocus too. Only an editor click or the
    // explicit keyboard control may open the IME. Keep the caret anchor.
    bamboo_text_input_area(text_input_bottom(window));

    return true;
}

static bool stop_text_input(SDL_VideoDevice *device, SDL_Window *window) {
    (void)device;
    (void)window;
    bamboo_text_input_stop();
    return true;
}

static bool update_text_input_area(SDL_VideoDevice *device, SDL_Window *window) {
    (void)device;
    bamboo_text_input_area(text_input_bottom(window));
    return true;
}

static void free_device(SDL_VideoDevice *device) {
    SDL_free(device->internal);
    SDL_free(device);
}

static SDL_VideoDevice *create_device(void) {
    SDL_VideoDevice *device = SDL_calloc(1, sizeof(*device));
    if (!device) return NULL;

    device->internal = SDL_calloc(1, sizeof(*device->internal));

    if (!device->internal) {
        SDL_free(device);
        return NULL;
    }

    device->VideoInit = video_init;
    device->VideoQuit = video_quit;
    device->PumpEvents = pump_events;
    device->StartTextInput = start_text_input;
    device->StopTextInput = stop_text_input;
    device->UpdateTextInputArea = update_text_input_area;
    device->CreateSDLWindow = create_window;
    device->DestroyWindow = destroy_window;
    device->GetWindowSizeInPixels = window_pixels;
    device->GL_LoadLibrary = load_gl;
    device->GL_UnloadLibrary = unload_gl;
    device->GL_GetProcAddress = gl_proc;
    device->GL_CreateContext = create_context;
    device->GL_DestroyContext = destroy_context;
    device->GL_MakeCurrent = make_current;
    device->GL_SetSwapInterval = set_interval;
    device->GL_GetSwapInterval = get_interval;
    device->GL_SwapWindow = swap_window;
#ifdef SDL_VIDEO_VULKAN
    device->Vulkan_LoadLibrary = Android_Vulkan_LoadLibrary;
    device->Vulkan_UnloadLibrary = Android_Vulkan_UnloadLibrary;
    device->Vulkan_GetInstanceExtensions = Android_Vulkan_GetInstanceExtensions;
    device->Vulkan_CreateSurface = create_vulkan_surface;
    device->Vulkan_DestroySurface = destroy_vulkan_surface;
#endif
    device->free = free_device;

    return device;
}

VideoBootStrap PRIVATE_bootstrap = {
    "bamboo", "Bamboo Android video driver", create_device, NULL, false,
};
