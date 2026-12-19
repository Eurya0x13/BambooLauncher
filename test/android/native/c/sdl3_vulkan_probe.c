#include "host.h"

#define VK_NO_PROTOTYPES
#include <vulkan/vulkan.h>
#define SDL_MAIN_HANDLED
#include <SDL3/SDL.h>
#include <SDL3/SDL_vulkan.h>
#include <android/log.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

#define TAG "BambooVulkanProbe"
#define INSTANCE_PROCS(X) \
    X(DestroyInstance) X(EnumeratePhysicalDevices) X(GetPhysicalDeviceProperties2) \
    X(EnumerateDeviceExtensionProperties) X(GetPhysicalDeviceFeatures2) \
    X(GetPhysicalDeviceQueueFamilyProperties) X(GetPhysicalDeviceSurfaceSupportKHR) \
    X(GetPhysicalDeviceSurfaceCapabilitiesKHR) X(GetPhysicalDeviceSurfaceFormatsKHR) \
    X(CreateDevice) X(GetDeviceProcAddr)
#define DEVICE_PROCS(X) \
    X(DestroyDevice) X(DeviceWaitIdle) X(GetDeviceQueue) X(QueueSubmit) X(QueuePresentKHR) \
    X(CreateSwapchainKHR) X(DestroySwapchainKHR) X(GetSwapchainImagesKHR) X(AcquireNextImageKHR) \
    X(CreateCommandPool) X(DestroyCommandPool) X(AllocateCommandBuffers) \
    X(BeginCommandBuffer) X(EndCommandBuffer) X(CmdPipelineBarrier) X(CmdClearColorImage) \
    X(CreateSemaphore) X(DestroySemaphore)

#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
#define FEATURE_PROCS(X) \
    X(CreateImageView) X(DestroyImageView) X(CreateBuffer) X(DestroyBuffer) \
    X(GetBufferMemoryRequirements) X(AllocateMemory) X(FreeMemory) X(BindBufferMemory) \
    X(MapMemory) X(UnmapMemory) X(CreateDescriptorSetLayout) X(DestroyDescriptorSetLayout) \
    X(CreatePipelineLayout) X(DestroyPipelineLayout) X(CreateGraphicsPipelines) X(DestroyPipeline) \
    X(CreateShaderModule) X(DestroyShaderModule) X(CmdBeginRenderingKHR) X(CmdEndRenderingKHR) \
    X(CmdBindPipeline) X(CmdPushDescriptorSetKHR) X(CmdBindVertexBuffers) X(CmdDrawIndirect)

static const uint32_t vertex_spirv[] =
#include "vulkan_probe_vert.inc"
;
static const uint32_t fragment_spirv[] =
#include "vulkan_probe_frag.inc"
;

typedef struct {
    float tint[4];
    float colors[2][4];
    VkDrawIndirectCommand draws[2];
} DrawData;
#endif

typedef struct {
    SDL_Window *window;
    PFN_vkGetInstanceProcAddr get;
    VkInstance instance;
    VkPhysicalDevice physical;
    VkDevice device;
    VkQueue queue;
    uint32_t family;
    VkSurfaceKHR surface;
    VkSwapchainKHR swapchain;
    VkImage *images;
    VkExtent2D extent;
    VkCommandPool pool;
    VkCommandBuffer command;
    VkSemaphore available, complete;
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    PFN_vkGetPhysicalDeviceMemoryProperties GetPhysicalDeviceMemoryProperties;
    VkImageView *views;
    uint32_t view_count;
    VkBuffer draw_buffer;
    VkDeviceMemory draw_memory;
    VkDescriptorSetLayout descriptors;
    VkPipelineLayout layout;
    VkPipeline pipeline;
#endif
#define DECLARE_PROC(name) PFN_vk##name name;
    INSTANCE_PROCS(DECLARE_PROC)
    DEVICE_PROCS(DECLARE_PROC)
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    FEATURE_PROCS(DECLARE_PROC)
#endif
#undef DECLARE_PROC
} Probe;

static bool check(VkResult result, const char *operation) {
    return result == VK_SUCCESS ||
       SDL_SetError("%s failed with Vulkan result %d", operation, result);
}

