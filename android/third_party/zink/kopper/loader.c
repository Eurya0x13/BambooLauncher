// SPDX-License-Identifier: MIT
// The pinned Zink screen uses its private VULKAN_PTR handle for both resolvers.
// This adapter never installs global Vulkan hooks or owns a BufferQueue.
#define _GNU_SOURCE
#define VK_NO_PROTOTYPES
#include "../bamboo_wsi.h"
#include <dlfcn.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    void *library;
    VkDriverId expected;
    PFN_vkGetInstanceProcAddr instance_proc;
    PFN_vkGetDeviceProcAddr device_proc;
    PFN_vkEnumerateDeviceExtensionProperties enumerate;
    PFN_vkGetPhysicalDeviceProperties2 properties;
    PFN_vkGetPhysicalDeviceFeatures2 features;
    PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR capabilities;
    PFN_vkGetPhysicalDeviceSurfacePresentModesKHR modes;
    PFN_vkCreateDevice create_device;
    PFN_vkDestroyDevice destroy_device;
    PFN_vkCreateSwapchainKHR create_chain;
    PFN_vkDestroySwapchainKHR destroy_chain;
    PFN_vkQueuePresentKHR present;
    PFN_vkGetPastPresentationTimingGOOGLE timing;
    VkDevice device;
    VkPhysicalDevice gpu;
    VkPhysicalDevice active_gpu;
    bool core_imageless;
    bool display_timing;
    bool has_driver_id;
    bool has_swapchain;
} Loader;

// Bamboo chooses one driver before exposing GL objects. The probe's screen
// is destroyed before the window screen, which owns one logical device.
static Loader vk;
static _Thread_local bool used;
typedef struct {
    VkSwapchainKHR handle;
    VkSwapchainCreateInfoKHR info;
    VkSurfaceTransformFlagBitsKHR initial_transform;
    uint64_t generation;
} Chain;

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static Chain current;

bool kopper_used_loader(void) {
    return used;
}

#define INSTANCE(name) ((PFN_vk##name)vk.instance_proc(instance, "vk" #name))
#define DEVICE(name) ((PFN_vk##name)vk.device_proc(vk.device, "vk" #name))

static bool extension(const VkExtensionProperties *list, uint32_t count, const char *name) {
    for (uint32_t i = 0; i < count; i++)
        if (!strcmp(list[i].extensionName, name)) return true;
    return false;
}

static bool inspect_gpu(VkPhysicalDevice gpu) {
    uint32_t n = 0;
    if (!vk.enumerate || vk.enumerate(gpu, NULL, &n, NULL) != VK_SUCCESS || !n) return false;
    VkExtensionProperties *props = calloc(n, sizeof(*props));
    if (!props) return false;
    if (vk.enumerate(gpu, NULL, &n, props) != VK_SUCCESS) {
        free(props);
        return false;
    }
    vk.display_timing = extension(props, n, VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME);
    vk.has_swapchain = extension(props, n, VK_KHR_SWAPCHAIN_EXTENSION_NAME);
    vk.has_driver_id = extension(props, n, VK_KHR_DRIVER_PROPERTIES_EXTENSION_NAME);
    bool imageless = extension(props, n, VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME);
    free(props);

    // Mesa 25 requires the extension spelling even when Vulkan 1.2 provides
    // the feature in core. Expose the alias only if this GPU really implements it.
    vk.core_imageless = false;
    if (!imageless && vk.features && vk.properties) {
        VkPhysicalDeviceProperties2 p = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2};
        vk.properties(gpu, &p);
        if (p.properties.apiVersion >= VK_API_VERSION_1_2) {
            VkPhysicalDeviceVulkan12Features core = {
                .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES,
            };
            VkPhysicalDeviceFeatures2 f = {
                .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &core,
            };
            vk.features(gpu, &f);
            vk.core_imageless = core.imagelessFramebuffer;
        }
    }
    vk.gpu = gpu;
    return true;
}

static VkResult enumerate(VkPhysicalDevice gpu, const char *layer, uint32_t *count,
                          VkExtensionProperties *props) {
    if (layer || (vk.gpu != gpu && !inspect_gpu(gpu)) || !vk.core_imageless)
        return vk.enumerate(gpu, layer, count, props);

    uint32_t capacity = props ? *count : 0;
    VkResult result = vk.enumerate(gpu, NULL, count, props);
    if (result != VK_SUCCESS) return result;
    if (props) {
        if (*count >= capacity) return VK_INCOMPLETE;
        props[*count] = (VkExtensionProperties){
            VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME, VK_KHR_IMAGELESS_FRAMEBUFFER_SPEC_VERSION
        };
    }
    ++*count;
    return VK_SUCCESS;
}

