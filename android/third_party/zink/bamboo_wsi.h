// SPDX-License-Identifier: MIT
#ifndef BAMBOO_ZINK_WSI_H
#define BAMBOO_ZINK_WSI_H

#include <stdbool.h>
#include <stddef.h>
#include <vulkan/vulkan_core.h>
#ifdef __ANDROID__
#include <dlfcn.h>
#include <pthread.h>
#endif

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

typedef VkResult (*BambooZinkPresentFn)(VkDevice device, VkQueue queue, const VkPresentInfoKHR *info,
                                        PFN_vkQueuePresentKHR present,
                                        PFN_vkGetPastPresentationTimingGOOGLE timing);
typedef void (*BambooZinkSwapchainDestroyedFn)(void);

#ifdef __ANDROID__
static pthread_once_t bamboo_zink_hooks_once = PTHREAD_ONCE_INIT;
static BambooZinkPresentFn bamboo_zink_present_hook;
static BambooZinkSwapchainDestroyedFn bamboo_zink_destroy_hook;

static void
bamboo_zink_resolve_hooks(void)
{
   void *host = dlopen("libbamboo_game.so", RTLD_NOW | RTLD_NOLOAD);
   if (!host)
      return;
   bamboo_zink_present_hook = (BambooZinkPresentFn)dlsym(host, "bamboo_zink_queue_present");
   bamboo_zink_destroy_hook = (BambooZinkSwapchainDestroyedFn)dlsym(host, "bamboo_zink_swapchain_destroyed");
}
#endif

static inline VkResult
bamboo_zink_present_khr(VkDevice device, VkQueue queue, const VkPresentInfoKHR *info,
                        PFN_vkQueuePresentKHR present, PFN_vkGetPastPresentationTimingGOOGLE timing)
{
#ifdef __ANDROID__
   pthread_once(&bamboo_zink_hooks_once, bamboo_zink_resolve_hooks);
   if (bamboo_zink_present_hook)
      return bamboo_zink_present_hook(device, queue, info, present, timing);
#else
   (void)device;
   (void)timing;
#endif
   return present(queue, info);
}

static inline void
bamboo_zink_notify_swapchain_destroyed(void)
{
#ifdef __ANDROID__
   pthread_once(&bamboo_zink_hooks_once, bamboo_zink_resolve_hooks);
   if (bamboo_zink_destroy_hook)
      bamboo_zink_destroy_hook();
#endif
}

#endif
