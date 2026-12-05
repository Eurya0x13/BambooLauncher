#include "../host/host.h"

#include <dirent.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "bridge.h"
#include "runtime_bridge.h"
#include "signal_bootstrap.h"

int bamboo_start_guest(JNIEnv *env, char *loader, char *service, const char *library_path,
                       struct gw_host_bridge_config *bridge) {
    struct gw_signal_contract signals;
    int status = gw_host_signal_contract_init(&signals);
    if (status) return status;
    struct gw_host_runtime_config config = {
        .version = GW_HOST_RUNTIME_CONFIG_V1,
        .size = sizeof(config),
        .backend = GW_EXECUTION_SAME_THREAD,
        .loader_path = loader,
        .library_path = library_path,
        .service_path = service,
        .bridge = bridge,
        .signals = &signals,
    };
    return gw_host_runtime_start(env, &config);
}

static bool register_bridge(JNIEnv *env) {
    const JNINativeMethod methods[] = {
        {"initialize", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
         (void *)Java_dev_bamboo_game_GlibcWorker_initialize},
    };
    jclass bridge = (*env)->FindClass(env, "dev/bamboo/game/GlibcWorker");
    if (!bridge) return false;
    bool registered = (*env)->RegisterNatives(env, bridge, methods, 1) == JNI_OK;
    (*env)->DeleteLocalRef(env, bridge);
    return registered;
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
    if (status) {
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
                                 sizeof(probe_args) / sizeof(probe_args[0]), register_bridge, NULL, false, -1);
    // The probe has finished all JNI calls. The Guest uses the installed image.
    remove_probe_directory(scratch);
    return result;
}
