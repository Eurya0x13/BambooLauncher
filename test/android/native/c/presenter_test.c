#define _POSIX_C_SOURCE 200809L
#include "present/controller.h"
#include "present/frame_rates.h"
#include "present/present_timing.h"

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <assert.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#if BAMBOO_ANDROID_DRAW_PACING
#include <GLFW/glfw3.h>
#include <time.h>
#endif

#if BAMBOO_ANDROID_DEADLINE_PACING
#include <android/native_window.h>
#include "present/display_timeline.h"
#endif

struct ANativeWindow { int placeholder; };
static struct ANativeWindow primary;
static int display_token, surface_token;
#if BAMBOO_ANDROID_SWAPPY && !BAMBOO_ANDROID_DEADLINE_PACING
static struct ANativeWindow other;
static int replacement_surface;
#endif
static unsigned generation;
static BambooPacingWindow state;
static EGLSurface current_surface = &surface_token;
static int native_interval = 1, min_interval;
static bool interval_fails;
#if BAMBOO_ANDROID_SWAPPY && BAMBOO_ANDROID_DEADLINE_PACING
static void (*interval_observer)(EGLDisplay, EGLSurface, EGLint, EGLBoolean);

void MobileGL_SetAndroidSwapIntervalObserver(void (*observer)(EGLDisplay, EGLSurface, EGLint,
                                                              EGLBoolean)) {
    interval_observer = observer;
}
#endif

typedef struct {
    BambooDisplayTiming timing;
    struct ANativeWindow *bound;
    uint64_t target;
    bool available;
    bool can_bind;
    bool submit_ok;
    EGLint submit_error;
    unsigned snapshots, binds, targets, swappy_submits, system_submits;
    unsigned order, detach_order, clear_order, zero_writes;
#if BAMBOO_ANDROID_DEADLINE_PACING
    unsigned votes;
    float requested_rate;
    bool reject_vote, reject_clear, reject_fixed;
#endif
#if BAMBOO_ANDROID_SWAPPY
    int64_t timestamp;
    unsigned timestamp_resets, timestamp_order;
    bool reject_auto_timestamp, reject_all_timestamps;
#endif
} PresenterMock;
static PresenterMock mock;

unsigned bamboo_display_revision(void) {
    return mock.timing.revision;
}

BambooDisplayTiming bamboo_display_timing(void) {
    mock.snapshots++;
    return mock.timing;
}

int android_get_device_api_level(void) {
    return 33;
}

int __android_log_print(int priority, const char *tag, const char *format, ...) {
    (void)priority;
    (void)tag;
    (void)format;
    return 0;
}

void bamboo_swappy_init(struct ANativeActivity *activity) {
    (void)activity;
}

void bamboo_swappy_shutdown(void) {}

EGLDisplay eglGetCurrentDisplay(void) {
    return &display_token;
}

EGLContext eglGetCurrentContext(void) {
    return &display_token;
}

EGLSurface eglGetCurrentSurface(EGLint which) {
    assert(which == EGL_DRAW);
    return current_surface;
}

EGLint eglGetError(void) {
    return EGL_BAD_MATCH;
}

EGLBoolean eglQuerySurface(EGLDisplay d, EGLSurface s, EGLint key, EGLint *out) {
    assert(d == &display_token && s == current_surface && key == EGL_CONFIG_ID);
    *out = 1;
    return EGL_TRUE;
}

EGLBoolean eglChooseConfig(EGLDisplay d, const EGLint *attrs, EGLConfig *config, EGLint n,
                           EGLint *count) {
    assert(d == &display_token && attrs[0] == EGL_CONFIG_ID && n == 1);
    *config = &display_token;
    *count = 1;
    return EGL_TRUE;
}

EGLBoolean eglGetConfigAttrib(EGLDisplay d, EGLConfig config, EGLint key, EGLint *value) {
    assert(d == &display_token && config == &display_token);
    assert(key == EGL_MIN_SWAP_INTERVAL || key == EGL_MAX_SWAP_INTERVAL);
    *value = key == EGL_MIN_SWAP_INTERVAL ? min_interval : 1;
    return EGL_TRUE;
}

EGLBoolean eglSwapInterval(EGLDisplay d, EGLint interval) {
    assert(d == &display_token);
    if (interval_fails) return EGL_FALSE;

    native_interval = interval;
    if (!interval) ++mock.zero_writes;
    if (interval != 0 || !mock.bound) mock.clear_order = ++mock.order;

    return EGL_TRUE;
}

bool bamboo_swappy_available(void) {
    return mock.available;
}

bool bamboo_swappy_bind(struct ANativeWindow *window, uint64_t target_ns) {
    assert(!mock.bound && target_ns && window == &primary);
    mock.binds++;

    if (!mock.can_bind) {
        return false;
    }

    mock.bound = window;
    mock.target = target_ns;

    return true;
}

bool bamboo_swappy_set_target(uint64_t target_ns) {
    assert(mock.bound && target_ns);
    mock.target = target_ns;
    mock.targets++;
    return true;
}

void bamboo_swappy_detach(void) {
    assert(mock.bound);
    mock.bound = NULL;
    mock.detach_order = ++mock.order;
}

EGLBoolean bamboo_swappy_submit(EGLDisplay display, EGLSurface surface, EGLint *error) {
    assert(mock.bound == &primary && display == &display_token && surface == &surface_token);
    assert(native_interval == 0);
    mock.swappy_submits++;
#if BAMBOO_ANDROID_SWAPPY
    mock.timestamp = INT64_C(12345678);
#endif
    *error = mock.submit_error;

    return mock.submit_ok ? EGL_TRUE : EGL_FALSE;
}

static void start_case(void) {
    bamboo_pacing_unbind(&state);
    state = (BambooPacingWindow){0};
    native_interval = 1;
    min_interval = 0;
    interval_fails = false;
    current_surface = &surface_token;
    mock = (PresenterMock){
        .timing = {.revision = 1, .physical_millihz = 120000, .effective_millihz = 120000},
        .available = true, .submit_ok = true, .submit_error = EGL_SUCCESS,
        .can_bind = true,
    };
    bamboo_pacing_interval(&state, 1, true);
    bamboo_pacing_bind(&state, &primary, ++generation);
    bamboo_pacing_interval(&state, 1, true);
}

static bool native_swap(struct ANativeWindow *window, bool full, EGLBoolean *result) {
    return bamboo_present_native_swap(&display_token, &surface_token, window, full, result);
}

static void check_budget(int64_t expected) {
    assert(bamboo_pacing_begin(&state) == expected);
    bamboo_pacing_end(false, EGL_BAD_SURFACE);
}

