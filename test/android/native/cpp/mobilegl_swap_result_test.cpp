#include "AndroidWindowSwap.h"
extern "C" {
#include "present/presenter.h"
int __android_log_print(int, const char*, const char*, ...) {
    return 0;
}
}

#include <EGL/eglext.h>
#include <cassert>
#include <initializer_list>
#include <thread>

using MobileGL::MG_Backend::AndroidWindowSwap;

// Match MobileGL's thread-local EGL error semantics, including sticky errors on success.
struct VirtualErrors {
    EGLint value = EGL_SUCCESS;
    void SetError(EGLint error) {
        if (error != EGL_SUCCESS) value = error;
    }
    EGLint ConsumeError() {
        const EGLint previous = value;
        value = EGL_SUCCESS;
        return previous;
    }
};

int main() {
    // Mesa's headless platform supplies a real EGL display and drawable on Linux.
    const EGLDisplay display = eglGetPlatformDisplay(EGL_PLATFORM_SURFACELESS_MESA,
                                                     EGL_DEFAULT_DISPLAY, nullptr);
    assert(display != EGL_NO_DISPLAY && eglInitialize(display, nullptr, nullptr));
    const EGLint config_attrs[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE,
        EGL_OPENGL_ES2_BIT, EGL_NONE};
    EGLConfig config;
    EGLint count;

    assert(eglChooseConfig(display, config_attrs, &config, 1, &count) && count == 1);
    const EGLint size[] = {EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE};
    const EGLSurface surface = eglCreatePbufferSurface(display, config, size);
    const EGLint version[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    const EGLContext context = eglCreateContext(display, config, EGL_NO_CONTEXT, version);

    assert(surface != EGL_NO_SURFACE && context != EGL_NO_CONTEXT &&
           eglMakeCurrent(display, surface, surface, context));

    const auto swap = [](EGLDisplay dpy, EGLSurface drawable) {
        return AndroidWindowSwap::attempt([&] { return eglSwapBuffers(dpy, drawable); },
                                          eglGetError);
    };
    const auto damage = reinterpret_cast<PFNEGLSWAPBUFFERSWITHDAMAGEEXTPROC>(
        eglGetProcAddress("eglSwapBuffersWithDamageEXT"));
    assert(damage);
    const auto refused_damage = [&] {
        return AndroidWindowSwap::attempt([&] { return damage(EGL_NO_DISPLAY, EGL_NO_SURFACE,
                                                              nullptr, 0); }, eglGetError);
    };
    VirtualErrors state;

    // The first attempt is refused. A successful plain fallback supersedes it.
    assert(AndroidWindowSwap::submit([&] {
        assert(refused_damage().error == EGL_BAD_DISPLAY);
        assert(swap(display, surface).ok == EGL_TRUE);
        return true;
    }, state));
    assert(state.ConsumeError() == EGL_SUCCESS);

    // Exercise the system-EGL Presenter with the same outer result GLFW supplies.
    bamboo_present_begin_frame(1, {}, {}, BAMBOO_PRESENT_EGL, "game_owns_limiter");
    const bool outer_ok = AndroidWindowSwap::submit([&] {
        assert(refused_damage().error == EGL_BAD_DISPLAY);
        assert(swap(display, EGL_NO_SURFACE).error == EGL_BAD_SURFACE);
        assert(eglGetError() == EGL_SUCCESS);

        // A trace observer or post-swap EGL cleanup can touch the native error slot.
        assert(eglSwapBuffers(EGL_NO_DISPLAY, EGL_NO_SURFACE) == EGL_FALSE);
        assert(eglGetError() == EGL_BAD_DISPLAY);
        return true; // The registry reports success after its void Present callback.
    }, state);
    const BambooSwapResult result = bamboo_present_end_frame(outer_ok, state.ConsumeError());
    assert(result.status == BAMBOO_SWAP_ERROR && result.error == EGL_BAD_SURFACE && !result.paced);

    // Keep a driver failure visible even when it supplied no error code.
    for (const EGLint driver_error : {EGL_BAD_NATIVE_WINDOW, EGL_CONTEXT_LOST, EGL_SUCCESS}) {
        state.SetError(EGL_BAD_PARAMETER);
        assert(!AndroidWindowSwap::submit([&] {
            AndroidWindowSwap::attempt([] { return EGL_FALSE; }, [&] { return driver_error; });
            return true;
        }, state));
        assert(state.ConsumeError() == driver_error);
    }

    // Other threads and nested virtual swaps have independent results.
    assert(AndroidWindowSwap::submit([&] {
        std::thread other([&] { swap(EGL_NO_DISPLAY, EGL_NO_SURFACE); });
        other.join();
        VirtualErrors nested;
        assert(!AndroidWindowSwap::submit([&] {
            swap(EGL_NO_DISPLAY, EGL_NO_SURFACE);
            return true;
        }, nested));
        assert(nested.ConsumeError() == EGL_BAD_DISPLAY);

        return true;
    }, state));
    assert(state.ConsumeError() == EGL_SUCCESS);
    assert(!AndroidWindowSwap::submit([] { return false; }, state));
    assert(state.ConsumeError() == EGL_BAD_SURFACE);

    assert(eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT));
    assert(eglDestroyContext(display, context) && eglDestroySurface(display, surface));
    assert(eglTerminate(display));
}
