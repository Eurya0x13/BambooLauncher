#include "controller.h"
#include "host.h"
#define GLFW_INCLUDE_NONE
#include "glfw_pacing.h"
#include <android/log.h>
#include <android/trace.h>
#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>

static int64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static void wait_until(int64_t deadline) {
    struct timespec ts = {deadline / 1000000000, deadline % 1000000000};
    while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &ts, NULL) == EINTR) {}
}

static void *post_after_delay(void *opaque) {
    atomic_bool *posting = opaque;
    wait_until(now_ns() + 20000000);
    atomic_store(posting, true);
    glfwPostEmptyEvent();

    return NULL;
}

static bool check_windowless_wait(void) {
    // A normal poll must also consume previously posted empty events.
    glfwPostEmptyEvent();
    glfwPostEmptyEvent();
    glfwPollEvents();
    bool timed_out = false;
    for (int i = 0; i < 8 && !timed_out; ++i) {
        int64_t start = now_ns();
        glfwWaitEventsTimeout(.010);
        timed_out = now_ns() - start >= 10000000;
    }

    if (!timed_out) return false;

    atomic_bool posting = false;
    pthread_t worker;
    if (pthread_create(&worker, NULL, post_after_delay, &posting) != 0) return false;

    // Activity events are also valid wakeups during startup.
    for (int i = 0; i < 8 && !atomic_load(&posting); ++i) glfwWaitEvents();

    bool woke = atomic_load(&posting);
    pthread_join(worker, NULL);

    return woke && glfwGetError(NULL) == GLFW_NO_ERROR;
}

static bool run(GLFWwindow *window, FILE *samples, bool offer, unsigned seconds,
                const char *label) {
    void (*clear_color)(float, float, float, float) = (void *)glfwGetProcAddress("glClearColor");
    void (*clear)(unsigned) = (void *)glfwGetProcAddress("glClear");
    if (!clear_color || !clear) return false;

    const int64_t start = now_ns(), end = start + (int64_t)seconds * 1000000000;
    const int64_t period_ns = 1000000000 / BAMBOO_PACING_PROBE_FPS;
    int64_t previous = start;
    unsigned frames = 0, paced = 0, waits = 0;

    ATrace_beginSection(label);

    while (!glfwWindowShouldClose(window) && previous < end) {
        clear_color((frames % 61) / 60.f, .25f, .5f, 1.f);
        clear(0x4000);
        if (offer) bambooGlfwOfferFramePacing(window, 1000 * BAMBOO_PACING_PROBE_FPS);

        glfwSwapBuffers(window);

        if (bambooGlfwFrameWasPaced(window)) {
            ++paced;
        } else if (now_ns() < previous + period_ns) {
            ATrace_beginSection("BFP client limiter");
            wait_until(previous + period_ns);
            ATrace_endSection();
            ++waits;
        }

        ++frames;
        previous = now_ns();
        glfwPollEvents();
    }

    ATrace_endSection();
    __android_log_print(ANDROID_LOG_INFO, "BambooGame",
        "BFP_ROUND name=%s offer=%d frames=%u swappy=%u client_waits=%u tick_hz_milli=%d",
        label, offer, frames, paced, waits, bamboo_display_timing().physical_millihz);

    if (fprintf(samples, "%s\t%" PRId64 "\t%" PRId64 "\t%u\t%u\t%u\t%d\n", label, start, previous,
                frames, paced, waits, bamboo_display_timing().physical_millihz) < 0 ||
        fflush(samples) != 0)
        return false;

    return !glfwWindowShouldClose(window);
}

// Exercise the same public GLFW calls as a cooperating game on a real window.
static bool check_swap(GLFWwindow *window, void (*clear)(unsigned), FILE *report,
                       const char *name, bool expect_paced) {
    clear(0x4000);
    glfwSwapBuffers(window);
    int error = glfwGetError(NULL);
    bool paced = bambooGlfwFrameWasPaced(window);
    bool ok = error == GLFW_NO_ERROR && !glfwWindowShouldClose(window) && paced == expect_paced;

    fprintf(report, "%s\t%s\t%d\t%d\n", name, ok ? "PASS" : "FAIL", paced, error);

    return ok;
}