static void test_work_budget(void) {
    start_case();
    bamboo_pacing_interval(&state, 0, true);
    bamboo_pacing_offer(&state, 60000, true);
    check_budget(16666666);
    check_budget(8333333); // Never reuse a previous offer.
    bamboo_pacing_interval(&state, 1, true);
    bamboo_pacing_offer(&state, 90000, false);
    check_budget(11111111);
    bamboo_pacing_offer(&state, BAMBOO_FRAME_RATE_UNKNOWN, true);
    check_budget(8333333);
    mock.timing = (BambooDisplayTiming){2, 165000, 165000, 165000};
    bamboo_pacing_offer(&state, 60000, true);
    check_budget(16666666);
    mock.timing = (BambooDisplayTiming){3, 120000, 60000, 120000};
    bamboo_pacing_offer(&state, 120000, true);
    check_budget(16666666);
    mock.timing = (BambooDisplayTiming){.revision = 4};
    check_budget(0);
    bamboo_pacing_offer(&state, 20000, false);
    check_budget(50000000);
    bamboo_pacing_unbind(&state);
}

#if BAMBOO_ANDROID_SWAPPY && !BAMBOO_ANDROID_DEADLINE_PACING
static EGLBoolean reset_timestamp(EGLDisplay display, EGLSurface surface,
                                  EGLnsecsANDROID timestamp) {
    assert(display == &display_token && surface == current_surface);
    mock.timestamp_resets++;

    if (mock.reject_all_timestamps || (mock.reject_auto_timestamp && timestamp == INT64_MIN))
        return EGL_FALSE;

    mock.timestamp = timestamp;
    mock.timestamp_order = ++mock.order;

    return EGL_TRUE;
}

__eglMustCastToProperFunctionPointerType eglGetProcAddress(const char *name) {
    assert(!strcmp(name, "eglPresentationTimeANDROID"));
    return (__eglMustCastToProperFunctionPointerType)reset_timestamp;
}

static EGLBoolean mobilegl_swap(bool full) {
    EGLBoolean result = EGL_FALSE;
    if (!native_swap(&primary, full, &result)) {
        assert(!mock.bound);
        mock.system_submits++;
        return EGL_TRUE;
    }

    return result;
}

static void begin(unsigned cap) {
    bamboo_pacing_offer(&state, cap, true);
    bamboo_pacing_begin(&state);
}

static BambooSwapResult swap_at(bool full, unsigned cap) {
    begin(cap);
    const bool ok = mobilegl_swap(full) == EGL_TRUE;
    return bamboo_pacing_end(ok, EGL_SUCCESS);
}

static BambooSwapResult swap(bool full) {
    return swap_at(full, 30000);
}

static void test_one_submission_and_scope(void) {
    start_case();
    EGLBoolean result = EGL_TRUE;
    assert(!native_swap(&primary, true, &result) && result == EGL_TRUE);
    begin(30000);
    assert(!native_swap(&other, true, &result) && result == EGL_TRUE);
    assert(mock.binds == 0 && mock.swappy_submits == 0);
    assert(native_swap(&primary, true, &result) && result == EGL_TRUE);
    assert(native_swap(&primary, true, &result) && result == EGL_TRUE);
    assert(bamboo_pacing_end(true, EGL_SUCCESS).status == BAMBOO_SWAP_OK);
    assert(mock.binds == 1 && mock.swappy_submits == 1 && mock.system_submits == 0);
    assert(!native_swap(&primary, true, &result));
}

static void test_partial_and_vsync(void) {
    start_case();
    assert(swap(true).status == BAMBOO_SWAP_OK);
    assert(swap(false).status == BAMBOO_SWAP_OK);
    assert(mock.swappy_submits == 1 && mock.system_submits == 1);
    assert(mock.detach_order < mock.clear_order);

    assert(swap(true).status == BAMBOO_SWAP_OK);
    const unsigned first_detach = mock.detach_order;
    bamboo_pacing_interval(&state, 0, true);
    assert(swap(true).status == BAMBOO_SWAP_OK);
    assert(mock.swappy_submits == 2 && mock.system_submits == 2);
    assert(first_detach < mock.detach_order && mock.detach_order < mock.clear_order);
    bamboo_pacing_interval(&state, 1, true);
    assert(swap(true).status == BAMBOO_SWAP_OK && mock.swappy_submits == 3);
}

static void test_bind_failure(void) {
    start_case();
    mock.can_bind = false;
    begin(30000);
    assert(mobilegl_swap(true) == EGL_TRUE);
    assert(mobilegl_swap(true) == EGL_FALSE);
    assert(bamboo_pacing_end(true, EGL_SUCCESS).status == BAMBOO_SWAP_OK);
    assert(mock.binds == 1 && mock.swappy_submits == 0 && mock.system_submits == 1);
    assert(mock.clear_order == 0);
    mock.can_bind = true;
    assert(swap(true).status == BAMBOO_SWAP_OK && mock.binds == 1 && mock.system_submits == 2);
}

static void test_native_surface_replacement(void) {
    start_case();
    assert(swap(true).status == BAMBOO_SWAP_OK);
    begin(30000);
    EGLBoolean result = EGL_TRUE;
    current_surface = &replacement_surface;
    assert(!bamboo_present_native_swap(&display_token, &replacement_surface, &primary, false,
                                       &result));
    assert(bamboo_pacing_end(true, EGL_SUCCESS).status == BAMBOO_SWAP_OK);
    assert(mock.swappy_submits == 1 && mock.bound == NULL);
}

static void test_unavailable(void) {
    start_case();
    mock.available = false;
    assert(swap(true).status == BAMBOO_SWAP_OK);
    assert(mock.binds == 0 && mock.swappy_submits == 0 && mock.system_submits == 1);
}

static void test_swap_failure(EGLint error, BambooSwapStatus expected) {
    start_case();
    mock.submit_ok = false;
    mock.submit_error = error;
    begin(30000);
    assert(mobilegl_swap(true) == EGL_FALSE);
    assert(mobilegl_swap(true) == EGL_FALSE);
    const BambooSwapResult failure = bamboo_pacing_end(true, EGL_SUCCESS);
    assert(failure.status == expected);

    if (expected == BAMBOO_SWAP_ERROR) {
        assert(failure.error == error);
    }

    assert(mock.swappy_submits == 1 && mock.system_submits == 0);
    assert(failure.paced && !mock.bound);
    mock.submit_ok = true;
    assert(swap(true).status == BAMBOO_SWAP_OK && mock.binds == 1);
    assert(mock.system_submits == 1 && mock.swappy_submits == 1);

    bamboo_pacing_unbind(&state);
    mock.submit_error = EGL_SUCCESS;
    bamboo_pacing_bind(&state, &primary, ++generation);
    bamboo_pacing_interval(&state, 1, true);
    assert(swap(true).status == BAMBOO_SWAP_OK && mock.binds == 2 && mock.swappy_submits == 2);
}

