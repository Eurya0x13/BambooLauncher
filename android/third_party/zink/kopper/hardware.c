// SPDX-License-Identifier: MIT
#include <errno.h>
#include <stddef.h>

struct hw_module_t;

// Kopper presents via Vulkan WSI. The app does not provide any gralloc HAL.
int hw_get_module(const char *id, const struct hw_module_t **module) {
    (void)id;
    if (module) *module = NULL;
    return -ENOENT;
}
