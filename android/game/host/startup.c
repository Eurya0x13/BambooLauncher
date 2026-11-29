#include "startup.h"
#include "startup_state.h"
#if BAMBOO_ANDROID_VULKAN_QA
#include "host.h"
#include <vulkan/vulkan_core.h>
#endif

#include <android/log.h>
#include <pthread.h>
#include <stdatomic.h>

#define TAG "BambooGame"

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static atomic_bool active;
static BambooStartupState startup;
static _Thread_local BambooStartupDraw draw;

static void reset_startup(void) {
    pthread_mutex_lock(&lock);
    startup = (BambooStartupState){.progress.stage = BAMBOO_STARTUP_SURFACE};
    atomic_store_explicit(&active, true, memory_order_release);
    pthread_mutex_unlock(&lock);
}

void bamboo_startup_stop(void) {
    pthread_mutex_lock(&lock);
    startup = (BambooStartupState){0};
    atomic_store_explicit(&active, false, memory_order_release);
    pthread_mutex_unlock(&lock);
}

static bool update(BambooStartupStage stage, int completed, int total) {
    if (!atomic_load_explicit(&active, memory_order_acquire)) return false;
    pthread_mutex_lock(&lock);
    bamboo_startup_update(&startup, stage, completed, total);
    pthread_mutex_unlock(&lock);
    return true;
}

void bamboo_startup_enter_jvm(void) {
    update(BAMBOO_STARTUP_JVM, 0, 0);
}

void bamboo_startup_plan(bool mods, bool resources) {
    pthread_mutex_lock(&lock);
    if (startup.progress.stage == BAMBOO_STARTUP_SURFACE) {
        startup.plan_known = true;
        startup.has_mods = mods;
        startup.has_resources = resources;
    }
    pthread_mutex_unlock(&lock);
}

static void set_lifecycle(JNIEnv *env, jclass cls, jboolean required) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&lock);
    if (required && !startup.needs_game_frame) startup.handoff = BAMBOO_STARTUP_INACTIVE;
    startup.needs_game_frame = required == JNI_TRUE;
    pthread_mutex_unlock(&lock);
}

static void show_prompt(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    bamboo_startup_stop();
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_STARTUP_HANDOFF mode=prompt");
}

static void clear_frame(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    draw = (BambooStartupDraw){0};
}

static jboolean begin_frame(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    if (!atomic_load_explicit(&active, memory_order_acquire)) return JNI_FALSE;
    draw = (BambooStartupDraw){0};
    draw.begun = bamboo_startup_draw_revision(&draw.revision);
    if (draw.begun) update(BAMBOO_STARTUP_WAITING_FRAME, 0, 0);
    return JNI_TRUE;
}

static void frame_drawn(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    if (draw.begun) {
        draw.begun = false;
        draw.drawn = true;
    }
}

static jboolean progress(JNIEnv *env, jclass cls, jint stage, jint completed, jint total) {
    (void)env;
    (void)cls;
    if (stage != BAMBOO_STARTUP_MODS && stage != BAMBOO_STARTUP_RESOURCES) return JNI_FALSE;
    return update(stage, completed, total) ? JNI_TRUE : JNI_FALSE;
}

#if BAMBOO_ANDROID_VULKAN_QA
static jboolean vulkan_surface_stale(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    return bamboo_sdl_vulkan_surface_stale() ? JNI_TRUE : JNI_FALSE;
}

static jboolean await_vulkan_window(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    return bamboo_window_await() ? JNI_TRUE : JNI_FALSE;
}

static void vulkan_presented(JNIEnv *env, jclass cls, jint result) {
    (void)env;
    (void)cls;
    unsigned revision;
    if (!atomic_load_explicit(&active, memory_order_acquire) || !bamboo_sdl_vulkan_revision(&revision)) return;
    bamboo_startup_swap(revision, result == VK_SUCCESS || result == VK_SUBOPTIMAL_KHR);
}
#endif

