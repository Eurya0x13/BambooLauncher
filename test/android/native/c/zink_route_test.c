#include "host/zink.h"
#include <assert.h>
#include <stdlib.h>
#include <string.h>

static const char *available;
static unsigned attempts;

bool bamboo_probe_zink(const BambooRendererContext *ctx, BambooDriverPlan plan,
                       BambooProbeResult *out) {
    assert(ctx->legacy && plan.first);
    const BambooVkDriver *choices[] = {plan.first, plan.fallback};
    strcpy(ctx->graphics->renderer, "test probe");

    for (unsigned i = 0; i < 2 && choices[i]; ++i) {
        ++attempts;

        if (!strcmp(available, choices[i]->id)) {
            out->driver = choices[i];
            return true;
        }
    }

    return false;
}

int main(void) {
    GraphicsInfo info = {0};
    BambooRendererContext ctx = {"files", "log", true, &info, false};
    BambooRendererSelection result;

    assert(bamboo_selected_gl() == &bamboo_default_gl);
    assert(!strcmp(bamboo_glfw_egl_library(), "libMobileGL.so"));
    const char *invalid[] = {NULL, "", "turnip", "zink-auto-system", "zink-../x", "opengl-x"};
    for (unsigned i = 0; i < sizeof(invalid) / sizeof(*invalid); ++i)
        assert(!bamboo_renderer_prepare(invalid[i], &ctx, &result));

    assert(!attempts && !bamboo_vk_driver("/tmp/driver.so"));
    assert(bamboo_renderer_prepare("opengl", &ctx, &result));
    assert(!result.probe.driver && !result.probe.failure[0]);
    assert(result.provider->present == BAMBOO_NATIVE_EGL);
    assert(!strcmp(getenv("MOBILEGL_BACKEND_TYPE"), "DirectGLES"));
    assert(!strcmp(result.provider->probe_label, "GLES"));
    assert(!strcmp(result.provider->hooks.interval, "MobileGL_SetAndroidSwapIntervalObserver"));
    const char *names[] = {"system", "turnip", "panvk"};
    const char *manual[] = {"zink-system", "zink-turnip", "zink-panvk"};
    const char *automatic[] = {NULL, "zink-auto-turnip", "zink-auto-panvk"};
    const char *libs[] = {"libvulkan.so", "libbamboo_vulkan_turnip.so",
                          "libbamboo_vulkan_panvk.so"};

    for (unsigned i = 0; i < 3; ++i) {
        available = names[i];
        attempts = 0;
        assert(bamboo_renderer_prepare(manual[i], &ctx, &result));
        assert(result.probe.driver == bamboo_vk_driver(names[i]));
        assert(result.probe.driver->bundled == (i != 0));
        assert(!strcmp(result.probe.driver->library, libs[i]));
        assert(attempts == 1 && !result.probe.failure[0]);
        assert(result.provider->present == BAMBOO_KOPPER);
        bamboo_select_gl(result.provider);
        assert(!strcmp(bamboo_glfw_egl_library(), "libEGL_bamboo_zink.so"));
        if (!i) continue;

        attempts = 0;
        assert(bamboo_renderer_prepare(automatic[i], &ctx, &result));
        assert(attempts == 2 && result.probe.failure[0] &&
               result.probe.driver == bamboo_vk_driver(names[i]));
        available = "system";
        attempts = 0;
        assert(bamboo_renderer_prepare(automatic[i], &ctx, &result));
        assert(attempts == 1 && !result.probe.failure[0] && !result.probe.driver->bundled);
    }

    available = "none";
    assert(bamboo_renderer_prepare("zink-auto-panvk", &ctx, &result));
    assert(result.probe.failure[0] && !result.probe.driver && !info.renderer[0]);
    assert(result.provider == &bamboo_default_gl);
    ctx.files = NULL;
    assert(!bamboo_renderer_prepare("zink-panvk", &ctx, &result));
    assert(!result.provider && bamboo_selected_gl()->present == BAMBOO_KOPPER);

    return 0;
}
