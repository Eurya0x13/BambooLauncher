#define _POSIX_C_SOURCE 200809L
#include "frame_rates.h"

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <pthread.h>
#include <stdatomic.h>
#include <string.h>
#include <time.h>
#if BAMBOO_ANDROID_FRAME_TIMELINE
#include <android/trace.h>
#endif
#ifdef __ANDROID__
#include <android/log.h>
#define RATES_LOG(...) __android_log_print(ANDROID_LOG_INFO, "BambooGame", __VA_ARGS__)
#else
#define RATES_LOG(...) ((void)0)
#endif

enum { DRAW_QUERY_AGE = 2, QUERY_AGE = 3, DRAW_RETRY_AGE = 4, MAX_QUERY_AGE = 7,
    QUEUE_CAPACITY = 32 };
// Some producers retain more than Android's default eight history entries.
// Probe one additional submission only for unresolved display timestamps.
enum { LATE_PRESENT_AGE = MAX_QUERY_AGE + 1 };
enum { LATCH_FALLBACK_INITIAL = 6, LATCH_FALLBACK_AFTER_PRESENT = 16 };
enum { READ_PRESENT = 1, READ_GPU = 2 };
static const uint64_t NS_PER_SECOND = 1000000000;
static const uint64_t NS_PER_TENTH_MS = 100000;

#ifdef __ANDROID__
static const char *timestamp_field_name(EGLint field) {
    switch (field) {
        case EGL_DISPLAY_PRESENT_TIME_ANDROID: return "display_present";
        case EGL_COMPOSITION_LATCH_TIME_ANDROID: return "composition_latch";
        case EGL_FIRST_COMPOSITION_START_TIME_ANDROID: return "composition_start";
        default: return "none";
    }
}
#endif

typedef struct {
    EGLuint64KHR id;
    uint64_t sequence, hud_epoch, draw_epoch;
    int64_t started_ns, swap_ns, target_ns;
    EGLnsecsANDROID present, latch;
    unsigned waiting, query_age;
    bool missing_present, unresolved, queried_display;
} SubmittedFrame;

static atomic_uint_fast64_t visible_epoch;

uint64_t bamboo_frame_rates_hud_epoch(void) {
    return atomic_load_explicit(&visible_epoch, memory_order_relaxed);
}

// Owned by the render thread through the outer swap.
static struct {
    EGLDisplay display;
    EGLSurface surface;
    PFNEGLGETFRAMETIMESTAMPSUPPORTEDANDROIDPROC supported;
    PFNEGLGETNEXTFRAMEIDANDROIDPROC next_id;
    SubmittedFrame frame;
    bool valid, gpu_checked, track_gpu, draw_active, has_display_present;
    bool enabled, disable_failed;
} swap;

static struct {
    pthread_mutex_t lock;
    pthread_cond_t changed;
    pthread_t thread;
    bool started, stopping, querying, track_latch, short_history;
    bool using_fallback, seen_real_present;
    EGLint primary_field;
    EGLnsecsANDROID last_latch;
    unsigned latch_only_streak, recovery_streak;
    uint64_t next_probe_ns;
    EGLnsecsANDROID last_probe;
    EGLDisplay display;
    EGLSurface surface;
    PFNEGLGETFRAMETIMESTAMPSANDROIDPROC read;
    SubmittedFrame queue[QUEUE_CAPACITY];
    unsigned head, count;
    uint64_t binding, sequence, hud_epoch, draw_epoch;
    BambooDrawFeedback feedback;
    uint64_t gpu_sequence;
    uint64_t submitted, presented, sampled_submitted, sampled_presented, sample_ns;
    EGLnsecsANDROID last_present, interval_anchor;
    uint64_t observed_intervals, observed_ns, last_rate_ns;
    uint16_t last_rate;
    bool missing_data, unresolved, fallback_used, vulkan;
    bool fifo_fallback_active, logged_fifo_fallback;
    int fifo_swap_interval, fifo_refresh_millihz;
} rates = {
    .lock = PTHREAD_MUTEX_INITIALIZER, .changed = PTHREAD_COND_INITIALIZER,
    .hud_epoch = 1, .draw_epoch = 1,
};