static bool create_instance(Probe *probe) {
    probe->get = (PFN_vkGetInstanceProcAddr)SDL_Vulkan_GetVkGetInstanceProcAddr();
    if (!probe->get) return false;
    PFN_vkCreateInstance create = (PFN_vkCreateInstance)probe->get(VK_NULL_HANDLE,
                                                                   "vkCreateInstance");
    if (!create) return SDL_SetError("Missing vkCreateInstance");

    uint32_t count;
    const char *const *extensions = SDL_Vulkan_GetInstanceExtensions(&count);
    if (!extensions) return false;
    const VkApplicationInfo app = {
        .sType = VK_STRUCTURE_TYPE_APPLICATION_INFO,
        .pApplicationName = "Bamboo SDL3 Vulkan probe",
        .apiVersion = VK_API_VERSION_1_2,
    };
    const VkInstanceCreateInfo info = {
        .sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app,
        .enabledExtensionCount = count, .ppEnabledExtensionNames = extensions,
    };
    if (!check(create(&info, NULL, &probe->instance), "vkCreateInstance")) return false;
#define LOAD_INSTANCE(name) \
    probe->name = (PFN_vk##name)probe->get(probe->instance, "vk" #name); \
    if (!probe->name) return SDL_SetError("Missing vk" #name);
    INSTANCE_PROCS(LOAD_INSTANCE)
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    LOAD_INSTANCE(GetPhysicalDeviceMemoryProperties)
#endif
#undef LOAD_INSTANCE
    return true;
}

static bool choose_device(Probe *probe) {
    uint32_t count = 0;
    if (!check(probe->EnumeratePhysicalDevices(probe->instance, &count, NULL),
               "vkEnumeratePhysicalDevices"))
        return false;

    VkPhysicalDevice *devices = calloc(count, sizeof(*devices));
    if (!count || !devices) {
        free(devices);
        return SDL_SetError("No Vulkan physical devices available");
    }

    VkResult result = probe->EnumeratePhysicalDevices(probe->instance, &count, devices);
    for (uint32_t i = 0; result == VK_SUCCESS && i < count && !probe->physical; ++i) {
        uint32_t families = 0;
        probe->GetPhysicalDeviceQueueFamilyProperties(devices[i], &families, NULL);
        VkQueueFamilyProperties *queues = calloc(families, sizeof(*queues));
        if (!queues) break;

        probe->GetPhysicalDeviceQueueFamilyProperties(devices[i], &families, queues);

        for (uint32_t j = 0; j < families; ++j) {
            VkBool32 present = VK_FALSE;
            if ((queues[j].queueFlags & VK_QUEUE_GRAPHICS_BIT) &&
                probe->GetPhysicalDeviceSurfaceSupportKHR(devices[i], j, probe->surface,
                    &present) == VK_SUCCESS && present) {
                probe->physical = devices[i];
                probe->family = j;
                break;
            }
        }

        free(queues);
    }

    free(devices);

    return check(result, "vkEnumeratePhysicalDevices") && (probe->physical ||
        SDL_SetError("No Vulkan graphics queue can present to the Android surface"));
}

static bool check_device_support(Probe *probe, uint32_t api) {
    uint32_t count = 0;
    if (!check(probe->EnumerateDeviceExtensionProperties(probe->physical, NULL, &count, NULL),
               "vkEnumerateDeviceExtensionProperties")) return false;

    if (!count) return SDL_SetError("No Vulkan device extensions");

    VkExtensionProperties *extensions = calloc(count, sizeof(*extensions));
    if (!extensions) return SDL_OutOfMemory();

    VkResult result = probe->EnumerateDeviceExtensionProperties(probe->physical, NULL, &count,
                                                                extensions);
    bool swapchain = false, push = false, divisor = false, rendering = false, sync2 = false;

    for (uint32_t i = 0; result == VK_SUCCESS && i < count; i++) {
        const char *name = extensions[i].extensionName;
        if (!strcmp(name, VK_KHR_SWAPCHAIN_EXTENSION_NAME)) swapchain = true;
        if (!strcmp(name, VK_KHR_PUSH_DESCRIPTOR_EXTENSION_NAME)) push = true;
        if (!strcmp(name, VK_EXT_VERTEX_ATTRIBUTE_DIVISOR_EXTENSION_NAME)) divisor = true;
        if (!strcmp(name, VK_KHR_DYNAMIC_RENDERING_EXTENSION_NAME)) rendering = true;
        if (!strcmp(name, VK_KHR_SYNCHRONIZATION_2_EXTENSION_NAME)) sync2 = true;
    }

    free(extensions);
    if (!check(result, "vkEnumerateDeviceExtensionProperties")) return false;

    VkPhysicalDeviceDynamicRenderingFeatures dynamic = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES,
    };
    VkPhysicalDeviceVertexAttributeDivisorFeaturesEXT instance_rate = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES_EXT,
    };
    VkPhysicalDeviceSynchronization2Features sync = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SYNCHRONIZATION_2_FEATURES,
    };
    VkPhysicalDeviceFeatures2 features = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2};
    VkPhysicalDeviceVulkan11Features core11 =
        {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES};
    VkPhysicalDeviceVulkan12Features core12 =
        {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES};

    if (api >= VK_API_VERSION_1_2) {
        core11.pNext = &core12;
        features.pNext = &core11;
    }

    if (rendering) {
        dynamic.pNext = features.pNext;
        features.pNext = &dynamic;
    }

    if (sync2) {
        sync.pNext = features.pNext;
        features.pNext = &sync;
    }

    if (divisor) {
        instance_rate.pNext = features.pNext;
        features.pNext = &instance_rate;
    }

    probe->GetPhysicalDeviceFeatures2(probe->physical, &features);
    __android_log_print(ANDROID_LOG_INFO, TAG,
        "SUPPORT swapchain=%d pushDescriptor=%d divisorEXT=%d dynamicRenderingKHR=%d "
        "instanceRateDivisor=%u dynamicRendering=%u multiDrawIndirect=%u synchronization2KHR=%d "
        "synchronization2=%u",
        swapchain, push, divisor, rendering, instance_rate.vertexAttributeInstanceRateDivisor,
        dynamic.dynamicRendering, features.features.multiDrawIndirect, sync2,
            sync.synchronization2);

    if (api >= VK_API_VERSION_1_2)
        __android_log_print(ANDROID_LOG_INFO, TAG,
                            "CORE samplerAnisotropy=%u shaderDrawParameters=%u timelineSemaphore=%u"
                            " hostQueryReset=%u drawIndirectFirstInstance=%u fillModeNonSolid=%u",
                            features.features.samplerAnisotropy, core11.shaderDrawParameters,
                            core12.timelineSemaphore,
                            core12.hostQueryReset, features.features.drawIndirectFirstInstance,
                            features.features.fillModeNonSolid);

    if (!swapchain) return SDL_SetError("Missing VK_KHR_swapchain");
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    if (!push || !instance_rate.vertexAttributeInstanceRateDivisor || !dynamic.dynamicRendering ||
        !features.features.multiDrawIndirect)
        return SDL_SetError("Required Vulkan draw features unavailable");
