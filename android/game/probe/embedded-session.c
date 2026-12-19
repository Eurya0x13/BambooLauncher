#include "../host/host.h"

#include <android/log.h>
#include <dlfcn.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#define TAG "BambooGame"

static jint JNICALL acquire_surface(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;

    BambooWindowBinding binding = {0};
    if (!bamboo_window_acquire(&binding)) {
        return 0;
    }

    unsigned generation = bamboo_window_current(&binding) ? binding.generation : 0;
    bamboo_window_release(&binding);

    return (jint)generation;
}

static jboolean JNICALL report_session(JNIEnv *env, jclass type, jlong java_pid,
                                      jint run, jint generation) {
    (void)env;
    (void)type;

    if (java_pid != getpid() || generation <= 0) {
        return JNI_FALSE;
    }

    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SESSION_JAVA pid=%d run=%d surface=%d",
                        getpid(), run, generation);

    return JNI_TRUE;
}

static bool register_probe(JNIEnv *env) {
    jclass type = (*env)->FindClass(env, "dev/bamboo/game/EmbeddedSession");
    if (!type) {
        return false;
    }

    const JNINativeMethod methods[] = {
        {"acquireSurface", "()I", (void *)acquire_surface},
        {"report", "(JII)Z", (void *)report_session},
    };
    return (*env)->RegisterNatives(env, type, methods, 2) == JNI_OK;
}

int bamboo_launch(ANativeActivity *activity) {
    const char *files = activity->internalDataPath;
    char jre[PATH_MAX], jar[PATH_MAX], libraries[PATH_MAX];
    Dl_info image;

    if (!files ||
        snprintf(jre, sizeof(jre), "%s/java17", files) >= (int)sizeof(jre) ||
        snprintf(jar, sizeof(jar), "%s/embedded-session.jar", files) >= (int)sizeof(jar) ||
        !dladdr((void *)bamboo_launch, &image) ||
        strlcpy(libraries, image.dli_fname, sizeof(libraries)) >= sizeof(libraries)) {
        return 1;
    }

    char *basename = strrchr(libraries, '/');
    if (!basename) {
        return 1;
    }

    *basename = '\0';

    char cwd[PATH_MAX], after[PATH_MAX];
    if (!getcwd(cwd, sizeof(cwd))) {
        return 1;
    }

    const int result = bamboo_run_embedded_session(jre, libraries, jar, files, register_probe);
    if (!getcwd(after, sizeof(after)) || strcmp(cwd, after) != 0) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Launcher cwd changed");
        return 1;
    }

    return result;
}