static uint64_t monotonic_ns(void) {
    struct timespec time = {0};
    clock_gettime(CLOCK_MONOTONIC, &time);
    return (uint64_t)time.tv_sec * NS_PER_SECOND + (uint64_t)time.tv_nsec;
}

static void clear_hud_samples(bool visible) {
    rates.hud_epoch++;
    rates.submitted = rates.presented = rates.sampled_submitted = rates.sampled_presented = 0;
    rates.sample_ns = monotonic_ns();
    rates.last_present = 0;
    rates.interval_anchor = 0;
    rates.observed_intervals = rates.observed_ns = rates.last_rate_ns = 0;
    rates.missing_data = false;
    rates.unresolved = false;
    rates.fallback_used = false;
    rates.latch_only_streak = rates.recovery_streak = 0;
    rates.next_probe_ns = rates.last_probe = rates.last_latch = 0;
    rates.vulkan = false;
    rates.logged_fifo_fallback = false;
    atomic_store_explicit(&visible_epoch, visible ? rates.hud_epoch : 0, memory_order_relaxed);
    if (rates.count && !rates.querying) pthread_cond_signal(&rates.changed);
}

static void mark_missing_present(void) {
    rates.missing_data = true;
    rates.interval_anchor = 0;
}

static unsigned pending_fields(const SubmittedFrame *frame) {
    unsigned fields = frame->waiting;
    if (frame->draw_epoch != rates.draw_epoch) fields &= ~READ_GPU;
    if (frame->draw_epoch != rates.draw_epoch && frame->hud_epoch != rates.hud_epoch)
        fields &= ~READ_PRESENT;

    return fields;
}

static void account_present_time(int64_t present, bool missing) {
    if (present > rates.last_present) {
        if (rates.interval_anchor) {
            rates.observed_ns += (uint64_t)(present - rates.interval_anchor);
            rates.observed_intervals++;
        }

        rates.last_present = present;
        rates.interval_anchor = present;
        rates.presented++;
    } else if (missing) {
        mark_missing_present();
    }
}

static bool query_due(const SubmittedFrame *frame) {
    return rates.sequence - frame->sequence >= frame->query_age;
}

static void account_draw_sample(const SubmittedFrame *frame, EGLnsecsANDROID present,
                                EGLnsecsANDROID gpu) {
    if (frame->draw_epoch != rates.draw_epoch) return;
    if (gpu > 0 && frame->sequence > rates.gpu_sequence) {
        const int64_t budget = bamboo_draw_gpu_budget(0, frame->started_ns, frame->swap_ns, gpu);
        if (budget > 0) {
            rates.feedback.budget_ns = bamboo_draw_gpu_budget(rates.feedback.budget_ns,
                frame->started_ns, frame->swap_ns, gpu);

            // Rendering complete measures readiness. Reads-done would include
            // compositor ownership and move the wake earlier as the queue fills.
            const int64_t tail = gpu > frame->swap_ns ? gpu - frame->swap_ns : 0;
            rates.feedback.gpu_tail_ns = rates.gpu_sequence
                ? rates.feedback.gpu_tail_ns + (tail - rates.feedback.gpu_tail_ns) / 8 : tail;
            rates.gpu_sequence = frame->sequence;
        }
    }

    if (present > 0 && frame->sequence > rates.feedback.sequence) {
        rates.feedback.sequence = frame->sequence;
        rates.feedback.target_ns = frame->target_ns;
        rates.feedback.actual_ns = present;
    }
}

