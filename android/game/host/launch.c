#include "host.h"
#include "../glibc-worker/lifecycle.h"
#include "startup.h"
#include "performance_tuner.h"
#include "controller.h"
#include "lwjgl_native.h"
#include "jvm_tuning.h"
#include "game_trim.h"

#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <android/log.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/system_properties.h>
#include <unistd.h>

#ifndef BAMBOO_ANDROID_FRAME_BASELINE
#define BAMBOO_ANDROID_FRAME_BASELINE ""
#endif

#define TAG "BambooGame"
#define REQUEST_LIMIT (1024 * 1024)
#define ARRAY_LENGTH(array) (sizeof(array) / sizeof((array)[0]))

static bool prepare_game(JNIEnv *env) {
    if (!bamboo_start_guest(env) || !bamboo_startup_register(env)) return false;

    JavaVM *vm = NULL;
    if ((*env)->GetJavaVM(env, &vm) == JNI_OK) {
        bool pageout = bamboo_game_switch("BAMBOO_GAME_PAGEOUT", "debug.bamboo.game_pageout",
                                         true);
        bamboo_game_trim_start(vm, pageout);
    }
    return true;
}

static void finish_game(JNIEnv *env) {
    bamboo_game_trim_stop();
    bamboo_finish_guest(env);
}

#if BAMBOO_ANDROID_VULKAN_GAME
// invoke_main runs this callback on the launch thread before converting argv.
// Only opt into Vulkan after the agent has installed the SDL surface lifecycle.
static _Thread_local char graphics_backend[sizeof("opengl")];

static bool register_vulkan_game(JNIEnv *env) {
    jclass type = (*env)->FindClass(env, "java/lang/Boolean");
    jmethodID get = type
        ? (*env)->GetStaticMethodID(env, type, "getBoolean", "(Ljava/lang/String;)Z") : NULL;
    jstring key = get ? (*env)->NewStringUTF(env, "bamboo.android.vulkanPatched") : NULL;

    if (!key) return false;
    if ((*env)->CallStaticBooleanMethod(env, type, get, key)) {
        strlcpy(graphics_backend, "vulkan", sizeof(graphics_backend));
    } else {
        fprintf(stderr, "Bamboo graphics: Vulkan surface lifecycle unavailable - OpenGL\n");
        __android_log_print(ANDROID_LOG_WARN, TAG,
                            "Vulkan surface lifecycle unavailable, using OpenGL");
    }

    return prepare_game(env);
}
#endif


static void copy_gl_string(GLenum field, char *destination, size_t size) {
    const GLubyte *value = glGetString(field);
    if (value) {
        strlcpy(destination, (const char *)value, size);
    }
}

static void strip_newline(char *line) {
    size_t len = strlen(line);
    while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r')) {
        line[--len] = '\0';
    }
}

static bool load_cached_graphics(const char *data_dir, const char *fingerprint,
                                 GraphicsInfo *info) {
    if (!data_dir || !data_dir[0] || !fingerprint[0]) {
        return false;
    }

    char path[PATH_MAX];
    if (snprintf(path, sizeof(path), "%s/gl_identity.cache", data_dir) >= (int)sizeof(path)) {
        return false;
    }

    FILE *file = fopen(path, "r");
    if (!file) {
        return false;
    }

    char cached_fp[PROP_VALUE_MAX + 2];
    bool ok = fgets(cached_fp, sizeof(cached_fp), file) &&
              fgets(info->renderer, sizeof(info->renderer), file) &&
              fgets(info->vendor, sizeof(info->vendor), file) &&
              fgets(info->version, sizeof(info->version), file);
    fclose(file);

    if (!ok) {
        memset(info, 0, sizeof(*info));
        return false;
    }

    strip_newline(cached_fp);
    strip_newline(info->renderer);
    strip_newline(info->vendor);
    strip_newline(info->version);

    if (strcmp(cached_fp, fingerprint) != 0 || !info->renderer[0]) {
        memset(info, 0, sizeof(*info));
        return false;
    }

    return true;
}

