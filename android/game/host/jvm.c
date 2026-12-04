#include "host.h"

#include <android/log.h>
#include <android/api-level.h>
#include <dlfcn.h>
#include <errno.h>
#include <jni.h>
#include <limits.h>
#include <malloc.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define TAG "BambooGame"

#if defined(__aarch64__)
static const char java8_arch[] = "aarch64";
#elif defined(__x86_64__)
static const char java8_arch[] = "amd64";
#else
#error Unsupported Android HotSpot ABI
#endif

static atomic_int jvm_exit_status_fd = -1;

static void report_jvm_exit(int code) {
    const int fd = atomic_load(&jvm_exit_status_fd);
    if (fd < 0) {
        return;
    }
    const int32_t status = code;
    ssize_t written;
    do {
        written = pwrite(fd, &status, sizeof(status), 0);
    } while (written < 0 && errno == EINTR);
    if (written != (ssize_t)sizeof(status)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to record JVM exit status %d", code);
        return;
    }
    __android_log_print(code == 0 ? ANDROID_LOG_INFO : ANDROID_LOG_ERROR, TAG,
                        "Game JVM requested exit %d", code);
}

static void *load_library(const char *directory, const char *relative) {
    char path[PATH_MAX];
    int length = snprintf(path, sizeof(path), "%s/%s", directory, relative);
    if (length < 0 || (size_t)length >= sizeof(path)) {
        return NULL;
    }
    void *handle = dlopen(path, RTLD_NOW | RTLD_GLOBAL);
    if (!handle) {
        const char *error = dlerror();
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Loading %s: %s", relative, error);
        fprintf(stderr, "Loading %s: %s\n", relative, error);
    }
    return handle;
}

static bool fill_arguments(JNIEnv *env, jobjectArray args, const char *const *values, size_t count) {
    for (size_t index = 0; index < count; index++) {
        jstring value = (*env)->NewStringUTF(env, values[index]);
        if (!value) {
            return false;
        }
        (*env)->SetObjectArrayElement(env, args, (jsize)index, value);
        (*env)->DeleteLocalRef(env, value);
        if ((*env)->ExceptionCheck(env)) {
            return false;
        }
    }
    return true;
}