// Change sources in submission order, even if later EGL queries finish first.
// Only a pending display fence with an advancing latch counts as a miss.
static void retire_hud_frame(const SubmittedFrame *frame) {
    const bool was_fallback = rates.using_fallback;
    if (rates.track_latch && !was_fallback) {
        if (frame->present > 0) rates.seen_real_present = true;
        if (frame->present == EGL_TIMESTAMP_PENDING_ANDROID && frame->latch > rates.last_latch) {
            rates.last_latch = frame->latch;
            const unsigned threshold = rates.seen_real_present
                ? LATCH_FALLBACK_AFTER_PRESENT : LATCH_FALLBACK_INITIAL;

            if (++rates.latch_only_streak >= threshold) {
                rates.using_fallback = true;
                rates.next_probe_ns = monotonic_ns() + NS_PER_SECOND;
            }
        } else {
            rates.latch_only_streak = 0;
        }
    } else if (rates.track_latch && frame->queried_display) {
        if (frame->present > rates.last_probe) {
            rates.last_probe = frame->present;

            if (++rates.recovery_streak >= 2) {
                rates.using_fallback = false;
                rates.seen_real_present = true;
            }
        } else {
            rates.recovery_streak = 0;
        }
    }

    if (rates.using_fallback != was_fallback) {
        // Never measure a duration between a latch and a scanout timestamp.
        rates.interval_anchor = rates.last_present = 0;
        rates.latch_only_streak = rates.recovery_streak = 0;
        rates.last_probe = 0;
        RATES_LOG("BAMBOO_FRAME_RATES source=%s",
                  rates.using_fallback ? "composition_latch" : "display_present");
    }

    if (!rates.using_fallback && !frame->queried_display) {
        // A latch-only frame can retire after an older recovery probe.
        mark_missing_present();
        return;
    }

    if (rates.using_fallback) {
        rates.fallback_used = true;
        account_present_time(frame->latch, frame->latch <= 0);
    } else {
        rates.unresolved |= frame->unresolved;
        account_present_time(frame->present, frame->missing_present);
    }
}

