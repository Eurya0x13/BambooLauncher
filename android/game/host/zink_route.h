#ifndef BAMBOO_ZINK_ROUTE_H
#define BAMBOO_ZINK_ROUTE_H

#include <stdbool.h>
#include <stddef.h>
#include <string.h>

// The launch request carries a policy, never a filesystem path. Keep the
// accepted values in sync with android_vulkan::Route::wire.
typedef struct {
    const char *first;
    const char *fallback;
} BambooZinkRoute;

static inline BambooZinkRoute bamboo_zink_route(const char *name) {
    const char *system = "libvulkan.so";
    const char *turnip = "libbamboo_vulkan_turnip.so";
    const char *panvk = "libbamboo_vulkan_panvk.so";
    if (!strcmp(name, "zink-system")) return (BambooZinkRoute){system, NULL};
    if (!strcmp(name, "zink-turnip")) return (BambooZinkRoute){turnip, NULL};
    if (!strcmp(name, "zink-panvk")) return (BambooZinkRoute){panvk, NULL};
    if (!strcmp(name, "zink-auto-turnip")) return (BambooZinkRoute){system, turnip};
    if (!strcmp(name, "zink-auto-panvk")) return (BambooZinkRoute){system, panvk};
    return (BambooZinkRoute){0};
}

#endif