#endif
    return true;
}

static bool create_device(Probe *probe) {
    if (!choose_device(probe)) return false;
    VkPhysicalDeviceDriverProperties driver =
        {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES};
    VkPhysicalDeviceProperties2 properties =
        {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2,.pNext = &driver};
    probe->GetPhysicalDeviceProperties2(probe->physical, &properties);
    const uint32_t api = properties.properties.apiVersion;
    __android_log_print(ANDROID_LOG_INFO, TAG,
                        "DEVICE name=%s driver=%s id=%u api=%u.%u.%u info=%s",
                        properties.properties.deviceName, driver.driverName,
                        (unsigned)driver.driverID, VK_API_VERSION_MAJOR(api),
                        VK_API_VERSION_MINOR(api), VK_API_VERSION_PATCH(api), driver.driverInfo);
#if BAMBOO_VULKAN_PROBE_CUSTOM_DRIVER
    if (driver.driverID != BAMBOO_VULKAN_EXPECTED_DRIVER)
        return SDL_SetError("Expected Vulkan driver ID %u, received %u",
                            (unsigned)BAMBOO_VULKAN_EXPECTED_DRIVER, (unsigned)driver.driverID);
#endif

    if (!check_device_support(probe, api)) return false;
    const float priority = 1.0f;
    const VkDeviceQueueCreateInfo queue = {
        .sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = probe->family,
        .queueCount = 1, .pQueuePriorities = &priority,
    };
    const char *extensions[] = {
        VK_KHR_SWAPCHAIN_EXTENSION_NAME,
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
        VK_KHR_PUSH_DESCRIPTOR_EXTENSION_NAME, VK_EXT_VERTEX_ATTRIBUTE_DIVISOR_EXTENSION_NAME,
        VK_KHR_DYNAMIC_RENDERING_EXTENSION_NAME,
#endif
    };
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    VkPhysicalDeviceDynamicRenderingFeatures rendering = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES,
            .dynamicRendering = VK_TRUE,
    };
    const VkPhysicalDeviceVertexAttributeDivisorFeaturesEXT divisor = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES_EXT,
        .pNext = &rendering, .vertexAttributeInstanceRateDivisor = VK_TRUE,
    };
    const VkPhysicalDeviceFeatures features = {.multiDrawIndirect = VK_TRUE};
#endif
    const VkDeviceCreateInfo info = {
        .sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1,
            .pQueueCreateInfos = &queue,.enabledExtensionCount = SDL_arraysize(extensions),
            .ppEnabledExtensionNames = extensions,
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
        .pNext = &divisor, .pEnabledFeatures = &features,
#endif
    };
    if (!check(probe->CreateDevice(probe->physical, &info, NULL, &probe->device), "vkCreateDevice"))
        return false;