static void *read_frame_times(void *unused) {
    (void)unused;
    pthread_mutex_lock(&rates.lock);

    while (!rates.stopping) {
        // Read later frames before EGL evicts them, but retire in submission
        // order so a late receipt never gets discarded as an older timestamp.
        while (rates.count && !pending_fields(&rates.queue[rates.head])) {
            const SubmittedFrame *frame = &rates.queue[rates.head];
            if (frame->hud_epoch == rates.hud_epoch) {
                retire_hud_frame(frame);
            }

            rates.head = (rates.head + 1) % QUEUE_CAPACITY;
            rates.count--;
        }

        SubmittedFrame *frame = NULL;
        for (unsigned i = 0; i < rates.count; ++i) {
            SubmittedFrame *candidate = &rates.queue[(rates.head + i) % QUEUE_CAPACITY];
            if (pending_fields(candidate) && query_due(candidate)) {
                frame = candidate;
                break;
            }
        }

        if (!frame) {
            pthread_cond_wait(&rates.changed, &rates.lock);
            continue;
        }

        const unsigned pending = pending_fields(frame);
        const bool hud = frame->hud_epoch == rates.hud_epoch;
        const bool draw = frame->draw_epoch == rates.draw_epoch;
        const bool sample = pending & READ_PRESENT;

        // Keep real feedback for the controller. HUD-only fallback probes share
        // the latch query and retry the same frame while its fence is pending.
        bool display_time = rates.primary_field == EGL_DISPLAY_PRESENT_TIME_ANDROID &&
            (!rates.using_fallback || draw || frame->queried_display);

        if (sample && hud && rates.track_latch && !display_time) {
            const uint64_t now = monotonic_ns();
            if (now >= rates.next_probe_ns) {
                display_time = true;
                rates.next_probe_ns = now + NS_PER_SECOND;
            }
        }

        EGLint fields[3];
        EGLint count = 0;
        const int present_index = sample && display_time ? count++ : -1;
        const int latch_index = sample && hud && (rates.track_latch || !display_time) ? count++
            : -1;
        const int gpu_index = pending & READ_GPU ? count++ : -1;

        if (present_index >= 0) fields[present_index] = EGL_DISPLAY_PRESENT_TIME_ANDROID;
        if (latch_index >= 0) fields[latch_index] = rates.track_latch
            ? EGL_COMPOSITION_LATCH_TIME_ANDROID : rates.primary_field;

        if (gpu_index >= 0) fields[gpu_index] = EGL_RENDERING_COMPLETE_TIME_ANDROID;

        const EGLuint64KHR id = frame->id;
        const EGLDisplay display = rates.display;
        const EGLSurface surface = rates.surface;
        const PFNEGLGETFRAMETIMESTAMPSANDROIDPROC read = rates.read;
        const uint64_t binding = rates.binding;
        const uint64_t age = rates.sequence - frame->sequence;

        rates.querying = true;
        pthread_mutex_unlock(&rates.lock);

        EGLnsecsANDROID times[3];
        const bool read_ok = read(display, surface, id, count, fields, times);
        const EGLint error = read_ok ? EGL_SUCCESS : eglGetError();

        pthread_mutex_lock(&rates.lock);
        rates.querying = false;

        if (binding != rates.binding) {
            pthread_cond_broadcast(&rates.changed);
            continue;
        }

        const EGLnsecsANDROID present = read_ok && present_index >= 0
            ? times[present_index] : EGL_TIMESTAMP_INVALID_ANDROID;
        const EGLnsecsANDROID latch = read_ok && latch_index >= 0
            ? times[latch_index] : EGL_TIMESTAMP_INVALID_ANDROID;
        if (latch > 0) frame->latch = latch;

        const EGLnsecsANDROID gpu = read_ok && gpu_index >= 0
            ? times[gpu_index] : EGL_TIMESTAMP_INVALID_ANDROID;
        account_draw_sample(frame, present, gpu);
        frame->waiting &= ~pending;

        if (present_index >= 0) {
            if (age == LATE_PRESENT_AGE && error == EGL_BAD_ACCESS) rates.short_history = true;

            frame->present = present;
            frame->queried_display = true;

            // BLAST can leave both fields pending on a replaced buffer. A
            // delayed transaction callback looks identical. Keep real gaps
            // between confirmed presents and mark this sample as uncertain.
            if (read_ok) {
                frame->unresolved = present == EGL_TIMESTAMP_PENDING_ANDROID &&
                    latch_index >= 0 && times[latch_index] == EGL_TIMESTAMP_PENDING_ANDROID;
            }

            frame->missing_present = !frame->unresolved &&
                (!read_ok || present == EGL_TIMESTAMP_PENDING_ANDROID);

            if (present == EGL_TIMESTAMP_PENDING_ANDROID &&
                (age < MAX_QUERY_AGE || (age == MAX_QUERY_AGE && !rates.short_history &&
                                         frame->hud_epoch == rates.hud_epoch))) {
                frame->waiting |= READ_PRESENT;
            }
        } else if (latch == EGL_TIMESTAMP_PENDING_ANDROID && age < MAX_QUERY_AGE) {
            frame->waiting |= READ_PRESENT;
        }

        if (gpu == EGL_TIMESTAMP_PENDING_ANDROID && age < MAX_QUERY_AGE) frame->waiting |= READ_GPU;

        // A pending query can refresh Android's Surface cache. Give fences
        // time to resolve and retry only fields still missing.
        if (frame->waiting) {
            if (age == MAX_QUERY_AGE) {
                frame->query_age = LATE_PRESENT_AGE;
            } else {
                frame->query_age = frame->draw_epoch == rates.draw_epoch && age < DRAW_RETRY_AGE
                    ? DRAW_RETRY_AGE : MAX_QUERY_AGE;
            }
        }
    }

    pthread_mutex_unlock(&rates.lock);

    return NULL;
}

