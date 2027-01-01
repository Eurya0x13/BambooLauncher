#include "host.h"
#include "zink.h"

#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <android/log.h>
#include <android/api-level.h>
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Probe in the game process, before GLFW or SDL has selected an EGL provider.
// No window, BufferQueue or game frame is consumed during driver selection.
static bool probe(void *lib, const char *loader, bool legacy, GraphicsInfo *info,
                  char reason[128]) {
    if (setenv("BAMBOO_ZINK_VULKAN", loader, 1)) return false;
#define RESOLVE(name) __typeof__(&egl##name) name = dlsym(lib, "egl" #name); if (!name) return false
    RESOLVE(GetError);
#if BAMBOO_PREBUILT_KOPPER
    RESOLVE(QueryString);
#else
    RESOLVE(CreatePbufferSurface);
#endif
    RESOLVE(GetDisplay);
    RESOLVE(Initialize);
    RESOLVE(BindAPI);
    RESOLVE(ChooseConfig);
    RESOLVE(CreateContext);
    RESOLVE(MakeCurrent);
    RESOLVE(GetProcAddress);
    RESOLVE(DestroySurface);
    RESOLVE(DestroyContext);
    RESOLVE(Terminate);
#undef RESOLVE
    EGLDisplay display = GetDisplay(EGL_DEFAULT_DISPLAY);
    if (!display || !Initialize(display, NULL, NULL)) {
        snprintf(reason, 128, "%s (EGL 0x%04x)", display ? "eglInitialize" : "eglGetDisplay",
                 GetError());
        return false;
    }

    const EGLint format[] = {
        EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_SURFACE_TYPE, EGL_WINDOW_BIT | EGL_PBUFFER_BIT,
        EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8, EGL_NONE,
    };

    // The LWJGL 2 compatibility layer uses separate vertex formats and bindings.
    const EGLint attrs[] = {
        EGL_CONTEXT_MAJOR_VERSION, legacy ? 4 : 3, EGL_CONTEXT_MINOR_VERSION, 3,
        EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT, EGL_NONE,
    };
    EGLConfig config;
    EGLint count;
    bool ok = false;

    if (!BindAPI(EGL_OPENGL_API)) {
        snprintf(reason, 128, "eglBindAPI (EGL 0x%04x)", GetError());
    } else if (!ChooseConfig(display, format, &config, 1, &count) || !count) {
        snprintf(reason, 128, "No matching EGLConfig (EGL 0x%04x)", GetError());
    } else {
        EGLContext context = CreateContext(display, config, EGL_NO_CONTEXT, attrs);
#if BAMBOO_PREBUILT_KOPPER
        // Mesa 25's Android Kopper assumes a non-null window even for pbuffers.
        EGLSurface surface = EGL_NO_SURFACE;
        const char *extensions = context ? QueryString(display, EGL_EXTENSIONS) : NULL;
        bool offscreen = context && extensions && strstr(extensions, "EGL_KHR_surfaceless_context");
#else
        const EGLint size[] = { EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE };
        EGLSurface surface = context ? CreatePbufferSurface(display, config, size) : EGL_NO_SURFACE;
        bool offscreen = surface != EGL_NO_SURFACE;
#endif
        if (offscreen && MakeCurrent(display, surface, surface, context)) {
            const char *(*get)(GLenum) = (void *)GetProcAddress("glGetString");
            const char *renderer = get ? get(GL_RENDERER) : NULL;
            const char *vendor = get ? get(GL_VENDOR) : NULL;
            const char *version = get ? get(GL_VERSION) : NULL;

            if (renderer && vendor && version && strcasestr(renderer, "zink")) {
                strlcpy(info->renderer, renderer, sizeof(info->renderer));
                strlcpy(info->vendor, vendor, sizeof(info->vendor));
                strlcpy(info->version, version, sizeof(info->version));
                ok = true;
            } else {
                snprintf(reason, 128, "Unexpected GL renderer: %.90s",
                         renderer ? renderer : "unknown");
            }

            MakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
        } else {
            const char *stage = !context ? "eglCreateContext" : !offscreen ? "EGL offscreen"
                : "eglMakeCurrent";
            snprintf(reason, 128, "%s OpenGL %d.3 (EGL 0x%04x)", stage, legacy ? 4 : 3, GetError());
        }

        if (surface) DestroySurface(display, surface);
        if (context) DestroyContext(display, context);
    }

    Terminate(display);

    return ok;
}

bool bamboo_probe_zink(const BambooRendererContext *ctx, BambooDriverPlan plan,
                       BambooProbeResult *out) {
#if BAMBOO_PREBUILT_KOPPER
    // The pinned pair imports LIBC_R and only supports rendering to real windows.
    if (ctx->needs_pbuffer) {
        strcpy(out->failure, "Prebuilt Kopper does not support SDL hidden-window pbuffers");
        return false;
    }
    if (android_get_device_api_level() < 30) {
        strcpy(out->failure, "Prebuilt Kopper requires Android 11");
        return false;
    }
#endif
    const BambooVkDriver *drivers[] = {plan.first, plan.fallback};
    GraphicsInfo *info = ctx->graphics;
    void *lib = dlopen(BAMBOO_ZINK_LIBRARY, RTLD_NOW | RTLD_LOCAL);

    if (!lib) __android_log_print(ANDROID_LOG_WARN, "BambooGame", "Zink: %s", dlerror());
    if (!lib) strcpy(out->failure, "Zink dlopen failed");

    FILE *log = ctx->log ? fopen(ctx->log, "a") : NULL;
    if (!lib && log) fprintf(log, "Zink dlopen failed: %s\n", BAMBOO_ZINK_LIBRARY);

    bool ok = false;
    for (int i = 0; lib && i < 2 && drivers[i] && !ok; i++) {
        char reason[128] = "EGL entry points or loader setup unavailable";
        ok = probe(lib, drivers[i]->library, ctx->legacy, info, reason);

        if (ok) out->driver = drivers[i];
        else snprintf(out->failure, sizeof(out->failure), "%s: %s", drivers[i]->id, reason);

        const char *result = ok ? info->renderer : reason;
        __android_log_print(ANDROID_LOG_INFO, "BambooGame", "Zink %s: %s",
                            drivers[i]->library, result);
        if (log) fprintf(log, "Zink %s - %s\n", drivers[i]->library, result);
    }

    if (!ok) {
        unsetenv("BAMBOO_ZINK_VULKAN");
        if (log) fprintf(log, "Zink unavailable - OpenGL fallback: MobileGL\n");
    }

    if (log) fclose(log);
    if (lib) dlclose(lib);

    return ok;
}
