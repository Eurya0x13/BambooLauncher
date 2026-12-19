#include "host.h"
#include "controller.h"

#define SDL_MAIN_HANDLED
#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>
#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <android/log.h>
#include <limits.h>
#include <stdio.h>

#define TAG "BambooGame"

// Exercise the installed callback with SDL's real focus state machine.
// The game may clear its grab while unfocused when opening the pause menu.
static bool check_cursor_resume(SDL_Window *window) {
    GLFWwindow *native = glfwGetCurrentContext();
    if (!native || glfwGetWindowUserPointer(native) != window) return false;

    GLFWwindowfocusfun focus = glfwSetWindowFocusCallback(native, NULL);
    if (!focus) return false;

    glfwSetWindowFocusCallback(native, focus);
    focus(native, GLFW_TRUE);

    if (!SDL_SetWindowRelativeMouseMode(window, true) ||
        glfwGetInputMode(native, GLFW_CURSOR) != GLFW_CURSOR_DISABLED) return false;

    focus(native, GLFW_FALSE);
    if (glfwGetInputMode(native, GLFW_CURSOR) != GLFW_CURSOR_NORMAL) return false;

    focus(native, GLFW_TRUE);
    if (glfwGetInputMode(native, GLFW_CURSOR) != GLFW_CURSOR_DISABLED) return false;

    focus(native, GLFW_FALSE);
    if (!SDL_SetWindowRelativeMouseMode(window, false)) return false;

    focus(native, glfwGetWindowAttrib(native, GLFW_FOCUSED));

    return glfwGetInputMode(native, GLFW_CURSOR) == GLFW_CURSOR_NORMAL;
}

