#include "host.h"

#include <limits.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static pthread_mutex_t runtime_env_lock = PTHREAD_MUTEX_INITIALIZER;
static bool handoff_started;
static const char *actual_backend;
static char runtime_env_path[PATH_MAX];
static char runtime_env_header[2048];

// Only report library names. Application paths also contain "bamboo" and
// can disclose instance names, mapped worlds and unrelated resources.
static bool driver_library(const char *name) {
    static const char *const tokens[] = {
        "adreno", "kgsl", "vulkan", "gles", "egl", "mali", "mesa", "zink",
        "turnip", "panvk", "mobilegl", "bamboo", "swappy", "openal", "lwjgl",
        "sdl3", "freedreno", "gallium", "pvr", "powervr", "xclipse", "amdgpu"
    };
    if (!strstr(name, ".so")) return false;
    for (size_t i = 0; i < sizeof(tokens) / sizeof(tokens[0]); ++i) {
        if (strcasestr(name, tokens[i])) return true;
    }

    return false;
}

static void write_runtime_env_locked(const char *stage) {
    if (!runtime_env_path[0]) return;

    char tmp_path[PATH_MAX];
    const int tmp_len = snprintf(tmp_path, sizeof(tmp_path), "%s.tmp", runtime_env_path);
    if (tmp_len < 0 || (size_t)tmp_len >= sizeof(tmp_path)) return;

    FILE *out = fopen(tmp_path, "wb");
    if (!out) return;

    fprintf(out, "pid=%d\nstage=%s\ntime_epoch=%lld\n%s",
            (int)getpid(), stage ? stage : "unknown", (long long)time(NULL), runtime_env_header);
    if (actual_backend) fprintf(out, "backend=%s\n", actual_backend);

    FILE *maps = handoff_started ? fopen("/proc/self/maps", "r") : NULL;
    if (maps) {
        fputs("=== Mapped libraries ===\n", out);
        char seen[96][256];
        size_t count = 0;
        char line[4096];

        while (count < 96 && fgets(line, sizeof(line), maps)) {
            char *name = strrchr(line, '/');
            if (!name) continue;

            ++name;
            name[strcspn(name, "\r\n")] = 0;
            if (strlen(name) >= sizeof(seen[0]) || !driver_library(name)) continue;

            size_t i = 0;
            while (i < count && strcmp(seen[i], name)) ++i;
            if (i == count) {
                strcpy(seen[count++], name);
                fprintf(out, "%s\n", name);
            }
        }

        fclose(maps);
    }

    const bool failed = ferror(out);
    if (fclose(out) != 0 || failed || rename(tmp_path, runtime_env_path) != 0) {
        unlink(tmp_path);
    }
}

void bamboo_runtime_env_record(const BambooRuntimeEnv *env) {
    if (!env || !env->external_dir || !env->external_dir[0]) return;

    pthread_mutex_lock(&runtime_env_lock);
    const int path_len = snprintf(runtime_env_path, sizeof(runtime_env_path),
                                  "%s/runtime-env.txt", env->external_dir);

    if (path_len < 0 || (size_t)path_len >= sizeof(runtime_env_path)) {
        runtime_env_path[0] = '\0';
        pthread_mutex_unlock(&runtime_env_lock);
        return;
    }

    snprintf(runtime_env_header, sizeof(runtime_env_header),
             "device=%s\n"
             "soc_manufacturer=%s\n"
             "soc_model=%s\n"
             "requested_backend=%s\n"
             "lwjgl=%s\n"
             "vulkan_driver=%s\n"
             "requested_gl=%s\n"
             "selected_gl=%s\n"
             "gl_driver=%s\n"
             "gl_fallback=%s\n"
             "opengl_library=%s\n"
             "gl_vendor=%s\n"
             "gl_renderer=%s\n"
             "gl_version=%s\n",
             env->device_model ? env->device_model : "",
             env->soc_manufacturer ? env->soc_manufacturer : "",
             env->soc_model ? env->soc_model : "",
             env->backend ? env->backend : "",
             env->lwjgl ? env->lwjgl : "",
             env->vulkan_driver ? env->vulkan_driver : "",
             env->requested_gl ? env->requested_gl : "",
             env->selected_gl ? env->selected_gl : "",
             env->gl_driver ? env->gl_driver : "",
             env->gl_fallback ? env->gl_fallback : "",
             env->renderer_library ? env->renderer_library : "",
             env->gl_vendor ? env->gl_vendor : "",
             env->gl_renderer ? env->gl_renderer : "",
             env->gl_version ? env->gl_version : "");
    actual_backend = NULL;
    handoff_started = false;
    write_runtime_env_locked("launch");
    pthread_mutex_unlock(&runtime_env_lock);
}

static void *refresh_maps(void *unused) {
    (void)unused;
    pthread_mutex_lock(&runtime_env_lock);
    if (handoff_started) write_runtime_env_locked("handoff");

    pthread_mutex_unlock(&runtime_env_lock);

    return NULL;
}

void bamboo_runtime_env_handoff(bool native_vulkan) {
    pthread_mutex_lock(&runtime_env_lock);

    if (runtime_env_path[0] && !handoff_started) {
        actual_backend = native_vulkan ? "NativeVulkan" :
            bamboo_selected_gl()->name;
        pthread_t thread;
        handoff_started = pthread_create(&thread, NULL, refresh_maps, NULL) == 0;
        if (handoff_started) pthread_detach(thread);
    }

    pthread_mutex_unlock(&runtime_env_lock);
}
