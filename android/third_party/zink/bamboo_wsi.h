// SPDX-License-Identifier: MIT
#ifndef BAMBOO_ZINK_WSI_H
#define BAMBOO_ZINK_WSI_H

#include <stdbool.h>
#include <vulkan/vulkan_core.h>

// Android's QueuePresentKHR can return SUBOPTIMAL on every landscape frame
// when SurfaceFlinger rotates an identity swapchain. Recreating it with the
// same parameters can't resolve that mismatch. Recheck the surface against
// the snapshot of the presented chain, even when Kopper presents asynchronously.
// https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp
static inline bool
bamboo_zink_keep_rotated_chain(VkResult result, const VkSwapchainCreateInfoKHR *info,
                               VkSurfaceTransformFlagBitsKHR initial_transform,
                               VkPhysicalDevice device, PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR query)
{
   if (result != VK_SUBOPTIMAL_KHR || info->preTransform != VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR ||
       info->preTransform == initial_transform)
      return false;

   VkSurfaceCapabilitiesKHR caps;
   return query(device, info->surface, &caps) == VK_SUCCESS &&
          caps.currentTransform == initial_transform &&
          (caps.supportedTransforms & info->preTransform) &&
          caps.currentExtent.width == info->imageExtent.width &&
          caps.currentExtent.height == info->imageExtent.height;
}

#endif
