#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif
#include "renderer.h"
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if BAMBOO_ANDROID_VULKAN_GAME
#include "zink.h"
#endif

// Wire names are policy, never user-provided paths. Native Vulkan and Kopper share this list.
static const BambooVkDriver drivers[] = {
    {"system", "libvulkan.so", false},
    {"panvk", "libbamboo_vulkan_panvk.so", true},
    {"turnip", "libbamboo_vulkan_turnip.so", true},
};

const BambooVkDriver *bamboo_vk_driver(const char *id) {
    for (size_t i = 0; i < sizeof(drivers) / sizeof(*drivers); ++i)
        if (id && !strcmp(id, drivers[i].id)) return &drivers[i];
    return NULL;
}

bool bamboo_configure_mobilegl(const char *files) {
    if (!files || !*files) return false;

    char log_path[PATH_MAX];
    int length = snprintf(log_path, sizeof(log_path), "%s/mobilegl.log", files);

    if (length < 0 || length >= (int)sizeof(log_path) ||
        setenv("MOBILEGL_BACKEND_TYPE", "DirectGLES", 1) != 0 ||
        setenv("MOBILEGL_TRANSPORT", "monolith", 1) != 0 ||
        setenv("MOBILEGL_LOG_FILE_PATH", log_path, 1) != 0 ||
        unsetenv("MOBILEGL_ES_CONTEXT_IDENTITY") != 0) {
        return false;
    }

    return true;
}

static bool prepare_mobilegl(const BambooRendererContext *ctx, BambooDriverPlan plan,
                             BambooProbeResult *probe) {
    (void)plan;
    (void)probe;
    return bamboo_configure_mobilegl(ctx->files);
}

const BambooGlProvider bamboo_default_gl = {
    "opengl", "MobileGL", "GLES", BAMBOO_MOBILEGL_LIBRARY, "BAMBOO_FHOST_EGL bridge=mobilegl",
    BAMBOO_NATIVE_EGL, {
        .swap = "MobileGL_SetAndroidWindowSwapHook",
        .interval = "MobileGL_SetAndroidSwapIntervalObserver",
        .observer = "MobileGL_SetAndroidWindowSwapObserver",
        .sample = "MobileGL_SetAndroidFrameTraceSample",
    }, prepare_mobilegl
};

#if BAMBOO_ANDROID_VULKAN_GAME
static const BambooGlProvider zink = {
    "zink-", "Zink", "Zink", BAMBOO_ZINK_LIBRARY, "BAMBOO_FHOST_EGL bridge=zink",
    BAMBOO_KOPPER, {0}, bamboo_probe_zink
};
#endif

static const BambooGlProvider *const providers[] = {
    &bamboo_default_gl,
#if BAMBOO_ANDROID_VULKAN_GAME
    &zink,
#endif
};

bool bamboo_renderer_prepare(const char *wire, const BambooRendererContext *ctx,
                             BambooRendererSelection *out) {
    *out = (BambooRendererSelection){0};
    if (!wire) return false;
    for (size_t i = 0; i < sizeof(providers) / sizeof(*providers); ++i) {
        const BambooGlProvider *provider = providers[i];
        size_t prefix = strlen(provider->wire);
        if (strncmp(wire, provider->wire, prefix)) continue;

        const char *suffix = wire + prefix;
        BambooDriverPlan plan = {0};

        if (provider->present == BAMBOO_KOPPER) {
            bool automatic = !strncmp(suffix, "auto-", 5);
            const BambooVkDriver *driver = bamboo_vk_driver(suffix + (automatic ? 5 : 0));
            if (!driver || (automatic && !driver->bundled)) return false;

            plan.first = automatic ? bamboo_vk_driver("system") : driver;
            plan.fallback = automatic ? driver : NULL;
        } else if (*suffix) {
            return false;
        }

        if (!provider->prepare(ctx, plan, &out->probe)) {
            if (provider == &bamboo_default_gl) return false;

            provider = &bamboo_default_gl;
            out->probe.driver = NULL;
            *ctx->graphics = (GraphicsInfo){0};
            if (!provider->prepare(ctx, (BambooDriverPlan){0}, &out->probe)) return false;
            if (!out->probe.failure[0]) strcpy(out->probe.failure, "provider probe failed");
        } else if (out->probe.driver && out->probe.driver == plan.fallback &&
                   !out->probe.failure[0]) {
            strcpy(out->probe.failure, "system Vulkan probe failed");
        }

        out->provider = provider;

        return true;
    }

    return false;
}

static const BambooGlProvider *selected = &bamboo_default_gl;

void bamboo_select_gl(const BambooGlProvider *provider) {
    selected = provider;
}

const BambooGlProvider *bamboo_selected_gl(void) {
    return selected;
}

const char *bamboo_glfw_egl_library(void) {
    return selected->library;
}
