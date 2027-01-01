#include "present/vulkan_rates.h"
#include "present/display_timeline.h"
#include "present/frame_rates.h"
#include <assert.h>
#include <stdio.h>

static int64_t tick = 8490000;
static int64_t now = 84900000;
static bool requested;
static VkPresentTimeGOOGLE last;
static VkResult result;
static bool empty;
static unsigned polls;
static const VkPresentInfoKHR *passthrough;

int64_t bamboo_monotonic_ns(void) {
    return now;
}

unsigned bamboo_display_revision(void) {
    return 1;
}

BambooDisplayTiming bamboo_display_timing(void) { return (BambooDisplayTiming){1,120000,120000,
    120000}; }

void bamboo_request_display_timeline(bool needed) {
    requested = needed;
}

size_t bamboo_display_slots(BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS]) {
    for (int i = 1; i <= 5; i++)
        slots[i-1] = (BambooDisplaySlot){now, now+i*tick, now+(i+1)*tick, i, 1};
    return 5;
}

void bamboo_frame_rates_record_vulkan(uint64_t epoch, const int64_t *times, unsigned count,
                                      bool incomplete) {
    (void)times;
    (void)count;
    assert(epoch && !incomplete);
}

static VkResult VKAPI_CALL present(VkQueue q, const VkPresentInfoKHR *info) {
    (void)q;

    if (passthrough) {
        assert(passthrough == info);
    } else {
        const VkPresentTimesInfoGOOGLE *next = info->pNext;
        assert(next && next->sType == VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE);
        last = next->pTimes[0];
    }

    return result;
}

static VkResult VKAPI_CALL history(VkDevice d, VkSwapchainKHR s, uint32_t *size,
                                    VkPastPresentationTimingGOOGLE *out) {
    (void)d;
    (void)s;
    polls++;
    *size = empty ? 0 : 1;
    out[0] = (VkPastPresentationTimingGOOGLE){
        .presentID = last.presentID, .actualPresentTime = now + (polls == 2 ? 3 : 2)*tick + 400000,
    };

    return VK_SUCCESS;
}

static const uint32_t device_mask = 1;
static const VkDeviceGroupPresentInfoKHR group = {
    .sType = VK_STRUCTURE_TYPE_DEVICE_GROUP_PRESENT_INFO_KHR,
    .swapchainCount = 1,
    .pDeviceMasks = &device_mask,
    .mode = VK_DEVICE_GROUP_PRESENT_MODE_LOCAL_BIT_KHR,
};
static const VkSemaphore wait_semaphore = (VkSemaphore)2;
static const VkPresentInfoKHR *submitted;
static unsigned forwards, tags, targets;

static VkResult VKAPI_CALL count_present(VkQueue queue, const VkPresentInfoKHR *info) {
    (void)queue;
    forwards++;
    assert(info->waitSemaphoreCount == 1);
    assert(info->pWaitSemaphores == &wait_semaphore);
    assert(info->swapchainCount == 1 && info->pSwapchains == submitted->pSwapchains);
    assert(info->pImageIndices == submitted->pImageIndices);

    if (info == submitted) {
        assert(info->pNext == &group);
    } else {
        const VkPresentTimesInfoGOOGLE *times = info->pNext;
        assert(times && times->sType == VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE);
        assert(times->pNext == &group && times->swapchainCount == 1);
        last = times->pTimes[0];
        tags++;
        if (last.desiredPresentTime) targets++;
    }

    return VK_SUCCESS;
}

