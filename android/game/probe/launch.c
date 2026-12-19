#include "../host/host.h"
#include "lwjgl_native.h"

#include <android/log.h>
#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define TAG "BambooGame"
#define ARRAY_LENGTH(array) (sizeof(array) / sizeof((array)[0]))

static int run_probe(const char *files, const char *jre, const char *libraries,
                     const char *host_library, const char *aliases) {
    char bridge[PATH_MAX + 40], natives[PATH_MAX + 30];
    snprintf(bridge, sizeof(bridge), "-Dorg.lwjgl.glfw.libname=%s", host_library);
    snprintf(natives, sizeof(natives), "-Dorg.lwjgl.librarypath=%s", aliases);

#if BAMBOO_VANILLA_QA
    char game[PATH_MAX], assets[PATH_MAX], classpath_file[PATH_MAX];
    char classpath[16384];
    if (snprintf(game, sizeof(game), "%s/minecraft", files) >= (int)sizeof(game) ||
        snprintf(assets, sizeof(assets), "%s/assets", game) >= (int)sizeof(assets) ||
        snprintf(classpath_file, sizeof(classpath_file), "%s/classpath.txt",
            game) >= (int)sizeof(classpath_file)) {
        return 1;
    }
    FILE *classpath_stream = fopen(classpath_file, "r");
    if (!classpath_stream) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Missing private Minecraft QA classpath");
        return 1;
    }
    bool read_classpath = fgets(classpath, sizeof(classpath), classpath_stream) &&
                          strchr(classpath, '\n');
    fclose(classpath_stream);
    if (!read_classpath) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid Minecraft QA classpath");
        return 1;
    }
    classpath[strcspn(classpath, "\r\n")] = '\0';
    char opengl[PATH_MAX + 50], openal[PATH_MAX + 50], jna[PATH_MAX + 30];
    snprintf(opengl, sizeof(opengl), "-Dorg.lwjgl.opengl.libname=%s/" BAMBOO_MOBILEGL_LIBRARY,
             libraries);
    snprintf(openal, sizeof(openal), "-Dorg.lwjgl.openal.libname=%s/libopenal.so", libraries);
    snprintf(jna, sizeof(jna), "-Djna.boot.library.path=%s", libraries);
    const char *java_args[] = {
        "-Xmx1024m", "-XX:-UsePerfData", "-Djava.awt.headless=true", bridge, opengl, openal,
        natives, jna, "-Dorg.lwjgl.system.allocator=system", "-Dminecraft.launcher.brand=Bamboo",
    };
    const char *game_args[] = {
        "--username", "BambooQA", "--version", "1.21.4", "--gameDir", game,
        "--assetsDir", assets, "--assetIndex", "19", "--uuid", "a74f58f9a6b14f52a1fd63f42ce6b3b6",
        "--accessToken", "0", "--userType", "legacy", "--versionType", "release", "--demo",
    };
    return bamboo_run_java(jre, libraries, classpath, game, NULL, "net/minecraft/client/main/Main",
                           java_args, ARRAY_LENGTH(java_args), game_args, ARRAY_LENGTH(game_args),
                           NULL, NULL, true, -1);
#else
    char classpath[PATH_MAX];
    if (snprintf(classpath, sizeof(classpath), "%s/probe.jar:%s/lwjgl.jar:%s/lwjgl-glfw.jar",
                 files, files, files) >= (int)sizeof(classpath)) {
        return 1;
    }
    const char *java_args[] = {
        "-Xmx192m", "-XX:-UsePerfData", "-Djava.awt.headless=true", bridge, natives,
    };
    const char *probe_args[] = {host_library};
    return bamboo_run_java(jre, libraries, classpath, files, NULL, "dev/bamboo/game/SurfaceProbe",
                           java_args, ARRAY_LENGTH(java_args), probe_args, ARRAY_LENGTH(probe_args),
                           NULL, NULL, true, -1);
#endif
}

int bamboo_launch(ANativeActivity *activity) {
    const char *files = activity->internalDataPath;
    char jre[PATH_MAX], libraries[PATH_MAX], aliases[PATH_MAX];
    Dl_info info;

    if (!files || !dladdr((void *)bamboo_launch, &info) ||
        strlcpy(libraries, info.dli_fname, sizeof(libraries)) >= sizeof(libraries) ||
        snprintf(jre, sizeof(jre), "%s/java21", files) >= (int)sizeof(jre) ||
        snprintf(aliases, sizeof(aliases), "%s/.lwjgl-XXXXXX", files) >= (int)sizeof(aliases)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to locate the game runtime");
        return 1;
    }

    char *end = strrchr(libraries, '/');
    if (!end) {
        return 1;
    }

    *end = '\0';

    if (!bamboo_configure_mobilegl(files)) {
        return 1;
    }

    const BambooLwjglProfile *lwjgl = bamboo_lwjgl_profile(NULL);
    if (!lwjgl) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Probe requires one LWJGL profile");
        return 1;
    }

    if (!mkdtemp(aliases)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Creating probe LWJGL directory failed (%s)",
                            strerror(errno));
        return 1;
    }

    char error[PATH_MAX + 256];
    int result = 1;

    if (bamboo_lwjgl_stage(lwjgl, libraries, aliases, error, sizeof(error))) {
        result = run_probe(files, jre, libraries, info.dli_fname, aliases);
        bamboo_lwjgl_unstage(lwjgl, aliases);
    } else {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "%s", error);
    }

    rmdir(aliases);

    return result;
}
