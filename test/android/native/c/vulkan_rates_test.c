#include "present/vulkan_rates.h"
#include "present/display_timeline.h"
#include "present/frame_rates.h"
#include <assert.h>
#include <stdio.h>

static const int64_t tick = 8490000;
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
    puts("Vulkan cadence passed");
}