static void bind_egl(EGLDisplay display, EGLSurface surface) {
    swap.display = display;
    swap.surface = surface;
    const char *extensions = eglQueryString(display, EGL_EXTENSIONS);
    const char *name = "EGL_ANDROID_get_frame_timestamps";
    const char *entry = extensions ? strstr(extensions, name) : NULL;

    if (!entry || (entry != extensions && entry[-1] != ' ') ||
        (entry[strlen(name)] != '\0' && entry[strlen(name)] != ' ')) {
        if (!extensions) (void)eglGetError();
        RATES_LOG("BAMBOO_FRAME_RATES egl_ext=missing");
        return;
    }

    const PFNEGLGETFRAMETIMESTAMPSUPPORTEDANDROIDPROC supported =
        (PFNEGLGETFRAMETIMESTAMPSUPPORTEDANDROIDPROC)eglGetProcAddress(
            "eglGetFrameTimestampSupportedANDROID");
    const PFNEGLGETFRAMETIMESTAMPSANDROIDPROC read =
        (PFNEGLGETFRAMETIMESTAMPSANDROIDPROC)eglGetProcAddress("eglGetFrameTimestampsANDROID");
    const PFNEGLGETNEXTFRAMEIDANDROIDPROC next =
        (PFNEGLGETNEXTFRAMEIDANDROIDPROC)eglGetProcAddress("eglGetNextFrameIdANDROID");

    if (!supported || !read || !next) {
        (void)eglGetError();
        RATES_LOG("BAMBOO_FRAME_RATES egl_procs=missing");
        return;
    }

    const bool has_present = supported(display, surface, EGL_DISPLAY_PRESENT_TIME_ANDROID);
    if (!has_present) (void)eglGetError();

    const bool has_latch = supported(display, surface, EGL_COMPOSITION_LATCH_TIME_ANDROID);
    if (!has_latch) (void)eglGetError();

    EGLint primary_field = 0;
    bool track_latch = false;
    bool using_fallback = false;

    if (has_present) {
        primary_field = EGL_DISPLAY_PRESENT_TIME_ANDROID;
        track_latch = has_latch;
    } else if (has_latch) {
        primary_field = EGL_COMPOSITION_LATCH_TIME_ANDROID;
        using_fallback = true;
    } else if (supported(display, surface, EGL_FIRST_COMPOSITION_START_TIME_ANDROID)) {
        primary_field = EGL_FIRST_COMPOSITION_START_TIME_ANDROID;
        using_fallback = true;
    } else {
        (void)eglGetError();
        RATES_LOG("BAMBOO_FRAME_RATES egl_timestamps=none");
        return;
    }

    pthread_mutex_lock(&rates.lock);

    if (!rates.started)
        rates.started = pthread_create(&rates.thread, NULL, read_frame_times, NULL) == 0;

    if (rates.started) {
        rates.display = display;
        rates.surface = surface;
        rates.read = read;
        rates.primary_field = primary_field;
        rates.track_latch = track_latch;
        rates.using_fallback = using_fallback;
        rates.seen_real_present = false;
        rates.last_latch = 0;
        rates.latch_only_streak = 0;
        swap.supported = supported;
        swap.next_id = next;
        swap.has_display_present = has_present;
        RATES_LOG("BAMBOO_FRAME_RATES bound field=%s track_latch=%d fallback=%d",
                  timestamp_field_name(primary_field), (int)track_latch, (int)using_fallback);
    }

    pthread_mutex_unlock(&rates.lock);
}

bool bamboo_frame_rates_uses_timestamps(void *display, void *surface) {
    return swap.enabled && swap.display == display && swap.surface == surface;
}

bool bamboo_frame_rates_before_swap(void *display, void *surface, bool measure_draw) {
    const bool hud = bamboo_frame_rates_hud_epoch() != 0;
    if (swap.display != display || swap.surface != surface) {
        if (swap.surface) bamboo_frame_rates_detach();
        if (hud || measure_draw) bind_egl(display, surface);
    }

    swap.frame = (SubmittedFrame){0};
    swap.valid = false;

    if (measure_draw && swap.next_id && swap.has_display_present && !swap.gpu_checked) {
        swap.gpu_checked = true;
        swap.track_gpu = swap.supported(display, surface, EGL_RENDERING_COMPLETE_TIME_ANDROID);
        if (!swap.track_gpu) (void)eglGetError();
    }

    const bool draw = measure_draw && swap.has_display_present && swap.track_gpu;
    if (!draw) bamboo_frame_rates_invalidate_draw();
    if (!hud && !draw) {
        if (!swap.enabled || swap.disable_failed) return false;
#if BAMBOO_ANDROID_FRAME_TIMELINE
        if (ATrace_isEnabled()) return false;
#endif
        pthread_mutex_lock(&rates.lock);
        const bool idle = !rates.querying && !bamboo_frame_rates_hud_epoch();
        pthread_mutex_unlock(&rates.lock);

        if (idle) {
            if (eglSurfaceAttrib(display, surface, EGL_TIMESTAMPS_ANDROID, EGL_FALSE)) {
                swap.enabled = false;
            } else {
                (void)eglGetError();
                swap.disable_failed = true;
            }
        }

        return false;
    }

    if (swap.next_id && !swap.enabled) {
        swap.enabled = eglSurfaceAttrib(display, surface, EGL_TIMESTAMPS_ANDROID, EGL_TRUE);

        if (!swap.enabled) {
            swap.next_id = NULL;
            const EGLint err = eglGetError();
            (void)err;
            RATES_LOG("BAMBOO_FRAME_RATES enable_failed error=0x%x", (unsigned)err);
        }
    }

    if (swap.enabled) {
        swap.valid = swap.next_id(display, surface, &swap.frame.id);
        if (!swap.valid) (void)eglGetError();
    }

    swap.draw_active = draw && swap.enabled;

    return swap.draw_active;
}