static void save_cached_graphics(const char *data_dir, const char *fingerprint,
                                 const GraphicsInfo *info) {
    if (!data_dir || !data_dir[0] || !fingerprint[0] || !info->renderer[0]) {
        return;
    }

    char path[PATH_MAX], tmp[PATH_MAX];
    if (snprintf(path, sizeof(path), "%s/gl_identity.cache", data_dir) >= (int)sizeof(path) ||
        snprintf(tmp, sizeof(tmp), "%s/gl_identity.cache.tmp", data_dir) >= (int)sizeof(tmp)) {
        return;
    }

    FILE *file = fopen(tmp, "w");
    if (!file) {
        return;
    }

    int written = fprintf(file, "%s\n%s\n%s\n%s\n", fingerprint, info->renderer, info->vendor,
                          info->version);

    if (fclose(file) == 0 && written > 0) {
        if (rename(tmp, path) != 0) {
            unlink(tmp);
        }
    } else {
        unlink(tmp);
    }
}

static void configure_openal(const char *data_dir) {
    if (!data_dir || !data_dir[0] || getenv("ALSOFT_CONF")) {
        return;
    }

    char path[PATH_MAX], tmp[PATH_MAX];
    if (snprintf(path, sizeof(path), "%s/alsoft.conf", data_dir) >= (int)sizeof(path) ||
        snprintf(tmp, sizeof(tmp), "%s/alsoft.conf.tmp", data_dir) >= (int)sizeof(tmp)) {
        return;
    }

    FILE *file = fopen(tmp, "w");
    if (!file) {
        return;
    }

    // Disable OpenAL Soft's per-sample logf/expf output limiter and spline resampler
    // so idle and active audio mixing does not burn CPU on mobile cores.
    static const char config[] =
        "[general]\n"
        "output-limiter = false\n"
        "resampler = linear\n";
    const bool wrote = fwrite(config, 1, sizeof(config) - 1, file) == sizeof(config) - 1;

    if (fclose(file) == 0 && wrote && rename(tmp, path) == 0) {
        setenv("ALSOFT_CONF", path, 0);
    } else {
        unlink(tmp);
    }
}

static GraphicsInfo graphics_info(const char *data_dir) {
    GraphicsInfo info = {0};
    char fingerprint[PROP_VALUE_MAX] = {0};
    __system_property_get("ro.build.fingerprint", fingerprint);

    if (load_cached_graphics(data_dir, fingerprint, &info)) {
        return info;
    }

    EGLDisplay display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    if (display == EGL_NO_DISPLAY || !eglInitialize(display, NULL, NULL)) {
        return info;
    }

    const EGLint attributes[] = {
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT, EGL_NONE,
    };
    const EGLint surface_attributes[] = {EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE};
    const EGLint context_attributes[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    EGLConfig config;
    EGLint count;

    if (eglBindAPI(EGL_OPENGL_ES_API) &&
        eglChooseConfig(display, attributes, &config, 1, &count) && count > 0) {
        EGLSurface surface = eglCreatePbufferSurface(display, config, surface_attributes);
        EGLContext context = eglCreateContext(display, config, EGL_NO_CONTEXT, context_attributes);

        if (surface != EGL_NO_SURFACE && context != EGL_NO_CONTEXT &&
            eglMakeCurrent(display, surface, surface, context)) {
            copy_gl_string(GL_RENDERER, info.renderer, sizeof(info.renderer));
            copy_gl_string(GL_VENDOR, info.vendor, sizeof(info.vendor));
            copy_gl_string(GL_VERSION, info.version, sizeof(info.version));
            eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
        }

        if (context != EGL_NO_CONTEXT) {
            eglDestroyContext(display, context);
        }

        if (surface != EGL_NO_SURFACE) {
            eglDestroySurface(display, surface);
        }
    }

    eglTerminate(display);
    eglReleaseThread();
    save_cached_graphics(data_dir, fingerprint, &info);

    return info;
}

static char *request_path(ANativeActivity *activity) {
    JNIEnv *env = NULL;
    if ((*activity->vm)->AttachCurrentThread(activity->vm, &env, NULL) != JNI_OK) {
        return NULL;
    }

    char *path = NULL;
    jclass cls = (*env)->GetObjectClass(env, activity->clazz);
    jmethodID read = cls ? (*env)->GetMethodID(env, cls, "bambooLaunchFile", "()Ljava/lang/String;")
        : NULL;
    jstring value = read ? (*env)->CallObjectMethod(env, activity->clazz, read) : NULL;

    if (value && !(*env)->ExceptionCheck(env)) {
        const char *utf = (*env)->GetStringUTFChars(env, value, NULL);
        if (utf) {
            path = strdup(utf);
            (*env)->ReleaseStringUTFChars(env, value, utf);
        }
    }

    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
    }

    (*activity->vm)->DetachCurrentThread(activity->vm);

    return path;
}

