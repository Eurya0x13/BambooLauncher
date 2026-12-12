#include "host/zink_route.h"
#include <assert.h>

int main(void) {
    BambooZinkRoute system = bamboo_zink_route("zink-system");
    assert(!strcmp(system.first, "libvulkan.so") && !system.fallback);
    const char *manual[] = {"zink-turnip", "zink-panvk"};
    const char *automatic[] = {"zink-auto-turnip", "zink-auto-panvk"};
    const char *libs[] = {"libbamboo_vulkan_turnip.so", "libbamboo_vulkan_panvk.so"};
    for (unsigned i = 0; i < 2; ++i) {
        BambooZinkRoute selected = bamboo_zink_route(manual[i]);
        BambooZinkRoute inherited = bamboo_zink_route(automatic[i]);
        assert(!strcmp(selected.first, libs[i]) && !selected.fallback);
        assert(!strcmp(inherited.first, system.first));
        assert(!strcmp(inherited.fallback, selected.first));
    }
    assert(!bamboo_zink_route("zink-other").first);
    assert(!bamboo_zink_route("turnip").first);
    assert(!bamboo_zink_route("opengl").first);
    return 0;
}