bool bamboo_startup_register(JNIEnv *env) {
    update(BAMBOO_STARTUP_GAME, 0, 0);
    // This JNIEnv belongs to HotSpot. The resulting state is read by ART through its own JNI.
    jclass signals = (*env)->FindClass(env, "dev/bamboo/startup/StartupSignals");
    if (signals) {
        const JNINativeMethod methods[] = {
            {"setLifecycle", "(Z)V", (void *)set_lifecycle},
            {"showPrompt", "()V", (void *)show_prompt},
            {"clearFrame0", "()V", (void *)clear_frame},
            {"beginFrame0", "()Z", (void *)begin_frame},
            {"frameDrawn0", "()V", (void *)frame_drawn},
            {"progress", "(III)Z", (void *)progress},
#if BAMBOO_ANDROID_VULKAN_QA
            {"vulkanSurfaceStale", "()Z", (void *)vulkan_surface_stale},
            {"awaitVulkanWindow", "()Z", (void *)await_vulkan_window},
            {"vulkanPresented", "(I)V", (void *)vulkan_presented},
#endif
        };
        jmethodID connected = (*env)->GetStaticMethodID(env, signals, "connected", "()V");
        if (connected && (*env)->RegisterNatives(env, signals, methods,
            sizeof(methods) / sizeof(methods[0])) == JNI_OK) {
            (*env)->CallStaticVoidMethod(env, signals, connected);
        }
        (*env)->DeleteLocalRef(env, signals);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        set_lifecycle(env, NULL, JNI_FALSE);
    }
    return true;
}

void bamboo_startup_swap(unsigned revision, bool accepted) {
    if (!atomic_load_explicit(&active, memory_order_acquire)) return;
    pthread_mutex_lock(&lock);
    bool submitted = bamboo_startup_submit(&startup, &draw, revision,
        accepted && revision == bamboo_startup_surface_revision());
    const bool ready = startup.handoff == BAMBOO_STARTUP_READY;
    pthread_mutex_unlock(&lock);
    if (submitted) {
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_STARTUP_FRAME_QUEUED kind=%s revision=%u",
            ready ? "game-frame" : "unclassified", revision);
    }
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeBeginStartup(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    reset_startup();
}

JNIEXPORT jintArray JNICALL Java_dev_bamboo_game_GameActivity_nativeStartupSnapshot(JNIEnv *env, jclass cls) {
    (void)cls;
    pthread_mutex_lock(&lock);
    const BambooStartupProgress status = bamboo_startup_read(&startup, bamboo_startup_surface_revision());
    const BambooStartupStage progress = status.stage == BAMBOO_STARTUP_SPLASH ? startup.progress.stage : status.stage;
    const jint values[] = {status.stage, status.completed, status.total,
        bamboo_startup_milestones(&startup, progress),
        startup.plan_known ? bamboo_startup_milestones(&startup, BAMBOO_STARTUP_READY) : 0};
    pthread_mutex_unlock(&lock);
    const jsize length = sizeof(values) / sizeof(values[0]);
    jintArray snapshot = (*env)->NewIntArray(env, length);
    if (snapshot) (*env)->SetIntArrayRegion(env, snapshot, 0, length, values);
    return snapshot;
}

JNIEXPORT jboolean JNICALL Java_dev_bamboo_game_GameActivity_nativeCompleteStartup(
        JNIEnv *env, jclass cls, jint expected) {
    (void)env;
    (void)cls;
    pthread_mutex_lock(&lock);
    const unsigned revision = bamboo_startup_surface_revision();
    const bool completed = bamboo_startup_complete(&startup, revision, expected);
    if (completed) atomic_store_explicit(&active, false, memory_order_release);
    pthread_mutex_unlock(&lock);
    if (completed) {
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_STARTUP_HANDOFF mode=%s revision=%u",
            expected == BAMBOO_STARTUP_READY ? "lifecycle" : "original-splash", revision);
    }
    return completed ? JNI_TRUE : JNI_FALSE;
}