static void test_rejected_interval(void) {
    start_case();
    assert(swap(true).paced && native_interval == 0);

    // MobileGL rejects the new request before touching the native driver.
    bamboo_pacing_interval(&state, -1, false);
    assert(state.interval == 1 && !state.accepted);
    const BambooSwapResult fallback = swap(true);
    assert(!fallback.paced && fallback.status == BAMBOO_SWAP_OK && native_interval == 1);

    // Recreating a Surface reapplies the last accepted virtual interval. The
    // outstanding rejected game request still prevents automatic handoff.
    bamboo_pacing_unbind(&state);
    bamboo_pacing_bind(&state, &primary, ++generation);
    assert(state.interval == 1 && !state.binding_confirmed);
    assert(eglSwapInterval(eglGetCurrentDisplay(), state.interval));
    bamboo_pacing_reapplied(&state, true);
    assert(!swap(true).paced && native_interval == 1);
    bamboo_pacing_interval(&state, 1, true);
    assert(swap(true).paced);

    // A new accepted game request can arrive after the last swap and before
    // detach. Restoration on the retiring surface must also use that new value.
    bamboo_pacing_interval(&state, 2, true);
    bamboo_pacing_interval(&state, -1, false);
    bamboo_pacing_unbind(&state);
    assert(state.interval == 2 && native_interval == 2);

    bamboo_pacing_bind(&state, &primary, ++generation);
    bamboo_pacing_interval(&state, 1, true);
    bamboo_pacing_unbind(&state);
    bamboo_pacing_bind(&state, &primary, ++generation);
    bamboo_pacing_reapplied(&state, false);
    assert(!swap(true).paced);
    bamboo_pacing_reapplied(&state, true);
    assert(swap(true).paced);
}

static void test_display_revision(void) {
    start_case();
    const unsigned attached = mock.snapshots;
    assert(swap(true).status == BAMBOO_SWAP_OK);
    assert(mock.snapshots == attached && mock.target == 33333332 && mock.binds == 1);
    mock.timing = (BambooDisplayTiming){.revision = 2, .physical_millihz = 90000,
                                      .effective_millihz = 90000};
    assert(swap(true).status == BAMBOO_SWAP_OK && mock.targets == 1);
    assert(mock.snapshots == attached + 1 && mock.target == 33333333 && mock.binds == 1);
    assert(swap(true).status == BAMBOO_SWAP_OK);
    assert(mock.snapshots == attached + 1 && mock.targets == 1);
}

static void test_display_cadence(void) {
    const int refresh_rates[] = {60000, 90000, 120000, 144000, 165000};
    for (size_t i = 0; i < sizeof(refresh_rates) / sizeof(refresh_rates[0]); ++i) {
        start_case();
        const int millihz = refresh_rates[i];
        mock.timing = (BambooDisplayTiming){.revision = 2, .physical_millihz = millihz,
            .effective_millihz = millihz};
        const BambooSwapResult explicit = swap_at(true, (unsigned)millihz);
        const BambooSwapResult implicit = swap_at(true, 0);
        const unsigned expected_swaps = millihz == 120000;

        assert(explicit.status == BAMBOO_SWAP_OK && explicit.paced == (expected_swaps != 0));
        assert(implicit.status == BAMBOO_SWAP_OK && !implicit.paced);
        assert(native_interval == 1 && mock.system_submits == 2 - expected_swaps &&
               mock.binds == expected_swaps && mock.swappy_submits == expected_swaps);
    }

    start_case();
    assert(swap(true).paced && native_interval == 0);
    assert(!swap_at(true, 0).paced && native_interval == 1 && !mock.bound);
    assert(mock.swappy_submits == 1 && mock.system_submits == 1 &&
           mock.detach_order < mock.clear_order);
    assert(mock.timestamp_resets == 1 && mock.timestamp == INT64_MIN &&
           mock.clear_order < mock.timestamp_order);
    assert(swap_at(true, 60000).paced && native_interval == 0);
    assert(mock.swappy_submits == 2 && mock.system_submits == 1 && mock.target == 16666666);
}

static void test_timestamp_restore(void) {
    start_case();
    assert(swap(true).paced);
    mock.reject_auto_timestamp = true;
    const BambooSwapResult fallback = swap_at(true, 0);
    assert(fallback.status == BAMBOO_SWAP_OK && !fallback.paced);
    assert(mock.timestamp_resets == 2 && mock.timestamp > 0 && mock.system_submits == 1);
    assert(!swap_at(true, 0).paced && mock.timestamp_resets == 2);

    start_case();
    assert(swap(true).paced);
    mock.reject_all_timestamps = true;
    const BambooSwapResult restored = swap_at(true, 0);
    assert(restored.status == BAMBOO_SWAP_OK && !restored.paced && native_interval == 1);
    assert(mock.timestamp_resets == 2 && mock.swappy_submits == 1 && mock.system_submits == 1);
    assert(!swap_at(true, 0).paced && mock.timestamp_resets == 2 && mock.system_submits == 2);
}

static void test_saved_interval_after_unbound_rebuild(void) {
    for (int interval = 0; interval <= 2; ++interval) {
        start_case();
        bamboo_pacing_interval(&state, interval, true);
        bamboo_pacing_offer(&state, 30000, true);
        bamboo_pacing_context_changed();
        bamboo_pacing_unbind(&state);
        bamboo_pacing_bind(&state, &primary, ++generation);
        assert(state.accepted && state.interval == interval && !state.binding_confirmed);

        // Rebind the context after the replacement Surface was published.
        bamboo_pacing_context_changed();
        bamboo_pacing_reapplied(&state, eglSwapInterval(eglGetCurrentDisplay(), state.interval));
        assert(native_interval == interval);
        bamboo_pacing_begin(&state);
        assert(mobilegl_swap(true));
        assert(!bamboo_pacing_end(true, EGL_SUCCESS).paced);
        assert(swap(true).paced == (interval == 1));
    }
}

