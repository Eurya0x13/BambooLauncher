#ifndef BAMBOO_GUEST_LIFECYCLE_H
#define BAMBOO_GUEST_LIFECYCLE_H

#include <jni.h>
#include <stdbool.h>

// The bridge lives on the boot class path, independent of mod and probe loaders.
static inline bool bamboo_start_guest(JNIEnv *env) {
    jclass type = (*env)->FindClass(env, "dev/bamboo/game/GlibcWorker");
    if (!type) return false;

    jmethodID start = (*env)->GetStaticMethodID(env, type, "startGame", "()V");
    if (start) (*env)->CallStaticVoidMethod(env, type, start);

    (*env)->DeleteLocalRef(env, type);

    return start && !(*env)->ExceptionCheck(env);
}

static inline void bamboo_finish_guest(JNIEnv *env) {
    jclass type = (*env)->FindClass(env, "dev/bamboo/game/GlibcWorker");
    if (!type) return;

    jmethodID finish = (*env)->GetStaticMethodID(env, type, "finishGame", "()V");
    if (finish) (*env)->CallStaticVoidMethod(env, type, finish);

    (*env)->DeleteLocalRef(env, type);
}

#endif
