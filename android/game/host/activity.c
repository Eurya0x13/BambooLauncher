#include "host.h"
#include "startup.h"
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
#include "display_timeline.h"
#endif

#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
#include <android/api-level.h>
#endif
#include <android/log.h>
#include <android/window.h>
#include <android_native_app_glue.h>
#include <pthread.h>
#if BAMBOO_ANDROID_EMBEDDED_SESSION
#include <stdatomic.h>
#endif
#include <unistd.h>

#define TAG "BambooGame"

typedef struct {
    struct android_app *app;
    pthread_t thread;
    bool started;
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
    bool resumed, focused;
#endif
} Session;

static void finish_session(ANativeActivity *activity, int result) {
    JNIEnv *env = NULL;
    if ((*activity->vm)->AttachCurrentThread(activity->vm, &env, NULL) == JNI_OK) {
        jclass cls = (*env)->GetObjectClass(env, activity->clazz);
        jmethodID finish = cls ? (*env)->GetMethodID(env, cls, "bambooFinishGame", "(I)V") : NULL;

        if (finish) {
            (*env)->CallVoidMethod(env, activity->clazz, finish, (jint)result);
        }

        bool sent = finish && !(*env)->ExceptionCheck(env);
        if ((*env)->ExceptionCheck(env)) {
            (*env)->ExceptionDescribe(env);
            (*env)->ExceptionClear(env);
        }

        (*activity->vm)->DetachCurrentThread(activity->vm);

        if (sent) {
            return;
        }
    }

    ANativeActivity_finish(activity);
}

static void *run_session(void *opaque) {
    Session *session = opaque;
    pthread_setname_np(pthread_self(), "BambooRender");
    glfwInitHint(GLFW_PLATFORM, GLFW_PLATFORM_NULL);
    int result = bamboo_launch(session->app->activity);
    if (bamboo_finish_window() && result == 0) {
        result = 1;
    }

    bamboo_startup_stop();
    __android_log_print(result ? ANDROID_LOG_ERROR : ANDROID_LOG_INFO, TAG, "Game JVM exit %d",
                        result);
    finish_session(session->app->activity, result);

    return NULL;
}

static void app_command(struct android_app *app, int32_t command) {
    Session *session = app->userData;
    switch (command) {
        case APP_CMD_INIT_WINDOW:
            bamboo_set_window(app->window);
            if (!session->started && app->window) {
                if (pthread_create(&session->thread, NULL, run_session, session) == 0) {
                    session->started = true;
                } else {
                    __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to start render thread");
                    ANativeActivity_finish(app->activity);
                }
            }
            break;
        case APP_CMD_TERM_WINDOW:
            bamboo_retire_window();
            break;
        case APP_CMD_WINDOW_RESIZED:
            bamboo_resize_window(app->window);
            break;
        case APP_CMD_RESUME:
            bamboo_set_resumed(true);
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
            session->resumed = true;
#endif
            break;
        case APP_CMD_PAUSE:
            bamboo_set_resumed(false);
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
            session->resumed = false;
#endif
            break;
        case APP_CMD_GAINED_FOCUS:
        case APP_CMD_LOST_FOCUS:
            bamboo_set_focus(command == APP_CMD_GAINED_FOCUS);
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
            session->focused = command == APP_CMD_GAINED_FOCUS;
#endif
            break;
        case APP_CMD_CONFIG_CHANGED:
            bamboo_set_touch_density(AConfiguration_getDensity(app->config));
            break;
        case APP_CMD_DESTROY:
            bamboo_stop_window();
            break;
        default:
            break;
    }
}

static int32_t app_input(struct android_app *app, AInputEvent *event) {
    (void)app;
    return bamboo_on_input(event);
}

void android_main(struct android_app *app) {
#if BAMBOO_ANDROID_EMBEDDED_SESSION
    static atomic_bool session_active;
    if (atomic_exchange(&session_active, true)) {
        ANativeActivity_finish(app->activity);
        return;
    }
    if (!bamboo_reset_window_session()) {
        atomic_store(&session_active, false);
        ANativeActivity_finish(app->activity);
        return;
    }
#endif
    Session session = {.app = app};
    app->userData = &session;
    app->onAppCmd = app_command;
    app->onInputEvent = app_input;
    bamboo_set_touch_density(AConfiguration_getDensity(app->config));
    ANativeActivity_setWindowFlags(app->activity,
                                   AWINDOW_FLAG_FULLSCREEN | AWINDOW_FLAG_KEEP_SCREEN_ON, 0);

#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
    const bool has_display_timeline = android_get_device_api_level() >= 33;
#endif
    while (!app->destroyRequested) {
        struct android_poll_source *source = NULL;
        int timeout = -1;
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
        const bool observing = has_display_timeline && session.resumed && session.focused &&
                               session.started && app->window;
        bamboo_observe_display(observing);
#endif
#if BAMBOO_ANDROID_FRAME_TIMELINE
        // Detect when a tracing session starts while the looper is idle.
        timeout = observing ? 100 : -1;
#endif
        if (ALooper_pollOnce(timeout, NULL, NULL, (void **)&source) >= 0 && source) {
            source->process(app, source);
        }
    }
#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_observe_display(false);
#endif
    bamboo_stop_window();

    if (session.started) {
        pthread_join(session.thread, NULL);
    }

#if BAMBOO_ANDROID_DEADLINE_PACING || BAMBOO_ANDROID_FRAME_TIMELINE
    bamboo_detach_display_timeline();
#endif
    bamboo_retire_window();
#if BAMBOO_ANDROID_EMBEDDED_SESSION
    atomic_store(&session_active, false);
    __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_SESSION_CLOSED pid=%d", getpid());
#else
    // HotSpot is hosted for one game session in this dedicated process.
    _exit(0);
#endif
}
