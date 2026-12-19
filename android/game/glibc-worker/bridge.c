#include "runtime_bridge.h"

#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>

static jint (*arm_exit)(JNIEnv *);

static int start_worker(JNIEnv *env, const char *native_dir, const char *library_path,
                        const char *catalog) {
    char loader[PATH_MAX], service[PATH_MAX];
    if (snprintf(loader, sizeof(loader), "%s/libguest_loader.so",
                 native_dir) >= (int)sizeof(loader) || snprintf(service, sizeof(service),
                     "%s/libguest_service.so", native_dir) >= (int)sizeof(service)) {
        return ENAMETOOLONG;
    }

    // host/jvm.c opens the selected libjava globally before JNI_CreateJavaVM.
    // Pin the SDK for the process, including failed starts and VM teardown.
    void *sdk = dlopen("libglibc_bridge.so", RTLD_NOW | RTLD_NOLOAD);
    jint (*start)(JNIEnv *, void *, const void *) = dlsym(RTLD_DEFAULT, "BambooJDK_StartGuestV1");
    arm_exit = dlsym(RTLD_DEFAULT, "BambooJDK_ArmGuestExitV1");

    if (!sdk || !start || !arm_exit || !dlsym(RTLD_DEFAULT, "BambooJDK_StopGuestV1")) {
        return ENOSYS;
    }

    const struct gw_host_bridge_config bridge = {
        .abi_version = GW_HOST_BRIDGE_CONFIG_V2,
        .struct_size = sizeof(bridge),
        .flags = GW_HOST_VM_ENV | GW_HOST_VM_HANDLES,
        .native_directory = native_dir,
        .image_catalog = catalog,
    };
    const struct gw_host_runtime_config config = {
        .version = GW_HOST_RUNTIME_CONFIG_V3,
        .size = sizeof(config),
        .backend = GW_EXECUTION_BORROWED_CARRIER,
        .borrowed_options = GW_HOST_BORROWED_X18,
        .loader_path = loader,
        .library_path = library_path,
        .service_path = service,
        .bridge = &bridge,
    };
    jint status = start(env, sdk, &config);

    if (!status && full_host_state() != GW_HOST_READY) status = EPROTO;

    fprintf(stderr, "BAMBOO_GLIBC_START status=%d state=%d\n", status, full_host_state());

    return status;
}

JNIEXPORT jint JNICALL Java_dev_bamboo_game_GlibcWorker_initialize(
    JNIEnv *env, jclass type, jstring native_dir, jstring library_path, jstring catalog) {
    (void)type;
    jstring strings[] = {native_dir, library_path, catalog};
    const char *paths[sizeof(strings) / sizeof(strings[0])] = {0};
    size_t count = 0;
    int status = ENOMEM;

    for (; count < sizeof(strings) / sizeof(strings[0]); ++count) {
        paths[count] = (*env)->GetStringUTFChars(env, strings[count], NULL);
        if (!paths[count]) break;
    }

    if (count == sizeof(strings) / sizeof(strings[0])) {
        status = start_worker(env, paths[0], paths[1], paths[2]);
    }

    while (count > 0) {
        --count;
        (*env)->ReleaseStringUTFChars(env, strings[count], paths[count]);
    }

    return status;
}

JNIEXPORT jint JNICALL Java_dev_bamboo_game_GlibcWorker_armExit(JNIEnv *env, jclass type) {
    (void)type;
    int status = gw_host_runtime_release_thread();
    return status ? status : arm_exit(env);
}