static void test_wait_owner(void) {
    start_case();
    bamboo_pacing_offer(&state, 30000, true);
    bamboo_pacing_begin(&state);
    assert(mobilegl_swap(true));
    assert(bamboo_pacing_end(true, EGL_SUCCESS).paced && mock.target == 33333332);
    bamboo_pacing_begin(&state);
    assert(mobilegl_swap(true));
    assert(!bamboo_pacing_end(true, EGL_SUCCESS).paced && native_interval == 1);
    bamboo_pacing_offer(&state, 30000, true);
    bamboo_pacing_context_changed();
    bamboo_pacing_begin(&state);
    assert(mobilegl_swap(true));
    assert(!bamboo_pacing_end(true, EGL_SUCCESS).paced);
    start_case();
    mock.timing = (BambooDisplayTiming){.revision = 2, .physical_millihz = 90000,
        .effective_millihz = 90000};
    bamboo_pacing_offer(&state, 60000, true);
    bamboo_pacing_begin(&state);
    assert(mobilegl_swap(true));
    assert(!bamboo_pacing_end(true, EGL_SUCCESS).paced && mock.swappy_submits == 0);
    start_case();
    min_interval = 1;
    assert(!swap(true).paced && !mock.swappy_submits);
    start_case();
    interval_fails = true;
    assert(!swap(true).paced && !mock.swappy_submits);
    start_case();
    assert(swap(true).paced);
    interval_fails = true;
    bamboo_pacing_begin(&state);
    assert(!mobilegl_swap(true));
    assert(bamboo_pacing_end(false, EGL_BAD_MATCH).status == BAMBOO_SWAP_ERROR);
    assert(mock.system_submits == 0);
}

int main(void) {
    test_work_budget();
    test_wait_owner();
    test_display_cadence();
    test_timestamp_restore();
    test_saved_interval_after_unbound_rebuild();
    test_one_submission_and_scope();
    test_partial_and_vsync();
    test_bind_failure();
    test_native_surface_replacement();
    test_unavailable();
    test_swap_failure(EGL_SUCCESS, BAMBOO_SWAP_SKIPPED);
    test_swap_failure(EGL_CONTEXT_LOST, BAMBOO_SWAP_ERROR);
    test_display_revision();
    test_rejected_interval();
    bamboo_pacing_unbind(&state);
}
#endif

#if BAMBOO_ANDROID_DEADLINE_PACING
static const int64_t tick_ns = INT64_C(8333333);
static int64_t now_ns, target_ns;
static size_t slot_count;
static BambooDisplaySlot display_slots[3];
static bool stamp_ok;
static unsigned stamp_calls, reset_calls;
#if BAMBOO_ANDROID_DRAW_PACING
static bool timing_supported, timing_enabled, change_mode_during_wait;
static unsigned draw_waits, next_id_calls;

GLFWwindow *glfwGetCurrentContext(void) {
    return (GLFWwindow *)&state;
}
int glfwWindowShouldClose(GLFWwindow *window) {
    assert(window == glfwGetCurrentContext());
    return 0;
}
int glfwGetWindowAttrib(GLFWwindow *window, int attribute) {
    assert(window == glfwGetCurrentContext() && attribute == GLFW_FOCUSED);
    return 1;
}
void glfwWaitEventsTimeout(double seconds) {
    assert(seconds > 0);
    ++draw_waits;
    now_ns += (int64_t)(seconds * 1e9 + .5);
    if (change_mode_during_wait) ++mock.timing.revision;
}

EGLBoolean eglSurfaceAttrib(EGLDisplay display, EGLSurface surface, EGLint attribute,
                            EGLint value) {
    assert(display == &display_token && surface == current_surface &&
           attribute == EGL_TIMESTAMPS_ANDROID);
    timing_enabled = value == EGL_TRUE;
    return EGL_TRUE;
}

static EGLBoolean timestamps_supported(EGLDisplay display, EGLSurface surface, EGLint field) {
    assert(display == &display_token && surface == current_surface);
    if (field == EGL_COMPOSITION_LATCH_TIME_ANDROID) return EGL_FALSE;

    assert(field == EGL_RENDERING_COMPLETE_TIME_ANDROID ||
           field == EGL_DISPLAY_PRESENT_TIME_ANDROID);
    return timing_supported;
}

static EGLBoolean next_id(EGLDisplay display, EGLSurface surface, EGLuint64KHR *id) {
    assert(display == &display_token && surface == current_surface && timing_enabled);
    ++next_id_calls;
    *id = (EGLuint64KHR)now_ns;
    return EGL_TRUE;
}

static EGLBoolean read_timestamps(EGLDisplay display, EGLSurface surface, EGLuint64KHR id,
                                 EGLint count, const EGLint *fields, EGLnsecsANDROID *values) {
    assert(display == &display_token && surface == current_surface && timing_enabled && count > 0);

    for (EGLint i = 0; i < count; ++i)
        values[i] = (int64_t)id + (fields[i] == EGL_RENDERING_COMPLETE_TIME_ANDROID ? 10000000
                                   : 2 * tick_ns);

    return EGL_TRUE;
}
#endif

int32_t ANativeWindow_setFrameRate(ANativeWindow *window, float rate, int8_t compatibility) {
    assert(window == &primary);

    if (rate && compatibility == ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_FIXED_SOURCE) {
        if (mock.reject_vote || mock.reject_fixed) return -1;
    } else {
        assert(compatibility == ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT);
        assert(!rate || mock.reject_vote || mock.reject_fixed);
    }

    mock.votes++;
    if (rate ? mock.reject_vote : mock.reject_clear) return -1;

    mock.requested_rate = rate;

    return 0;
}

int32_t ANativeWindow_setFrameRateWithChangeStrategy(ANativeWindow *window, float rate,
                                                     int8_t compatibility, int8_t strategy) {
    assert(strategy == (rate ? ANATIVEWINDOW_CHANGE_FRAME_RATE_ALWAYS :
                        ANATIVEWINDOW_CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS));
    return ANativeWindow_setFrameRate(window, rate, compatibility);
}

int64_t bamboo_monotonic_ns(void) {
    return now_ns;
}

static bool timeline_requested;

void bamboo_request_display_timeline(bool requested) {
    timeline_requested = requested;
}

size_t bamboo_display_slots(BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS]) {
    memcpy(slots, display_slots, slot_count * sizeof(slots[0]));
    return slot_count;
}

const char *eglQueryString(EGLDisplay display, EGLint name) {
    assert(display == &display_token && name == EGL_EXTENSIONS);
#if BAMBOO_ANDROID_DRAW_PACING
    if (timing_supported) return "EGL_ANDROID_presentation_time EGL_ANDROID_get_frame_timestamps";
#endif
    return "EGL_ANDROID_presentation_time";
}

static EGLBoolean set_target(EGLDisplay display, EGLSurface surface, EGLnsecsANDROID target) {
    assert(display == &display_token && surface == current_surface && native_interval == 1);

    if (target == INT64_MIN) {
        reset_calls++;
        target_ns = target;
        return EGL_TRUE;
    }

    stamp_calls++;
    if (!stamp_ok) return EGL_FALSE;

    target_ns = target;

    return EGL_TRUE;
}

