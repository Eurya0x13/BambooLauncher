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

typedef SDL_FunctionPointer (EGLAPIENTRYP BambooEglGetProcAddress)(const char *name);

struct SDL_WindowData {
    EGLSurface pbuffer;
    double mouse_x, mouse_y;
    bool mouse_position_known;
};

struct SDL_VideoData {
    GLFWwindow *context;
    SDL_Window *presented;
    SDL_Window *current;
    BambooEglGetProcAddress get_proc;
};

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
    if (key >= GLFW_KEY_A && key <= GLFW_KEY_Z) code = SDL_SCANCODE_A + key - GLFW_KEY_A;
    else if (key >= GLFW_KEY_1 && key <= GLFW_KEY_9) code = SDL_SCANCODE_1 + key - GLFW_KEY_1;
    else if (key >= GLFW_KEY_F1 && key <= GLFW_KEY_F12) code = SDL_SCANCODE_F1 + key - GLFW_KEY_F1;
    else if (key == GLFW_KEY_0) code = SDL_SCANCODE_0;
    else if (key == GLFW_KEY_ESCAPE) code = SDL_SCANCODE_ESCAPE;
    else if (key == GLFW_KEY_SPACE) code = SDL_SCANCODE_SPACE;
    else if (key == GLFW_KEY_ENTER) code = SDL_SCANCODE_RETURN;
    else if (key == GLFW_KEY_LEFT_SHIFT) code = SDL_SCANCODE_LSHIFT;
    if (code != SDL_SCANCODE_UNKNOWN)
        SDL_SendKeyboardKey(0, SDL_GLOBAL_KEYBOARD_ID, scan, code, action != GLFW_RELEASE);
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

static bool relative_mouse(bool enabled) {
    SDL_Window *window = SDL_GetMouseFocus();
    struct SDL_VideoData *video = SDL_GetVideoDevice()->internal;
    if (!window || window != video->presented || !video->context) return true;
    window->internal->mouse_position_known = false;
    glfwSetInputMode(video->context, GLFW_CURSOR, enabled ? GLFW_CURSOR_DISABLED : GLFW_CURSOR_NORMAL);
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
}

static void pump_events(SDL_VideoDevice *device) {
    (void)device;
    glfwPollEvents();
}

static bool create_window(SDL_VideoDevice *device, SDL_Window *window, SDL_PropertiesID props) {
    (void)device;
    (void)props;
    if (!(window->flags & SDL_WINDOW_OPENGL))
        return SDL_SetError("Bamboo SDL requires an OpenGL window");
    window->internal = SDL_calloc(1, sizeof(*window->internal));
    return window->internal != NULL;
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
    const char *library = path ? path : BAMBOO_MOBILEGL_LIBRARY;
    const char *base = SDL_strrchr(library, '/');
    if (SDL_strcmp(base ? base + 1 : library, BAMBOO_MOBILEGL_LIBRARY) != 0)
        return SDL_SetError("Bamboo SDL requires %s", BAMBOO_MOBILEGL_LIBRARY);
    SDL_SharedObject *handle = SDL_LoadObject(library);
    if (!handle) return false;
    device->internal->get_proc = (BambooEglGetProcAddress)SDL_LoadFunction(handle, "eglGetProcAddress");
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
    return device->internal->get_proc ? (SDL_FunctionPointer)device->internal->get_proc(name) : NULL;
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
            window->internal->pbuffer = bamboo_sdl_create_pbuffer(video->context, window->w, window->h);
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
    glfwSetWindowSizeCallback(native, resize);
    glfwSetWindowFocusCallback(native, focus);
    glfwSetWindowCloseCallback(native, close_window);
    glfwSetKeyCallback(native, keyboard);
    glfwSetCursorPosCallback(native, cursor);
    glfwSetMouseButtonCallback(native, mouse_button);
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
        ? bamboo_sdl_swap_window(video->context) : bamboo_sdl_swap_pbuffer(window->internal->pbuffer);
    return swapped ||
           SDL_SetError("Bamboo could not present the SDL window");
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
    device->free = free_device;
    return device;
}

VideoBootStrap PRIVATE_bootstrap = {
    "bamboo", "Bamboo Android video driver", create_device, NULL, false,
};
