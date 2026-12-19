#define _POSIX_C_SOURCE 200809L
#include "present/frame_rates.h"

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <assert.h>
#include <pthread.h>
#include <stdatomic.h>
#include <string.h>
#include <time.h>

static int display_token, surface_token, replacement_surface_token;
static pthread_t render;
static atomic_uint last_query, waited_after_query, reader_signals, pending_queries;
static atomic_uint submitted_id, late_queries;
static enum { NORMAL, DELAYED, SHORT_HISTORY, DROPPED, LATCH_ONLY, START_ONLY, INTERMITTENT,
    BROKEN_HWC } stream;
static atomic_uint held_query, detach_waiting;
static atomic_uint seconds = 1;
static EGLuint64KHR next_frame = 1;
static bool supports_present = true;
static bool supports_display_field = true;
static bool supports_latch_field = true;
static bool supports_comp_start_field = false;
static bool supports_reads_done_field = false;
static atomic_uint fallback_single_field_queries;
static bool incomplete;
static bool hold_query;
static atomic_bool combined;
static unsigned id_reads;
static atomic_uint first_present_reads, first_gpu_reads;

int __wrap_clock_gettime(clockid_t clock, struct timespec *time) {
    assert(clock == CLOCK_MONOTONIC);
    *time = (struct timespec){.tv_sec = seconds};
    return 0;
}

int __real_pthread_cond_wait(pthread_cond_t *cond, pthread_mutex_t *mutex);
int __real_pthread_cond_signal(pthread_cond_t *cond);

static void wait_for_value(atomic_uint *counter, unsigned value) {
    for (unsigned i = 0; atomic_load(counter) < value && i < 1000; ++i)
        nanosleep(&(struct timespec){.tv_nsec = 1000000}, NULL);
    assert(atomic_load(counter) >= value);
}

int __wrap_pthread_cond_wait(pthread_cond_t *cond, pthread_mutex_t *mutex) {
    if (!pthread_equal(render, pthread_self())) {
        atomic_store(&waited_after_query, atomic_load(&last_query));
        return __real_pthread_cond_wait(cond, mutex);
    }

    // Bound the teardown test if the reader forgets to wake the render thread.
    atomic_store(&detach_waiting, 1);
    struct timespec deadline;
    assert(timespec_get(&deadline, TIME_UTC) == TIME_UTC);
    deadline.tv_sec++;
    const int result = pthread_cond_timedwait(cond, mutex, &deadline);
    assert(result == 0);

    return result;
}

int __wrap_pthread_cond_signal(pthread_cond_t *cond) {
    atomic_fetch_add(&reader_signals, 1);
    return __real_pthread_cond_signal(cond);
}

static void check_handles(EGLDisplay display, EGLSurface surface) {
    assert(display == &display_token);
    assert(surface == &surface_token || surface == &replacement_surface_token);
}

const char *eglQueryString(EGLDisplay display, EGLint name) {
    assert(display == &display_token && name == EGL_EXTENSIONS);
    return supports_present ? "EGL_ANDROID_get_frame_timestamps" : "";
}

EGLint eglGetError(void) {
    return EGL_BAD_ACCESS;
}

EGLDisplay eglGetCurrentDisplay(void) {
    return &display_token;
}

EGLSurface eglGetCurrentSurface(EGLint which) {
    assert(which == EGL_DRAW);
    return &surface_token;
}

EGLBoolean eglSurfaceAttrib(EGLDisplay display, EGLSurface surface, EGLint field, EGLint value) {
    check_handles(display, surface);
    assert(field == EGL_TIMESTAMPS_ANDROID && (value == EGL_TRUE || value == EGL_FALSE));
    return EGL_TRUE;
}

static EGLBoolean supported(EGLDisplay display, EGLSurface surface, EGLint field) {
    check_handles(display, surface);
    if (field == EGL_RENDERING_COMPLETE_TIME_ANDROID) return combined;
    if (field == EGL_DISPLAY_PRESENT_TIME_ANDROID) return supports_display_field;
    if (field == EGL_COMPOSITION_LATCH_TIME_ANDROID) return supports_latch_field;
    if (field == EGL_FIRST_COMPOSITION_START_TIME_ANDROID) return supports_comp_start_field;
    if (field == EGL_READS_DONE_TIME_ANDROID) return supports_reads_done_field;

    assert(false);

    return EGL_FALSE;
}

