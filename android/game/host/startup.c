#include "startup.h"
#include "host.h"
#include "startup_state.h"
#include "adpf.h"
#include "thread_sched.h"
#if BAMBOO_ANDROID_VULKAN_GAME
#include "display_timeline.h"
#include "controller.h"
#include "vulkan_rates.h"
#include "frame_rates.h"
#include "present_timing.h"
#endif

#include <android/log.h>
#include <stdio.h>
#include <pthread.h>
#include <stdatomic.h>

#define TAG "BambooGame"

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static atomic_bool active;
static bool last_submission_vulkan;
static void startup_submit(unsigned revision, bool accepted, bool vulkan);
// HotSpot and ART share only this value. No cross-VM references or render waits.
static atomic_int game_scene;

static void game_scene_changed(JNIEnv *env, jclass cls, jint scene) {
    (void)env;
    (void)cls;
    bamboo_adpf_scene((unsigned)scene);
    bamboo_thread_sched_scene((unsigned)scene);
    atomic_store_explicit(&game_scene, scene & 7, memory_order_relaxed);
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeThermalStatus(JNIEnv *env,
                                                                             jclass cls,
                                                                             jint status) {
    (void)env;
    (void)cls;
    bamboo_thread_sched_thermal(status);
}

JNIEXPORT jint JNICALL Java_dev_bamboo_game_GameActivity_nativeGameScene(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    return atomic_load_explicit(&game_scene, memory_order_relaxed);
}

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

#if BAMBOO_ANDROID_VULKAN_GAME
// The renderer configures and presents on the same thread.
static _Thread_local struct {
    unsigned surface_revision, size_revision, geometry_revision;
    bool compositor_rotation;
} vulkan_rotation;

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

static jint vulkan_pre_transform(JNIEnv *env, jclass cls, jint current, jint supported) {
    (void)env;
    (void)cls;
    const jint identity = VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR;
    const jint selected = supported & identity ? identity : current;
    vulkan_rotation.compositor_rotation = selected != current &&
        bamboo_sdl_vulkan_revision(&vulkan_rotation.surface_revision);

    if (vulkan_rotation.compositor_rotation) {
        vulkan_rotation.size_revision = bamboo_window_size_revision();
        vulkan_rotation.geometry_revision = bamboo_display_geometry_revision();
        __android_log_print(ANDROID_LOG_INFO, TAG,
                            "BAMBOO_VK_COMPOSITOR_ROTATION current=0x%x "
                            "preTransform=0x%x revision=%u",
                            (unsigned)current, (unsigned)selected,
                            vulkan_rotation.surface_revision);
    }

    // Re-assert the surface frame-rate vote once the new swapchain presents.
    bamboo_window_sync_frame_rate(true);

    return selected;
}

static jint vulkan_present(JNIEnv *env, jclass cls, jlong device, jlong queue, jlong info,
        jlong present_proc, jlong timing_proc, jboolean fifo) {
    (void)env;
    (void)cls;
    const uint64_t epoch = bamboo_frame_rates_hud_epoch();
    const bool startup_active = atomic_load_explicit(&active, memory_order_acquire);
    unsigned revision;
    const bool current = bamboo_sdl_vulkan_revision(&revision);
    const int64_t work_end_ns = bamboo_monotonic_ns();
    const int64_t cpu_end_ns = bamboo_adpf_cpu_time();
    const unsigned cap = current && fifo ? bamboo_pacing_limiter()->reported_cap_millihz : 0;
    BambooFpsSlot receipt = {0};
    const VkResult result =
                            bamboo_vulkan_queue_present(current ? epoch : 0, cap, &receipt,
                                (VkDevice)(uintptr_t)device, (VkQueue)(uintptr_t)queue,
                                (const VkPresentInfoKHR *)(uintptr_t)info,
                                (PFN_vkQueuePresentKHR)(uintptr_t)present_proc,
                                (PFN_vkGetPastPresentationTimingGOOGLE)(uintptr_t)timing_proc);

    // A Surface may have retired while the driver was presenting. This also
    // runs with the HUD hidden and after the startup overlay has gone away.
    unsigned after;
    const bool accepted = current && (result == VK_SUCCESS || result == VK_SUBOPTIMAL_KHR) &&
        bamboo_sdl_vulkan_revision(&after) && after == revision;

    bamboo_pacing_vulkan_present(accepted, receipt.period_ns ? &receipt : NULL);

    if (accepted) {
        bamboo_window_sync_frame_rate(false);
        bamboo_adpf_vulkan_complete(bamboo_pacing_target_millihz(), work_end_ns, cpu_end_ns);
    } else {
        bamboo_adpf_reset_frame();
    }

    static atomic_bool presented;
    static atomic_bool device_lost;

    if (startup_active && current && (result == VK_SUCCESS || result == VK_SUBOPTIMAL_KHR)
            && !atomic_exchange(&presented, true))
        fprintf(stderr, "Bamboo graphics frame: Vulkan\n");

    if (result == VK_ERROR_DEVICE_LOST && !atomic_exchange(&device_lost, true))
        fprintf(stderr, "Bamboo graphics error: VK_ERROR_DEVICE_LOST\n");

    if (startup_active && current) startup_submit(revision, accepted, true);

    // Android can repeat this advisory whenever the compositor rotates an
    // identity swapchain. Keep usable images until the window configuration changes.
    if (result == VK_SUBOPTIMAL_KHR && vulkan_rotation.compositor_rotation && accepted &&
        revision == vulkan_rotation.surface_revision &&
        bamboo_window_size_revision() == vulkan_rotation.size_revision &&
        bamboo_display_geometry_revision() == vulkan_rotation.geometry_revision) return VK_SUCCESS;

    return result;
}

static void vulkan_swapchain_destroyed(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    vulkan_rotation.compositor_rotation = false;
#if BAMBOO_ANDROID_DEADLINE_PACING
    bamboo_request_display_timeline(false);
#endif
    bamboo_vulkan_forget_swapchain();
}

static atomic_bool zink_present_hook_seen;

__attribute__((visibility("default"), used))
VkResult bamboo_zink_queue_present(VkDevice device, VkQueue queue, const VkPresentInfoKHR *info,
        PFN_vkQueuePresentKHR present, PFN_vkGetPastPresentationTimingGOOGLE timing) {
    atomic_store_explicit(&zink_present_hook_seen, true, memory_order_release);
    return bamboo_vulkan_queue_present(bamboo_frame_rates_hud_epoch(), bamboo_zink_frame_cap(),
                                       NULL, device, queue, info, present, timing);
}

__attribute__((visibility("default"), used))
void bamboo_zink_swapchain_destroyed(void) {
    bamboo_vulkan_forget_swapchain();
}

bool bamboo_zink_present_hook_active(void) {
    return atomic_load_explicit(&zink_present_hook_seen, memory_order_acquire);
}
#else
bool bamboo_zink_present_hook_active(void) {
    return false;
}
#endif

static void text_input_clicked(JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    bamboo_text_input_clicked();
}

bool bamboo_startup_register(JNIEnv *env) {
    update(BAMBOO_STARTUP_GAME, 0, 0);
    if (!bamboo_game_switch("BAMBOO_DISABLE_FPS_PACER", "debug.bamboo.disable_fps_pacer", false)) {
        bamboo_window_register_limiter(env);
    } else {
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_FPS_PACER disabled");
    }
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
            {"gameScene0", "(I)V", (void *)game_scene_changed},
            {"textInputClicked0", "()V", (void *)text_input_clicked},
#if BAMBOO_ANDROID_VULKAN_GAME
            {"vulkanSurfaceStale", "()Z", (void *)vulkan_surface_stale},
            {"awaitVulkanWindow", "()Z", (void *)await_vulkan_window},
            {"vulkanPreTransform", "(II)I", (void *)vulkan_pre_transform},
            {"vulkanPresent", "(JJJJJZ)I", (void *)vulkan_present},
            {"vulkanSwapchainDestroyed", "()V", (void *)vulkan_swapchain_destroyed},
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
    startup_submit(revision, accepted, false);
}

static void startup_submit(unsigned revision, bool accepted, bool vulkan) {
    if (!atomic_load_explicit(&active, memory_order_acquire)) return;

    pthread_mutex_lock(&lock);
    bool submitted = bamboo_startup_submit(&startup, &draw, revision,
        accepted && revision == bamboo_startup_surface_revision());
    if (submitted) last_submission_vulkan = vulkan;

    const bool ready = startup.handoff == BAMBOO_STARTUP_READY;
    pthread_mutex_unlock(&lock);

    if (submitted) {
        __android_log_print(ANDROID_LOG_INFO, TAG,
                            "BAMBOO_STARTUP_FRAME_QUEUED kind=%s revision=%u",
                            ready ? "game-frame" : "unclassified", revision);
    }
}

JNIEXPORT void JNICALL Java_dev_bamboo_game_GameActivity_nativeBeginStartup(JNIEnv *env,
                                                                            jclass cls) {
    (void)env;
    (void)cls;
    atomic_store_explicit(&game_scene, 0, memory_order_relaxed);
    bamboo_thread_sched_scene(0);
    reset_startup();
}

JNIEXPORT jintArray JNICALL Java_dev_bamboo_game_GameActivity_nativeStartupSnapshot(JNIEnv *env,
                                                                                    jclass cls) {
    (void)cls;
    pthread_mutex_lock(&lock);
    const BambooStartupProgress status = bamboo_startup_read(&startup,
                                                             bamboo_startup_surface_revision());
    const BambooStartupStage progress = status.stage == BAMBOO_STARTUP_SPLASH
        ? startup.progress.stage : status.stage;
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
    const bool vulkan = last_submission_vulkan;

    if (completed) atomic_store_explicit(&active, false, memory_order_release);

    pthread_mutex_unlock(&lock);

    if (completed) {
        bamboo_runtime_env_handoff(vulkan);
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_STARTUP_HANDOFF mode=%s revision=%u",
            expected == BAMBOO_STARTUP_READY ? "lifecycle" : "original-splash", revision);
    }

    return completed ? JNI_TRUE : JNI_FALSE;
}