void bamboo_frame_rates_stage_draw(int64_t started_ns, int64_t swap_ns, int64_t target_ns) {
    swap.frame.started_ns = started_ns;
    swap.frame.swap_ns = swap_ns;
    swap.frame.target_ns = target_ns;
}

BambooDrawFeedback bamboo_frame_rates_draw_feedback(void) {
    if (!swap.draw_active) return (BambooDrawFeedback){0};

    pthread_mutex_lock(&rates.lock);
    BambooDrawFeedback feedback = rates.feedback;
    if (!feedback.sequence || !rates.gpu_sequence ||
        rates.sequence - feedback.sequence > MAX_QUERY_AGE ||
        rates.sequence - rates.gpu_sequence > MAX_QUERY_AGE)
        feedback = (BambooDrawFeedback){0};

    pthread_mutex_unlock(&rates.lock);

    return feedback;
}

void bamboo_frame_rates_invalidate_draw(void) {
    if (!swap.draw_active) return;

    swap.draw_active = false;
    swap.frame.started_ns = 0;
    pthread_mutex_lock(&rates.lock);
    rates.draw_epoch++;
    rates.feedback = (BambooDrawFeedback){0};
    rates.gpu_sequence = 0;
    if (rates.count && !rates.querying) pthread_cond_signal(&rates.changed);

    pthread_mutex_unlock(&rates.lock);
}

void bamboo_frame_rates_after_swap(bool submitted) {
    SubmittedFrame frame = swap.frame;
    const bool valid = swap.valid;
    swap.valid = false;
    swap.frame = (SubmittedFrame){0};
    const bool draw = swap.draw_active && frame.started_ns > 0;
    if (!submitted || (!draw && !bamboo_frame_rates_hud_epoch())) return;

    pthread_mutex_lock(&rates.lock);
    const bool hud = bamboo_frame_rates_hud_epoch() != 0;
    if (hud || draw) {
        if (hud) rates.submitted++;

        frame.sequence = ++rates.sequence;

        if (valid && rates.count < QUEUE_CAPACITY) {
            frame.hud_epoch = hud ? rates.hud_epoch : 0;
            frame.draw_epoch = draw ? rates.draw_epoch : 0;
            frame.waiting = READ_PRESENT | (draw ? READ_GPU : 0);
            frame.query_age = draw ? DRAW_QUERY_AGE : QUERY_AGE;
            rates.queue[(rates.head + rates.count) % QUEUE_CAPACITY] = frame;
            rates.count++;
        } else if (hud && rates.read) {
            mark_missing_present();
        }

        if (!rates.querying && rates.count && (draw || rates.count > QUERY_AGE ||
                                               query_due(&rates.queue[rates.head])))
            pthread_cond_signal(&rates.changed);
    }

    pthread_mutex_unlock(&rates.lock);
}

void bamboo_frame_rates_record_vulkan(uint64_t epoch, const int64_t *present_ns, unsigned count,
                                      bool incomplete) {
    pthread_mutex_lock(&rates.lock);

    if (epoch && epoch == bamboo_frame_rates_hud_epoch()) {
        rates.submitted++;
        rates.vulkan = true;
        if (incomplete) mark_missing_present();
        for (unsigned i = 0; i < count; ++i) account_present_time(present_ns[i], false);
    }

    pthread_mutex_unlock(&rates.lock);
}