static EGLBoolean next_id(EGLDisplay display, EGLSurface surface, EGLuint64KHR *frame) {
    check_handles(display, surface);
    assert(pthread_equal(render, pthread_self()));
    ++id_reads;
    *frame = next_frame;

    return EGL_TRUE;
}

static EGLBoolean timestamps(EGLDisplay display, EGLSurface surface, EGLuint64KHR id, EGLint count,
                             const EGLint *fields, EGLnsecsANDROID *values) {
    check_handles(display, surface);
    assert(!pthread_equal(render, pthread_self()));

    if (combined) {
        for (EGLint i = 0; i < count; ++i) {
            switch (fields[i]) {
                case EGL_DISPLAY_PRESENT_TIME_ANDROID:
                    values[i] = id == 1 && atomic_fetch_add(&first_present_reads, 1) == 0
                        ? EGL_TIMESTAMP_PENDING_ANDROID : (EGLnsecsANDROID)(id + 1) * 12000000;
                    break;
                case EGL_COMPOSITION_LATCH_TIME_ANDROID:
                    values[i] = (EGLnsecsANDROID)id * 12000000 + 8000000;
                    break;
                case EGL_RENDERING_COMPLETE_TIME_ANDROID:
                    if (id == 1) assert(atomic_fetch_add(&first_gpu_reads, 1) == 0);
                    values[i] = (EGLnsecsANDROID)id * 12000000 + 4000000;
                    break;
                default:
                    assert(false);
            }
        }

        atomic_store(&last_query, (unsigned)id);
        return EGL_TRUE;
    }

    if (stream == LATCH_ONLY) {
        assert(count == 1 && fields[0] == EGL_COMPOSITION_LATCH_TIME_ANDROID);
        values[0] = (EGLnsecsANDROID)id * 16666667;
        atomic_store(&last_query, (unsigned)id);
        return EGL_TRUE;
    }

    if (stream == START_ONLY) {
        assert(count == 1 && fields[0] == EGL_FIRST_COMPOSITION_START_TIME_ANDROID);
        values[0] = (EGLnsecsANDROID)id * 16666667;
        atomic_store(&last_query, (unsigned)id);
        return EGL_TRUE;
    }

    if (stream == INTERMITTENT) {
        // Five misses followed by an invalid frame must never reach six.
        assert(count == 2 && fields[0] == EGL_DISPLAY_PRESENT_TIME_ANDROID);
        values[0] = id % 6 ? EGL_TIMESTAMP_PENDING_ANDROID : EGL_TIMESTAMP_INVALID_ANDROID;
        values[1] = id % 6 ? (EGLnsecsANDROID)id * 16666667 : EGL_TIMESTAMP_INVALID_ANDROID;
        atomic_store(&last_query, (unsigned)id);

        return EGL_TRUE;
    }

    if (stream == BROKEN_HWC) {
        if (count == 2) {
            assert(fields[0] == EGL_DISPLAY_PRESENT_TIME_ANDROID &&
                   fields[1] == EGL_COMPOSITION_LATCH_TIME_ANDROID);
            values[0] = id > 120 ? (EGLnsecsANDROID)id * 16666667 + 5000000
                : EGL_TIMESTAMP_PENDING_ANDROID;
            values[1] = (EGLnsecsANDROID)id * 16666667;
        } else {
            assert(count == 1 && fields[0] == EGL_COMPOSITION_LATCH_TIME_ANDROID);
            atomic_fetch_add(&fallback_single_field_queries, 1);
            values[0] = (EGLnsecsANDROID)id * 16666667;
        }

        atomic_store(&last_query, (unsigned)id);
        return EGL_TRUE;
    }

    assert(count == 2 && fields[0] == EGL_DISPLAY_PRESENT_TIME_ANDROID);
    assert(fields[1] == EGL_COMPOSITION_LATCH_TIME_ANDROID);

    if (stream != NORMAL) {
        // Nine swaps for every eight display opportunities. A replaced buffer
        // has no timestamp. Every tenth displayed frame has a delayed receipt.
        const unsigned slot = (unsigned)id * 8 / 9;
        const unsigned age = atomic_load(&submitted_id) - (unsigned)id;
        const int64_t present = (int64_t)slot * 1000000000 / 120;
        bool ok = true;

        if (slot == (id - 1) * 8 / 9 || (stream == DROPPED && slot % 10 == 0)) {
            values[0] = values[1] = EGL_TIMESTAMP_INVALID_ANDROID;
        } else if (slot % 10 == 0 && age < 8) {
            values[0] = values[1] = EGL_TIMESTAMP_PENDING_ANDROID;
        } else {
            if (age >= 8) {
                atomic_fetch_add(&late_queries, 1);
                ok = stream != SHORT_HISTORY;
            }

            values[0] = present;
            values[1] = present - 1000000;
        }

        atomic_store(&last_query, (unsigned)id);

        return ok;
    }

    if (hold_query) {
        atomic_store(&held_query, 1);
        wait_for_value(&detach_waiting, 1);
    }

    if (incomplete) {
        values[0] = (EGLnsecsANDROID)id * 20000000;
        values[1] = values[0] - 1000000;
        atomic_store(&last_query, (unsigned)id);
        return id == 3 ? EGL_FALSE : EGL_TRUE;
    }

    // The original surface drops frame 2 and both surfaces repeat frame 1's timestamp.
    const EGLnsecsANDROID present[] = {8333333, EGL_TIMESTAMP_PENDING_ANDROID, 8333333, 16666666,
        33333333};
    values[0] = id <= sizeof(present) / sizeof(*present) ? present[id - 1]
        : EGL_TIMESTAMP_INVALID_ANDROID;

    if (id == 2) {
        const unsigned previous_reads = atomic_fetch_add(&pending_queries, 1);
        if (surface == &replacement_surface_token && previous_reads) values[0] = 10000000;
    }

    values[1] = values[0] == EGL_TIMESTAMP_PENDING_ANDROID ? EGL_TIMESTAMP_PENDING_ANDROID : 10;
    atomic_store(&last_query, (unsigned)id);

    return EGL_TRUE;
}