__eglMustCastToProperFunctionPointerType eglGetProcAddress(const char *name) {
#if BAMBOO_ANDROID_DRAW_PACING
    if (!strcmp(name, "eglGetFrameTimestampSupportedANDROID"))
        return (__eglMustCastToProperFunctionPointerType)timestamps_supported;
    if (!strcmp(name, "eglGetNextFrameIdANDROID"))
        return (__eglMustCastToProperFunctionPointerType)next_id;
    if (!strcmp(name, "eglGetFrameTimestampsANDROID"))
        return (__eglMustCastToProperFunctionPointerType)read_timestamps;
#endif
    assert(!strcmp(name, "eglPresentationTimeANDROID"));
    return (__eglMustCastToProperFunctionPointerType)set_target;
}

static void publish_slots(int64_t first_cutoff) {
    slot_count = sizeof(display_slots) / sizeof(display_slots[0]);

    for (size_t i = 0; i < slot_count; i++) {
        const int64_t cutoff = first_cutoff + (int64_t)i * tick_ns;
        display_slots[i] = (BambooDisplaySlot){
            .observed_ns = now_ns, .deadline_ns = cutoff, .present_ns = cutoff + tick_ns,
            .token = (int64_t)i, .revision = mock.timing.revision,
        };
    }
}

static void system_swap(unsigned ceiling) {
    if (ceiling) bamboo_pacing_offer(&state, ceiling, true);

    bamboo_pacing_begin(&state);
    EGLBoolean result = EGL_TRUE;
    assert(!native_swap(&primary, true, &result));
    mock.system_submits++;
    assert(native_swap(&primary, true, &result) && result == EGL_FALSE);
    assert(bamboo_pacing_end(true, EGL_SUCCESS).status == BAMBOO_SWAP_OK && !state.paced);
    bamboo_frame_rates_after_swap(true);
}

#if BAMBOO_ANDROID_SWAPPY
static BambooSwapResult swappy_120_swap(bool succeed) {
    mock.submit_ok = succeed;
    bamboo_pacing_offer(&state, 120000, true);
    bamboo_pacing_begin(&state);
    EGLBoolean result = EGL_FALSE;
    assert(native_swap(&primary, true, &result) && (result == EGL_TRUE) == succeed);
    assert(native_swap(&primary, true, &result) && (result == EGL_TRUE) == succeed);

    return bamboo_pacing_end(succeed, EGL_SUCCESS);
}

static void test_production_120_handoff(void) {
    start_case();
    stamp_ok = true;
    now_ns = INT64_C(30000000);
    publish_slots(now_ns + INT64_C(2000000));
    const unsigned stamps = stamp_calls;
    const unsigned resets = reset_calls;
    system_swap(60000);
    assert(stamp_calls == stamps + 1 && mock.swappy_submits == 0 && timeline_requested);

    BambooSwapResult handed_off = swappy_120_swap(true);
    assert(handed_off.status == BAMBOO_SWAP_OK && handed_off.paced && state.paced);
    assert(!timeline_requested);
    assert(mock.swappy_submits == 1 && mock.system_submits == 1 && native_interval == 0);
    assert(mock.target == (uint64_t)tick_ns && stamp_calls == stamps + 1 &&
           reset_calls == resets + 1);

    system_swap(60000);
    assert(stamp_calls == stamps + 2 && reset_calls == resets + 2 && native_interval == 1);
    assert(!mock.bound && mock.swappy_submits == 1 && mock.system_submits == 2);
    assert(mock.detach_order < mock.clear_order);

    BambooSwapResult failed = swappy_120_swap(false);
    assert(failed.status == BAMBOO_SWAP_SKIPPED && failed.paced && state.paced);
    assert(mock.swappy_submits == 2 && mock.system_submits == 2);
    system_swap(120000);
    assert(!state.paced && native_interval == 1 && !mock.bound && mock.system_submits == 3);

    start_case();
    system_swap(0);  // Every frame requires its own explicit offer.
    min_interval = 1;
    system_swap(120000);
    assert(mock.swappy_submits == 0 && native_interval == 1);

    start_case();
    mock.timing = (BambooDisplayTiming){.revision = 2, .physical_millihz = 144000,
        .effective_millihz = 144000};
    system_swap(120000);
    system_swap(144000);
    mock.timing = (BambooDisplayTiming){.revision = 3, .physical_millihz = 0,
        .effective_millihz = 120000};
    system_swap(120000);
    assert(mock.swappy_submits == 0 && mock.binds == 0);
    bamboo_pacing_unbind(&state);
}

static void test_native_interval_confirmation_and_replay(void) {
    start_case();
    assert(!bamboo_present_interval_confirmed(1, bamboo_present_interval_revision()));
    bamboo_present_start_native_hook(NULL, false);
    assert(interval_observer);
    const uint64_t before = bamboo_present_interval_revision();
    assert(!bamboo_present_interval_confirmed(1, before));
    interval_observer(&display_token, current_surface, 1, EGL_FALSE);
    assert(!bamboo_present_interval_confirmed(1, before));
    system_swap(120000);
    assert(mock.swappy_submits == 0 && mock.zero_writes == 0);

    interval_observer(&display_token, current_surface, 1, EGL_TRUE);
    assert(bamboo_present_interval_confirmed(1, before));
    assert(swappy_120_swap(true).paced);
    assert(swappy_120_swap(true).paced);
    assert(mock.zero_writes == 1);

    native_interval = 1; // MobileGL replayed the virtual interval while rebinding.
    interval_observer(&display_token, current_surface, 1, EGL_TRUE);
    assert(swappy_120_swap(true).paced);
    assert(mock.zero_writes == 2);
    system_swap(0);
    assert(native_interval == 1 && !mock.bound);

    bamboo_present_stop_native_hook();
    assert(!interval_observer);
}
#endif