static bool wait_for_surface_cycle(GLFWwindow *window, const char *directory, FILE *report,
                                   unsigned cycle) {
    char path[PATH_MAX];
    int n = snprintf(path, sizeof(path), "%s/resumed-%u", directory, cycle);
    if (n < 0 || (size_t)n >= sizeof(path)) return false;

    fprintf(report, "surface_cycle_%u\tREADY\n", cycle);
    if (fflush(report) != 0) return false;

    int64_t deadline = now_ns() + INT64_C(60000000000);
    do {
        glfwPollEvents();
        if (access(path, F_OK) == 0) return true;
        wait_until(now_ns() + 10000000);
    } while (now_ns() < deadline && !glfwWindowShouldClose(window));

    fprintf(report, "surface_resume_%u\tFAIL\n", cycle);

    return false;
}

static bool run_checks(GLFWwindow *window, const char *directory, bool windowless_wait) {
    char path[PATH_MAX];
    int n = snprintf(path, sizeof(path), "%s/result.tsv", directory);
    if (n < 0 || (size_t)n >= sizeof(path)) return false;

    FILE *report = fopen(path, "w");
    if (!report) return false;

    void (*clear)(unsigned) = (void *)glfwGetProcAddress("glClear");
    BambooDisplayTiming display = bamboo_display_timing();
    fprintf(report, "case\tstatus\tpaced\tglfw_error\n");
    fprintf(report, "windowless_wait_and_post\t%s\n", windowless_wait ? "PASS" : "FAIL");
    bool ok = clear && glfwGetCurrentContext() == window && display.physical_millihz > 0;
    if (ok) {
        // On 120 Hz this exercises the game's explicit 30 FPS cap. Accommodate
        // devices that expose a lower effective refresh rate to the app.
        unsigned physical = (unsigned)display.physical_millihz;
        unsigned effective = display.effective_millihz > 0 ? (unsigned)display.effective_millihz
            : physical;
        unsigned ticks = (physical + effective - 1) / effective;

        if (ticks < 4) ticks = 4;

        const unsigned cap = physical / ticks;
        ok = check_swap(window, clear, report, "client_owns_first_frame", false);
        bambooGlfwOfferFramePacing(window, cap);
        glfwMakeContextCurrent(window);
        ok &= check_swap(window, clear, report, "same_context_preserves_offer", true);
        ok &= check_swap(window, clear, report, "offer_consumed_once", false);
        bambooGlfwOfferFramePacing(window, cap);
        fprintf(report, "explicit_cap_millihz\t%u\n", cap);
        ok &= check_swap(window, clear, report, "explicit_game_cap_accepted", true);

        if (!BAMBOO_ANDROID_FRAME_BASELINE[0] &&
            bamboo_present_timing(display, 1, physical).vblanks == 1) {
            const BambooPresentTiming target_120 = bamboo_present_timing(display, 1, 120000);
            const bool handoff_120 = target_120.vblanks == 1 &&
                bamboo_present_matches_rate(display, target_120, 120000);
            bambooGlfwOfferFramePacing(window, handoff_120 ? 120000 : physical);
            ok &= check_swap(window, clear, report,
                             handoff_120 ? "one_beat_120_handoff" : "one_beat_keeps_client_limiter",
                             handoff_120);

            if (handoff_120)
                ok &= check_swap(window, clear, report, "one_beat_offer_consumed_once", false);

            bambooGlfwOfferFramePacing(window, cap);
            ok &= check_swap(window, clear, report, "multi_beat_handoff_recovers", true);
        }

        bambooGlfwOfferFramePacing(window, cap);
        glfwMakeContextCurrent(NULL);
        ok &= glfwGetCurrentContext() == NULL && !bambooGlfwFrameWasPaced(window);
        glfwMakeContextCurrent(window);
        ok &= check_swap(window, clear, report, "detach_cancels_offer", false);
        glfwSwapInterval(0);
        bambooGlfwOfferFramePacing(window, cap);
        ok &= check_swap(window, clear, report, "vsync_off_keeps_client_limiter", false);
        glfwSwapInterval(1);

        // Two thirds of the physical refresh cannot be expressed in whole refresh periods.
        bambooGlfwOfferFramePacing(window, (unsigned)display.physical_millihz * 2 / 3);
        ok &= check_swap(window, clear, report, "unrepresentable_cap_keeps_client_limiter", false);
        bambooGlfwOfferFramePacing(window, cap);
        ok &= check_swap(window, clear, report, "handoff_recovers", true);

        // This renderer rejects a negative interval. A rejected request must
        // leave the previous usable interval available for system presentation.
        glfwSwapInterval(-1);
        bambooGlfwOfferFramePacing(window, cap);
        ok &= check_swap(window, clear, report, "rejected_interval_falls_back", false);
        glfwSwapInterval(1);
        bambooGlfwOfferFramePacing(window, cap);
        ok &= check_swap(window, clear, report, "accepted_interval_restores_handoff", true);

        // Keep the offer pending while Android retires and replaces this Surface.
        bambooGlfwOfferFramePacing(window, cap);

        if (wait_for_surface_cycle(window, directory, report, 1)) {
            ok &= check_swap(window, clear, report, "new_surface_drops_old_offer", false);
            ok &= check_swap(window, clear, report, "new_surface_client_owned", false);
            bambooGlfwOfferFramePacing(window, cap);
            ok &= check_swap(window, clear, report, "new_surface_accepts_fresh_offer", true);
        } else {
            ok = false;
        }

        // Rebuild again with no context current. The game does not repeat its VSync request.
        bambooGlfwOfferFramePacing(window, cap);
        glfwMakeContextCurrent(NULL);

        if (glfwGetCurrentContext() == NULL &&
            wait_for_surface_cycle(window, directory, report, 2)) {
            glfwMakeContextCurrent(window);

            if (glfwGetCurrentContext() == window) {
                ok &= check_swap(window, clear, report, "unbound_rebuild_discards_old_frame",
                                 false);
                ok &= check_swap(window, clear, report, "unbound_rebuild_drops_old_offer", false);
                bambooGlfwOfferFramePacing(window, cap);
                ok &= check_swap(window, clear, report, "unbound_rebuild_preserves_vsync", true);
            } else {
                ok = false;
            }
        } else {
            ok = false;
        }
    }

    ok = ok && windowless_wait;
    fprintf(report, "suite\t%s\n", ok ? "PASS" : "FAIL");

    return fclose(report) == 0 && ok;
}

