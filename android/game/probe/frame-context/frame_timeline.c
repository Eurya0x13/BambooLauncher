#include "frame_timeline.h"
#include "frame_rates.h"

#if BAMBOO_ANDROID_FRAME_TIMELINE
#include "display_timeline.h"
#define GLFW_INCLUDE_NONE
#include "glfw_pacing.h"
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <android/api-level.h>
#include <android/trace.h>
#include <dlfcn.h>
#include <inttypes.h>
#include <jni.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>

enum {
    MAX_PENDING = 8,
    MAX_POLLS_PER_ATTEMPT = 4,
    MIN_POLL_AGE = 2,
    MAX_POLL_AGE = 7,
    MARKER_SIZE = 128,
    WORK_SAMPLE_STRIDE = 8,
    VALIDATION_LEAD_NS = 1000000,
};

static const struct {
    EGLint token;
    const char *name;
} fields[] = {
    {EGL_REQUESTED_PRESENT_TIME_ANDROID, "req"},
    {EGL_RENDERING_COMPLETE_TIME_ANDROID, "gpu"},
    {EGL_COMPOSITION_LATCH_TIME_ANDROID, "latch"},
    {EGL_FIRST_COMPOSITION_START_TIME_ANDROID, "comp"},
    {EGL_FIRST_COMPOSITION_GPU_FINISHED_TIME_ANDROID, "comp_gpu"},
    {EGL_DISPLAY_PRESENT_TIME_ANDROID, "present"},
    {EGL_READS_DONE_TIME_ANDROID, "reads_done"},
    {EGL_DEQUEUE_READY_TIME_ANDROID, "dequeue_ready"},
};

#define FIELD_COUNT (sizeof(fields) / sizeof(fields[0]))

typedef struct {
    uint64_t sequence;
    EGLuint64KHR frame_id;
    unsigned waiting;
    unsigned observed_pending;
#if BAMBOO_ANDROID_BALL_GAME
    int64_t draw_start_ns, swap_start_ns;
    int64_t target_present_ns;
#endif
} PendingFrame;

// This state belongs to the same render thread that owns the Surface.
static struct {
    EGLDisplay display;
    EGLSurface surface;
    unsigned generation, binding, supported;
    uint64_t sequence;
    bool tracing, timestamps_enabled;
    PFNEGLGETNEXTFRAMEIDANDROIDPROC next_id;
    PFNEGLGETFRAMETIMESTAMPSANDROIDPROC timestamps;
    PFNEGLGETCOMPOSITORTIMINGANDROIDPROC compositor_timing;
    PFNEGLPRESENTATIONTIMEANDROIDPROC presentation_time;
    BambooCompositionForecast forecast;
    PendingFrame current;
    int64_t started_mono_ns, desired_mono_ns, deadline_mono_ns;
    PendingFrame pending[MAX_PENDING];
    unsigned write_pos, poll_pos;
} timeline;

#if BAMBOO_ANDROID_BALL_GAME
static int64_t ball_draw_start_ns, ball_render_ns;
static BambooBallPresentRequest *ball_present_request;
static BambooDrawFeedback ball_present_feedback;

void bamboo_frame_ball_draw_start(int64_t start_ns) {
    ball_draw_start_ns = start_ns;
}

int64_t bamboo_frame_ball_render_budget(void) {
    return ball_render_ns;
}

void bamboo_frame_ball_set_present_request(BambooBallPresentRequest *request) {
    ball_present_request = request;
}

BambooDrawFeedback bamboo_frame_ball_present_feedback(void) {
    return ball_present_feedback;
}
#endif

static BambooFrameSchedule frame_schedule;
static atomic_bool apply_presentation_target;

JNIEXPORT void JNICALL Java_dev_bamboo_probe_FrameLifecycle_enablePresentationTarget(
    JNIEnv *env, jclass type, jboolean enabled) {
    (void)env;
    (void)type;
    atomic_store(&apply_presentation_target, enabled == JNI_TRUE && !BAMBOO_ANDROID_SWAPPY);
}