__eglMustCastToProperFunctionPointerType eglGetProcAddress(const char *name) {
    if (!strcmp(name, "eglGetFrameTimestampSupportedANDROID"))
        return (__eglMustCastToProperFunctionPointerType)supported;

    if (!strcmp(name, "eglGetNextFrameIdANDROID"))
        return (__eglMustCastToProperFunctionPointerType)next_id;

    if (!strcmp(name, "eglGetFrameTimestampsANDROID"))
        return (__eglMustCastToProperFunctionPointerType)timestamps;

    return NULL;
}

static void assert_metrics(uint16_t submit, uint16_t present, uint16_t interval) {
    const BambooFrameMetrics metrics = bamboo_frame_rates_snapshot();
    assert(metrics.submit_fps == submit);
    assert(metrics.present_fps == present);
    assert(metrics.present_interval_tenths_ms == interval);
}

static void submit_frame(EGLSurface surface, bool accepted) {
    bamboo_frame_rates_before_swap(&display_token, surface, false);
    bamboo_frame_rates_after_swap(accepted);
}

static void submit_through(EGLSurface surface, EGLuint64KHR last_frame) {
    for (; next_frame <= last_frame; next_frame++) submit_frame(surface, true);
}

static void reset_queries(void) {
    atomic_store(&last_query, 0);
    atomic_store(&waited_after_query, 0);
    atomic_store(&pending_queries, 0);
    atomic_store(&late_queries, 0);
    next_frame = 1;
}

static void test_high_rate_receipts(void) {
    const uint16_t estimate = BAMBOO_FRAME_METRIC_ESTIMATED;
    for (int scenario = DELAYED; scenario <= DROPPED; ++scenario) {
        bamboo_frame_rates_detach();
        reset_queries();
        stream = scenario;

        for (unsigned second = 1; second <= 2; ++second) {
            for (; next_frame <= 135 * second; ++next_frame) {
                atomic_store(&submitted_id, (unsigned)next_frame);
                submit_frame(&surface_token, true);
                if (next_frame > 3) wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
            }

            seconds++;

            if (stream == DELAYED) {
                assert_metrics(135, 120, 83);
            } else {
                // The first snapshot covers slots 1..117. The second includes
                // the cross-snapshot interval and all 120 refresh opportunities.
                const uint16_t flag = stream == SHORT_HISTORY ? estimate : 0;
                assert_metrics(135, flag | (second == 1 ? 109 : 108),
                               flag | (second == 1 ? 92 : 93));
            }
        }

        if (stream == SHORT_HISTORY) assert(atomic_load(&late_queries) == 1);
        if (stream == DELAYED) assert(atomic_load(&late_queries) > 1);
        if (stream == DROPPED) assert(atomic_load(&late_queries) == 0);
    }

    bamboo_frame_rates_detach();
    stream = NORMAL;
}

