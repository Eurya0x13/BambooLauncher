#include "bridge.h"
#include "jvm_adapter.h"

#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>

struct runtime_profile {
    const char *java_specification_version;
    const char *libjava;
    struct gw_jvm_profile_v2 profile;
};

#include "bamboo-jvm-profiles.h"

static int start_worker(JNIEnv *env, const char *home, const char *native_dir,
                        const char *library_path, const char *catalog,
                        const char *java_specification_version) {
    const struct runtime_profile *runtime = NULL;
    for (size_t i = 0; i < sizeof(runtime_profiles) / sizeof(runtime_profiles[0]); ++i) {
        if (strcmp(java_specification_version, runtime_profiles[i].java_specification_version) == 0) {
            runtime = &runtime_profiles[i];
            break;
        }
    }
    if (!runtime) {
        fprintf(stderr, "No glibc-worker JVM profile for Java %s\n", java_specification_version);
        return ENOTSUP;
    }
    char java[PATH_MAX], loader[PATH_MAX], service[PATH_MAX];
    if (snprintf(java, sizeof(java), "%s/%s", home, runtime->libjava) >= (int)sizeof(java) ||
        snprintf(loader, sizeof(loader), "%s/" BAMBOO_GUEST_LOADER, native_dir) >= (int)sizeof(loader) ||
        snprintf(service, sizeof(service), "%s/" BAMBOO_GUEST_SERVICE, native_dir) >= (int)sizeof(service)) {
        return ENAMETOOLONG;
    }
    struct gw_loader_error error = {0};
    int status = gw_jvm_jni_register();
    if (status != GW_OK) return status;
    status = gw_jvm_jni_set_profile(&runtime->profile, &error);
    if (status != GW_OK) {
        fprintf(stderr, "Could not configure JVM profile %s: %s\n",
                runtime->profile.name, error.message);
        return status;
    }

    struct gw_host_bridge_config bridge = {
        .abi_version = GW_HOST_BRIDGE_CONFIG_V2,
        .struct_size = sizeof(bridge),
        .flags = GW_HOST_VM_ADAPTER | (*catalog ? 0 : GW_HOST_DIRECT_IMAGES),
        .native_directory = native_dir,
        .image_catalog = catalog,
        .jre_library_path = java,
    };
    status = bamboo_start_guest(env, loader, service, library_path, &bridge);
    fprintf(stderr, "BAMBOO_GLIBC_START status=%d profile=%s\n", status, runtime->profile.name);
    return status;
}

JNIEXPORT jint JNICALL Java_dev_bamboo_game_GlibcWorker_initialize(
    JNIEnv *env, jclass type, jstring home, jstring native_dir,
    jstring library_path, jstring catalog, jstring java_specification_version) {
    (void)type;
    jstring strings[] = {home, native_dir, library_path, catalog, java_specification_version};
    const char *paths[sizeof(strings) / sizeof(strings[0])] = {0};
    size_t count = 0;
    int status = ENOMEM;
    for (; count < sizeof(strings) / sizeof(strings[0]); ++count) {
        paths[count] = (*env)->GetStringUTFChars(env, strings[count], NULL);
        if (!paths[count]) {
            break;
        }
    }
    if (count == sizeof(strings) / sizeof(strings[0])) {
        status = start_worker(env, paths[0], paths[1], paths[2], paths[3], paths[4]);
    }
    while (count > 0) {
        --count;
        (*env)->ReleaseStringUTFChars(env, strings[count], paths[count]);
    }
    return status;
}