static void mark(const char *marker) {
    ATrace_beginSection(marker);
    ATrace_endSection();
}

// The optional 1.21.4 probe and GLFW execute on the same game thread. IDs
// are local to that thread and can be absent when tracing starts mid-frame.
static _Thread_local uint64_t game_frame_id;
static _Thread_local uint64_t next_game_frame_id;
static _Thread_local uint64_t completed_fps_frame;
static _Thread_local unsigned completed_fps, current_fps;
static _Thread_local bool draw_ready;
static void (*sample_renderer_work)(bool);

void bamboo_frame_set_work_sampler(void (*sample)(bool)) {
    if (sample_renderer_work) {
        sample_renderer_work(false);
    }

    sample_renderer_work = sample;
}

// The explicit Java QA agent checks this symbol before transforming game classes.
JNIEXPORT void JNICALL Java_dev_bamboo_probe_FramePacing_checkNative(JNIEnv *env, jclass cls) {}

JNIEXPORT void JNICALL Java_dev_bamboo_probe_FramePacing_offer(JNIEnv *env, jclass cls,
                                                               jlong window, jint fps) {
    if (fps > 0 && fps < 260)
        bambooGlfwOfferFramePacing((GLFWwindow *)(uintptr_t)window, (unsigned)fps * 1000);
}