static void submit_draw_through(EGLuint64KHR last_frame) {
    for (; next_frame <= last_frame; next_frame++) {
        const int64_t started = (int64_t)next_frame * 12000000;
        const unsigned previous_reads = id_reads;
        assert(bamboo_frame_rates_before_swap(&display_token, &surface_token, true));
        bamboo_frame_rates_stage_draw(started, started + 2000000, started + 12000000);
        bamboo_frame_rates_after_swap(true);
        assert(id_reads == previous_reads + 1);
    }
}

static void test_shared_draw_samples(void) {
    bamboo_frame_rates_detach();
    reset_queries();
    combined = true;
    submit_draw_through(4);

    // The first present fence remains pending. Feedback from frame 2 can be
    // consumed without waiting for it, while HUD accounting stays in order.
    wait_for_value(&waited_after_query, 2);
    assert(atomic_load(&first_gpu_reads) == 1 && atomic_load(&first_present_reads) == 1);
    BambooDrawFeedback feedback = bamboo_frame_rates_draw_feedback();
    assert(feedback.budget_ns == 4000000 && feedback.actual_ns == 36000000);
    assert(feedback.gpu_tail_ns == 2000000);

    submit_draw_through(5);
    wait_for_value(&waited_after_query, 3);
    assert(atomic_load(&first_gpu_reads) == 1 && atomic_load(&first_present_reads) == 2);
    seconds++;
    assert_metrics(5, 3, 120);

    bamboo_frame_rates_show(false);
    feedback = bamboo_frame_rates_draw_feedback();
    assert(feedback.budget_ns == 4000000 && feedback.actual_ns == 48000000);
    bamboo_frame_rates_invalidate_draw();
    assert(!bamboo_frame_rates_draw_feedback().budget_ns);
    bamboo_frame_rates_detach();
    combined = false;
    bamboo_frame_rates_show(true);
}

static void test_timestamp_fallbacks(void) {
    const uint16_t estimated = BAMBOO_FRAME_METRIC_ESTIMATED;
    const uint16_t unavailable = BAMBOO_FRAME_METRIC_UNAVAILABLE;

    // 1. Static fallback: DISPLAY_PRESENT unsupported -> COMPOSITION_LATCH.
    bamboo_frame_rates_detach();
    reset_queries();
    supports_present = true;
    supports_display_field = false;
    supports_latch_field = true;
    supports_comp_start_field = false;
    supports_reads_done_field = false;
    stream = LATCH_ONLY;

    // Draw pacing must stay disabled when DISPLAY_PRESENT is absent.
    assert(!bamboo_frame_rates_before_swap(&display_token, &surface_token, true));
    bamboo_frame_rates_after_swap(true);
    next_frame = 2;

    for (; next_frame <= 60; ++next_frame) {
        submit_frame(&surface_token, true);
        if (next_frame > 3) wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
    }

    seconds++;
    assert_metrics(60, estimated | 60, estimated | 167);

    // 2. Only composition start is available.
    bamboo_frame_rates_detach();
    reset_queries();
    supports_display_field = false;
    supports_latch_field = false;
    supports_comp_start_field = true;
    supports_reads_done_field = false;
    stream = START_ONLY;

    for (; next_frame <= 60; ++next_frame) {
        submit_frame(&surface_token, true);
        if (next_frame > 3) wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
    }

    seconds++;
    assert_metrics(60, estimated | 60, estimated | 167);

    // 3. Dynamic fallback: DISPLAY_PRESENT advertises support but stays permanently
    //    PENDING while COMPOSITION_LATCH advances cleanly every vsync.
    bamboo_frame_rates_detach();
    reset_queries();
    atomic_store(&fallback_single_field_queries, 0);
    supports_display_field = true;
    supports_latch_field = true;
    supports_comp_start_field = false;
    supports_reads_done_field = false;
    stream = INTERMITTENT;

    for (; next_frame <= 40; ++next_frame) {
        submit_frame(&surface_token, true);
        if (next_frame > 3) wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
    }

    seconds++;
    assert_metrics(40, unavailable, unavailable);
    bamboo_frame_rates_detach();
    reset_queries();
    stream = BROKEN_HWC;

    for (; next_frame <= 60; ++next_frame) {
        submit_frame(&surface_token, true);
        if (next_frame > 3) wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
    }

    seconds++;
    assert(atomic_load(&fallback_single_field_queries) > 0);
    assert_metrics(60, estimated | 60, estimated | 167);

    // Second window after switching runs cleanly on latch-only queries.
    for (; next_frame <= 120; ++next_frame) {
        submit_frame(&surface_token, true);
        wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
    }

    seconds++;
    assert_metrics(60, estimated | 60, estimated | 167);

    // Two successful probes restore scanout without a surface rebind.
    for (unsigned window = 3; window <= 5; ++window) {
        for (; next_frame <= window * 60; ++next_frame) {
            submit_frame(&surface_token, true);
            wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
        }

        seconds++;

        if (window == 5) {
            assert_metrics(60, 60, 167);
        } else {
            assert_metrics(60, estimated | 60, estimated | 167);
        }
    }

    // Trigger fallback again, then request draw feedback while the HUD is estimating.
    bamboo_frame_rates_detach();
    atomic_store(&fallback_single_field_queries, 0);
    reset_queries();

    for (; next_frame <= 40; ++next_frame) {
        submit_frame(&surface_token, true);
        if (next_frame > 3) wait_for_value(&waited_after_query, (unsigned)next_frame - 3);
    }

    assert(atomic_load(&fallback_single_field_queries) > 0);
    combined = true;
    submit_draw_through(44);
    wait_for_value(&waited_after_query, 42);
    assert(bamboo_frame_rates_draw_feedback().actual_ns == 43 * 12000000);
    bamboo_frame_rates_detach();
    combined = false;

    // Reads-done alone says nothing about scanout.
    bamboo_frame_rates_detach();
    reset_queries();
    supports_display_field = false;
    supports_latch_field = false;
    supports_comp_start_field = false;
    supports_reads_done_field = true;
    stream = NORMAL;
    submit_frame(&surface_token, true);
    seconds++;
    assert_metrics(1, unavailable, unavailable);

    supports_reads_done_field = false;

    // Restore defaults.
    bamboo_frame_rates_detach();
    supports_display_field = true;
    supports_latch_field = true;
}

