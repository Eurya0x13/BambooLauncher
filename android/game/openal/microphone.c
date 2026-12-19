// This translation unit is linked into Bamboo's Android OpenAL Soft library.
#include <jni.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <unistd.h>

static _Atomic(JavaVM *) art;
static jclass game_activity;
static jmethodID allow_capture;

// Called on the Activity thread. Keep only the class for the process lifetime.
JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeBindOpenAL(JNIEnv *env,
                                                                          jclass type) {
    if (atomic_load(&art)) return;

    JavaVM *vm;
    if ((*env)->GetJavaVM(env, &vm) != JNI_OK) return;

    allow_capture = (*env)->GetStaticMethodID(env, type, "allowMicrophoneCapture", "()Z");
    if (!allow_capture) return;

    game_activity = (*env)->NewGlobalRef(env, type);
    if (game_activity) atomic_store(&art, vm);
}

static bool ask(JNIEnv *env) {
    jboolean allowed = (*env)->CallStaticBooleanMethod(env, game_activity, allow_capture);
    if (!(*env)->ExceptionCheck(env)) return allowed == JNI_TRUE;

    (*env)->ExceptionDescribe(env);
    (*env)->ExceptionClear(env);

    return false;
}

static void *ask_from_art(void *result) {
    JavaVM *vm = atomic_load(&art);
    JNIEnv *env;

    if ((*vm)->AttachCurrentThread(vm, &env, NULL) == JNI_OK) {
        *(bool *)result = ask(env);
        (*vm)->DetachCurrentThread(vm);
    }

    return NULL;
}

bool bambooAllowMicrophoneCapture(void) {
    JavaVM *vm = atomic_load(&art);
    if (!vm) return false;

    // Never join a worker waiting for a permission result on the Android UI thread.
    if (gettid() == getpid()) {
        JNIEnv *env;
        return (*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) == JNI_OK && ask(env);
    }

    // The caller usually belongs to the game's HotSpot VM. Attach a fresh thread
    // to ART only for device opens. Neither playback nor capture reads enter JNI.
    bool allowed = false;
    pthread_t thread;
    if (pthread_create(&thread, NULL, ask_from_art, &allowed) != 0) return false;

    pthread_join(thread, NULL);

    return allowed;
}
