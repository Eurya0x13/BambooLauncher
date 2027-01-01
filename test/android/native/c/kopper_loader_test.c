// SPDX-License-Identifier: MIT
// Exercise the two Vulkan resolvers without loading a platform driver or Android libraries.
#define _GNU_SOURCE
#define VK_NO_PROTOTYPES
#include "../../../../android/third_party/zink/bamboo_wsi.h"
#include <assert.h>
#include <stdio.h>

static unsigned observed, retired;
static bool expect_timing;

static VkResult observe(VkDevice device, VkQueue queue, const VkPresentInfoKHR *info,
                        PFN_vkQueuePresentKHR submit,
                        PFN_vkGetPastPresentationTimingGOOGLE timing) {
    assert(device && (timing != NULL) == expect_timing);
    observed++;
    return submit(queue, info);
}

#define bamboo_zink_present_khr observe
#define bamboo_zink_notify_swapchain_destroyed() ((void)++retired)
#include "../../../../android/third_party/zink/kopper/loader.c"

#define INSTANCE_HANDLE ((VkInstance)(uintptr_t)1)
#define GPU ((VkPhysicalDevice)(uintptr_t)2)
#define DEVICE_HANDLE ((VkDevice)(uintptr_t)3)
#define SURFACE ((VkSurfaceKHR)(uintptr_t)4)
#define QUEUE ((VkQueue)(uintptr_t)5)
#define GET_INSTANCE(name) ((PFN_vk##name)vkGetInstanceProcAddr(INSTANCE_HANDLE, "vk" #name))
#define GET_DEVICE(name) ((PFN_vk##name)vkGetDeviceProcAddr(DEVICE_HANDLE, "vk" #name))

static const char *extensions[4];
static uint32_t available, api;
static bool imageless, mailbox, no_feature_query;
static VkSurfaceCapabilitiesKHR caps;
static VkSwapchainCreateInfoKHR requested;
static VkResult present_result;
static VkSwapchainKHR recycled;
static bool replace_during_present;
static unsigned feature_queries, creates, destroys, chains, discarded, submits;
static unsigned sent_aliases, sent_timing;
static const void *features_in;

static VkResult list_extensions(VkPhysicalDevice gpu, const char *layer, uint32_t *count,
                                VkExtensionProperties *out) {
    assert(gpu == GPU);
    uint32_t size = layer ? 0 : available;
    uint32_t n = out && *count < size ? *count : size;

    for (uint32_t i = 0; out && i < n; i++) {
        out[i] = (VkExtensionProperties){.specVersion = 1};
        strcpy(out[i].extensionName, extensions[i]);
    }
    *count = n;
    return n < size ? VK_INCOMPLETE : VK_SUCCESS;
}

static void get_properties(VkPhysicalDevice gpu, VkPhysicalDeviceProperties2 *p) {
    assert(gpu == GPU && p->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2);
    p->properties.apiVersion = api;
    if (p->pNext) {
        VkPhysicalDeviceDriverProperties *driver = p->pNext;
        assert(driver->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES);
        driver->driverID = VK_DRIVER_ID_MESA_TURNIP;
    }
}

static void get_features(VkPhysicalDevice gpu, VkPhysicalDeviceFeatures2 *f) {
    assert(gpu == GPU && f->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2);
    VkPhysicalDeviceVulkan12Features *core = f->pNext;
    assert(core && core->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES);
    core->imagelessFramebuffer = imageless;
    feature_queries++;
}

static VkResult make_device(VkPhysicalDevice gpu, const VkDeviceCreateInfo *info,
                            const VkAllocationCallbacks *alloc, VkDevice *out) {
    assert(gpu == GPU && !alloc && info->pNext == features_in);
    unsigned swapchains = 0;
    creates++;
    sent_aliases = sent_timing = 0;
    for (uint32_t i = 0; i < info->enabledExtensionCount; i++) {
        const char *name = info->ppEnabledExtensionNames[i];
        if (!strcmp(name, VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME)) sent_aliases++;
        else if (!strcmp(name, VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME)) sent_timing++;
        else if (!strcmp(name, VK_KHR_SWAPCHAIN_EXTENSION_NAME)) swapchains++;
        else assert(0 && "unexpected extension");
    }
    assert(swapchains == 1);
    *out = DEVICE_HANDLE;
    return VK_SUCCESS;
}

static void drop_device(VkDevice device, const VkAllocationCallbacks *alloc) {
    assert(device == DEVICE_HANDLE && !alloc);
    destroys++;
}