static void test_composition_deadline(void) {
    start_case();
    stamp_ok = true;
    now_ns = INT64_C(30000000);
    const int64_t cutoff = now_ns + INT64_C(2000000);
    publish_slots(cutoff);
    system_swap(60000);
    assert(stamp_calls == 1 && target_ns == cutoff + tick_ns - tick_ns / 2 && native_interval == 1);
    assert(mock.system_submits == 1 && mock.order == 0);

    // One missed 60 FPS cutoff moves the target by three panel periods.
    now_ns = cutoff + 2 * tick_ns;
    publish_slots(now_ns);
    system_swap(60000);
    assert(stamp_calls == 2 && target_ns == cutoff + 4 * tick_ns - tick_ns / 2);

    // The system swap can use every beat when Swappy is unavailable.
    now_ns += tick_ns;
    publish_slots(now_ns + INT64_C(2000000));
    mock.available = false;
    system_swap(120000);
    mock.available = true;
    assert(stamp_calls == 2 && reset_calls == 1 && target_ns == INT64_MIN && native_interval == 1);
    now_ns += 3 * tick_ns;
    system_swap(60000);
    assert(stamp_calls == 2 && reset_calls == 1 && native_interval == 1);

    // Future candidates beyond two physical refreshes cannot grow the queue.
    publish_slots(now_ns + tick_ns + 1);
    system_swap(60000);
    assert(stamp_calls == 2);

    publish_slots(now_ns + INT64_C(2000000));
    system_swap(0);  // A missing offer never inherits the previous cap.
    system_swap(90000);
    assert(stamp_calls == 2 && native_interval == 1);

    stamp_ok = false;
    system_swap(60000);
    assert(stamp_calls == 3 && native_interval == 1);
    stamp_ok = true;
    system_swap(60000);
    assert(stamp_calls == 3 && native_interval == 1);

    start_case();
    publish_slots(now_ns + INT64_C(2000000));
    system_swap(60000);
    assert(stamp_calls == 4 && native_interval == 1);
    bamboo_pacing_unbind(&state);
    assert(native_interval == 1);
}

static void test_fractional_swap_and_vote_lifecycle(void) {
    start_case();
    stamp_ok = true;
    now_ns = INT64_C(100000000);
    const int64_t cutoff = now_ns + INT64_C(2000000);
    const unsigned stamps = stamp_calls;
    const unsigned resets = reset_calls;

    for (unsigned i = 0; i < 3; i++) {
        publish_slots(cutoff + i * tick_ns);

        for (size_t slot = 0; slot < slot_count; slot++) {
            display_slots[slot].present_ns = display_slots[slot].deadline_ns + tick_ns / 2;
        }

        system_swap(90000);
        assert(mock.votes == 1 && mock.requested_rate == 120.0f);
        assert(mock.system_submits == i + 1 && mock.swappy_submits == 0 && native_interval == 1);
        assert(stamp_calls == stamps + (i == 2));
        now_ns += tick_ns;
    }

    // The third frame skips the nearest refresh. Its timestamp lies between
    // that refresh and the selected one, while the first two used automatic EGL.
    assert(target_ns == cutoff + 3 * tick_ns);

    now_ns += tick_ns;
    publish_slots(now_ns + INT64_C(2000000));

    for (size_t slot = 0; slot < slot_count; slot++) {
        display_slots[slot].present_ns = display_slots[slot].deadline_ns + tick_ns / 2;
    }

    system_swap(90000);
    assert(mock.votes == 1 && stamp_calls == stamps + 1 && native_interval == 1);
    assert(reset_calls == resets + 1 && target_ns == INT64_MIN);

    mock.timing = (BambooDisplayTiming){.revision = 2, .physical_millihz = 90000,
        .effective_millihz = 90000};
    system_swap(90000);
    assert(mock.votes == 2 && mock.requested_rate == 90.0f && stamp_calls == stamps + 1);

    mock.reject_vote = true;
    mock.timing = (BambooDisplayTiming){.revision = 3, .physical_millihz = 120000,
        .effective_millihz = 120000, .max_millihz = 120000};
    system_swap(60000);
    assert(mock.votes == 4 && mock.requested_rate == 0);
    system_swap(60000);
    assert(mock.votes == 4);
    mock.reject_vote = false;
    now_ns += INT64_C(1000000000);
    system_swap(30000);
    assert(mock.votes == 5 && mock.requested_rate == 120.0f &&
           bamboo_pacing_display_vote() == 120000);
    assert(bamboo_pacing_target_millihz() == 120000);
    system_swap(0);
    assert(mock.votes == 5 && mock.requested_rate == 120.0f &&
           bamboo_pacing_display_vote() == 120000);

    // An idle 60 Hz active mode still votes the panel's peak refresh rate when capped, uncapped, or
    // VSync is off.
    mock.timing = (BambooDisplayTiming){
        .revision = 4, .physical_millihz = 60000, .effective_millihz = 60000,
            .max_millihz = 120000};
    bamboo_pacing_interval(&state, 0, true);
    system_swap(0);
    assert(mock.votes == 5 && mock.requested_rate == 120.0f &&
           bamboo_pacing_display_vote() == 120000);
    system_swap(144000);
    assert(mock.votes == 5 && mock.requested_rate == 120.0f &&
           bamboo_pacing_display_vote() == 120000);
    bamboo_pacing_interval(&state, 1, true);
    bamboo_pacing_unbind(&state);
    assert(mock.votes == 6 && mock.requested_rate == 0 && bamboo_pacing_display_vote() == 0);

    assert(bamboo_pacing_target_millihz() == 120000);
    mock.reject_fixed = true;

    // Non-EGL (Vulkan) surfaces still vote peak display rate, reapply after swapchain rebuild, and
    // clear on release.
    bamboo_pacing_vote_surface(&primary, 2);
    assert(mock.votes == 7 && mock.requested_rate == 120.0f &&
           bamboo_pacing_display_vote() == 120000);
    bamboo_pacing_vote_surface(&primary, 2);
    assert(mock.votes == 7);
    bamboo_pacing_reapply_surface_vote();
    bamboo_pacing_vote_surface(&primary, 2);
    assert(mock.votes == 8 && mock.requested_rate == 120.0f &&
           bamboo_pacing_display_vote() == 120000);
    bamboo_pacing_clear_surface_vote(&primary, 2);
    assert(mock.votes == 9 && mock.requested_rate == 0 && bamboo_pacing_display_vote() == 0);
    mock.reject_fixed = false;
}

