// SPDX-License-Identifier: MIT
// Private EGL entry point for the pinned Kopper fork. All other EGL symbols
// are resolved from the matching DT_NEEDED libEGL_mesa.so by the host.
#define _GNU_SOURCE
#include <EGL/egl.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

bool kopper_open_loader(const char *name);
bool kopper_used_loader(void);

static pthread_mutex_t init_lock = PTHREAD_MUTEX_INITIALIZER;

typedef struct {
    const char *key;
    const char *value;
    char *previous;
} Option;

static EGLBoolean initialize(EGLDisplay display, EGLint *major, EGLint *minor) {
    void *mesa = dlopen("libEGL_mesa.so", RTLD_NOW | RTLD_NOLOAD);
    if (!mesa) return EGL_FALSE;
    PFNEGLINITIALIZEPROC init = (PFNEGLINITIALIZEPROC)dlsym(mesa, "eglInitialize");
    dlclose(mesa);

    if (!init || init == eglInitialize || !kopper_open_loader(getenv("BAMBOO_ZINK_VULKAN")))
        return EGL_FALSE;

    // Zink consumes a dlopen reference per screen and drops it in zink_destroy_screen.
    // Give it a fresh reference both in the surfaceless probe and at the real window.
    void *self = dlopen("libEGL_bamboo_zink.so", RTLD_NOW | RTLD_NOLOAD);
    if (!self) return EGL_FALSE;
    char token[2 * sizeof(uintptr_t) + 1];
    snprintf(token, sizeof(token), "%lx", (unsigned long)self);
    Option options[] = {
        {"MESA_LOADER_DRIVER_OVERRIDE", "zink", NULL},
        {"LIBGL_KOPPER_DISABLE", "0", NULL},
        {"LIBGL_ALWAYS_SOFTWARE", "0", NULL},
        {"VULKAN_PTR", token, NULL},
    };
    size_t count = 0;
    EGLBoolean ok = EGL_FALSE;
    for (; count < sizeof(options) / sizeof(options[0]); ++count) {
        Option *opt = &options[count];
        const char *old = getenv(opt->key);
        if (old && !(opt->previous = strdup(old))) break;
        if (setenv(opt->key, opt->value, 1)) {
            free(opt->previous);
            break;
        }
    }
    if (count == sizeof(options) / sizeof(options[0])) ok = init(display, major, minor);

    while (count) {
        Option *opt = &options[--count];
        if (opt->previous) setenv(opt->key, opt->previous, 1);
        else unsetenv(opt->key);
        free(opt->previous);
    }
    if (!kopper_used_loader()) dlclose(self);
    return ok;
}

EGLBoolean eglInitialize(EGLDisplay display, EGLint *major, EGLint *minor) {
    pthread_mutex_lock(&init_lock);
    EGLBoolean result = initialize(display, major, minor);
    pthread_mutex_unlock(&init_lock);
    return result;
}

static pthread_once_t resolver_once = PTHREAD_ONCE_INIT;
static PFNEGLGETPROCADDRESSPROC resolve;

static void resolve_egl(void) {
    void *mesa = dlopen("libEGL_mesa.so", RTLD_NOW | RTLD_NOLOAD);
    if (!mesa) return;
    resolve = (PFNEGLGETPROCADDRESSPROC)dlsym(mesa, "eglGetProcAddress");
    dlclose(mesa);
}

typedef __eglMustCastToProperFunctionPointerType Proc;

Proc eglGetProcAddress(const char *name) {
    if (!name) return NULL;
    if (!strcmp(name, "eglInitialize")) return (Proc)eglInitialize;
    if (!strcmp(name, "eglCreatePbufferSurface")) return (Proc)eglCreatePbufferSurface;
    if (!strcmp(name, "eglGetProcAddress")) return (Proc)eglGetProcAddress;
    pthread_once(&resolver_once, resolve_egl);
    return resolve && resolve != eglGetProcAddress ? resolve(name) : NULL;
}

Proc glXGetProcAddress(const unsigned char *name) {
    return eglGetProcAddress((const char *)name);
}

Proc glXGetProcAddressARB(const unsigned char *name) {
    return glXGetProcAddress(name);
}

// This fork dereferences the null ANativeWindow of its pbuffer on MakeCurrent.
// Let the host use a real surfaceless context for the driver probe.
EGLSurface eglCreatePbufferSurface(EGLDisplay display, EGLConfig config, const EGLint *attrs) {
    (void)display;
    (void)config;
    (void)attrs;
    return EGL_NO_SURFACE;
}