#define LOAD_DEVICE(name) \
    probe->name = (PFN_vk##name)probe->GetDeviceProcAddr(probe->device, "vk" #name); \
    if (!probe->name) return SDL_SetError("Missing vk" #name);
    DEVICE_PROCS(LOAD_DEVICE)
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    FEATURE_PROCS(LOAD_DEVICE)
#endif
#undef LOAD_DEVICE
    probe->GetDeviceQueue(probe->device, probe->family, 0, &probe->queue);
    return true;
}

static bool surface_format(Probe *probe, VkSurfaceFormatKHR *format) {
    uint32_t count = 0;
    VkResult result = probe->GetPhysicalDeviceSurfaceFormatsKHR(probe->physical, probe->surface,
                                                                &count, NULL);
    if (!check(result, "vkGetPhysicalDeviceSurfaceFormatsKHR")) return false;
    if (!count) return SDL_SetError("The Android Vulkan surface has no formats");

    VkSurfaceFormatKHR *formats = calloc(count, sizeof(*formats));
    if (!formats) return SDL_OutOfMemory();

    result = probe->GetPhysicalDeviceSurfaceFormatsKHR(probe->physical, probe->surface, &count,
                                                       formats);

    if (result == VK_SUCCESS && count) {
        *format = formats[0];
        if (format->format == VK_FORMAT_UNDEFINED) format->format = VK_FORMAT_R8G8B8A8_UNORM;
    }

    free(formats);

    return check(result, "vkGetPhysicalDeviceSurfaceFormatsKHR") &&
           (count || SDL_SetError("The Android Vulkan surface has no formats"));
}

static uint32_t clamp_dimension(int pixels, uint32_t minimum, uint32_t maximum) {
    uint32_t positive = pixels > 0 ? (uint32_t)pixels : minimum;
    return positive < minimum ? minimum : (positive > maximum ? maximum : positive);
}

#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
static bool create_draw_buffer(Probe *probe, unsigned frame) {
    const VkBufferCreateInfo info = {
        .sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = sizeof(DrawData),
        .usage = VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT | VK_BUFFER_USAGE_VERTEX_BUFFER_BIT |
                 VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT,
        .sharingMode = VK_SHARING_MODE_EXCLUSIVE,
    };

    if (!check(probe->CreateBuffer(probe->device, &info, NULL, &probe->draw_buffer),
               "vkCreateBuffer"))
        return false;

    VkMemoryRequirements requirements;
    probe->GetBufferMemoryRequirements(probe->device, probe->draw_buffer, &requirements);
    VkPhysicalDeviceMemoryProperties properties;
    probe->GetPhysicalDeviceMemoryProperties(probe->physical, &properties);
    const VkMemoryPropertyFlags mapped = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT |
        VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    uint32_t index = 0;

    while (index < properties.memoryTypeCount &&
           (!(requirements.memoryTypeBits & (1u << index)) ||
            (properties.memoryTypes[index].propertyFlags & mapped) != mapped)) ++index;

    if (index == properties.memoryTypeCount)
        return SDL_SetError("No coherent memory for the Vulkan draw probe");

    const VkMemoryAllocateInfo memory = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = requirements.size,
            .memoryTypeIndex = index,
    };

    if (!check(probe->AllocateMemory(probe->device, &memory, NULL, &probe->draw_memory),
               "vkAllocateMemory") ||
        !check(probe->BindBufferMemory(probe->device, probe->draw_buffer, probe->draw_memory, 0),
            "vkBindBufferMemory"))
        return false;

    void *data;
    if (!check(probe->MapMemory(probe->device, probe->draw_memory, 0, sizeof(DrawData), 0, &data),
               "vkMapMemory"))
        return false;

    const DrawData input = {
        .tint = {frame % 2 ? 0.0f : 1.0f, 0.f, 0.f, 1.f},.colors = {{1.f, 1.f, 1.f, 1.f}, {0.f, 0.f,
            0.f, 1.f}},.draws = {{.vertexCount = 3, .instanceCount = 2},
                {.vertexCount = 3, .instanceCount = 2, .firstVertex = 3}},
    };
    memcpy(data, &input, sizeof(input));
    probe->UnmapMemory(probe->device, probe->draw_memory);

    return true;
}