void bamboo_frame_rates_reset_hud(void) {
    pthread_mutex_lock(&rates.lock);
    clear_hud_samples(bamboo_frame_rates_hud_epoch() != 0);
    pthread_mutex_unlock(&rates.lock);
}

void bamboo_frame_rates_set_fifo_fallback(bool fifo_active, int swap_interval,
                                          int refresh_millihz) {
    pthread_mutex_lock(&rates.lock);
    rates.fifo_fallback_active = fifo_active && swap_interval >= 1 && refresh_millihz > 0;
    rates.fifo_swap_interval = rates.fifo_fallback_active ? swap_interval : 0;
    rates.fifo_refresh_millihz = rates.fifo_fallback_active ? refresh_millihz : 0;
    pthread_mutex_unlock(&rates.lock);
}

void bamboo_frame_rates_detach(void) {
    pthread_mutex_lock(&rates.lock);
    // Retire the queue and wait for the single in-flight EGL call before destruction.
    rates.binding++;
    rates.sequence = 0;
    rates.head = rates.count = 0;
    rates.short_history = false;
    rates.primary_field = 0;
    rates.using_fallback = false;
    rates.seen_real_present = false;
    rates.last_latch = 0;
    rates.latch_only_streak = 0;
    rates.feedback = (BambooDrawFeedback){0};
    rates.gpu_sequence = 0;
    clear_hud_samples(bamboo_frame_rates_hud_epoch() != 0);
    while (rates.querying) pthread_cond_wait(&rates.changed, &rates.lock);
    rates.read = NULL;
    pthread_mutex_unlock(&rates.lock);
    if (swap.enabled &&
#if BAMBOO_ANDROID_FRAME_TIMELINE
        !ATrace_isEnabled() &&
#endif
        eglGetCurrentDisplay() == swap.display && eglGetCurrentSurface(EGL_DRAW) == swap.surface &&
            !eglSurfaceAttrib(swap.display, swap.surface, EGL_TIMESTAMPS_ANDROID,
                EGL_FALSE)) (void)eglGetError();
    memset(&swap, 0, sizeof(swap));
}

void bamboo_frame_rates_stop(void) {
    bamboo_frame_rates_detach();
    pthread_mutex_lock(&rates.lock);
    const bool started = rates.started;
    rates.stopping = true;
    pthread_cond_signal(&rates.changed);
    pthread_mutex_unlock(&rates.lock);
    if (started) pthread_join(rates.thread, NULL);

    pthread_mutex_lock(&rates.lock);
    rates.stopping = rates.started = false;
    pthread_mutex_unlock(&rates.lock);
}

void bamboo_frame_rates_show(bool show) {
    pthread_mutex_lock(&rates.lock);
    if (show != (bamboo_frame_rates_hud_epoch() != 0)) clear_hud_samples(show);
    pthread_mutex_unlock(&rates.lock);
}

static uint16_t frame_metric(uint64_t numerator, uint64_t denominator, bool estimated) {
    const uint64_t value = (numerator + denominator / 2) / denominator;
    if (value >= BAMBOO_FRAME_METRIC_ESTIMATED - 1) return BAMBOO_FRAME_METRIC_UNAVAILABLE;
    return (uint16_t)(value | (estimated ? BAMBOO_FRAME_METRIC_ESTIMATED : 0));
}