static VkResult query_caps(VkPhysicalDevice gpu, VkSurfaceKHR surface,
                           VkSurfaceCapabilitiesKHR *out) {
    assert(gpu == GPU && surface == SURFACE);
    *out = caps;
    return VK_SUCCESS;
}

static VkResult query_modes(VkPhysicalDevice gpu, VkSurfaceKHR surface, uint32_t *count,
                            VkPresentModeKHR *out) {
    assert(gpu == GPU && surface == SURFACE);
    if (out) {
        assert(*count >= 2);
        out[0] = VK_PRESENT_MODE_FIFO_KHR;
        if (mailbox) out[1] = VK_PRESENT_MODE_MAILBOX_KHR;
    }
    *count = mailbox ? 2 : 1;
    return VK_SUCCESS;
}

static VkResult make_chain(VkDevice device, const VkSwapchainCreateInfoKHR *info,
                           const VkAllocationCallbacks *alloc, VkSwapchainKHR *out) {
    assert(device == DEVICE_HANDLE && !alloc);
    requested = *info;
    *out = recycled ? recycled : (VkSwapchainKHR)(uintptr_t)++chains;
    recycled = VK_NULL_HANDLE;
    return VK_SUCCESS;
}

static void drop_chain(VkDevice device, VkSwapchainKHR chain, const VkAllocationCallbacks *alloc) {
    assert(device == DEVICE_HANDLE && chain && !alloc);
    discarded++;
}

static VkResult submit(VkQueue queue, const VkPresentInfoKHR *info) {
    assert(queue == QUEUE && info->swapchainCount == 1 && *info->pSwapchains);
    submits++;
    if (replace_during_present) {
        // Simulate retirement after the driver consumed the frame but before the
        // wrapper sees its result. Reuse the handle to require a generation check.
        replace_during_present = false;
        recycled = *info->pSwapchains;
        GET_DEVICE(DestroySwapchainKHR)(DEVICE_HANDLE, recycled, NULL);
        VkSwapchainCreateInfoKHR replacement = requested;
        replacement.oldSwapchain = VK_NULL_HANDLE;
        VkSwapchainKHR next;
        assert(GET_DEVICE(CreateSwapchainKHR)(DEVICE_HANDLE, &replacement, NULL, &next)
               == VK_SUCCESS);
        assert(next == *info->pSwapchains);
    }

    return present_result;
}

static VkResult past_timings(VkDevice device, VkSwapchainKHR chain, uint32_t *count,
                             VkPastPresentationTimingGOOGLE *times) {
    assert(device == DEVICE_HANDLE && chain && !times);
    *count = 0;
    return VK_SUCCESS;
}

#define PROC(name, fn) if (!strcmp(symbol, "vk" #name)) return (PFN_vkVoidFunction)fn

static PFN_vkVoidFunction device_proc(VkDevice device, const char *symbol) {
    assert(device);
    PROC(CreateSwapchainKHR, make_chain);
    PROC(DestroySwapchainKHR, drop_chain);
    PROC(QueuePresentKHR, submit);
    PROC(DestroyDevice, drop_device);
    PROC(GetPastPresentationTimingGOOGLE, past_timings);
    return NULL;
}

static PFN_vkVoidFunction instance_proc(VkInstance instance, const char *symbol) {
    assert(instance == INSTANCE_HANDLE);
    PROC(GetDeviceProcAddr, device_proc);
    PROC(EnumerateDeviceExtensionProperties, list_extensions);
    PROC(GetPhysicalDeviceProperties2, get_properties);
    if (!no_feature_query) {
        PROC(GetPhysicalDeviceFeatures2, get_features);
    }
    PROC(GetPhysicalDeviceSurfaceCapabilitiesKHR, query_caps);
    PROC(GetPhysicalDeviceSurfacePresentModesKHR, query_modes);
    PROC(CreateDevice, make_device);
    return NULL;
}

static void reset(void) {
    assert(!vk.device);
    vk = (Loader){.instance_proc = instance_proc, .device_proc = device_proc};
    extensions[0] = VK_KHR_SWAPCHAIN_EXTENSION_NAME;
    available = 1;
    api = VK_API_VERSION_1_2;
    imageless = true;
    no_feature_query = false;
    feature_queries = creates = destroys = 0;
    features_in = NULL;
}

