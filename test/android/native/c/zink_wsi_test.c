#include "bamboo_wsi.h"
#include <assert.h>

static unsigned queries;
static VkResult status = VK_SUCCESS;
static VkSurfaceCapabilitiesKHR caps = {
    .currentExtent = {1600, 720},
        .currentTransform = VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR,.supportedTransforms =
        VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR | VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR,
};

static VKAPI_ATTR VkResult VKAPI_CALL query(VkPhysicalDevice device, VkSurfaceKHR surface,
                                            VkSurfaceCapabilitiesKHR *out) {
    (void)device;
    (void)surface;
    ++queries;
    *out = caps;

    return status;
}

int main(void) {
    VkSwapchainCreateInfoKHR info = {
        .imageExtent = caps.currentExtent,
        .preTransform = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
    };
    const VkSurfaceTransformFlagBitsKHR initial = caps.currentTransform;
    assert(!bamboo_zink_keep_rotated_chain(VK_SUCCESS, &info, initial, NULL, query));
    assert(!bamboo_zink_keep_rotated_chain(VK_ERROR_OUT_OF_DATE_KHR, &info, initial, NULL, query));
    assert(!bamboo_zink_keep_rotated_chain(VK_ERROR_SURFACE_LOST_KHR, &info, initial, NULL, query));
    assert(!bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, info.preTransform, NULL,
                                           query));
    assert(queries == 0);

    for (unsigned i = 0; i < 120; ++i)
        assert(bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, initial, NULL, query));

    caps.currentExtent.width++;
    assert(!bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, initial, NULL, query));
    caps.currentExtent = info.imageExtent;
    caps.currentExtent.height++;
    assert(!bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, initial, NULL, query));
    caps.currentExtent = info.imageExtent;
    caps.currentTransform = VK_SURFACE_TRANSFORM_ROTATE_270_BIT_KHR;
    assert(!bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, initial, NULL, query));
    caps.currentTransform = initial;
    caps.supportedTransforms = initial;
    assert(!bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, initial, NULL, query));
    caps.supportedTransforms |= info.preTransform;
    status = VK_ERROR_SURFACE_LOST_KHR;
    assert(!bamboo_zink_keep_rotated_chain(VK_SUBOPTIMAL_KHR, &info, initial, NULL, query));

    return 0;
}