int bamboo_launch(ANativeActivity *activity) {
    char *path = request_path(activity);
    FILE *request = path ? fopen(path, "rb") : NULL;
    free(path);

    if (!request) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Missing launch request");
        return 1;
    }

    char *buffer = malloc(REQUEST_LIMIT + 1);
    size_t size = buffer ? fread(buffer, 1, REQUEST_LIMIT + 1, request) : 0;
    bool ready = size > 0 && size <= REQUEST_LIMIT && !ferror(request);

    fclose(request);

    enum { HOME, DIRECTORY, LOCK, LOG, EXIT_STATUS, CLASSPATH, MAIN, LWJGL, LWJGL_NATIVES,
        JNA_DISPATCH, VULKAN_DRIVER, OPENGL_RENDERER, JAVA_COUNT, FIRST_ARG };
    const char *fields[FIRST_ARG + BAMBOO_MAX_JAVA_ARGS + BAMBOO_MAX_GAME_ARGS];
    size_t count = 0;
    size_t offset = 0;

    while (ready && offset < size && count < ARRAY_LENGTH(fields)) {
        char *end = memchr(buffer + offset, '\0', size - offset);
        if (!end) {
            break;
        }

        fields[count++] = buffer + offset;
        offset = (size_t)(end - buffer) + 1;
    }

    int result = 1;
    int lock = -1;
    int runtime_lock = -1;
    int exit_status_fd = -1;

    if (!ready || count < FIRST_ARG || offset != size) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid launch request");
        goto finish;
    }

    char *end = NULL;
    unsigned long java_count = strtoul(fields[JAVA_COUNT], &end, 10);

    if (end == fields[JAVA_COUNT] || *end || java_count > count - FIRST_ARG ||
        java_count > BAMBOO_MAX_JAVA_ARGS ||
        count - FIRST_ARG - java_count > BAMBOO_MAX_GAME_ARGS) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid launch argument counts");
        goto finish;
    }

    const BambooLwjglProfile *lwjgl = bamboo_lwjgl_profile(fields[LWJGL]);
    const bool legacy = lwjgl && lwjgl->legacy;
    bool vulkan_game = false;
    const char *gl_request = "opengl";
    GraphicsInfo graphics = {0};
    const char *mesa_loader = NULL;
    bool (*before_main)(JNIEnv *) = prepare_game;
#if BAMBOO_ANDROID_VULKAN_GAME
    vulkan_game = strcmp(fields[VULKAN_DRIVER], "opengl") != 0;
    if (vulkan_game) {
        const BambooVkDriver *driver = bamboo_vk_driver(fields[VULKAN_DRIVER]);
        if (driver && driver->bundled) mesa_loader = driver->library;
        if (!lwjgl || !lwjgl->sdl || !driver ||
            count - FIRST_ARG - java_count < 2 || strcmp(fields[count - 2], "--graphicsBackend") ||
            strcmp(fields[count - 1], "vulkan")) {
            __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid SDL Vulkan launch request");
            goto finish;
        }

        strlcpy(graphics_backend, "opengl", sizeof(graphics_backend));
        fields[count - 1] = graphics_backend;
        before_main = register_vulkan_game;
    }
    gl_request = fields[OPENGL_RENDERER];