int bamboo_launch(ANativeActivity *activity) {
    if (!bamboo_configure_mobilegl(activity->internalDataPath)) return 1;

    char report_path[PATH_MAX];
    int length = snprintf(report_path, sizeof(report_path), "%s/sdl3-probe.txt",
                          activity->internalDataPath);
    if (length < 0 || (size_t)length >= sizeof(report_path)) return 1;

    FILE *report = fopen(report_path, "w");
    if (!report) return 1;

    bamboo_pacing_start(activity, BAMBOO_MOBILEGL_LIBRARY);
    SDL_Window *window = NULL;
    SDL_Window *bootstrap = NULL;
    SDL_Window *hidden = NULL;
    SDL_GLContext context = NULL;
    int result = 1;

    if (!bamboo_sdl_prepare() ||
        !SDL_SetAppMetadata("Bamboo SDL3 probe", "1", "com.eurya0x13.bamboo.launcher.sdlprobe") ||
        !SDL_Init(SDL_INIT_VIDEO)) goto finish;

    if (!SDL_GL_LoadLibrary(BAMBOO_MOBILEGL_LIBRARY) ||
        !SDL_GL_GetProcAddress("glGetError") ||
        !SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 3) ||
        !SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 3) ||
        !SDL_GL_SetAttribute(SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CONTEXT_PROFILE_CORE))
        goto finish;

    bootstrap = SDL_CreateWindow("Bootstrap", 64, 48, SDL_WINDOW_OPENGL | SDL_WINDOW_HIDDEN);
    if (!bootstrap) goto finish;

    context = SDL_GL_CreateContext(bootstrap);
    if (!context) goto finish;

    const char *(*get_string)(unsigned) = (void *)SDL_GL_GetProcAddress("glGetString");
    void (*clear_color)(float, float, float, float) = (void *)SDL_GL_GetProcAddress("glClearColor");
    void (*clear)(unsigned) = (void *)SDL_GL_GetProcAddress("glClear");
    void (*read_pixels)(int, int, int, int, unsigned, unsigned,
                        void *) = (void *)SDL_GL_GetProcAddress("glReadPixels");

    if (!get_string || !clear_color || !clear || !read_pixels) goto finish;

    int width, height;
    if (!SDL_GetWindowSizeInPixels(bootstrap, &width, &height) || width != 64 || height != 48)
        goto finish;

    clear_color(1.0f, 0.0f, 0.0f, 1.0f);
    clear(0x4000);
    hidden = SDL_CreateWindow("Offscreen", 32, 24, SDL_WINDOW_OPENGL | SDL_WINDOW_HIDDEN);
    if (!hidden || !SDL_GL_MakeCurrent(hidden, context)) goto finish;

    clear_color(0.0f, 1.0f, 0.0f, 1.0f);
    clear(0x4000);
    if (!SDL_GL_MakeCurrent(bootstrap, context)) goto finish;

    unsigned char pixel[4] = {0};
    read_pixels(0, 0, 1, 1, 0x1908, 0x1401, pixel);
    if (pixel[0] < 254 || pixel[1] > 1 || pixel[2] > 1) goto finish;

    SDL_DestroyWindow(hidden);
    hidden = NULL;
    fprintf(report, "offscreen surfaces and context switching passed\n");
    fflush(report);

    window = SDL_CreateWindow("Bamboo SDL3", 640, 360, SDL_WINDOW_OPENGL);
    int interval;
    if (!window || !SDL_GL_MakeCurrent(window, context) ||
        !SDL_GL_SetSwapInterval(0) || !SDL_GL_GetSwapInterval(&interval) || interval != 0 ||
        !SDL_GL_SetSwapInterval(1) || !SDL_GL_GetSwapInterval(&interval) || interval != 1)
        goto finish;

    if (!SDL_GetWindowSizeInPixels(window, &width, &height) || width <= 0 || height <= 0)
        goto finish;

    if (!check_cursor_resume(window)) {
        fprintf(report, "SDL focus and GLFW cursor mode diverged\n");
        goto finish;
    }

    if (!SDL_SetWindowFullscreen(window, true) ||
        !(SDL_GetWindowFlags(window) & SDL_WINDOW_FULLSCREEN))
        goto finish;

    clear_color(0.0f, 0.5f, 1.0f, 1.0f);
    clear(0x4000); // GL_COLOR_BUFFER_BIT
    read_pixels(0, 0, 1, 1, 0x1908, 0x1401, pixel); // GL_RGBA, GL_UNSIGNED_BYTE

    if (pixel[0] > 1 || pixel[1] < 126 || pixel[1] > 129 || pixel[2] < 254 ||
        !SDL_GL_SwapWindow(window)) goto finish;

    fprintf(report,
        "ready driver=%s sdl=%d size=%dx%d renderer=%s intervals=0,1 fullscreen=1 pixel=%u,%u,%u\n",
        SDL_GetCurrentVideoDriver(), SDL_GetVersion(), width, height, get_string(0x1F01),
        pixel[0], pixel[1], pixel[2]);
    fflush(report);
    __android_log_print(ANDROID_LOG_INFO, TAG,
        "BAMBOO_SDL_PROBE_READY driver=%s sdl=%d size=%dx%d renderer=%s pixel=%u,%u,%u",
        SDL_GetCurrentVideoDriver(), SDL_GetVersion(), width, height, get_string(0x1F01),
        pixel[0], pixel[1], pixel[2]);
    result = 0;

    const Uint64 end = SDL_GetTicks() + 30000;
    bool open = true;

    while (open && SDL_GetTicks() < end) {
        SDL_Event event;
        while (SDL_PollEvent(&event)) {
            if (event.type == SDL_EVENT_QUIT || event.type == SDL_EVENT_WINDOW_CLOSE_REQUESTED)
                open = false;

            if (event.type == SDL_EVENT_MOUSE_BUTTON_DOWN ||
                event.type == SDL_EVENT_WINDOW_FOCUS_GAINED ||
                event.type == SDL_EVENT_WINDOW_FOCUS_LOST) {
                fprintf(report, "event type=%u\n", event.type);
                fflush(report);
                __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SDL_PROBE_EVENT type=%u",
                                    event.type);
            }
        }

        clear(0x4000);

        if (!SDL_GL_SwapWindow(window)) {
            result = 1;
            break;
        }
    }

finish:
    if (result) {
        fprintf(report, "error %s\n", SDL_GetError());
        __android_log_print(ANDROID_LOG_ERROR, TAG, "BAMBOO_SDL_PROBE_ERROR %s", SDL_GetError());
    }
    if (context) SDL_GL_DestroyContext(context);
    if (hidden) SDL_DestroyWindow(hidden);
    if (bootstrap) SDL_DestroyWindow(bootstrap);
    if (window) SDL_DestroyWindow(window);

    SDL_Quit();
    fprintf(report, "exit=%d\n", result);
    fclose(report);

    return result;
}