static bool create_draw_pipeline(Probe *probe, VkFormat format) {
    const VkDescriptorSetLayoutBinding ubo = {
        .binding = 0, .descriptorType = VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, .descriptorCount = 1,
        .stageFlags = VK_SHADER_STAGE_VERTEX_BIT,
    };
    const VkDescriptorSetLayoutCreateInfo descriptors = {
        .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            .flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_PUSH_DESCRIPTOR_BIT_KHR, .bindingCount = 1,
            .pBindings = &ubo,
    };

    if (!check(probe->CreateDescriptorSetLayout(probe->device, &descriptors, NULL,
                                                &probe->descriptors),
               "vkCreateDescriptorSetLayout"))
        return false;

    const VkPipelineLayoutCreateInfo layout = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1,
            .pSetLayouts = &probe->descriptors,
    };

    if (!check(probe->CreatePipelineLayout(probe->device, &layout, NULL, &probe->layout),
               "vkCreatePipelineLayout"))
        return false;

    const VkShaderModuleCreateInfo sources[] = {
        {.sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = sizeof(vertex_spirv),
            .pCode = vertex_spirv},
        {.sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = sizeof(fragment_spirv),
            .pCode = fragment_spirv},
    };
    VkPipelineShaderStageCreateInfo shaders[] = {
        {.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
            .stage = VK_SHADER_STAGE_VERTEX_BIT, .pName = "main"},
        {.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
            .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .pName = "main"},
    };
    VkResult result = VK_SUCCESS;

    for (unsigned i = 0; i < SDL_arraysize(shaders) && result == VK_SUCCESS; i++)
        result = probe->CreateShaderModule(probe->device, &sources[i], NULL, &shaders[i].module);

    const VkVertexInputBindingDescription binding = {.stride = sizeof(float[4]),
        .inputRate = VK_VERTEX_INPUT_RATE_INSTANCE};
    const VkVertexInputAttributeDescription color = {.format = VK_FORMAT_R32G32B32A32_SFLOAT};
    const VkVertexInputBindingDivisorDescriptionEXT divisor = {.divisor = 2};
    const VkPipelineVertexInputDivisorStateCreateInfoEXT divisors = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO_EXT,
        .vertexBindingDivisorCount = 1, .pVertexBindingDivisors = &divisor,
    };
    const VkPipelineVertexInputStateCreateInfo vertices = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, .pNext = &divisors,
        .vertexBindingDescriptionCount = 1, .pVertexBindingDescriptions = &binding,
        .vertexAttributeDescriptionCount = 1, .pVertexAttributeDescriptions = &color,
    };
    const VkPipelineInputAssemblyStateCreateInfo assembly = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO,
            .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
    };
    const VkViewport viewport = {.width = (float)probe->extent.width,
        .height = (float)probe->extent.height, .maxDepth = 1.f};
    const VkRect2D rect = {.extent = probe->extent};
    const VkPipelineViewportStateCreateInfo view = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1,
            .pViewports = &viewport,.scissorCount = 1, .pScissors = &rect,
    };
    const VkPipelineRasterizationStateCreateInfo raster = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .lineWidth = 1.f,
    };
    const VkPipelineMultisampleStateCreateInfo samples = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
            .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT,
    };
    const VkPipelineColorBlendAttachmentState write = {
        .colorWriteMask = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT |
            VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT,
    };
    const VkPipelineColorBlendStateCreateInfo blend = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 1,
            .pAttachments = &write,
    };
    const VkPipelineRenderingCreateInfo attachment = {
        .sType = VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = 1,
            .pColorAttachmentFormats = &format,
    };
    const VkGraphicsPipelineCreateInfo pipeline = {
        .sType = VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &attachment,
        .stageCount = SDL_arraysize(shaders), .pStages = shaders, .pVertexInputState = &vertices,
        .pInputAssemblyState = &assembly, .pViewportState = &view, .pRasterizationState = &raster,
        .pMultisampleState = &samples, .pColorBlendState = &blend, .layout = probe->layout,
    };
    const char *operation = "vkCreateShaderModule";

    if (result == VK_SUCCESS) {
        operation = "vkCreateGraphicsPipelines";
        result = probe->CreateGraphicsPipelines(probe->device, VK_NULL_HANDLE, 1, &pipeline, NULL,
                                                &probe->pipeline);
    }

    for (unsigned i = 0; i < SDL_arraysize(shaders); i++)
        if (shaders[i].module) probe->DestroyShaderModule(probe->device, shaders[i].module, NULL);

    return check(result, operation);
}

static bool create_draw_views(Probe *probe, VkFormat format, uint32_t count) {
    probe->views = calloc(count, sizeof(*probe->views));
    if (!probe->views) return SDL_OutOfMemory();
    for (uint32_t i = 0; i < count; i++) {
        const VkImageViewCreateInfo view = {
            .sType = VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = probe->images[i],
            .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = format,
            .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1},
        };

        if (!check(probe->CreateImageView(probe->device, &view, NULL, &probe->views[i]),
                   "vkCreateImageView"))
            return false;

        ++probe->view_count;
    }

    return true;
}

