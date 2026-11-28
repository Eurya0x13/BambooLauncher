#include "../host/host.h"

#include <dirent.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "jvm_adapter.h"
#include "runtime_bridge.h"
#include "signal_bootstrap.h"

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
        snprintf(loader, sizeof(loader), "%s/libguest_loader.so", native_dir) >= (int)sizeof(loader) ||
        snprintf(service, sizeof(service), "%s/libguest_service.so", native_dir) >= (int)sizeof(service)) {
        return ENAMETOOLONG;
    }
    struct gw_signal_contract signals;
    int status = gw_host_signal_contract_init(&signals);
    if (status) {
        return status;
    }
    struct gw_loader_error error = {0};
    status = gw_jvm_jni_set_profile(&runtime->profile, &error);
    if (status != GW_OK) {
        fprintf(stderr, "Could not configure JVM profile %s: %s\n",
                runtime->profile.name, error.message);
        return status;
    }

    struct gw_host_bridge_config bridge = {
        .abi_version = GW_HOST_BRIDGE_CONFIG_V2,
        .struct_size = sizeof(bridge),
        .flags = GW_HOST_VM_ADAPTER,
        .native_directory = native_dir,
        .image_catalog = catalog,
        .jre_library_path = java,
    };
    struct gw_host_runtime_config config = {
        .version = GW_HOST_RUNTIME_CONFIG_V1,
        .size = sizeof(config),
        .backend = GW_EXECUTION_SAME_THREAD,
        .loader_path = loader,
        .library_path = library_path,
        .service_path = service,
        .bridge = &bridge,
        .signals = &signals,
    };
    status = gw_host_runtime_start(env, &config);
    fprintf(stderr, "BAMBOO_GLIBC_START backend=same-thread status=%d profile=%s\n",
            status, runtime->profile.name);
    return status;
}

static jint JNICALL initialize(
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

static bool register_bridge(JNIEnv *env) {
    const JNINativeMethod methods[] = {
        {"initialize", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
         (void *)initialize},
    };
    jclass bridge = (*env)->FindClass(env, "dev/bamboo/game/GlibcWorker");
    return bridge && (*env)->RegisterNatives(env, bridge, methods, 1) == JNI_OK;
}

static void remove_probe_directory(const char *path) {
    DIR *directory = opendir(path);
    if (directory) {
        struct dirent *entry;
        while ((entry = readdir(directory))) {
            if (strcmp(entry->d_name, ".") && strcmp(entry->d_name, "..")) {
                unlinkat(dirfd(directory), entry->d_name, 0);
            }
        }
        closedir(directory);
    }
    if (rmdir(path) != 0) {
        fprintf(stderr, "Removing probe directory %s: %s\n", path, strerror(errno));
    }
}

int main(int argc, char **argv) {
    if (argc != 5 || argv[1][0] != '/' || argv[2][0] != '/' ||
        argv[3][0] != '/' || argv[4][0] != '/') {
        fprintf(stderr, "Usage: %s <jre-home> <native-dir> <private-storage> <probe-jar>\n", argv[0]);
        return 2;
    }
    // The signal owner must be in place before HotSpot or application threads start.
    int status = gw_host_signal_bootstrap();
    fprintf(stderr, "BAMBOO_GLIBC_BOOTSTRAP uid=%u pid=%d status=%d\n", getuid(), getpid(), status);
    if (status || gw_jvm_jni_register() != GW_OK) {
        return 1;
    }

    char scratch[PATH_MAX];
    if (snprintf(scratch, sizeof(scratch), "%s/.glibc-probe-XXXXXX", argv[3]) >= (int)sizeof(scratch) ||
        !mkdtemp(scratch)) {
        fprintf(stderr, "Could not create a private directory for the glibc-worker probe\n");
        return 1;
    }
    char temporary_option[sizeof("-Djava.io.tmpdir=") + PATH_MAX];
    snprintf(temporary_option, sizeof(temporary_option), "-Djava.io.tmpdir=%s", scratch);
    const char *java_args[] = {
        "-Xmx256m", "-XX:-UsePerfData", "-Djava.awt.headless=true", temporary_option,
    };
    const char *probe_args[] = {argv[1], argv[2], argv[3], scratch};
    int result = bamboo_run_java(argv[1], argv[2], argv[4], argv[3], "glibc-worker.log",
                                 "dev/bamboo/game/GlibcWorkerProbe", java_args,
                                 sizeof(java_args) / sizeof(java_args[0]), probe_args,
                                 sizeof(probe_args) / sizeof(probe_args[0]), register_bridge, false, -1);
    // The probe has finished all JNI calls. The Guest uses the installed image.
    remove_probe_directory(scratch);
    return result;
}