static void test_tail_limit_votes(void) {
    start_case();
    mock.timing = (BambooDisplayTiming){.revision = 9, .physical_millihz = 120000,
        .effective_millihz = 120000, .max_millihz = 120000};
    BambooFpsPacer *p = bamboo_pacing_limiter();
    system_swap(0);
    assert(p->pending && p->vsync);
    bamboo_fps_plan(p, 60, mock.timing, now_ns);
    system_swap(0);

    // Display vote stays at peak refresh rate while ADPF target tracks the cap.
    assert(bamboo_pacing_display_vote() == 120000 && bamboo_pacing_target_millihz() == 60000 &&
           p->deadline);
    bamboo_fps_plan(p, 90, mock.timing, now_ns);
    system_swap(0);
    assert(bamboo_pacing_display_vote() == 120000 && bamboo_pacing_target_millihz() == 90000);
    system_swap(0);
    assert(bamboo_pacing_display_vote() == 120000 && bamboo_pacing_target_millihz() == 120000 &&
           !p->reported_cap_millihz);
    bamboo_pacing_interval(&state, 0, true);
    system_swap(0);
    assert(!p->vsync);
    bamboo_fps_plan(p, 60, mock.timing, now_ns);
    assert(bamboo_pacing_begin(&state) == 16666666);
    bamboo_pacing_end(false, EGL_BAD_SURFACE);
    assert(!p->pending && !p->reported_cap_millihz);
    bamboo_pacing_unbind(&state);
    bamboo_pacing_vulkan_present(true, NULL);
    assert(!p->vsync && p->pending);
    bamboo_fps_plan(p, 60, mock.timing, now_ns);
    bamboo_pacing_vote_surface(&primary, 2);
    assert(bamboo_pacing_target_millihz() == 60000 && mock.requested_rate == 120.0f);
    bamboo_pacing_vulkan_present(true, NULL);
    assert(p->reported_cap_millihz == 60000);
    bamboo_pacing_vulkan_present(true, NULL);
    bamboo_pacing_vote_surface(&primary, 2);
    assert(bamboo_pacing_target_millihz() == 120000 && mock.requested_rate == 120.0f);
    bamboo_pacing_vulkan_present(false, NULL);
    assert(!p->pending);
    bamboo_pacing_clear_surface_vote(&primary, 2);
}

static void test_surplus_submissions(void) {
    const unsigned caps[] = {130000, 140000, 0};
    for (unsigned c = 0; c < sizeof caps / sizeof caps[0]; ++c) {
        start_case();
        const unsigned cap = caps[c];
        const int64_t step = INT64_C(1000000000000) / (cap ? cap : 135000);
        const unsigned stamps = stamp_calls, resets = reset_calls;

        now_ns = INT64_C(100000000);
        stamp_ok = true;
        slot_count = 0;
#if BAMBOO_ANDROID_DRAW_PACING
        draw_waits = 0;
#endif
        for (unsigned i = 0; i < 8; ++i) {
            system_swap(cap);
            assert(!timeline_requested);
            now_ns += step;
        }

        // The first frame can reach the next refresh. Only a second
        // submission before the same cutoff needs a presentation hint.
        const int64_t cutoff = now_ns + tick_ns - 100000;
        publish_slots(cutoff);
        system_swap(cap);
        assert(timeline_requested && stamp_calls == stamps && mock.requested_rate == 120.0f);
        now_ns += step;
        system_swap(cap);
        assert(stamp_calls == stamps + 1 && target_ns == cutoff + 2 * tick_ns - tick_ns / 2);
        assert(mock.system_submits == 10 && !mock.swappy_submits && native_interval == 1);
        now_ns += step;
        publish_slots(cutoff + tick_ns);
        system_swap(cap);
        assert(reset_calls == resets + 1 && stamp_calls == stamps + 1);
        assert(target_ns == INT64_MIN && !state.paced);

        if (c == 0) {
            ++mock.timing.revision;
        } else if (c == 1) {
            now_ns += 2 * tick_ns;
        } else {
            now_ns += step;
            bamboo_pacing_begin(&state);
            assert(timeline_requested);
            assert(bamboo_pacing_end(false, EGL_BAD_SURFACE).status == BAMBOO_SWAP_ERROR);
        }

        now_ns += step;
        system_swap(cap);
        assert(!timeline_requested);
        bamboo_pacing_interval(&state, 0, true);

        for (unsigned i = 0; i < 20; ++i) {
            now_ns += step;
            publish_slots(now_ns + 1000000);
            system_swap(cap);
            assert(!timeline_requested && stamp_calls == stamps + 1 && !state.paced);
        }

        bamboo_pacing_interval(&state, 1, true);

        for (unsigned i = 0; i < 20; ++i) {
            now_ns += 2 * tick_ns;
            system_swap(cap);
            assert(!timeline_requested);
        }
#if BAMBOO_ANDROID_DRAW_PACING
        assert(draw_waits == 0);
#endif
        bamboo_pacing_unbind(&state);
    }
}

static void test_failed_vote_clear_retries(void) {
    start_case();
    now_ns = INT64_C(100000000);
    system_swap(90000);
    mock.timing = (BambooDisplayTiming){.revision = 2, .physical_millihz = 0,
        .effective_millihz = 0};
    mock.reject_clear = true;
    system_swap(0);
    assert(mock.votes == 2 && mock.requested_rate == 120.0f);
    mock.reject_clear = false;
    system_swap(0);
    assert(mock.votes == 2);
    now_ns += INT64_C(1000000000);
    system_swap(0);
    assert(mock.votes == 3 && mock.requested_rate == 0);
}

#if BAMBOO_ANDROID_DRAW_PACING
static void test_tail_sampling(void) {
    const int caps[] = {90, 120, 60, 40, 30};
    for (unsigned i = 0; i < sizeof caps / sizeof caps[0]; i++) {
        start_case();
        timing_supported = true;
        timing_enabled = false;
        now_ns = INT64_C(200000000);
        BambooFpsPacer *p = bamboo_pacing_limiter();
        system_swap(0);
        bamboo_fps_plan(p, caps[i], mock.timing, now_ns);
        p->last_wake_ns = now_ns;
        stamp_ok = true;
        now_ns += caps[i] == 90 ? 9000000 : 5000000;
        publish_slots(now_ns + 5000000);
        system_swap(0);
        assert(timing_enabled == (caps[i] <= 60));

        if (caps[i] == 90) {
            assert(p->deadline && !p->slot.deadline_ns);
            assert(!bamboo_fps_plan(p, 90, mock.timing, now_ns));
            p->last_wake_ns = now_ns;
            now_ns += 9000000;
            publish_slots(now_ns + 5000000);
            system_swap(0);
            assert(p->deadline && !p->slot.deadline_ns);
            assert(bamboo_fps_plan(p, 90, mock.timing, now_ns) == now_ns + 2111111);
        } else if (caps[i] == 60) {
            assert(p->slot.deadline_ns == now_ns + 5000000);

            for (int j = 0; j < 3; ++j) {
                p->last_wake_ns = bamboo_fps_plan(p, 60, mock.timing, now_ns);
                now_ns += 2 * tick_ns;
                publish_slots(now_ns + 5000000);

                if (j == 2) {
                    for (unsigned k = 0; !bamboo_frame_rates_draw_feedback().gpu_tail_ns &&
                         k < 1000; ++k)
                        nanosleep(&(struct timespec){.tv_nsec = 1000000}, NULL);
                }

                system_swap(0);
            }

            assert(p->slot.advance_ns > 0 && p->slot.advance_ns <= tick_ns / 2);
        }

        bamboo_pacing_unbind(&state);
    }
}

