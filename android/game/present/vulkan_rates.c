#include "vulkan_rates.h"
#include "frame_rates.h"

#include <stdatomic.h>

#ifdef __ANDROID__
#include <android/log.h>
#define RATES_LOG(...) __android_log_print(ANDROID_LOG_INFO, "BambooGame", __VA_ARGS__)
#else
#define RATES_LOG(...) ((void)0)
#endif

// Android's loader keeps ten tagged presents and checks timestamps at least
// five frames back. Batch reads on the swapchain's owning thread before its
// history rolls over.
enum { FIRST_POLL = 7, POLL_INTERVAL = 4, TIMING_CAPACITY = 16, EMPTY_POLL_LIMIT = 8 };

// The host has one Vulkan window. Present calls are serialized on the render
// or Kopper present queue thread; swapchain destruction may happen on another thread.
static atomic_bool swapchain_reset;
static uint32_t present_id;
static struct {
    VkSwapchainKHR swapchain;
    uint64_t epoch;
    uint32_t base_id;
    unsigned until_poll, empty_polls;
    bool game_timing;
    bool logged_unavailable, logged_empty, logged_active;
} sampling;

void bamboo_vulkan_forget_swapchain(void) {
    // A recreated swapchain can reuse the same handle value.
    atomic_store_explicit(&swapchain_reset, true, memory_order_release);
}

static bool uses_game_timing(const VkPresentInfoKHR *info) {
    for (const VkBaseInStructure *entry = info->pNext; entry; entry = entry->pNext) {
        if (entry->sType == VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE) return true;
    }
    return false;
}

static void record_present_times(VkDevice device, uint64_t hud_epoch, PFN_vkGetPastPresentationTimingGOOGLE timing) {
    VkPastPresentationTimingGOOGLE history[TIMING_CAPACITY];
    uint32_t size = TIMING_CAPACITY;
    const VkResult result = timing(device, sampling.swapchain, &size, history);
    int64_t timestamps[TIMING_CAPACITY];
    unsigned count = 0;
    if (result == VK_SUCCESS || result == VK_INCOMPLETE) {
        for (uint32_t i = 0; i < size; ++i) {
            // Exclude timing left by the previous HUD visibility epoch and
            // timestamp sentinels. Unsigned differences also handle ID wrap.
            const uint32_t offset = history[i].presentID - sampling.base_id;
            const uint64_t actual = history[i].actualPresentTime;
            if (!offset || offset > present_id - sampling.base_id || !actual || actual > INT64_MAX) continue;
            unsigned position = count++;
            while (position && timestamps[position - 1] > (int64_t)actual) {
                timestamps[position] = timestamps[position - 1];
                position--;
            }
            timestamps[position] = (int64_t)actual;
        }
    }
    sampling.empty_polls = count ? 0 : sampling.empty_polls + 1;
    if (count && !sampling.logged_active) {
        sampling.logged_active = true;
        RATES_LOG("BAMBOO_FRAME_RATES vulkan_timing=active");
    } else if (!count && sampling.empty_polls == EMPTY_POLL_LIMIT && !sampling.logged_empty) {
        sampling.logged_empty = true;
        RATES_LOG("BAMBOO_FRAME_RATES vulkan_timing=empty_history polls=%u", sampling.empty_polls);
    }
    bamboo_frame_rates_record_vulkan(hud_epoch, timestamps, count, result != VK_SUCCESS);
}

VkResult bamboo_vulkan_queue_present(uint64_t hud_epoch, VkDevice device, VkQueue queue,
        const VkPresentInfoKHR *info, PFN_vkQueuePresentKHR present, PFN_vkGetPastPresentationTimingGOOGLE timing) {
    if (!hud_epoch || info->swapchainCount != 1) return present(queue, info);

    const VkSwapchainKHR swapchain = info->pSwapchains[0];
    if (atomic_exchange_explicit(&swapchain_reset, false, memory_order_acq_rel) ||
        swapchain != sampling.swapchain || hud_epoch != sampling.epoch) {
        sampling.swapchain = swapchain;
        sampling.epoch = hud_epoch;
        sampling.base_id = present_id;
        sampling.until_poll = FIRST_POLL;
        sampling.empty_polls = 0;
        sampling.game_timing = false;
        sampling.logged_unavailable = false;
        sampling.logged_empty = false;
        sampling.logged_active = false;
    }
    if (!timing && !sampling.logged_unavailable) {
        sampling.logged_unavailable = true;
        RATES_LOG("BAMBOO_FRAME_RATES vulkan_timing=unavailable");
    }
    // Some WSI implementations advertise the extension and leave history empty.
    const bool sampling_available = timing && sampling.empty_polls < EMPTY_POLL_LIMIT;
    if (sampling_available && uses_game_timing(info)) sampling.game_timing = true;
    const bool tagged = sampling_available && !sampling.game_timing;
    const VkPresentTimeGOOGLE stamp = {.presentID = tagged ? ++present_id : 0, .desiredPresentTime = 0};
    const VkPresentTimesInfoGOOGLE times = {
        .sType = VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE,
        .pNext = info->pNext, .swapchainCount = 1, .pTimes = &stamp,
    };
    VkPresentInfoKHR timed = *info;
    timed.pNext = &times;
    const VkResult result = present(queue, tagged ? &timed : info);
    if (result == VK_SUCCESS || result == VK_SUBOPTIMAL_KHR) {
        if (tagged && --sampling.until_poll == 0) {
            sampling.until_poll = POLL_INTERVAL;
            record_present_times(device, hud_epoch, timing);
        } else {
            bamboo_frame_rates_record_vulkan(hud_epoch, NULL, 0, false);
        }
    }
    return result;
}