static void test_fifo_fallback(void) {
    const uint16_t estimated = BAMBOO_FRAME_METRIC_ESTIMATED;
    const uint16_t unavailable = BAMBOO_FRAME_METRIC_UNAVAILABLE;

    bamboo_frame_rates_detach();
    supports_present = false;
    stream = NORMAL;

    // 1. FIFO interval=1 at 120 Hz, submit below panel refresh -> estimate equals submit.
    bamboo_frame_rates_set_fifo_fallback(true, 1, 120000);
    for (unsigned i = 0; i < 90; ++i) submit_frame(&surface_token, true);

    seconds++;
    assert_metrics(90, estimated | 90, estimated | 111);

    // 2. FIFO interval=1 at 120 Hz, submit jitter above 120 -> clamped to 120.
    for (unsigned i = 0; i < 125; ++i) submit_frame(&surface_token, true);

    seconds++;
    assert_metrics(125, estimated | 120, estimated | 83);

    // 3. FIFO interval=2 at 120 Hz -> clamped to 60.
    bamboo_frame_rates_set_fifo_fallback(true, 2, 120000);
    for (unsigned i = 0; i < 80; ++i) submit_frame(&surface_token, true);

    seconds++;
    assert_metrics(80, estimated | 60, estimated | 167);

    // 4. Mailbox (interval=0) -> NEVER fabricate present FPS.
    bamboo_frame_rates_set_fifo_fallback(false, 0, 120000);
    for (unsigned i = 0; i < 180; ++i) submit_frame(&surface_token, true);

    seconds++;
    assert_metrics(180, unavailable, unavailable);

    // 5. Vulkan without display timing + FIFO -> honest clamped estimate.
    bamboo_frame_rates_reset_hud();
    bamboo_frame_rates_set_fifo_fallback(true, 1, 60000);
    const uint64_t epoch = bamboo_frame_rates_hud_epoch();
    for (unsigned i = 0; i < 62; ++i) bamboo_frame_rates_record_vulkan(epoch, NULL, 0, false);

    seconds++;
    assert_metrics(62, estimated | 60, estimated | 167);

    // Restore defaults.
    bamboo_frame_rates_set_fifo_fallback(false, 0, 0);
    bamboo_frame_rates_detach();
    supports_present = true;
}