static VkResult open_device(bool alias, bool timing) {
    const char *names[] = {
        VK_KHR_SWAPCHAIN_EXTENSION_NAME,
        VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME,
        VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME,
    };
    VkPhysicalDeviceImagelessFramebufferFeatures feature = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGELESS_FRAMEBUFFER_FEATURES,
        .imagelessFramebuffer = VK_TRUE,
    };
    VkDeviceCreateInfo info = {
        .sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
        .pNext = alias ? &feature : NULL,
        .enabledExtensionCount = timing ? 3 : alias ? 2 : 1,
        .ppEnabledExtensionNames = names,
    };
    features_in = info.pNext;
    VkDevice device = VK_NULL_HANDLE;
    VkResult result = GET_INSTANCE(CreateDevice)(GPU, &info, NULL, &device);
    assert(result != VK_SUCCESS || device == DEVICE_HANDLE);
    assert(feature.imagelessFramebuffer && !feature.pNext);
    assert(!strcmp(names[1], VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME));
    return result;
}

static void check_extensions(void) {
    reset();
    extensions[available++] = VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME;
    PFN_vkEnumerateDeviceExtensionProperties list =
        GET_INSTANCE(EnumerateDeviceExtensionProperties);
    assert(kopper_used_loader());
    uint32_t count = 0;
    assert(list(GPU, "layer", &count, NULL) == VK_SUCCESS && !count);
    assert(list(GPU, NULL, &count, NULL) == VK_SUCCESS && count == 3);
    VkExtensionProperties props[3] = {0};
    count = 2;
    assert(list(GPU, NULL, &count, props) == VK_INCOMPLETE && count == 2);
    assert(!props[2].extensionName[0]);
    count = 3;
    assert(list(GPU, NULL, &count, props) == VK_SUCCESS && count == 3);
    assert(!strcmp(props[2].extensionName, VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME));
    assert(feature_queries == 1);
    assert(open_device(true, true) == VK_SUCCESS);
    assert(!sent_aliases && sent_timing == 1);
    GET_DEVICE(DestroyDevice)(DEVICE_HANDLE, NULL);

    reset();
    extensions[available++] = VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME;
    list = GET_INSTANCE(EnumerateDeviceExtensionProperties);
    assert(list(GPU, NULL, &count, NULL) == VK_SUCCESS && count == 2);
    assert(open_device(true, false) == VK_SUCCESS);
    assert(sent_aliases == 1 && !sent_timing);
    GET_DEVICE(DestroyDevice)(DEVICE_HANDLE, NULL);

    reset();
    imageless = false;
    list = GET_INSTANCE(EnumerateDeviceExtensionProperties);
    assert(list(GPU, NULL, &count, NULL) == VK_SUCCESS && count == 1);
    assert(feature_queries == 1);
    reset();
    api = VK_API_VERSION_1_1;
    list = GET_INSTANCE(EnumerateDeviceExtensionProperties);
    assert(list(GPU, NULL, &count, NULL) == VK_SUCCESS && count == 1);
    assert(!feature_queries);

    reset();
    no_feature_query = true;
    list = GET_INSTANCE(EnumerateDeviceExtensionProperties);
    assert(list(GPU, NULL, &count, NULL) == VK_SUCCESS && count == 1);
    assert(!feature_queries);
}

static void check_creation_order(void) {
    reset();
    vk.expected = VK_DRIVER_ID_MESA_PANVK;
    assert(open_device(false, false) == VK_ERROR_INITIALIZATION_FAILED && !creates);
    reset();
    extensions[0] = VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME;
    assert(open_device(false, false) == VK_ERROR_INITIALIZATION_FAILED && !creates);
    reset();
    vk.expected = VK_DRIVER_ID_MESA_TURNIP;
    extensions[available++] = VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME;
    assert(open_device(false, false) == VK_SUCCESS);
    assert(creates == 1 && sent_timing == 1);
    assert(GET_INSTANCE(GetDeviceProcAddr) == vkGetDeviceProcAddr);
    assert(!vkGetDeviceProcAddr(DEVICE_HANDLE, "vkMissing"));
    VkDevice foreign = (VkDevice)(uintptr_t)19;
    assert(vkGetDeviceProcAddr(foreign, "vkQueuePresentKHR") == (PFN_vkVoidFunction)submit);
    assert(open_device(false, false) == VK_ERROR_INITIALIZATION_FAILED && creates == 1);
}