static bool matches_driver(VkPhysicalDevice gpu) {
    if (!vk.expected) return true;
    if (!vk.properties) return false;
    VkPhysicalDeviceProperties2 p = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2};
    vk.properties(gpu, &p);
    if (p.properties.apiVersion < VK_API_VERSION_1_2 && !vk.has_driver_id) return false;

    VkPhysicalDeviceDriverProperties driver = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES,
    };
    p.pNext = &driver;
    vk.properties(gpu, &p);
    return driver.driverID == vk.expected;
}

static VkResult create_device(VkPhysicalDevice gpu, const VkDeviceCreateInfo *info,
                              const VkAllocationCallbacks *alloc, VkDevice *device) {
    if (vk.device || (vk.gpu != gpu && !inspect_gpu(gpu)) ||
        !vk.has_swapchain || !matches_driver(gpu)) return VK_ERROR_INITIALIZATION_FAILED;

    const char **names = calloc((size_t)info->enabledExtensionCount + 1, sizeof(*names));
    if (!names) return VK_ERROR_OUT_OF_HOST_MEMORY;
    VkDeviceCreateInfo copy = *info;
    copy.ppEnabledExtensionNames = names;
    copy.enabledExtensionCount = 0;
    bool timing = false;
    for (uint32_t i = 0; i < info->enabledExtensionCount; i++) {
        const char *name = info->ppEnabledExtensionNames[i];
        if (vk.core_imageless && !strcmp(name, VK_KHR_IMAGELESS_FRAMEBUFFER_EXTENSION_NAME))
            continue;
        if (!strcmp(name, VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME)) timing = true;
        names[copy.enabledExtensionCount++] = name;
    }
    if (vk.display_timing && !timing)
        names[copy.enabledExtensionCount++] = VK_GOOGLE_DISPLAY_TIMING_EXTENSION_NAME;

    VkResult result = vk.create_device(gpu, &copy, alloc, device);
    free(names);
    if (result != VK_SUCCESS) return result;
    vk.device = *device;
    vk.active_gpu = gpu;
    vk.present = DEVICE(QueuePresentKHR);
    vk.timing = vk.display_timing ? DEVICE(GetPastPresentationTimingGOOGLE) : NULL;
    vk.create_chain = DEVICE(CreateSwapchainKHR);
    vk.destroy_chain = DEVICE(DestroySwapchainKHR);
    vk.destroy_device = DEVICE(DestroyDevice);
    return result;
}

static void destroy_device(VkDevice device, const VkAllocationCallbacks *alloc) {
    vk.destroy_device(device, alloc);
    vk.device = VK_NULL_HANDLE;
    vk.gpu = VK_NULL_HANDLE;
    vk.active_gpu = VK_NULL_HANDLE;
    current.handle = VK_NULL_HANDLE;
}

static VkResult create_chain(VkDevice device, const VkSwapchainCreateInfoKHR *info,
                             const VkAllocationCallbacks *alloc, VkSwapchainKHR *chain) {
    VkSwapchainCreateInfoKHR copy = *info;
    VkSurfaceCapabilitiesKHR caps = {0};
    if (vk.capabilities && vk.capabilities(vk.active_gpu, info->surface, &caps) == VK_SUCCESS &&
        (caps.supportedTransforms & VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR))
        copy.preTransform = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR;

    // This fork chooses MAILBOX for interval zero even on FIFO-only surfaces.
    if (info->presentMode == VK_PRESENT_MODE_MAILBOX_KHR && vk.modes) {
        VkPresentModeKHR modes[16];
        uint32_t count = 16;
        if (vk.modes(vk.active_gpu, info->surface, &count, modes) == VK_SUCCESS) {
            copy.presentMode = VK_PRESENT_MODE_FIFO_KHR;
            for (uint32_t i = 0; i < count; ++i)
                if (modes[i] == VK_PRESENT_MODE_MAILBOX_KHR) copy.presentMode = modes[i];
        }
    }
    VkResult result = vk.create_chain(device, &copy, alloc, chain);
    if (result == VK_SUCCESS) {
        pthread_mutex_lock(&lock);
        current.info = (VkSwapchainCreateInfoKHR){
            .surface = info->surface, .imageExtent = info->imageExtent,
            .preTransform = copy.preTransform,
        };
        current.initial_transform = caps.currentTransform;
        current.handle = *chain;
        current.generation++;
        pthread_mutex_unlock(&lock);
    }
    return result;
}