static void destroy_draw_resources(Probe *probe) {
    for (uint32_t i = 0; i < probe->view_count; i++)
        probe->DestroyImageView(probe->device, probe->views[i], NULL);

    free(probe->views);
    probe->views = NULL;
    probe->view_count = 0;
    if (probe->pipeline) probe->DestroyPipeline(probe->device, probe->pipeline, NULL);
    if (probe->layout) probe->DestroyPipelineLayout(probe->device, probe->layout, NULL);
    if (probe->descriptors)
        probe->DestroyDescriptorSetLayout(probe->device, probe->descriptors, NULL);

    if (probe->draw_buffer) probe->DestroyBuffer(probe->device, probe->draw_buffer, NULL);
    if (probe->draw_memory) probe->FreeMemory(probe->device, probe->draw_memory, NULL);

    probe->pipeline = VK_NULL_HANDLE;
    probe->layout = VK_NULL_HANDLE;
    probe->descriptors = VK_NULL_HANDLE;
    probe->draw_buffer = VK_NULL_HANDLE;
    probe->draw_memory = VK_NULL_HANDLE;
}

static void draw_feature_pattern(Probe *probe, uint32_t index) {
    const VkRenderingAttachmentInfo attachment = {
        .sType = VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = probe->views[index],
            .imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
            .loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR,.storeOp = VK_ATTACHMENT_STORE_OP_STORE,
            .clearValue.color = {{0.f, 0.f, 0.f, 1.f}},
    };
    const VkRenderingInfo render = {
        .sType = VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea.extent = probe->extent,
        .layerCount = 1, .colorAttachmentCount = 1, .pColorAttachments = &attachment,
    };
    const VkDescriptorBufferInfo tint = {.buffer = probe->draw_buffer, .range = sizeof(float[4])};
    const VkWriteDescriptorSet descriptor = {
        .sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .descriptorCount = 1,
        .descriptorType = VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, .pBufferInfo = &tint,
    };
    const VkDeviceSize colors = offsetof(DrawData, colors);

    probe->CmdBeginRenderingKHR(probe->command, &render);
    probe->CmdBindPipeline(probe->command, VK_PIPELINE_BIND_POINT_GRAPHICS, probe->pipeline);
    probe->CmdPushDescriptorSetKHR(probe->command, VK_PIPELINE_BIND_POINT_GRAPHICS, probe->layout,
                                   0, 1, &descriptor);
    probe->CmdBindVertexBuffers(probe->command, 0, 1, &probe->draw_buffer, &colors);
    probe->CmdDrawIndirect(probe->command, probe->draw_buffer, offsetof(DrawData, draws), 2,
                           sizeof(VkDrawIndirectCommand));
    probe->CmdEndRenderingKHR(probe->command);
}
#endif

static bool create_swapchain(Probe *probe, unsigned frame) {
    VkSurfaceCapabilitiesKHR caps;
    VkSurfaceFormatKHR format;

    if (!check(probe->GetPhysicalDeviceSurfaceCapabilitiesKHR(probe->physical,
                                                              probe->surface, &caps),
               "vkGetPhysicalDeviceSurfaceCapabilitiesKHR") || !surface_format(probe, &format))
        return false;
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    const VkImageUsageFlags usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
#else
    (void)frame;
    const VkImageUsageFlags usage = VK_IMAGE_USAGE_TRANSFER_DST_BIT;
#endif
    if (!(caps.supportedUsageFlags & usage))
        return SDL_SetError("The swapchain format does not support the probe image usage");

    probe->extent = caps.currentExtent;

    if (caps.currentExtent.width == UINT32_MAX) {
        int width, height;
        if (!SDL_GetWindowSizeInPixels(probe->window, &width, &height)) return false;

        probe->extent = (VkExtent2D){
            clamp_dimension(width, caps.minImageExtent.width, caps.maxImageExtent.width),
            clamp_dimension(height, caps.minImageExtent.height, caps.maxImageExtent.height),
        };
    }

    const uint32_t alpha = caps.supportedCompositeAlpha;
    const VkSurfaceTransformFlagBitsKHR transform = caps.supportedTransforms &
        VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR ? VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR
        : caps.currentTransform;
    const VkSwapchainCreateInfoKHR info = {
        .sType = VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR, .surface = probe->surface,
            .minImageCount = caps.minImageCount, .imageFormat = format.format,
            .imageColorSpace = format.colorSpace,
            .imageExtent = probe->extent, .imageArrayLayers = 1, .imageUsage = usage,
            .imageSharingMode = VK_SHARING_MODE_EXCLUSIVE, .preTransform = transform,
            .compositeAlpha = alpha & (0u - alpha), .presentMode = VK_PRESENT_MODE_FIFO_KHR,
            .clipped = VK_TRUE,
    };

    if (!check(probe->CreateSwapchainKHR(probe->device, &info, NULL, &probe->swapchain),
               "vkCreateSwapchainKHR"))
        return false;

    __android_log_print(ANDROID_LOG_INFO, TAG, "SWAPCHAIN currentTransform=0x%x preTransform=0x%x",
                        caps.currentTransform, transform);

    uint32_t count = 0;
    if (!check(probe->GetSwapchainImagesKHR(probe->device, probe->swapchain, &count, NULL),
               "vkGetSwapchainImagesKHR")) return false;

    if (!count) return SDL_SetError("The Android Vulkan swapchain has no images");

    probe->images = calloc(count, sizeof(*probe->images));
    if (!probe->images) return SDL_OutOfMemory();
    if (!check(probe->GetSwapchainImagesKHR(probe->device, probe->swapchain, &count, probe->images),
               "vkGetSwapchainImagesKHR")) return false;
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    if (!create_draw_views(probe, format.format, count) || !create_draw_buffer(probe, frame) ||
        !create_draw_pipeline(probe, format.format)) return false;
#endif

    const VkCommandPoolCreateInfo pool = {
        .sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .queueFamilyIndex = probe->family,
    };
    const VkSemaphoreCreateInfo semaphore = {.sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO};

    if (!check(probe->CreateCommandPool(probe->device, &pool, NULL, &probe->pool),
               "vkCreateCommandPool") ||
        !check(probe->CreateSemaphore(probe->device, &semaphore, NULL, &probe->available),
            "vkCreateSemaphore") ||
        !check(probe->CreateSemaphore(probe->device, &semaphore, NULL, &probe->complete),
            "vkCreateSemaphore"))
        return false;

    const VkCommandBufferAllocateInfo buffer = {
        .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool = probe->pool,
            .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount = 1,
    };

    return check(probe->AllocateCommandBuffers(probe->device, &buffer, &probe->command),
                 "vkAllocateCommandBuffers");
}