#endif
    const char loader_key[] = "-Dbamboo.android.gameLoader=";
    bool mod_meter = false;

    for (size_t i = 0; i < java_count; i++) {
        const char *argument = fields[FIRST_ARG + i];
        if (strncmp(argument, loader_key, sizeof(loader_key) - 1) == 0) {
            const char *loader = argument + sizeof(loader_key) - 1;
            mod_meter = strcmp(loader, legacy ? "forge" : "neoforge") == 0;
        }
    }

    bamboo_startup_plan(mod_meter, lwjgl && !legacy);

    exit_status_fd = open(fields[EXIT_STATUS], O_WRONLY | O_CLOEXEC);

    if (exit_status_fd < 0) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to open the JVM exit status file");
        goto finish;
    }

    lock = open(fields[LOCK], O_WRONLY | O_CREAT | O_CLOEXEC, 0600);

    if (lock < 0 || flock(lock, LOCK_EX | LOCK_NB) != 0) {
        __android_log_print(ANDROID_LOG_ERROR, TAG,
                            "Game directory is already in use or unavailable");
        goto finish;
    }

    char runtime_lock_path[PATH_MAX];
    if (snprintf(runtime_lock_path, sizeof(runtime_lock_path), "%s/../.lock",
                 fields[HOME]) >= (int)sizeof(runtime_lock_path)) {
        goto finish;
    }

    runtime_lock = open(runtime_lock_path, O_RDONLY | O_CLOEXEC);

    if (runtime_lock < 0 || flock(runtime_lock, LOCK_SH | LOCK_NB) != 0 ||
        access(fields[HOME], F_OK) != 0) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Java runtime is unavailable or being updated");
        goto finish;
    }

    char libraries[PATH_MAX];
    Dl_info info;

    if (!dladdr((void *)bamboo_launch, &info) ||
        strlcpy(libraries, info.dli_fname, sizeof(libraries)) >= sizeof(libraries)) {
        goto finish;
    }

    char *separator = strrchr(libraries, '/');
    if (!separator) {
        goto finish;
    }

    *separator = '\0';

    char lwjgl_error[PATH_MAX + 256];
    if (!lwjgl) {
        snprintf(lwjgl_error, sizeof(lwjgl_error), "Unsupported LWJGL version %s", fields[LWJGL]);
    }

    if (!lwjgl || !bamboo_lwjgl_stage(lwjgl, libraries, fields[LWJGL_NATIVES],
                                     lwjgl_error, sizeof(lwjgl_error))) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "%s", lwjgl_error);
        FILE *log = fopen(fields[LOG], "a");
        if (log) {
            fprintf(log, "%s\n", lwjgl_error);
            fclose(log);
        }

        goto finish;
    }

    char renderer_library[PATH_MAX];

    // Resolve the GL fallback before LWJGL binds either API, never during a live context.
    const BambooRendererContext context = {
        .files = activity->externalDataPath && activity->externalDataPath[0]
            ? activity->externalDataPath : activity->internalDataPath,
        .log = fields[LOG], .legacy = legacy, .graphics = &graphics, .needs_pbuffer = lwjgl->sdl,
    };
    BambooRendererSelection selection;

    if (!bamboo_renderer_prepare(gl_request, &context, &selection)) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Invalid or unavailable OpenGL provider");
        goto finish;
    }

    const BambooGlProvider *gl = selection.provider;
    bamboo_select_gl(gl);

    if (snprintf(renderer_library, sizeof(renderer_library), "%s/%s",
                 libraries, gl->library) >= (int)sizeof(renderer_library)) goto finish;

    configure_openal(activity->internalDataPath);

    char window_library[PATH_MAX + 40], opengl[PATH_MAX + 55], openal[PATH_MAX + 50];
    char natives[PATH_MAX + 35], jna[PATH_MAX + 35], freetype[PATH_MAX + 50];
    char vulkan_library[PATH_MAX + 75];

    // Both LWJGL window bindings resolve the C API in this host library.
    snprintf(window_library, sizeof(window_library), "-Dorg.lwjgl.%s.libname=%s",
             lwjgl->sdl ? "sdl" : "glfw", info.dli_fname);
    snprintf(opengl, sizeof(opengl), "-Dorg.lwjgl.opengl.libname=%s", renderer_library);

    if (mesa_loader) {
        // RenderPearl passes LWJGL's resolved loader path to SDL and compares the two dispatch
        // pointers.
        snprintf(vulkan_library, sizeof(vulkan_library), "-Dorg.lwjgl.vulkan.libname=%s/%s",
                 libraries, mesa_loader);
    } else {
        snprintf(vulkan_library, sizeof(vulkan_library), "-Dorg.lwjgl.vulkan.libname=%s",
                 bamboo_vk_driver("system")->library);
    }

    snprintf(openal, sizeof(openal), "-Dorg.lwjgl.openal.libname=%s/libopenal.so", libraries);
    snprintf(natives, sizeof(natives), "-Dorg.lwjgl.librarypath=%s", fields[LWJGL_NATIVES]);
    const char *jna_directory = libraries;
    if (fields[JNA_DISPATCH][0]) {
        char installed[PATH_MAX], alias[PATH_MAX];
        jna_directory = fields[LWJGL_NATIVES];

        if (strchr(fields[JNA_DISPATCH], '/') ||
            snprintf(installed, sizeof(installed), "%s/%s", libraries,
                fields[JNA_DISPATCH]) >= (int)sizeof(installed) || snprintf(alias, sizeof(alias),
                    "%s/libjnidispatch.so", jna_directory) >= (int)sizeof(alias) ||
            access(installed, R_OK) != 0 || (unlink(alias) != 0 && errno != ENOENT) ||
            symlink(installed, alias) != 0) {
            __android_log_print(ANDROID_LOG_ERROR, TAG, "Unable to stage JNA dispatch %s",
                                fields[JNA_DISPATCH]);
            goto finish;
        }

        __android_log_print(ANDROID_LOG_INFO, TAG, "JNA dispatch: %s", fields[JNA_DISPATCH]);
    }

    snprintf(jna, sizeof(jna), "-Djna.boot.library.path=%s", jna_directory);

    // Point LWJGL at the APK's FreeType explicitly. The JRE may carry an older copy.
    snprintf(freetype, sizeof(freetype), "-Dorg.lwjgl.freetype.libname=%s/libfreetype.so",
             fields[LWJGL_NATIVES]);

    if (lwjgl->sdl && !bamboo_sdl_prepare()) {
        __android_log_print(ANDROID_LOG_ERROR, TAG,
                            "Unable to initialize the Bamboo SDL video driver");
        goto finish;
    }

    char model[PROP_VALUE_MAX], manufacturer[PROP_VALUE_MAX];
    if (!__system_property_get("ro.soc.model", model) &&
        !__system_property_get("ro.hardware.chipname", model)) {
        __system_property_get("ro.board.platform", model);
    }

    __system_property_get("ro.soc.manufacturer", manufacturer);
    char device[PROP_VALUE_MAX] = {0};
    __system_property_get("ro.product.model", device);
    if (!graphics.renderer[0]) graphics = graphics_info(activity->internalDataPath);

    FILE *diagnostics = fopen(fields[LOG], "a");
    if (diagnostics) {
        fprintf(diagnostics, "Bamboo graphics: %s / %s %s\n", device, manufacturer, model);
        fprintf(diagnostics, "Bamboo graphics: %s - %s / %s\n",
                gl->probe_label, graphics.renderer, graphics.version);
        fclose(diagnostics);
    }

    const BambooRuntimeEnv runtime_env = {
        .external_dir = activity->externalDataPath,
        .backend = vulkan_game ? "NativeVulkan"
            : (legacy && gl->present == BAMBOO_NATIVE_EGL ? "LegacyGLES" : gl->probe_label),
        .lwjgl = fields[LWJGL], .requested_gl = gl_request, .selected_gl = gl->name,
        .gl_driver = selection.probe.driver ? selection.probe.driver->id : NULL,
        .gl_fallback = selection.probe.failure,
        .vulkan_driver = fields[VULKAN_DRIVER], .renderer_library = gl->library,
        .gl_vendor = graphics.vendor, .gl_renderer = graphics.renderer,
        .gl_version = graphics.version, .soc_manufacturer = manufacturer, .soc_model = model,
        .device_model = device,
    };
    bamboo_runtime_env_record(&runtime_env);

    if (legacy) {
        __android_log_print(ANDROID_LOG_INFO, TAG,
                            "LWJGL 2 renderer: %s with Bamboo GL compatibility",
                            bamboo_glfw_egl_library());
        bamboo_legacy_renderer(renderer_library);
    } else {
        __android_log_print(ANDROID_LOG_INFO, TAG, "LWJGL %s renderer: %s", fields[LWJGL],
                            bamboo_glfw_egl_library());

        // Kopper presents through Vulkan WSI and has no native GLES swap to pace.
        if (gl->present == BAMBOO_NATIVE_EGL) bamboo_pacing_start(activity, renderer_library);
    }

    char cpu_option[PROP_VALUE_MAX + 32], manufacturer_option[PROP_VALUE_MAX + 40];
    char logical_cpus_option[64];
    char renderer_option[sizeof(graphics.renderer) + 32],
        vendor_option[sizeof(graphics.vendor) + 32];
    char version_option[sizeof(graphics.version) + 32];

    snprintf(cpu_option, sizeof(cpu_option), "-Dbamboo.android.soc=%s", model);
    snprintf(manufacturer_option, sizeof(manufacturer_option),
             "-Dbamboo.android.socManufacturer=%s", manufacturer);
    snprintf(logical_cpus_option, sizeof(logical_cpus_option), "-Dbamboo.android.logicalCpus=%ld",
             sysconf(_SC_NPROCESSORS_CONF));
    snprintf(renderer_option, sizeof(renderer_option), "-Dbamboo.android.glRenderer=%s",
             graphics.renderer);
    snprintf(vendor_option, sizeof(vendor_option), "-Dbamboo.android.glVendor=%s", graphics.vendor);
    snprintf(version_option, sizeof(version_option), "-Dbamboo.android.glVersion=%s",
             graphics.version);
    __android_log_print(ANDROID_LOG_INFO, TAG, "Android hardware: %s %s, GPU %s (%s)",
                        manufacturer, model, graphics.renderer, graphics.vendor);
    const char *host[] = {
        "-XX:-UsePerfData", "-Djava.awt.headless=true", "-Dorg.lwjgl.system.allocator=system",
        window_library, opengl, openal, natives, jna, cpu_option, manufacturer_option,
        renderer_option, vendor_option, version_option, logical_cpus_option,
        legacy ? "-Dbamboo.android.legacyMobileGL=true" : "-Dbamboo.android.legacyMobileGL=false",
    };
    const char *modern[] = { freetype, vulkan_library };
    // Keep the launcher's preflight reservations in launch/jvm.rs in sync.
    _Static_assert(ARRAY_LENGTH(host) == 15 && ARRAY_LENGTH(modern) == 2,
                   "Update the Android JVM argument budget");
    const size_t host_count = ARRAY_LENGTH(host) + (legacy ? 0 : ARRAY_LENGTH(modern));
    const char *options[BAMBOO_MAX_JAVA_ARGS];

    if (java_count > ARRAY_LENGTH(options) - host_count - (size_t)vulkan_game) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Too many JVM arguments");
        goto finish;
    }

    memcpy(options, fields + FIRST_ARG, java_count * sizeof(options[0]));
    memcpy(options + java_count, host, sizeof(host));
    if (!legacy) {
        memcpy(options + java_count + ARRAY_LENGTH(host), modern, sizeof(modern));
    }

    size_t options_count = java_count + host_count;
    if (vulkan_game) {
        options[options_count++] = "-Dbamboo.android.vulkanGame=true";
        __android_log_print(ANDROID_LOG_INFO, TAG, "SDL3 Vulkan loader=%s", fields[VULKAN_DRIVER]);
    }

    BambooJvmTuning tuning;

    if (!legacy) {
        const BambooCpuPools *pools = bamboo_cpu_pools();
        if (bamboo_game_switch("BAMBOO_DISABLE_JVM_TUNING", "debug.bamboo.disable_jvm_tuning",
                               false)) {
            __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_JVM_TUNING disabled=1");
        } else {
            const size_t initial_count = options_count;
            options_count = bamboo_jvm_append_defaults(options, java_count, options_count,
                                                       ARRAY_LENGTH(options), pools, &tuning);
            options_count = bamboo_jvm_append_periodic_gc(options, options_count,
                                                          ARRAY_LENGTH(options), fields[HOME]);
            char applied[512] = {0};
            size_t used = 0;

            for (size_t i = initial_count; i < options_count && used < sizeof(applied) - 1; ++i) {
                const size_t remaining = sizeof(applied) - used;
                const int wrote = snprintf(applied + used, remaining, " %s", options[i]);
                if (wrote < 0) break;

                used += (size_t)wrote < remaining ? (size_t)wrote : remaining - 1;
            }

            __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_JVM_TUNING defaults=%zu%s",
                                options_count - initial_count, applied);
        }
    }

    const char *const *game_args = fields + FIRST_ARG + java_count;
    size_t game_count = count - FIRST_ARG - java_count;
    const char *legacy_args[BAMBOO_MAX_GAME_ARGS];
    char width_text[16], height_text[16];

    if (legacy) {
        int width, height;
        if (game_count > ARRAY_LENGTH(legacy_args) - 4 || !bamboo_surface_size(&width, &height)) {
            __android_log_print(ANDROID_LOG_ERROR, TAG,
                                "Unable to set the LWJGL 2 startup framebuffer size");
            goto finish;
        }

        snprintf(width_text, sizeof(width_text), "%d", width);
        snprintf(height_text, sizeof(height_text), "%d", height);

        // Minecraft 1.12.2 creates the first framebuffer at the size given by its game arguments.
        memcpy(legacy_args, game_args, game_count * sizeof(legacy_args[0]));
        legacy_args[game_count++] = "--width";
        legacy_args[game_count++] = width_text;
        legacy_args[game_count++] = "--height";
        legacy_args[game_count++] = height_text;
        game_args = legacy_args;
    }

    // Minecraft initially owns the wait. A cooperating game can offer its
    // current cap to the presenter for each individual frame.
    __android_log_print(ANDROID_LOG_INFO, TAG,
                        "BAMBOO_FRAME_POLICY lwjgl=%s window_api=%s software_cap_owner=game "
                        "swap_interval_owner=game "
                        "swappy_path_compiled=%d",
                        fields[LWJGL], lwjgl->sdl ? "SDL3" : "GLFW",
                            !legacy && BAMBOO_ANDROID_SWAPPY);

    if (BAMBOO_ANDROID_FRAME_BASELINE[0]) {
        __android_log_print(ANDROID_LOG_INFO, TAG, "BAMBOO_FRAME_BASELINE name=%s",
                            BAMBOO_ANDROID_FRAME_BASELINE);
    }
#if BAMBOO_ANDROID_PERFORMANCE_TUNER
#if BAMBOO_ANDROID_SWAPPY
    bamboo_performance_tuner_start(activity, !legacy && bamboo_swappy_available());
#else
    bamboo_performance_tuner_start(activity, false);
#endif
#endif
    bamboo_startup_enter_jvm();
    result = bamboo_run_java(fields[HOME], libraries, fields[CLASSPATH], fields[DIRECTORY],
                             fields[LOG], fields[MAIN], options, options_count, game_args,
                             game_count, before_main, finish_game, true, exit_status_fd);

finish:
    bamboo_pacing_stop();
#if BAMBOO_ANDROID_PERFORMANCE_TUNER
    bamboo_performance_tuner_stop();
#endif
    if (runtime_lock >= 0) {
        close(runtime_lock);
    }

    if (lock >= 0) {
        close(lock);
    }

    if (exit_status_fd >= 0) {
        close(exit_status_fd);
    }

    free(buffer);

    return result;
}