static void prime_draw_feedback(void) {
    start_case();
    now_ns = INT64_C(200000000);
    timing_supported = true;
    stamp_ok = true;
    draw_waits = 0;

    for (int i = 0; i < 3; ++i) {
        assert(!bamboo_pacing_prepare_draw(&state, 90));
        system_swap(90000);
        now_ns += INT64_C(11111111);
    }

    assert(timing_enabled && draw_waits == 0);

    for (unsigned i = 0; !bamboo_frame_rates_draw_feedback().budget_ns && i < 1000; ++i)
        nanosleep(&(struct timespec){.tv_nsec = 1000000}, NULL);

    assert(bamboo_frame_rates_draw_feedback().budget_ns == INT64_C(10000000));
}

static void test_draw_pacing_and_fallback(void) {
    prime_draw_feedback();
    const int64_t cutoff = now_ns + 2 * tick_ns;
    publish_slots(cutoff);
    const unsigned stamps = stamp_calls;
    const unsigned resets = reset_calls;
    assert(bamboo_pacing_prepare_draw(&state, 90));
    assert(draw_waits == 1 && now_ns == cutoff - INT64_C(10500000));
    const unsigned ids = next_id_calls;
    bamboo_frame_rates_show(true);
    bamboo_pacing_offer(&state, 90000, false);
    system_swap(0);
    assert(next_id_calls == ids + 1);
    assert(timeline_requested);
    assert(stamp_calls == stamps + 1 && target_ns == cutoff + tick_ns - tick_ns / 2);
    assert(mock.system_submits == 4 && !mock.swappy_submits && native_interval == 1);
    bamboo_frame_rates_show(false);

    assert(!bamboo_pacing_prepare_draw(&state, 60));
    system_swap(0);
    assert(reset_calls == resets + 1 && target_ns == INT64_MIN);
    assert(!timeline_requested);
    system_swap(0);
    assert(!timing_enabled);
    assert(draw_waits == 1);

    prime_draw_feedback();
    publish_slots(now_ns + tick_ns);
    const unsigned interrupted_stamps = stamp_calls;
    change_mode_during_wait = true;

    // The Java limiter must still skip this frame after the native wait ran.
    assert(bamboo_pacing_prepare_draw(&state, 90) && draw_waits == 1);
    change_mode_during_wait = false;
    bamboo_pacing_offer(&state, 90000, false);
    system_swap(0);
    assert(stamp_calls == interrupted_stamps && !timing_enabled && native_interval == 1);
    assert(mock.votes == 1 && mock.requested_rate == 120.0f);

    prime_draw_feedback();
    const int64_t entered = now_ns;
    slot_count = 0;
    assert(!bamboo_pacing_prepare_draw(&state, 90));
    assert(draw_waits == 0 && now_ns == entered);
    system_swap(90000);
    assert(mock.votes == 1 && mock.requested_rate == 120.0f);

    start_case();
    timing_supported = false;

    for (int i = 0; i < 4; ++i) {
        assert(!bamboo_pacing_prepare_draw(&state, 90));
        system_swap(90000);
        now_ns += INT64_C(11111111);
    }

    assert(draw_waits == 0 && !timing_enabled && !bamboo_frame_rates_draw_feedback().budget_ns);
#if BAMBOO_ANDROID_SWAPPY
    bamboo_present_start_native_hook(NULL, false);
    assert(interval_observer);
    interval_observer(&display_token, current_surface, 1, EGL_TRUE);
    prime_draw_feedback();
    assert(mock.order == 0); // Draw pacing reuses the accepted native interval.
    bamboo_present_stop_native_hook();
#endif
    bamboo_pacing_unbind(&state);
}

static void test_draw_automatic_timestamp(void) {
    prime_draw_feedback();
    const int64_t cutoff = now_ns + 2 * tick_ns;
    const unsigned stamps = stamp_calls;
    const unsigned resets = reset_calls;

    for (unsigned i = 0; i < 3; ++i) {
        publish_slots(cutoff + i * tick_ns);
        assert(bamboo_pacing_prepare_draw(&state, 90));
        if (i) now_ns += INT64_C(3000000);

        bamboo_pacing_offer(&state, 90000, false);
        system_swap(0);
        assert(stamp_calls == stamps + 1);
        assert(reset_calls == resets + (i > 0));
        assert(target_ns == (i ? INT64_MIN : cutoff + tick_ns - tick_ns / 2));
    }

    assert(mock.system_submits == 6 && !mock.swappy_submits && native_interval == 1);
    bamboo_pacing_unbind(&state);
}

static void test_draw_shortens_interval_after_overrun(void) {
    start_case();
    now_ns = INT64_C(200000000);
    draw_waits = 0;
    const int64_t period = INT64_C(11111111);
    const int64_t cutoff = now_ns + INT64_C(1000000);
    const int64_t first_possible = cutoff + tick_ns;
    BambooDrawPacing pacing = {.next_present_ns = first_possible - 3 * period};
    BambooDrawPlan plan;
    bool waited = false;

    publish_slots(cutoff);
    assert(bamboo_draw_wait(&pacing, period, tick_ns, mock.timing.revision, 4000000, &plan,
                            &waited));
    assert(!waited && plan.slot.present_ns == first_possible &&
           pacing.next_present_ns == first_possible);

    now_ns += INT64_C(4000000);
    publish_slots(cutoff + tick_ns);
    assert(bamboo_draw_wait(&pacing, period, tick_ns, mock.timing.revision, 4000000, &plan,
                            &waited));
    assert(waited && draw_waits == 1 && plan.slot.present_ns == first_possible + tick_ns);
    assert(pacing.next_present_ns == first_possible + period);
    bamboo_pacing_unbind(&state);
}
#endif

int main(void) {
    test_work_budget();
    test_composition_deadline();
#if BAMBOO_ANDROID_SWAPPY
    test_production_120_handoff();
    test_native_interval_confirmation_and_replay();
#endif
    test_fractional_swap_and_vote_lifecycle();
    test_tail_limit_votes();
    test_surplus_submissions();
    test_failed_vote_clear_retries();
#if BAMBOO_ANDROID_DRAW_PACING
    test_tail_sampling();
    test_draw_pacing_and_fallback();
    test_draw_automatic_timestamp();
    test_draw_shortens_interval_after_overrun();
    bamboo_frame_rates_stop();
#endif
}
#endif