int bamboo_launch(ANativeActivity *activity) {
    if (!bamboo_configure_mobilegl(activity->internalDataPath) || !glfwInit()) return 1;

    bamboo_pacing_start(activity, BAMBOO_MOBILEGL_LIBRARY);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 2);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    char path[PATH_MAX];
    int len = snprintf(path, sizeof(path), "%s/pacing-checks", activity->internalDataPath);
    bool testing = len >= 0 && (size_t)len < sizeof(path) && access(path, F_OK) == 0;
    bool windowless_wait = testing && check_windowless_wait();
    GLFWwindow *window = glfwCreateWindow(640, 360, "Bamboo frame pacing", NULL, NULL);
    bool ok = window && len >= 0 && (size_t)len < sizeof(path);
    FILE *samples = NULL;

    if (ok) {
        glfwMakeContextCurrent(window);
        glfwSwapInterval(1);

        if (testing) {
            ok = run_checks(window, path, windowless_wait);
            goto finish;
        }

        len = snprintf(path, sizeof(path), "%s/pacing-rounds.tsv", activity->internalDataPath);
        if (len >= 0 && (size_t)len < sizeof(path)) samples = fopen(path, "w");

        ok = samples != NULL;
        const char *labels[] = {"BFP A1", "BFP B1", "BFP B2", "BFP A2"};
        len = snprintf(path, sizeof(path), "%s/pacing-single-pair", activity->internalDataPath);
        ok = ok && len >= 0 && (size_t)len < sizeof(path);
        const unsigned rounds = ok && access(path, F_OK) == 0 ? 2 : 4;
        for (unsigned i = 0; ok && i < rounds; ++i) {
            bool offer = i == 1 || i == 2;
            char hold[PATH_MAX];
            int n = snprintf(hold, sizeof(hold), "%s/pacing-hold-%u", activity->internalDataPath,
                             i);

            if (n < 0 || (size_t)n >= sizeof(hold)) {
                ok = false;
                break;
            }

            // A thermal measurement can keep this exact workload running until it is steady.
            int64_t timeout = now_ns() + INT64_C(1200000000000);
            do {
                ok = run(window, samples, offer, 4, "BFP warmup");
                if (now_ns() >= timeout) ok = false;
            } while (ok && access(hold, F_OK) == 0);

            if (ok) ok = run(window, samples, offer, 12, labels[i]);
        }
    }
finish:
    if (samples && fclose(samples) != 0) ok = false;
    if (window) glfwDestroyWindow(window);

    bamboo_pacing_stop();
    glfwTerminate();

    return ok ? 0 : 1;
}
