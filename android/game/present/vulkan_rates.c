#include "vulkan_rates.h"
#include "frame_rates.h"
#include "display_timeline.h"

#include <stdatomic.h>
#include <string.h>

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

#if BAMBOO_ANDROID_DEADLINE_PACING
static struct {
    BambooFrameSchedule plan;
    int64_t phase_ns, advance_ns;
    struct { uint32_t id; int64_t target; } history[TIMING_CAPACITY];
} cadence;

static void correct_phase(uint32_t id, int64_t actual) {
    const unsigned i = id % TIMING_CAPACITY;
    const int64_t panel = cadence.plan.panel_ns;
    if (!panel || cadence.history[i].id != id || !cadence.history[i].target) return;

    // A delayed receipt can describe a missed refresh. Only feed sub-period
    // error back into the threshold, never shift the grid by a whole refresh.
    const int64_t delta = actual - cadence.history[i].target;
    const int64_t error = delta % panel;

    // Move the next draw earlier when the buffer missed its slot. Relax
    // gradually on clean presents, independently of the timestamp phase.
    if (delta > panel / 2) {
        cadence.advance_ns += panel / 8;
        if (cadence.advance_ns > panel / 2) cadence.advance_ns = panel / 2;
    } else {
        cadence.advance_ns -= panel / 128;
        if (cadence.advance_ns < 0) cadence.advance_ns = 0;
    }

    cadence.history[i].target = 0;

    if (error >= -panel / 4 && error <= panel / 4)
        cadence.phase_ns += (error - cadence.phase_ns) / 4;
}

static int64_t choose_time(unsigned cap, BambooDisplayTiming mode) {
    BambooFrameSchedule *plan = &cadence.plan;
    if ((plan->revision || plan->target_millihz) &&
        (plan->revision != mode.revision || plan->target_millihz != cap))
        memset(&cadence, 0, sizeof(cadence));

    if (!cap) return 0;

    BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS];
    const size_t count = bamboo_display_slots(slots);

    // The schedule is cleared on every swapchain retirement, including handle reuse.
    const BambooFrameSurface surface = {1, 1};

    if (bamboo_frame_schedule_choose(plan, surface, mode, 1, cap, bamboo_monotonic_ns(),
            1000000, NULL, slots, count) != BAMBOO_PLAN_SELECTED ||
        bamboo_frame_schedule_verify(plan, surface, bamboo_display_revision(),
            bamboo_monotonic_ns(), NULL) != BAMBOO_PLAN_VERIFIED) return 0;

    return plan->slot.present_ns - plan->panel_ns / 2 + cadence.phase_ns;
}
#endif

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

static void record_present_times(VkDevice device, uint64_t hud_epoch,
                                 PFN_vkGetPastPresentationTimingGOOGLE timing) {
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

            if (!offset || offset > present_id - sampling.base_id || !actual || actual > INT64_MAX)
                continue;
#if BAMBOO_ANDROID_DEADLINE_PACING
            correct_phase(history[i].presentID, (int64_t)actual);
#endif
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

    if (hud_epoch)
        bamboo_frame_rates_record_vulkan(hud_epoch, timestamps, count, result != VK_SUCCESS);
}

VkResult bamboo_vulkan_queue_present(uint64_t hud_epoch, unsigned cap, BambooFpsSlot *receipt,
        VkDevice device, VkQueue queue,
        const VkPresentInfoKHR *info, PFN_vkQueuePresentKHR present,
            PFN_vkGetPastPresentationTimingGOOGLE timing) {
    if (receipt) *receipt = (BambooFpsSlot){0};
    // Without a HUD or a selectable lower cadence there is no consumer of
    // present IDs. Leave the application's pNext and timing history untouched.
#if BAMBOO_ANDROID_DEADLINE_PACING
    BambooDisplayTiming mode = {0};
    if (cap && timing && info->swapchainCount == 1) mode = bamboo_display_timing();
    const bool pace = cap && mode.effective_millihz > 500 &&
        cap < (unsigned)mode.effective_millihz - 500;
#else
    (void)cap;
    const bool pace = false;
#endif
    if (info->swapchainCount != 1 || (!hud_epoch && !pace)) {
#if BAMBOO_ANDROID_DEADLINE_PACING
        if (receipt) bamboo_request_display_timeline(false);
#endif
        bamboo_vulkan_forget_swapchain();
        return present(queue, info);
    }

    const VkSwapchainKHR swapchain = info->pSwapchains[0];
    if (atomic_exchange_explicit(&swapchain_reset, false, memory_order_acq_rel) ||
        swapchain != sampling.swapchain || hud_epoch != sampling.epoch) {
#if BAMBOO_ANDROID_DEADLINE_PACING
        memset(&cadence, 0, sizeof(cadence));
#endif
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
    int64_t desired = 0;
#if BAMBOO_ANDROID_DEADLINE_PACING
    // Kopper shares the GL controller's subscription.
    if (receipt) bamboo_request_display_timeline(tagged && pace);
    desired = choose_time(tagged && pace ? cap : 0, mode);
#endif
    const VkPresentTimeGOOGLE stamp = {.presentID = tagged ? ++present_id : 0,
        .desiredPresentTime = desired};
    const VkPresentTimesInfoGOOGLE times = {
        .sType = VK_STRUCTURE_TYPE_PRESENT_TIMES_INFO_GOOGLE,
        .pNext = info->pNext, .swapchainCount = 1, .pTimes = &stamp,
    };
    VkPresentInfoKHR timed = *info;

    timed.pNext = &times;
    const VkResult result = present(queue, tagged ? &timed : info);
    const bool ok = result == VK_SUCCESS || result == VK_SUBOPTIMAL_KHR;
#if BAMBOO_ANDROID_DEADLINE_PACING
    BambooFrameSchedule *plan = &cadence.plan;
    bamboo_frame_schedule_finish(plan, ok && desired > 0);
    if (ok && desired > 0) {
        const unsigned i = stamp.presentID % TIMING_CAPACITY;
        cadence.history[i].id = stamp.presentID;
        cadence.history[i].target = plan->slot.present_ns;

        if (receipt && plan->vblanks >= 2) *receipt = (BambooFpsSlot){
            .deadline_ns = plan->cutoff_ns, .period_ns = plan->period_ns,
            .advance_ns = cadence.advance_ns,
            .revision = plan->revision, .cap_millihz = cap,
        };
    }
#endif
    if (ok) {
        if (tagged && --sampling.until_poll == 0) {
            sampling.until_poll = POLL_INTERVAL;
            record_present_times(device, hud_epoch, timing);
        } else if (hud_epoch) {
            bamboo_frame_rates_record_vulkan(hud_epoch, NULL, 0, false);
        }
    }

    return result;
}