static void release_surface(Probe *probe) {
    if (!probe->surface) return;
    if (probe->swapchain) {
        probe->DeviceWaitIdle(probe->device);
        if (probe->available) probe->DestroySemaphore(probe->device, probe->available, NULL);
        if (probe->complete) probe->DestroySemaphore(probe->device, probe->complete, NULL);
        if (probe->pool) probe->DestroyCommandPool(probe->device, probe->pool, NULL);
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
        destroy_draw_resources(probe);
#endif
        probe->DestroySwapchainKHR(probe->device, probe->swapchain, NULL);
        free(probe->images);
        probe->images = NULL;
        probe->available = probe->complete = VK_NULL_HANDLE;
        probe->pool = VK_NULL_HANDLE;
        probe->swapchain = VK_NULL_HANDLE;
    }

    SDL_Vulkan_DestroySurface(probe->instance, probe->surface, NULL);
    probe->surface = VK_NULL_HANDLE;
}

static VkResult render_frame(Probe *probe, unsigned frame) {
    uint32_t index;
    VkResult result = probe->AcquireNextImageKHR(probe->device, probe->swapchain,
                                                 UINT64_C(50000000), probe->available,
                                                 VK_NULL_HANDLE, &index);
    if (result != VK_SUCCESS && result != VK_SUBOPTIMAL_KHR) return result;

    const VkCommandBufferBeginInfo begin = {
        .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
        .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
    };
    result = probe->BeginCommandBuffer(probe->command, &begin);
    if (result != VK_SUCCESS) return result;

#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    (void)frame;
    const VkImageLayout layout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
    const VkAccessFlags write = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    const VkPipelineStageFlags stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
#else
    const VkImageLayout layout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
    const VkAccessFlags write = VK_ACCESS_TRANSFER_WRITE_BIT;
    const VkPipelineStageFlags stage = VK_PIPELINE_STAGE_TRANSFER_BIT;
#endif
    VkImageMemoryBarrier barrier = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .dstAccessMask = write,
            .oldLayout = VK_IMAGE_LAYOUT_UNDEFINED, .newLayout = layout,
            .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
            .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,.image = probe->images[index],
            .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1},
    };
    probe->CmdPipelineBarrier(probe->command, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, stage,
                              0, 0, NULL, 0, NULL, 1, &barrier);
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
    draw_feature_pattern(probe, index);
#else
    const VkClearColorValue color = frame % 2 ? (VkClearColorValue){{0.0f, 0.0f, 1.0f, 1.0f}}
        : (VkClearColorValue){{0.0f, 1.0f, 0.0f, 1.0f}};
    probe->CmdClearColorImage(probe->command, barrier.image, barrier.newLayout, &color, 1,
                              &barrier.subresourceRange);