int bamboo_run_java(const char *home, const char *library_dir, const char *classpath,
                    const char *game_dir, const char *log_path,
                    const char *main_class, const char *const *java_args, size_t java_count,
                    const char *const *game_args, size_t game_count,
                    bool (*before_main)(JNIEnv *), bool destroy_vm, int exit_status_fd) {
    if (java_count > BAMBOO_MAX_JAVA_ARGS || game_count > BAMBOO_MAX_GAME_ARGS || chdir(game_dir) != 0 ||
        setenv("JAVA_HOME", home, 1) != 0 || setenv("HOME", game_dir, 1) != 0) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid JVM launch configuration");
        return 1;
    }
    // An empty path keeps the caller's captured stdout and stderr.
    if ((!log_path || *log_path) &&
        (!freopen(log_path ? log_path : "java-output.log", log_path ? "a" : "w", stderr) ||
         dup2(STDERR_FILENO, STDOUT_FILENO) < 0)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to open the JVM log");
        return 1;
    }

    char lib[PATH_MAX], java8_lib[PATH_MAX], rt_jar[PATH_MAX];
    if (snprintf(lib, sizeof(lib), "%s/lib", home) >= (int)sizeof(lib) ||
        snprintf(java8_lib, sizeof(java8_lib), "%s/lib/%s", home, java8_arch) >= (int)sizeof(java8_lib) ||
        snprintf(rt_jar, sizeof(rt_jar), "%s/lib/rt.jar", home) >= (int)sizeof(rt_jar)) {
        return 1;
    }
    const bool java8 = access(rt_jar, R_OK) == 0;
    const char *boot = java8 ? java8_lib : lib;
    // The Android port of HotSpot can lose pointer tags. This process only hosts the game.
    if (android_get_device_api_level() >= 30) {
        mallopt(M_BIONIC_SET_HEAP_TAGGING_LEVEL, M_HEAP_TAGGING_LEVEL_NONE);
    }
    void *jvm = load_library(boot, "server/libjvm.so");
    if (!jvm) {
        return 1;
    }
    const char *required[] = {"libverify.so", "libjava.so", "libnet.so", "libnio.so"};
    for (size_t i = 0; i < sizeof(required) / sizeof(required[0]); i++) {
        if (!load_library(boot, required[i])) {
            return 1;
        }
    }
    // JNI starts HotSpot directly, so preload the bundled agent's launcher dependencies.
    for (size_t i = 0; i < java_count; i++) {
        if (strncmp(java_args[i], "-agentpath:", 11) == 0 &&
            strstr(java_args[i], "/libinstrument.so=")) {
            if (!load_library(boot, java8 ? "jli/libjli.so" : "libjli.so") ||
                (java8 && !load_library(boot, "libtinyiconv.so"))) {
                return 1;
            }
            break;
        }
    }
    typedef jint (*create_fn)(JavaVM **, void **, void *);
    create_fn create = (create_fn)dlsym(jvm, "JNI_CreateJavaVM");
    if (!create) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "JNI_CreateJavaVM is unavailable");
        return 1;
    }

    char *properties[6] = {};
    JavaVMOption options[7 + BAMBOO_MAX_JAVA_ARGS] = {};
    int result = 1;
    if (asprintf(&properties[0], "-Djava.home=%s", home) < 0 ||
        asprintf(&properties[1], "-Dsun.boot.library.path=%s", boot) < 0 ||
        asprintf(&properties[2], "-Djava.class.path=%s", classpath) < 0 ||
        asprintf(&properties[3], "-Djava.library.path=%s", library_dir) < 0 ||
        asprintf(&properties[4], "-Duser.home=%s", game_dir) < 0 ||
        asprintf(&properties[5], "-Djava.io.tmpdir=%s", game_dir) < 0) {
        goto cleanup;
    }
    for (size_t i = 0; i < 6; i++) {
        options[i].optionString = properties[i];
    }
    for (size_t i = 0; i < java_count; i++) {
        options[i + 6].optionString = (char *)java_args[i];
    }
    jint option_count = (jint)(6 + java_count);
    if (exit_status_fd >= 0) {
        // HotSpot can terminate this process from System.exit before main returns.
        // Publish the code without waiting for the Activity or the render thread.
        atomic_store(&jvm_exit_status_fd, exit_status_fd);
        options[option_count++] = (JavaVMOption){"exit", (void *)report_jvm_exit};
    }

    JavaVMInitArgs init = {
        .version = JNI_VERSION_1_6,
        .nOptions = option_count,
        .options = options,
        .ignoreUnrecognized = JNI_FALSE,
    };
    JavaVM *vm = NULL;
    JNIEnv *env = NULL;
    jint status = create(&vm, (void **)&env, &init);
    if (status != JNI_OK) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "OpenJDK failed to initialize (%d)", status);
        fprintf(stderr, "OpenJDK failed to initialize (%d)\n", status);
        goto cleanup;
    }
    __android_log_print(ANDROID_LOG_INFO, TAG, "OpenJDK initialized");

    if (before_main && (!before_main(env) || (*env)->ExceptionCheck(env))) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Failed to prepare the JVM host");
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
        goto shutdown;
    }

    jclass main = (*env)->FindClass(env, main_class);
    jclass string = main ? (*env)->FindClass(env, "java/lang/String") : NULL;
    jmethodID entry = string ? (*env)->GetStaticMethodID(env, main, "main", "([Ljava/lang/String;)V") : NULL;
    jobjectArray args = entry ? (*env)->NewObjectArray(env, (jsize)game_count, string, NULL) : NULL;
    if (args && fill_arguments(env, args, game_args, game_count)) {
        (*env)->CallStaticVoidMethod(env, main, entry, args);
        result = (*env)->ExceptionCheck(env) ? 1 : 0;
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
    }
shutdown:
    if (destroy_vm) {
        (*vm)->DestroyJavaVM(vm);
    }

cleanup:
    atomic_store(&jvm_exit_status_fd, -1);
    for (size_t i = 0; i < sizeof(properties) / sizeof(properties[0]); i++) {
        free(properties[i]);
    }
    return result;
}
