#include "../host/host.h"

#include <dirent.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "runtime_bridge.h"
#include "lifecycle.h"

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
    char boot[sizeof("-Xbootclasspath/a:") + PATH_MAX];
    if (strlen(argv[4]) >= PATH_MAX ||
        snprintf(boot, sizeof(boot), "-Xbootclasspath/a:%.*s/glibc-worker-native.jar",
                 (int)(strrchr(argv[4], '/') - argv[4]), argv[4]) >= (int)sizeof(boot)) {
        return 2;
    }
    char scratch[PATH_MAX];
    if (snprintf(scratch, sizeof(scratch), "%s/.glibc-probe-XXXXXX", argv[3]) >= (int)sizeof(scratch) ||
        !mkdtemp(scratch)) {
        fprintf(stderr, "Could not create a private directory for the glibc-worker probe\n");
        return 1;
    }
    char temporary_option[sizeof("-Djava.io.tmpdir=") + PATH_MAX];
    snprintf(temporary_option, sizeof(temporary_option), "-Djava.io.tmpdir=%s", scratch);
    char private_option[sizeof("-Dbamboo.android.privateDir=") + PATH_MAX];
    snprintf(private_option, sizeof(private_option), "-Dbamboo.android.privateDir=%s", argv[3]);
    const char *java_args[] = {
        "-Xmx256m", "-XX:-UsePerfData", "-Djava.awt.headless=true", temporary_option, private_option, boot,
    };
    const char *probe_args[] = {"--host-managed"};
    int result = bamboo_run_java(argv[1], argv[2], argv[4], argv[3], "glibc-worker.log",
                                 "dev/bamboo/game/GlibcWorkerProbe", java_args,
                                 sizeof(java_args) / sizeof(java_args[0]), probe_args, 1,
                                 bamboo_start_guest, bamboo_finish_guest, true, -1);
    if (full_host_state() != GW_HOST_STOPPED) {
        fprintf(stderr, "BAMBOO_GLIBC_EXIT state=%d\n", full_host_state());
        result = 1;
    }
    // The probe has finished all JNI calls. The Guest uses the installed image.
    remove_probe_directory(scratch);
    return result;
}