static void check_presentation(void) {
    const VkSurfaceTransformFlagBitsKHR rotated = VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR;
    const VkSurfaceTransformFlagBitsKHR identity = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR;
    caps = (VkSurfaceCapabilitiesKHR){
        .currentTransform = rotated,
        .supportedTransforms = rotated | identity,
        .currentExtent = {1600, 720},
    };
    VkSwapchainCreateInfoKHR info = {
        .sType = VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR,
        .surface = SURFACE,
        .preTransform = rotated,
        .presentMode = VK_PRESENT_MODE_MAILBOX_KHR,
        .imageExtent = caps.currentExtent,
    };
    PFN_vkCreateSwapchainKHR create = GET_DEVICE(CreateSwapchainKHR);
    PFN_vkDestroySwapchainKHR destroy = GET_DEVICE(DestroySwapchainKHR);
    PFN_vkQueuePresentKHR queue = GET_DEVICE(QueuePresentKHR);
    VkSwapchainKHR old, next;
    assert(create(DEVICE_HANDLE, &info, NULL, &old) == VK_SUCCESS);
    assert(requested.preTransform == identity && requested.presentMode == VK_PRESENT_MODE_FIFO_KHR);
    assert(info.preTransform == rotated && info.presentMode == VK_PRESENT_MODE_MAILBOX_KHR);
    mailbox = true;
    info.oldSwapchain = old;
    assert(create(DEVICE_HANDLE, &info, NULL, &next) == VK_SUCCESS);
    assert(requested.presentMode == VK_PRESENT_MODE_MAILBOX_KHR);
    assert(requested.oldSwapchain == old);
    VkPresentInfoKHR frame = {
        .sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
        .swapchainCount = 1,
        .pSwapchains = &old,
    };
    present_result = VK_SUBOPTIMAL_KHR;
    expect_timing = true;
    assert(queue(QUEUE, &frame) == VK_SUBOPTIMAL_KHR && observed == 0);
    destroy(DEVICE_HANDLE, old, NULL);
    assert(!retired && discarded == 1);
    frame.pSwapchains = &next;
    assert(queue(QUEUE, &frame) == VK_SUCCESS && observed == 1);
    caps.currentExtent.width++;
    assert(queue(QUEUE, &frame) == VK_SUBOPTIMAL_KHR);
    present_result = VK_ERROR_OUT_OF_DATE_KHR;
    assert(queue(QUEUE, &frame) == VK_ERROR_OUT_OF_DATE_KHR);
    assert(submits == 4 && observed == 3);
    destroy(DEVICE_HANDLE, next, NULL);
    assert(retired == 1 && discarded == 2);
    GET_DEVICE(DestroyDevice)(DEVICE_HANDLE, NULL);
    assert(destroys == 1);

    // A second screen may lack both display timing and identity transforms.
    reset();
    expect_timing = false;
    assert(open_device(false, false) == VK_SUCCESS && !sent_timing);
    caps.supportedTransforms = rotated;
    info.oldSwapchain = VK_NULL_HANDLE;
    info.imageExtent = caps.currentExtent;
    assert(GET_DEVICE(CreateSwapchainKHR)(DEVICE_HANDLE, &info, NULL, &next) == VK_SUCCESS);
    assert(requested.preTransform == rotated);
    present_result = VK_SUBOPTIMAL_KHR;
    assert(GET_DEVICE(QueuePresentKHR)(QUEUE, &frame) == VK_SUBOPTIMAL_KHR);
    assert(observed == 4 && submits == 5);
    GET_DEVICE(DestroySwapchainKHR)(DEVICE_HANDLE, next, NULL);
    GET_DEVICE(DestroyDevice)(DEVICE_HANDLE, NULL);
    assert(retired == 2 && discarded == 3 && destroys == 1);

    reset();
    assert(open_device(false, false) == VK_SUCCESS);
    caps.supportedTransforms |= identity;
    assert(GET_DEVICE(CreateSwapchainKHR)(DEVICE_HANDLE, &info, NULL, &next) == VK_SUCCESS);
    replace_during_present = true;
    assert(GET_DEVICE(QueuePresentKHR)(QUEUE, &frame) == VK_SUBOPTIMAL_KHR);
    assert(!replace_during_present && retired == 3 && discarded == 4);
    assert(GET_DEVICE(QueuePresentKHR)(QUEUE, &frame) == VK_SUCCESS);
    assert(observed == 6 && submits == 7);
    GET_DEVICE(DestroySwapchainKHR)(DEVICE_HANDLE, next, NULL);
    GET_DEVICE(DestroyDevice)(DEVICE_HANDLE, NULL);
    assert(retired == 4 && discarded == 5 && destroys == 1);
}

int main(void) {
    check_extensions();
    check_creation_order();
    check_presentation();
    puts("Kopper loader dispatch and swapchain lifecycle passed");
    return 0;
}