BambooFrameMetrics bamboo_frame_rates_snapshot(void) {
    BambooFrameMetrics metrics = {
        .submit_fps = BAMBOO_FRAME_METRIC_UNAVAILABLE,
        .present_fps = BAMBOO_FRAME_METRIC_UNAVAILABLE,
        .present_interval_tenths_ms = BAMBOO_FRAME_METRIC_UNAVAILABLE,
    };
    pthread_mutex_lock(&rates.lock);
    const uint64_t now = monotonic_ns();
    const uint64_t elapsed = now - rates.sample_ns;

    if (bamboo_frame_rates_hud_epoch() && elapsed >= NS_PER_SECOND * 9 / 10) {
        metrics.submit_fps = frame_metric((
            rates.submitted - rates.sampled_submitted) * NS_PER_SECOND, elapsed, false);
        const uint64_t confirmed = rates.presented - rates.sampled_presented;
        const bool has_estimate = rates.observed_ns >= NS_PER_SECOND / 5 &&
            rates.observed_intervals >= 3;
        bool fresh = true;
        bool full_span = false;
        const bool estimated = rates.unresolved || rates.fallback_used;

        if (rates.last_present && !rates.missing_data && (!rates.vulkan || confirmed)) {
            // Use display time for a full stream. The worker may retire a
            // batch on either side of the UI's one-second polling boundary.
            // A partial stream or stall must still count the idle time.
            const uint64_t skew = rates.observed_ns > elapsed ? rates.observed_ns - elapsed
                : elapsed - rates.observed_ns;
            full_span = !rates.vulkan && has_estimate && skew <= elapsed / 10 &&
                skew <= (LATE_PRESENT_AGE + 1) * (rates.observed_ns / rates.observed_intervals);
            metrics.present_fps = full_span
                ? frame_metric(rates.observed_intervals * NS_PER_SECOND, rates.observed_ns,
                    estimated) : frame_metric(confirmed * NS_PER_SECOND, elapsed, estimated);
        } else if (has_estimate) {
            // Estimate from contiguous intervals of the same timestamp source.
            // Never span a timestamp history gap or substitute the panel refresh rate.
            metrics.present_fps = frame_metric(rates.observed_intervals * NS_PER_SECOND,
                                               rates.observed_ns, true);
        } else {
            fresh = false;
            if (confirmed && rates.last_rate_ns && now - rates.last_rate_ns <= 2 * NS_PER_SECOND)
                metrics.present_fps = BAMBOO_FRAME_METRIC_ESTIMATED | rates.last_rate;
        }

        if (fresh && metrics.present_fps != BAMBOO_FRAME_METRIC_UNAVAILABLE) {
            rates.last_rate = metrics.present_fps & ~BAMBOO_FRAME_METRIC_ESTIMATED;
            rates.last_rate_ns = now;
        }

        if (rates.observed_intervals && (!rates.missing_data || has_estimate)) {
            metrics.present_interval_tenths_ms = frame_metric(rates.observed_ns,
                rates.observed_intervals * NS_PER_TENTH_MS, rates.missing_data || estimated);
        }

        if (metrics.present_fps == BAMBOO_FRAME_METRIC_UNAVAILABLE &&
            !rates.last_present && rates.fifo_fallback_active &&
            metrics.submit_fps != BAMBOO_FRAME_METRIC_UNAVAILABLE) {
            const uint64_t effective_millihz = (uint64_t)rates.fifo_refresh_millihz / (
                uint64_t)rates.fifo_swap_interval;
            const uint64_t cap_fps = (effective_millihz + 500) / 1000;

            if (cap_fps > 0) {
                const uint64_t submit = metrics.submit_fps & ~BAMBOO_FRAME_METRIC_ESTIMATED;
                const uint64_t est_fps = submit <= cap_fps ? submit : cap_fps;

                if (est_fps < BAMBOO_FRAME_METRIC_ESTIMATED - 1) {
                    metrics.present_fps = (uint16_t)(BAMBOO_FRAME_METRIC_ESTIMATED | est_fps);

                    if (est_fps > 0) {
                        metrics.present_interval_tenths_ms = frame_metric(10000, est_fps, true);
                    }

                    if (!rates.logged_fifo_fallback) {
                        rates.logged_fifo_fallback = true;
                        RATES_LOG("BAMBOO_FRAME_RATES fallback=fifo_estimate "
                                  "interval=%d refresh_millihz=%d",
                                  rates.fifo_swap_interval, rates.fifo_refresh_millihz);
                    }
                }
            }
        }

        rates.sampled_submitted = rates.submitted;
        rates.sampled_presented = rates.presented;
        rates.sample_ns = now;

        // Keep the interval across a polling boundary, including a missed
        // refresh on the very first frame of the next sample.
        if (!full_span) rates.interval_anchor = 0;

        rates.observed_ns = rates.observed_intervals = 0;
        rates.missing_data = false;
        rates.unresolved = false;
        rates.fallback_used = false;
    }

    pthread_mutex_unlock(&rates.lock);

    return metrics;
}