JNIEXPORT jboolean JNICALL Java_dev_bamboo_probe_FramePacing_receipt(JNIEnv *env, jclass cls,
                                                                     jlong window) {
    return bambooGlfwFrameWasPaced((GLFWwindow *)(uintptr_t)window) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_dev_bamboo_probe_FramePacing_focused(JNIEnv *env, jclass cls,
                                                                     jlong window) {
    return glfwGetWindowAttrib((GLFWwindow *)(uintptr_t)window, GLFW_FOCUSED) ? JNI_TRUE
       : JNI_FALSE;
}

JNIEXPORT jint JNICALL Java_dev_bamboo_probe_FrameLifecycle_nativeVersion(JNIEnv *env,
                                                                          jclass type) {
    (void)env;
    (void)type;
    return 1;
}

JNIEXPORT void JNICALL Java_dev_bamboo_probe_FrameLifecycle_record(
    JNIEnv *env, jclass type, jint event, jint value) {
    (void)env;
    (void)type;
    static const char *const phases[] = {
        "tick_begin", "tick_end", "render_begin", "render_end", "draw_ready", "fps_limit",
        "pacing_cap", "pacing_receipt", "limiter_entry_us", "limiter_return_us",
    };

    if (event < 0 || (unsigned)event >= sizeof(phases) / sizeof(phases[0])) {
        return;
    }

    const bool tracing = ATrace_isEnabled();
    if (event == 0) {
        game_frame_id = tracing ? ++next_game_frame_id : 0;
        draw_ready = false;
        current_fps = 0;

        if (!tracing) {
            completed_fps_frame = 0;
        }

        if (sample_renderer_work) {
            const bool sampled = game_frame_id && game_frame_id % WORK_SAMPLE_STRIDE == 0;
            sample_renderer_work(sampled);

            if (sampled) {
                char marker[MARKER_SIZE];
                snprintf(marker, sizeof(marker), "BAMBOO_FWORK c=%" PRIu64, game_frame_id);
                mark(marker);
            }
        }
    }

    if (event == 4 && game_frame_id) {
        draw_ready = true;
    } else if (event == 5 && game_frame_id && value > 0 && value <= 260) {
        current_fps = (unsigned)value;
    }

    if (tracing && game_frame_id) {
        char marker[MARKER_SIZE];
        snprintf(marker, sizeof(marker), "BAMBOO_FGAME c=%" PRIu64 " k=%s v=%d",
                 game_frame_id, phases[event], (int)value);
        mark(marker);
    }

    if (event == 1) {
        completed_fps_frame = game_frame_id;
        completed_fps = current_fps;

        if (sample_renderer_work) {
            sample_renderer_work(false);
        }

        game_frame_id = 0;
    }
}

bool bamboo_frame_scope_begin(const char *name) {
    if (!ATrace_isEnabled()) {
        return false;
    }

    ATrace_beginSection(name);
    return true;
}

void bamboo_frame_scope_end(bool active) {
    if (active) {
        ATrace_endSection();
    }
}

bool bamboo_host_swap_begin(unsigned generation, int interval) {
    if (!ATrace_isEnabled()) {
        return false;
    }

    char marker[MARKER_SIZE];
    snprintf(marker, sizeof(marker), "BAMBOO_FHOST_SWAP g=%u i=%d c=%" PRIu64,
             generation, interval, game_frame_id);
    ATrace_beginSection(marker);

    return true;
}

void bamboo_host_pick_frame(unsigned generation, int accepted_swap_interval) {
    if (!ATrace_isEnabled()) {
        return;
    }

    const BambooFrameSurface surface = {generation, timeline.binding};
    const BambooDisplayTiming mode = bamboo_display_timing();
    const unsigned fps = draw_ready && completed_fps_frame &&
        game_frame_id - 1 == completed_fps_frame ? completed_fps : 0;

    draw_ready = false;
    BambooDisplaySlot slots[BAMBOO_DISPLAY_SLOTS];
    const size_t count = fps && accepted_swap_interval == 1 ? bamboo_display_slots(slots) : 0;
    const int64_t now = bamboo_monotonic_ns();
    const BambooCompositionForecast forecast = generation == timeline.generation
        ? timeline.forecast : (BambooCompositionForecast){0};
    const unsigned target = fps == 260 ? 0 : fps ? fps * 1000 : BAMBOO_FRAME_RATE_UNKNOWN;
    const BambooFramePlanResult result = bamboo_frame_schedule_choose(
        &frame_schedule, surface, mode, accepted_swap_interval, target, now, VALIDATION_LEAD_NS,
        &forecast, slots, count);
    char marker[MARKER_SIZE];

    snprintf(marker, sizeof(marker), "BAMBOO_FDECIDE g=%u b=%u r=%u q=%s f=%u i=%d n=%u",
             generation, timeline.binding, mode.revision, bamboo_frame_plan_name(result),
             fps, accepted_swap_interval, frame_schedule.vblanks);
    mark(marker);

    if (result == BAMBOO_PLAN_SELECTED) {
        snprintf(marker, sizeof(marker),
                 "BAMBOO_FCHOICE v=%" PRId64 " p=%" PRId64 " d=%" PRId64 " t=%" PRId64,
                 frame_schedule.slot.token, frame_schedule.slot.present_ns,
                 frame_schedule.cutoff_ns, now);
        mark(marker);
    }
}

void bamboo_host_swap_end(bool active, unsigned generation, const char *result) {
    bamboo_frame_schedule_finish(&frame_schedule, false);

    if (!active) {
        return;
    }

    char marker[MARKER_SIZE];
    snprintf(marker, sizeof(marker), "BAMBOO_FHOST_RET g=%u result=%s", generation, result);
    mark(marker);
    ATrace_endSection();
}

static void timestamp(uint64_t sequence, unsigned field, EGLnsecsANDROID value) {
    char marker[MARKER_SIZE];
    snprintf(marker, sizeof(marker), "BAMBOO_FTS g=%u b=%u s=%" PRIu64 " k=%s t=%" PRId64,
             timeline.generation, timeline.binding, sequence, fields[field].name, (int64_t)value);
    mark(marker);
}

static void drop_pending(PendingFrame *pending, const char *reason) {
    if (!pending->sequence) {
        return;
    }

    const unsigned observed_pending = pending->waiting & pending->observed_pending;
    for (unsigned i = 0; i < FIELD_COUNT; i++) {
        if (observed_pending & (1u << i)) {
            timestamp(pending->sequence, i, EGL_TIMESTAMP_PENDING_ANDROID);
        }
    }

    char marker[MARKER_SIZE];
    snprintf(marker, sizeof(marker), "BAMBOO_FDROP g=%u b=%u s=%" PRIu64 " why=%s",
             timeline.generation, timeline.binding, pending->sequence, reason);
    mark(marker);
    *pending = (PendingFrame){0};
}

void bamboo_frame_detach(void) {
    if (timeline.tracing && ATrace_isEnabled()) {
        for (unsigned i = 0; i < MAX_PENDING; i++) {
            drop_pending(&timeline.pending[i], "retired");
        }
    } else {
        memset(timeline.pending, 0, sizeof(timeline.pending));
    }

    // The native handles may already have been replaced inside the renderer.
    timeline.display = EGL_NO_DISPLAY;
    timeline.surface = EGL_NO_SURFACE;
    timeline.current = (PendingFrame){0};
    timeline.supported = 0;
    timeline.tracing = false;
    timeline.timestamps_enabled = false;
    timeline.compositor_timing = NULL;
    timeline.presentation_time = NULL;
    timeline.forecast = (BambooCompositionForecast){0};
    timeline.write_pos = 0;
    timeline.poll_pos = 0;
#if BAMBOO_ANDROID_BALL_GAME
    ball_present_feedback = (BambooDrawFeedback){0};
#endif
}

static bool has_extension(const char *extensions, const char *wanted) {
    if (!extensions) {
        return false;
    }

    const size_t size = strlen(wanted);
    for (const char *name = strstr(extensions, wanted); name; name = strstr(name + size, wanted)) {
        if ((name == extensions || name[-1] == ' ') && (name[size] == '\0' || name[size] == ' ')) {
            return true;
        }
    }

    return false;
}

static const char *probe_timestamps(void) {
    timeline.supported = 0;

    if (timeline.display == EGL_NO_DISPLAY || timeline.surface == EGL_NO_SURFACE) {
        return "surface";
    }

    const char *extensions = eglQueryString(timeline.display, EGL_EXTENSIONS);
    if (!extensions) {
        (void)eglGetError();
    }

    if (has_extension(extensions, "EGL_ANDROID_presentation_time")) {
        timeline.presentation_time =
            (PFNEGLPRESENTATIONTIMEANDROIDPROC)eglGetProcAddress("eglPresentationTimeANDROID");
    }

    if (!has_extension(extensions, "EGL_ANDROID_get_frame_timestamps")) {
        return "extension";
    }

    timeline.next_id = (PFNEGLGETNEXTFRAMEIDANDROIDPROC)eglGetProcAddress(
        "eglGetNextFrameIdANDROID");
    timeline.timestamps =
        (PFNEGLGETFRAMETIMESTAMPSANDROIDPROC)eglGetProcAddress("eglGetFrameTimestampsANDROID");
    const PFNEGLGETFRAMETIMESTAMPSUPPORTEDANDROIDPROC supported =
        (PFNEGLGETFRAMETIMESTAMPSUPPORTEDANDROIDPROC)eglGetProcAddress(
            "eglGetFrameTimestampSupportedANDROID");

    if (!timeline.next_id || !timeline.timestamps || !supported) {
        return "entries";
    }

    for (unsigned i = 0; i < FIELD_COUNT; i++) {
        if (supported(timeline.display, timeline.surface, fields[i].token)) {
            timeline.supported |= 1u << i;
        } else {
            (void)eglGetError();
        }
    }

    if (!timeline.supported) {
        return "fields";
    }

    if (!eglSurfaceAttrib(timeline.display, timeline.surface, EGL_TIMESTAMPS_ANDROID, EGL_TRUE)) {
        (void)eglGetError();
        timeline.supported = 0;
        return "surface";
    }

    timeline.timestamps_enabled = true;
    timeline.compositor_timing =
        (PFNEGLGETCOMPOSITORTIMINGANDROIDPROC)eglGetProcAddress("eglGetCompositorTimingANDROID");

    return "ready";
}

static void record_compositor_timing(uint64_t sequence) {
    timeline.forecast = (BambooCompositionForecast){0};

    if (!timeline.compositor_timing) {
        return;
    }

    const EGLint fields[] = {EGL_COMPOSITE_DEADLINE_ANDROID, EGL_COMPOSITE_INTERVAL_ANDROID,
                             EGL_COMPOSITE_TO_PRESENT_LATENCY_ANDROID};
    EGLnsecsANDROID values[3];
    const unsigned revision = bamboo_display_revision();

    if (!timeline.compositor_timing(timeline.display, timeline.surface, 3, fields, values)) {
        (void)eglGetError();

        // A later binding can have different support.
        timeline.compositor_timing = NULL;
        return;
    }

    if (revision != bamboo_display_revision() || values[0] <= 0 || values[1] <= 0 ||
        values[2] <= 0) {
        return;
    }

    timeline.forecast = (BambooCompositionForecast){
        .observed_ns = bamboo_monotonic_ns(), .revision = revision, .deadline_ns = values[0],
        .period_ns = values[1], .latency_ns = values[2],
    };
    char marker[MARKER_SIZE];
    const int length = snprintf(marker, sizeof(marker),
        "BAMBOO_FPLAN g=%u b=%u s=%" PRIu64 " r=%u d=%" PRId64 " i=%" PRId64 " l=%" PRId64,
        timeline.generation, timeline.binding, sequence, revision,
        (int64_t)values[0], (int64_t)values[1], (int64_t)values[2]);

    if (length > 0 && (size_t)length < sizeof(marker)) {
        mark(marker);
    }
}

static void poll_one(PendingFrame *pending) {
    EGLint tokens[FIELD_COUNT];
    EGLnsecsANDROID values[FIELD_COUNT];
    unsigned count = 0;

    for (unsigned i = 0; i < FIELD_COUNT; i++) {
        if (pending->waiting & (1u << i)) {
            tokens[count++] = fields[i].token;
        }
    }

    if (!timeline.timestamps(timeline.display, timeline.surface, pending->frame_id, count, tokens,
                             values)) {
        const EGLint error = eglGetError();
        char marker[MARKER_SIZE];
        snprintf(marker, sizeof(marker), "BAMBOO_FQUERY g=%u b=%u s=%" PRIu64 " e=%d",
                 timeline.generation, timeline.binding, pending->sequence, error);
        mark(marker);
        drop_pending(pending, "query_error");

        return;
    }

    unsigned waiting = pending->waiting;
    unsigned result = 0;

    for (unsigned i = 0; i < FIELD_COUNT; i++) {
        const unsigned bit = 1u << i;
        if (waiting & bit) {
            if (values[result] == EGL_TIMESTAMP_PENDING_ANDROID) {
                pending->observed_pending |= bit;
            } else {
#if BAMBOO_ANDROID_BALL_GAME
                if (fields[i].token == EGL_RENDERING_COMPLETE_TIME_ANDROID && values[result] > 0 &&
                    pending->draw_start_ns > 0) {
                    ball_render_ns = bamboo_draw_gpu_budget(ball_render_ns, pending->draw_start_ns,
                                                           pending->swap_start_ns, values[result]);
                }
                if (fields[i].token == EGL_DISPLAY_PRESENT_TIME_ANDROID && values[result] > 0 &&
                    pending->target_present_ns > 0 &&
                    pending->sequence > ball_present_feedback.sequence) {
                    ball_present_feedback.sequence = pending->sequence;
                    ball_present_feedback.target_ns = pending->target_present_ns;
                    ball_present_feedback.actual_ns = values[result];
                }
#endif
                timestamp(pending->sequence, i, values[result]);
                pending->waiting &= ~bit;
            }

            result++;
        }
    }

    if (!pending->waiting) {
        *pending = (PendingFrame){0};
    }
}

static void poll_pending(void) {
    for (unsigned scanned = 0,
         polls = 0; scanned < MAX_PENDING && polls < MAX_POLLS_PER_ATTEMPT; scanned++) {
        PendingFrame *pending = &timeline.pending[timeline.poll_pos];
        timeline.poll_pos = (timeline.poll_pos + 1) % MAX_PENDING;

        if (!pending->sequence || timeline.sequence - pending->sequence < MIN_POLL_AGE) {
            continue;
        }

        poll_one(pending);
        polls++;

        if (pending->sequence && timeline.sequence - pending->sequence >= MAX_POLL_AGE) {
            drop_pending(pending, "expired");
        }
    }
}

BambooFrameTrace bamboo_frame_begin(void *display, void *surface, unsigned generation) {
    // Multiple private EGL calls can occur under a renderer frame. The host
    // brackets each serial attempt, rather than entering nested attempts.
    if (timeline.current.sequence) {
        return (BambooFrameTrace){0};
    }

    if (!ATrace_isEnabled()) {
        if (timeline.tracing) {
            // The recorder owns this attribute on its validation Surface.
            // Restore the disabled state only if these are still live handles.
            if (timeline.timestamps_enabled && timeline.display == display &&
                timeline.surface == surface &&
                !bamboo_frame_rates_uses_timestamps(display, surface) &&
                !eglSurfaceAttrib(display, surface, EGL_TIMESTAMPS_ANDROID, EGL_FALSE)) {
                (void)eglGetError();
            }

            bamboo_frame_detach();
        }

        return (BambooFrameTrace){0};
    }

    if (!timeline.tracing || timeline.display != display || timeline.surface != surface ||
        timeline.generation != generation) {
        bamboo_frame_detach();
        timeline.display = display;
        timeline.surface = surface;
        timeline.generation = generation;
        timeline.binding++;
        timeline.tracing = true;
        const char *why = probe_timestamps();
        char marker[MARKER_SIZE];
        snprintf(marker, sizeof(marker), "BAMBOO_FCAP g=%u b=%u m=%u why=%s",
                 timeline.generation, timeline.binding, timeline.supported, why);
        mark(marker);
    }

    const uint64_t sequence = ++timeline.sequence;
    if (timeline.supported) {
        poll_pending();
    }

    timeline.current.sequence = sequence;
    timeline.desired_mono_ns = 0;
    timeline.deadline_mono_ns = 0;

    if (timeline.supported) {
        if (timeline.next_id(display, surface, &timeline.current.frame_id)) {
            timeline.current.waiting = timeline.supported;
        } else {
            (void)eglGetError();
        }
    }

    char marker[MARKER_SIZE];
    if (timeline.current.waiting) {
        snprintf(marker, sizeof(marker), "BAMBOO_FSWAP g=%u b=%u s=%" PRIu64 " f=%" PRIu64,
                 generation, timeline.binding, sequence, (uint64_t)timeline.current.frame_id);
    } else {
        snprintf(marker, sizeof(marker), "BAMBOO_FSWAP g=%u b=%u s=%" PRIu64 " f=-",
                 generation, timeline.binding, sequence);
    }

    ATrace_beginSection(marker);
    record_compositor_timing(sequence);

    if (frame_schedule.pending == BAMBOO_PLAN_SELECTED) {
        const BambooFrameSurface surface = {generation, timeline.binding};
        const BambooFramePlanResult result = bamboo_frame_schedule_verify(&frame_schedule, surface,
                                                                          bamboo_display_revision(),
                                                                          bamboo_monotonic_ns(),
                                                                          &timeline.forecast);
        snprintf(marker, sizeof(marker), "BAMBOO_FVERIFY g=%u b=%u s=%" PRIu64 " q=%s v=%" PRId64,
                 generation, timeline.binding, sequence, bamboo_frame_plan_name(result),
                 frame_schedule.slot.token);
        mark(marker);
    }

    timeline.started_mono_ns = bamboo_monotonic_ns();
    const BambooFrameTrace trace = {.sequence = sequence};
#if BAMBOO_ANDROID_BALL_GAME
    timeline.current.draw_start_ns = ball_draw_start_ns;
    timeline.current.swap_start_ns = timeline.started_mono_ns;
    BambooBallPresentRequest *const request = ball_present_request;
    ball_present_request = NULL;
    if (request && timeline.presentation_time) {
        request->applied = timeline.presentation_time(display, surface,
                                                      request->requested_ns) == EGL_TRUE;

        if (request->applied) {
            timeline.current.target_present_ns = request->target_ns;
            bamboo_frame_target(trace, request->requested_ns, request->deadline_ns);
        } else {
            (void)eglGetError();
        }
    }
#endif
    return trace;
}

void bamboo_frame_apply_verified_target(BambooFrameTrace trace) {
    if (!atomic_load(&apply_presentation_target) || !trace.sequence ||
        trace.sequence != timeline.current.sequence ||
        frame_schedule.pending != BAMBOO_PLAN_VERIFIED) {
        return;
    }

    if (!timeline.presentation_time) {
        mark("BAMBOO_PACING no_extension");
        return;
    }

    const int64_t desired = frame_schedule.slot.present_ns;
    if (timeline.presentation_time(timeline.display, timeline.surface, desired)) {
        // The two timing sources predict the cutoff. Only the target was sent to EGL.
        bamboo_frame_target(trace, desired, 0);
    } else {
        char marker[MARKER_SIZE];
        snprintf(marker, sizeof(marker), "BAMBOO_PACING target_failed e=%d", eglGetError());
        mark(marker);
    }
}

void bamboo_frame_target(BambooFrameTrace trace, int64_t desired_mono_ns,
                         int64_t deadline_mono_ns) {
    if (trace.sequence && trace.sequence == timeline.current.sequence && desired_mono_ns > 0) {
        timeline.desired_mono_ns = desired_mono_ns;
        timeline.deadline_mono_ns = deadline_mono_ns > 0 ? deadline_mono_ns : 0;
    }
}

void bamboo_frame_end(BambooFrameTrace trace, bool success, int egl_error) {
    if (!trace.sequence || trace.sequence != timeline.current.sequence) {
        return;
    }

    const int64_t returned_ns = bamboo_monotonic_ns();
    const bool applied_or_shadow = !atomic_load(&apply_presentation_target) ||
        timeline.desired_mono_ns > 0;
    bamboo_frame_schedule_finish(&frame_schedule, success && applied_or_shadow);
    ATrace_endSection();
    char marker[MARKER_SIZE];
    snprintf(marker, sizeof(marker), "BAMBOO_FBEGIN g=%u b=%u s=%" PRIu64 " t=%" PRId64,
             timeline.generation, timeline.binding, trace.sequence, timeline.started_mono_ns);
    mark(marker);
    snprintf(marker, sizeof(marker), "BAMBOO_FRET g=%u b=%u s=%" PRIu64 " ok=%u e=%d t=%" PRId64,
             timeline.generation, timeline.binding, trace.sequence, success ? 1u : 0u, egl_error,
             returned_ns);
    mark(marker);

    if (timeline.desired_mono_ns) {
        snprintf(marker, sizeof(marker),
                 "BAMBOO_FTARGET g=%u b=%u s=%" PRIu64 " t=%" PRId64 " d=%" PRId64,
                 timeline.generation, timeline.binding, trace.sequence, timeline.desired_mono_ns,
                 timeline.deadline_mono_ns);
        mark(marker);
    }

    if (success && timeline.current.waiting) {
        PendingFrame *slot = &timeline.pending[timeline.write_pos];
        drop_pending(slot, "queue_full");
        *slot = timeline.current;
        timeline.write_pos = (timeline.write_pos + 1) % MAX_PENDING;
    }

    timeline.current = (PendingFrame){0};
}

#endif