static void check_sampling(unsigned cap, uint64_t hud, bool native) {
    VkSwapchainKHR chain = (VkSwapchainKHR)1;
    uint32_t index = 0;
    const VkPresentInfoKHR info = {
        .sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
        .pNext = &group,
        .waitSemaphoreCount = 1,
        .pWaitSemaphores = &wait_semaphore,
        .swapchainCount = 1,
        .pSwapchains = &chain,
        .pImageIndices = &index,
    };
    const bool pace = cap < 120000;
    const bool sample = hud || pace;
    submitted = &info;
    forwards = tags = targets = polls = 0;
    empty = false;
    tick = 1000000000 / 120;
    now = 1000000000;
    bamboo_vulkan_forget_swapchain();

    for (unsigned i = 0; i < 120; i++) {
        BambooFpsSlot receipt = {0};
        VkResult rc = bamboo_vulkan_queue_present(hud, cap, native ? &receipt : NULL,
                                                 NULL, NULL, &info, count_present, history);
        assert(rc == VK_SUCCESS && forwards == i + 1);
        assert(info.pNext == &group && info.pWaitSemaphores == &wait_semaphore);
        if (native) assert(requested == pace);
        if (!pace) assert(!receipt.period_ns);

        // At 90 FPS on a 120 Hz display three frames span four refresh intervals.
        now += tick * (1 + (cap == 60000 || (cap == 90000 && i % 3 == 2)));
    }

    assert(tags == (sample ? 120u : 0u));
    assert(polls == (sample ? 29u : 0u));
    assert((targets > 0) == pace);
    submitted = NULL;
}

int main(void) {
    VkSwapchainKHR chain = (VkSwapchainKHR)1;
    VkPresentInfoKHR info = {.swapchainCount = 1, .pSwapchains = &chain};
    BambooFpsSlot receipt;

    for (int i = 0; i < 8; i++, now += 2*tick) {
        bamboo_vulkan_queue_present(0, 60000, &receipt, NULL, NULL, &info, present, history);
        assert(requested && receipt.period_ns == 2*tick && receipt.deadline_ns == now + tick);
        assert((int64_t)last.desiredPresentTime == now + tick + tick/2 + (i == 7 ? 100000 : 0));
    }

    assert(polls == 1 && receipt.advance_ns == 0);

    for (int i = 0; i < 4; i++, now += 2*tick)
        bamboo_vulkan_queue_present(0, 60000, &receipt, NULL, NULL, &info, present, history);

    assert(polls == 2 && receipt.advance_ns == tick/8);
    last.desiredPresentTime = 0;
    bamboo_vulkan_queue_present(0, 90000, &receipt, NULL, NULL, &info, present, history);
    assert(requested && last.desiredPresentTime && !receipt.period_ns);
    bamboo_vulkan_forget_swapchain();
    result = VK_ERROR_OUT_OF_DATE_KHR;
    bamboo_vulkan_queue_present(0, 60000, &receipt, NULL, NULL, &info, present, history);
    assert(!receipt.period_ns && (int64_t)last.desiredPresentTime == now + tick + tick/2);
    result = VK_SUCCESS;
    passthrough = &info;
    bamboo_vulkan_queue_present(0, 60000, &receipt, NULL, NULL, &info, present, NULL);
    assert(!requested && !receipt.period_ns);
    VkPresentTimesInfoGOOGLE owned = {.sType = VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE};
    info.pNext = &owned;
    bamboo_vulkan_queue_present(1, 60000, &receipt, NULL, NULL, &info, present, history);
    assert(!requested && !receipt.period_ns);
    info.pNext = NULL;
    bamboo_vulkan_forget_swapchain();
    empty = true;
    passthrough = NULL;

    for (int i = 0; i < 35; i++, now += 2*tick)
        bamboo_vulkan_queue_present(1, 60000, &receipt, NULL, NULL, &info, present, history);

    passthrough = &info;
    bamboo_vulkan_queue_present(1, 60000, &receipt, NULL, NULL, &info, present, history);
    assert(!requested && !receipt.period_ns);

    // At panel rate only the HUD needs timing samples. Neither path should select slots.
    for (unsigned native = 0; native <= 1; native++) {
        check_sampling(60000, 0, native);
        check_sampling(90000, 0, native);
        check_sampling(120000, 0, native);
        check_sampling(144000, 0, native);
        check_sampling(120000, 1, native);
    }

    puts("Vulkan cadence passed");
}