#endif
    barrier.srcAccessMask = write;
    barrier.dstAccessMask = 0;
    barrier.oldLayout = layout;
    barrier.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
    probe->CmdPipelineBarrier(probe->command, stage, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
                              0, 0, NULL, 0, NULL, 1, &barrier);
    result = probe->EndCommandBuffer(probe->command);
    if (result != VK_SUCCESS) return result;

    const VkSubmitInfo submit = {
        .sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .waitSemaphoreCount = 1,
            .pWaitSemaphores = &probe->available,.pWaitDstStageMask = &stage,
            .commandBufferCount = 1, .pCommandBuffers = &probe->command,.signalSemaphoreCount = 1,
            .pSignalSemaphores = &probe->complete,
    };
    result = probe->QueueSubmit(probe->queue, 1, &submit, VK_NULL_HANDLE);
    if (result != VK_SUCCESS) return result;
    if (!bamboo_sdl_vulkan_surface_current(probe->window, NULL)) return VK_ERROR_SURFACE_LOST_KHR;

    const VkPresentInfoKHR present = {
        .sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, .waitSemaphoreCount = 1,
            .pWaitSemaphores = &probe->complete,.swapchainCount = 1,
            .pSwapchains = &probe->swapchain, .pImageIndices = &index,
    };

    return probe->QueuePresentKHR(probe->queue, &present);
}

int bamboo_launch(ANativeActivity *activity) {
    (void)activity;
    Probe probe = {0};
    unsigned frames = 0;
    unsigned retries = 0;
    unsigned generation = 0;
    bool loaded = false;
    int status = 1;

    if (!bamboo_sdl_prepare() || !SDL_Init(SDL_INIT_VIDEO)) goto finish;

    const char *library = NULL;
#if BAMBOO_VULKAN_PROBE_CUSTOM_DRIVER
    library = BAMBOO_VULKAN_PROBE_LOADER;
#endif
    if (!SDL_Vulkan_LoadLibrary(library)) goto finish;

    loaded = true;
    probe.window = SDL_CreateWindow("Bamboo Vulkan Probe", 640, 360, SDL_WINDOW_VULKAN);
    if (!probe.window || !create_instance(&probe)) goto finish;

    const Uint64 end = SDL_GetTicks() + 180000;
    while (!bamboo_window_stopped() && SDL_GetTicks() < end) {
        if (!bamboo_sdl_vulkan_surface_current(probe.window, &generation)) {
            // Drain the old queue and release the old Android window before waiting for resume.
            release_surface(&probe);

            if (!SDL_Vulkan_CreateSurface(probe.window, probe.instance, NULL, &probe.surface)) {
                if (bamboo_window_stopped()) break;
                goto finish;
            }

            if (!bamboo_sdl_vulkan_surface_current(probe.window, &generation)) continue;
            if (!probe.device && !create_device(&probe)) goto finish;
        }

        if (!probe.swapchain) {
            if (!create_swapchain(&probe, frames)) {
                if (!bamboo_sdl_vulkan_surface_current(probe.window, NULL)) continue;
                goto finish;
            }

            const VkResult frame = render_frame(&probe, frames);
            if (frame == VK_ERROR_OUT_OF_DATE_KHR || frame == VK_ERROR_SURFACE_LOST_KHR ||
                frame == VK_TIMEOUT) {
                release_surface(&probe);
                if (++retries < 5) continue;
            }

            if (frame != VK_SUBOPTIMAL_KHR && !check(frame, "submit and present")) goto finish;

            retries = 0;
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
            const char *pattern = frames % 2 ? "rotated-palette" : "corner-palette";
#else
            const char *pattern = frames % 2 ? "blue" : "green";
#endif
            __android_log_print(ANDROID_LOG_INFO, TAG,
                                "PRESENT generation=%u frame=%u size=%ux%u pattern=%s", generation,
                                frames + 1, probe.extent.width, probe.extent.height, pattern);
#if BAMBOO_VULKAN_PROBE_TEST_FEATURES
            __android_log_print(ANDROID_LOG_INFO, TAG,
                "DRAW push_descriptor=1 multi_draw_count=2 divisor=2 instances_per_draw=2");
#endif
            ++frames;
        }

        SDL_Event event;
        if (SDL_WaitEventTimeout(&event, 20) &&
            (event.type == SDL_EVENT_QUIT || event.type == SDL_EVENT_WINDOW_CLOSE_REQUESTED ||
                (event.type == SDL_EVENT_KEY_DOWN && event.key.scancode == SDL_SCANCODE_ESCAPE)))
            break;
    }

    status = frames ? 0 : 1;

finish:
    if (status) __android_log_print(ANDROID_LOG_ERROR, TAG, "ERROR %s", SDL_GetError());
    release_surface(&probe);
    if (probe.device && probe.DestroyDevice) probe.DestroyDevice(probe.device, NULL);
    if (probe.instance && probe.DestroyInstance) probe.DestroyInstance(probe.instance, NULL);
    if (probe.window) SDL_DestroyWindow(probe.window);
    if (loaded) SDL_Vulkan_UnloadLibrary();

    SDL_Quit();

    return status;
}