static void test_vulkan_samples(void) {
    const uint16_t unavailable = BAMBOO_FRAME_METRIC_UNAVAILABLE;
    bamboo_frame_rates_reset_hud();
    uint64_t epoch = bamboo_frame_rates_hud_epoch();
    assert(epoch);
    bamboo_frame_rates_record_vulkan(epoch, NULL, 0, false);
    seconds++;
    assert_metrics(1, unavailable, unavailable);

    const int64_t timestamps[] = {10000000, 20000000, 20000000, 30000000};
    bamboo_frame_rates_record_vulkan(epoch, NULL, 0, false);
    bamboo_frame_rates_record_vulkan(epoch, timestamps, 4, false);
    seconds++;
    assert_metrics(2, 3, 100);
    bamboo_frame_rates_record_vulkan(epoch, NULL, 0, false);
    seconds++;
    assert_metrics(1, unavailable, unavailable);

    bamboo_frame_rates_reset_hud();
    assert(bamboo_frame_rates_hud_epoch() != epoch);
    bamboo_frame_rates_record_vulkan(epoch, timestamps, 4, false);
    epoch = bamboo_frame_rates_hud_epoch();
    bamboo_frame_rates_record_vulkan(epoch, NULL, 0, false);
    seconds++;
    assert_metrics(1, unavailable, unavailable);

    bamboo_frame_rates_show(false);
    assert(!bamboo_frame_rates_hud_epoch());
    bamboo_frame_rates_record_vulkan(epoch, timestamps, 4, false);
    assert_metrics(unavailable, unavailable, unavailable);
}

int main(void) {
    const uint16_t unavailable = BAMBOO_FRAME_METRIC_UNAVAILABLE;
    const uint16_t estimated = BAMBOO_FRAME_METRIC_ESTIMATED;
    render = pthread_self();
    bamboo_frame_rates_show(true);
    assert_metrics(unavailable, unavailable, unavailable);
    submit_frame(&surface_token, false);
    submit_through(&surface_token, 5);

    // Later timestamps can be read even while frame 2 is unresolved.
    wait_for_value(&waited_after_query, 2);
    assert(atomic_load(&pending_queries) == 1);
    const unsigned signals_before_retry = atomic_load(&reader_signals);
    submit_through(&surface_token, 8);
    wait_for_value(&waited_after_query, 5);
    assert(atomic_load(&reader_signals) > signals_before_retry);
    assert(atomic_load(&pending_queries) == 1);
    submit_through(&surface_token, 9);
    wait_for_value(&waited_after_query, 6);
    assert(atomic_load(&pending_queries) == 2);
    submit_through(&surface_token, 10);
    wait_for_value(&waited_after_query, 7);
    assert(atomic_load(&pending_queries) == 3);
    seconds++;
    assert_metrics(10, estimated | 3, estimated | 125);
    seconds++;
    assert_metrics(0, 0, unavailable);

    // Switch surfaces while a retry is pending. The new surface starts at age 3
    // and can supply an actual display timestamp on its final read.
    bamboo_frame_rates_show(false);
    bamboo_frame_rates_show(true);
    reset_queries();
    submit_through(&surface_token, 5);
    wait_for_value(&waited_after_query, 2);
    reset_queries();
    submit_through(&replacement_surface_token, 5);
    wait_for_value(&waited_after_query, 2);
    assert(atomic_load(&pending_queries) == 1);
    submit_through(&replacement_surface_token, 9);
    wait_for_value(&last_query, 6);
    assert(atomic_load(&pending_queries) == 2);
    seconds++;
    assert_metrics(9, 4, 83);

    test_shared_draw_samples();
    test_high_rate_receipts();

    bamboo_frame_rates_detach();
    reset_queries();
    hold_query = true;
    submit_through(&surface_token, 4);
    wait_for_value(&held_query, 1);
    bamboo_frame_rates_detach();
    hold_query = false;
    assert(atomic_load(&detach_waiting));
    assert_metrics(unavailable, unavailable, unavailable);

    bamboo_frame_rates_detach();
    incomplete = true;
    atomic_store(&last_query, 0);

    for (next_frame = 1; next_frame <= 22; next_frame++) {
        submit_frame(&surface_token, true);
        if (next_frame > 4) wait_for_value(&last_query, (unsigned)next_frame - 3);
    }

    seconds++;

    // Derive a marked estimate from the observed intervals despite expired EGL history.
    assert_metrics(22, estimated | 50, estimated | 200);

    bamboo_frame_rates_detach();
    supports_present = false;
    submit_frame(&surface_token, true);
    seconds++;
    assert_metrics(1, unavailable, unavailable);
    test_timestamp_fallbacks();
    test_fifo_fallback();
    test_vulkan_samples();
    bamboo_frame_rates_stop();
}
