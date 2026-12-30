#include <android/log.h>
#include <android/native_activity.h>
#include <dlfcn.h>
#include <jni.h>
#include <stdbool.h>
#include <sys/stat.h>
#include <unistd.h>

#define DEV_METHOD(name) Java_com_eurya0x13_bamboo_launcher_DevApplication_##name

// Application and NativeActivity callbacks run on the main thread. Never replace a live entry.
static void *candidate;
static ANativeActivity_createFunc *entry;

JNIEXPORT jboolean JNICALL DEV_METHOD(isPrivate)(JNIEnv *env, jclass cls, jstring path,
                                                jboolean directory) {
    (void)cls;
    const char *name = (*env)->GetStringUTFChars(env, path, NULL);
    if (!name) return JNI_FALSE;

    struct stat st;
    int result = lstat(name, &st);
    (*env)->ReleaseStringUTFChars(env, path, name);
    if (result != 0 || st.st_uid != getuid() || (st.st_mode & 0077)) return JNI_FALSE;

    if (directory) return S_ISDIR(st.st_mode);
    return S_ISREG(st.st_mode) && st.st_nlink == 1 && !(st.st_mode & S_IWUSR);
}

// Check the entry before ART registers JNI symbols. Keep this reference until System.load
// takes its own reference, so constructors do not run twice.
JNIEXPORT jboolean JNICALL DEV_METHOD(prepare)(JNIEnv *env, jclass cls, jstring path) {
    (void)cls;
    if (entry || candidate) return JNI_FALSE;

    const char *name = (*env)->GetStringUTFChars(env, path, NULL);
    if (!name) return JNI_FALSE;

    candidate = dlopen(name, RTLD_NOW | RTLD_LOCAL);
    (*env)->ReleaseStringUTFChars(env, path, name);
    if (!candidate || !dlsym(candidate, "ANativeActivity_onCreate")) {
        __android_log_print(ANDROID_LOG_ERROR, "BambooDev", "Cannot bind launcher: %s", dlerror());
        if (candidate) dlclose(candidate);
        candidate = NULL;
        return JNI_FALSE;
    }
    return JNI_TRUE;
}

JNIEXPORT void JNICALL DEV_METHOD(finishLoad)(JNIEnv *env, jclass cls, jboolean success) {
    (void)env;
    (void)cls;
    if (success) entry = (ANativeActivity_createFunc *)dlsym(candidate, "ANativeActivity_onCreate");
    dlclose(candidate);
    candidate = NULL;
}

JNIEXPORT void ANativeActivity_onCreate(ANativeActivity *activity, void *state, size_t size) {
    if (!entry) {
        __android_log_print(ANDROID_LOG_ERROR, "BambooDev", "Launcher was not initialized");
        ANativeActivity_finish(activity);
        return;
    }

    entry(activity, state, size);
}
