#ifndef BAMBOO_VULKAN_RATES_H
#define BAMBOO_VULKAN_RATES_H

#include <vulkan/vulkan_core.h>
#include "fps_pacer.h"

VkResult bamboo_vulkan_queue_present(uint64_t hud_epoch, unsigned cap, BambooFpsSlot *receipt,
    VkDevice device, VkQueue queue,
    const VkPresentInfoKHR *info, PFN_vkQueuePresentKHR present,
        PFN_vkGetPastPresentationTimingGOOGLE timing);
void bamboo_vulkan_forget_swapchain(void);

#endif