static void destroy_chain(VkDevice device, VkSwapchainKHR chain,
                          const VkAllocationCallbacks *alloc) {
    pthread_mutex_lock(&lock);
    if (chain && current.handle == chain) {
        current.handle = VK_NULL_HANDLE;
        bamboo_zink_notify_swapchain_destroyed();
    }
    pthread_mutex_unlock(&lock);
    vk.destroy_chain(device, chain, alloc);
}

static VkResult present(VkQueue queue, const VkPresentInfoKHR *info) {
    // Kopper may replace the chain while its queue thread is inside the driver.
    // Never hold the lock across a driver call or consult a different generation.
    pthread_mutex_lock(&lock);
    Chain chain = current;
    pthread_mutex_unlock(&lock);
    if (info->swapchainCount != 1 || *info->pSwapchains != chain.handle)
        return vk.present(queue, info);

    VkResult result = bamboo_zink_present_khr(vk.device, queue, info, vk.present, vk.timing);
    if (result != VK_SUBOPTIMAL_KHR || !chain.initial_transform || !vk.capabilities)
        return result;
    pthread_mutex_lock(&lock);
    bool active = chain.handle == current.handle && chain.generation == current.generation;
    pthread_mutex_unlock(&lock);
    if (active && bamboo_zink_keep_rotated_chain(result, &chain.info, chain.initial_transform,
                                                 vk.active_gpu, vk.capabilities)) return VK_SUCCESS;
    return result;
}

PFN_vkVoidFunction vkGetDeviceProcAddr(VkDevice device, const char *name) {
    PFN_vkVoidFunction original = vk.device_proc(device, name);
    if (!original || device != vk.device) return original;
    if (!strcmp(name, "vkQueuePresentKHR")) return (PFN_vkVoidFunction)present;
    if (!strcmp(name, "vkCreateSwapchainKHR")) return (PFN_vkVoidFunction)create_chain;
    if (!strcmp(name, "vkDestroySwapchainKHR")) return (PFN_vkVoidFunction)destroy_chain;
    if (!strcmp(name, "vkDestroyDevice")) return (PFN_vkVoidFunction)destroy_device;
    return original;
}

PFN_vkVoidFunction vkGetInstanceProcAddr(VkInstance instance, const char *name) {
    used = true;
    PFN_vkVoidFunction original = vk.instance_proc(instance, name);
    if (!original || !instance) return original;
    if (!strcmp(name, "vkGetDeviceProcAddr")) return (PFN_vkVoidFunction)vkGetDeviceProcAddr;
    if (!strcmp(name, "vkEnumerateDeviceExtensionProperties") || !strcmp(name, "vkCreateDevice")) {
        vk.enumerate = INSTANCE(EnumerateDeviceExtensionProperties);
        vk.features = INSTANCE(GetPhysicalDeviceFeatures2);
        vk.properties = INSTANCE(GetPhysicalDeviceProperties2);
        vk.capabilities = INSTANCE(GetPhysicalDeviceSurfaceCapabilitiesKHR);
        vk.modes = INSTANCE(GetPhysicalDeviceSurfacePresentModesKHR);
        vk.create_device = INSTANCE(CreateDevice);
        if (!strcmp(name, "vkCreateDevice")) return (PFN_vkVoidFunction)create_device;
        return (PFN_vkVoidFunction)enumerate;
    }
    return original;
}

bool kopper_open_loader(const char *name) {
    used = false;
    VkDriverId expected = 0;
    if (!name) return false;
    if (!strcmp(name, "libbamboo_vulkan_turnip.so")) expected = VK_DRIVER_ID_MESA_TURNIP;
    else if (!strcmp(name, "libbamboo_vulkan_panvk.so")) expected = VK_DRIVER_ID_MESA_PANVK;
    else if (strcmp(name, "libvulkan.so")) return false;
    if (vk.library && vk.expected == expected) return true;
    if (vk.device) return false;

    void *lib = dlopen(name, RTLD_NOW | RTLD_LOCAL);
    if (!lib) return false;
    PFN_vkGetInstanceProcAddr get = (PFN_vkGetInstanceProcAddr)dlsym(lib, "vkGetInstanceProcAddr");
    PFN_vkGetDeviceProcAddr gd = (PFN_vkGetDeviceProcAddr)dlsym(lib, "vkGetDeviceProcAddr");
    if (!get || !gd || !get(NULL, "vkCreateInstance")) {
        dlclose(lib);
        return false;
    }
    if (vk.library) dlclose(vk.library);
    vk = (Loader){.library = lib, .expected = expected, .instance_proc = get, .device_proc = gd};
    return true;
}

__attribute__((destructor))
static void release_loader(void) {
    if (vk.library && !vk.device) dlclose(vk.library);
}
