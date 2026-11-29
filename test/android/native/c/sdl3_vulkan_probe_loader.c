#define _GNU_SOURCE
#define VK_NO_PROTOTYPES
#include <vulkan/vulkan.h>
#include <adrenotools/driver.h>
#include <android/log.h>
#include <dlfcn.h>
#include <limits.h>
#include <pthread.h>
#include <string.h>

static pthread_once_t once = PTHREAD_ONCE_INIT;
static PFN_vkGetInstanceProcAddr get_proc;

static void open_loader(void) {
    Dl_info info;
    if (!dladdr((const void *)open_loader, &info)) return;
    const char *slash = strrchr(info.dli_fname, '/');
    if (!slash) return;
    char library_dir[PATH_MAX];
    size_t length = (size_t)(slash - info.dli_fname) + 1;
    if (length >= sizeof(library_dir)) return;
    memcpy(library_dir, info.dli_fname, length);
    library_dir[length] = '\0';
    // Android's loader still owns the WSI dispatch for the app's private driver.
    void *loader = adrenotools_open_libvulkan(RTLD_NOW | RTLD_LOCAL, ADRENOTOOLS_DRIVER_CUSTOM,
        NULL, library_dir, library_dir, "libvulkan_panfrost.so", NULL, NULL);
    if (loader) get_proc = (PFN_vkGetInstanceProcAddr)dlsym(loader, "vkGetInstanceProcAddr");
    if (!get_proc) __android_log_print(ANDROID_LOG_ERROR, "BambooVulkanProbe", "Cannot open the PanVK loader");
}

VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL vkGetInstanceProcAddr(VkInstance instance, const char *name) {
    pthread_once(&once, open_loader);
    return get_proc ? get_proc(instance, name) : NULL;
}
