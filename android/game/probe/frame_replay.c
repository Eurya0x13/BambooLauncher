#include "controller.h"
#include "display_timeline.h"
#include "host.h"
#include "replay_begin_frame.h"
#if BAMBOO_ANDROID_BALL_GAME
#include "ball_scene.h"
#include "filament_pacing.h"
#include "frame_timeline.h"
#endif

#define GLFW_INCLUDE_NONE
#include "glfw_pacing.h"

#include <GLES3/gl3.h>
#include <android/log.h>
#include <android/trace.h>
#include <ctype.h>
#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define TAG "BambooGame"
#define NS_PER_SECOND INT64_C(1000000000)

enum {
    DEFAULT_FPS = 60,
    PANEL_HZ = 120,
    WARMUP_FRAMES = 120,
#if BAMBOO_ANDROID_BALL_GAME
    MEASURED_FRAMES = 600,
#else
    BALL_SEGMENTS = 64,
    BALL_TRAVEL_FRAMES = 90,
#endif
};

typedef enum { POST_SWAP, BEGIN_FRAME, FILAMENT_PACING, ARM_COUNT } ReplayArm;
static const char arm_names[] = "ABC";
static const char *const arm_sections[ARM_COUNT] = {"BFR A", "BFR B", "BFR C"};

typedef struct {
    int target_fps;
    bool filament;
    bool phase_only;
    bool deadline;
    bool present_feedback;
} ReplayMode;

typedef struct {
    BambooReplayBeginFrame begin;
    int64_t work_start_ns, draw_start_ns, swap_enter_ns, swap_return_ns;
#if BAMBOO_ANDROID_BALL_GAME
    BambooFilamentFrame filament;
#endif
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
    uint64_t present_feedback_sequence;
    int64_t present_error_ns;
#endif
} ReplaySample;

typedef struct {
    unsigned work_us;
    ReplaySample samples[ARM_COUNT];
} ReplayFrame;

typedef struct {
    size_t completed;
#if BAMBOO_ANDROID_BALL_GAME
    BambooBallSceneGeometry submitted;
#endif
} ReplayArmResult;

typedef struct {
    int64_t last_draw_ns, planned_ns;
    bool capped;
} ReplayLimiter;

#if BAMBOO_ANDROID_BALL_GAME
typedef struct {
    int width, height;
    BambooBallScene *scene;
} BallRenderer;

static bool ball_init(BallRenderer *ball, GLFWwindow *window, bool heavy) {
    glfwGetFramebufferSize(window, &ball->width, &ball->height);
    if (ball->width <= 0 || ball->height <= 0) return false;

    ball->scene = bamboo_ball_scene_create(ball->width, ball->height, heavy);
    return ball->scene != NULL;
}

static bool read_benchmark_mode(const char *path, ReplayMode *mode) {
    static const char sixty[] = "filament 60\n", one_twenty[] = "filament 120\n";
    static const char begin_frame[] = "begin-frame 120\n";
    char setting[sizeof(begin_frame)];
    FILE *marker = fopen(path, "r");

    if (!marker) return false;

    const size_t length = fread(setting, 1, sizeof(setting), marker);
    const bool complete = feof(marker) && !ferror(marker);
    if (fclose(marker) != 0 || !complete) return false;
    if (!length) return true;
    if (length == sizeof(sixty) - 1 && memcmp(setting, sixty, length) == 0) {
        *mode = (ReplayMode){.target_fps = DEFAULT_FPS, .filament = true};
        return true;
    }

    if (length == sizeof(one_twenty) - 1 && memcmp(setting, one_twenty, length) == 0) {
        *mode = (ReplayMode){.target_fps = PANEL_HZ, .filament = true};
        return true;
    }

    if (length == sizeof(begin_frame) - 1 && memcmp(setting, begin_frame, length) == 0) {
        *mode = (ReplayMode){.target_fps = PANEL_HZ, .phase_only = true};
        return true;
    }
#if BAMBOO_ANDROID_FRAME_TIMELINE
    static const char deadline[] = "deadline 90\n";
    if (length == sizeof(deadline) - 1 && memcmp(setting, deadline, length) == 0) {
        *mode = (ReplayMode){.target_fps = 90, .phase_only = true, .deadline = true};
        return true;
    }
    static const char present[] = "present 90\n";
    if (length == sizeof(present) - 1 && memcmp(setting, present, length) == 0) {
        *mode = (ReplayMode){.target_fps = 90, .phase_only = true, .deadline = true,
            .present_feedback = true};
        return true;
    }
#endif
    return false;
}

static const int64_t jump_length_ns = 680000000;

typedef struct { int64_t jump_start_ns; } PlayInput;

static void play_button(GLFWwindow *window, int button, int action, int mods) {
    (void)mods;
    if (button != GLFW_MOUSE_BUTTON_LEFT || action != GLFW_PRESS) return;

    PlayInput *input = glfwGetWindowUserPointer(window);
    const int64_t now = bamboo_monotonic_ns();

    if (now >= 0 && (!input->jump_start_ns || now - input->jump_start_ns >= jump_length_ns)) {
        input->jump_start_ns = now;
    }
}

static const char *play(GLFWwindow *window, BallRenderer *ball) {
    const int64_t start_ns = bamboo_monotonic_ns();
    if (start_ns < 0) return "monotonic clock unavailable";

    PlayInput input = {0};
    glfwSetWindowUserPointer(window, &input);
    glfwSetMouseButtonCallback(window, play_button);
    __android_log_write(ANDROID_LOG_INFO, TAG, "BFR standalone ball game ready");
    const char *failure = NULL;
    bool first_frame = true;

    while (!glfwWindowShouldClose(window)) {
        glfwPollEvents();
        if (glfwWindowShouldClose(window)) break;

        int width, height;
        glfwGetFramebufferSize(window, &width, &height);

        if (width <= 0 || height <= 0 || !glfwGetWindowAttrib(window, GLFW_FOCUSED)) {
            glfwWaitEventsTimeout(.1);
            continue;
        }

        if (width != ball->width || height != ball->height) {
            bamboo_ball_scene_resize(ball->scene, width, height);
            ball->width = width;
            ball->height = height;
        }

        const int64_t now = bamboo_monotonic_ns();
        if (now < 0) {
            failure = "monotonic clock unavailable";
            break;
        }

        const double elapsed = (double)(now - start_ns) / NS_PER_SECOND;
        const int64_t jump_ns = now - input.jump_start_ns;
        float jump_height = 0.f;

        if (input.jump_start_ns && jump_ns < jump_length_ns) {
            const float progress = (float)jump_ns / (float)jump_length_ns;
            jump_height = 4.4f * progress * (1.f - progress);
        }

        bamboo_ball_scene_prepare(ball->scene, elapsed, jump_height);
        bamboo_ball_scene_draw(ball->scene);
        glfwSwapBuffers(window);

        if (glfwGetError(NULL) != GLFW_NO_ERROR ||
            (first_frame && bamboo_ball_scene_error(ball->scene) != GL_NO_ERROR)) {
            failure = "could not render the 3D ball game";
            break;
        }

        first_frame = false;
    }

    glfwSetMouseButtonCallback(window, NULL);
    glfwSetWindowUserPointer(window, NULL);

    return failure;
}
#else
#define BALL_GL_FUNCTIONS(X) \
    X(PFNGLCREATESHADERPROC, glCreateShader) \
    X(PFNGLSHADERSOURCEPROC, glShaderSource) \
    X(PFNGLCOMPILESHADERPROC, glCompileShader) \
    X(PFNGLGETSHADERIVPROC, glGetShaderiv) \
    X(PFNGLGETSHADERINFOLOGPROC, glGetShaderInfoLog) \
    X(PFNGLCREATEPROGRAMPROC, glCreateProgram) \
    X(PFNGLATTACHSHADERPROC, glAttachShader) \
    X(PFNGLBINDATTRIBLOCATIONPROC, glBindAttribLocation) \
    X(PFNGLLINKPROGRAMPROC, glLinkProgram) \
    X(PFNGLGETPROGRAMIVPROC, glGetProgramiv) \
    X(PFNGLGETPROGRAMINFOLOGPROC, glGetProgramInfoLog) \
    X(PFNGLUSEPROGRAMPROC, glUseProgram) \
    X(PFNGLGETUNIFORMLOCATIONPROC, glGetUniformLocation) \
    X(PFNGLGENVERTEXARRAYSPROC, glGenVertexArrays) \
    X(PFNGLBINDVERTEXARRAYPROC, glBindVertexArray) \
    X(PFNGLGENBUFFERSPROC, glGenBuffers) \
    X(PFNGLBINDBUFFERPROC, glBindBuffer) \
    X(PFNGLBUFFERDATAPROC, glBufferData) \
    X(PFNGLVERTEXATTRIBPOINTERPROC, glVertexAttribPointer) \
    X(PFNGLENABLEVERTEXATTRIBARRAYPROC, glEnableVertexAttribArray) \
    X(PFNGLVIEWPORTPROC, glViewport) \
    X(PFNGLCLEARCOLORPROC, glClearColor) \
    X(PFNGLCLEARPROC, glClear) \
    X(PFNGLUNIFORM4FPROC, glUniform4f) \
    X(PFNGLDRAWARRAYSPROC, glDrawArrays) \
    X(PFNGLGETERRORPROC, glGetError)

typedef struct {
#define BALL_GL_FIELD(type, name) type name;
    BALL_GL_FUNCTIONS(BALL_GL_FIELD)
#undef BALL_GL_FIELD
    int width, height;
    GLint pose;
    float radius_x;
} BallRenderer;

static GLuint compile_shader(const BallRenderer *ball, GLenum type, const char *source) {
    const GLuint shader = ball->glCreateShader(type);
    if (!shader) return 0;

    ball->glShaderSource(shader, 1, &source, NULL);
    ball->glCompileShader(shader);
    GLint compiled = GL_FALSE;
    ball->glGetShaderiv(shader, GL_COMPILE_STATUS, &compiled);
    if (compiled) return shader;

    char log[512] = {0};
    ball->glGetShaderInfoLog(shader, sizeof(log), NULL, log);
    __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR shader compilation failed: %s", log);

    return 0;
}

static bool ball_init(BallRenderer *ball, GLFWwindow *window) {
#define BALL_GL_LOAD(type, name) \
    ball->name = (type)glfwGetProcAddress(#name); \
    if (!ball->name) { \
        __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR GL function unavailable: %s", #name); \
        return false; \
    }
    BALL_GL_FUNCTIONS(BALL_GL_LOAD)
#undef BALL_GL_LOAD

    glfwGetFramebufferSize(window, &ball->width, &ball->height);
    if (ball->width <= 0 || ball->height <= 0) return false;
    ball->radius_x = .14f * (float)ball->height / (float)ball->width;
    static const char vertex_source[] =
        "#version 150\n"
        "in vec2 vertex;\n"
        "uniform vec4 pose;\n"
        "void main() { gl_Position = vec4(pose.xy + vertex * pose.zw, 0.0, 1.0); }\n";
    static const char fragment_source[] =
        "#version 150\n"
        "out vec4 color;\n"
        "void main() { color = vec4(0.35, 0.9, 0.8, 1.0); }\n";
    const GLuint vertex = compile_shader(ball, GL_VERTEX_SHADER, vertex_source);
    const GLuint fragment = compile_shader(ball, GL_FRAGMENT_SHADER, fragment_source);
    const GLuint program = ball->glCreateProgram();
    if (!vertex || !fragment || !program) return false;
    ball->glAttachShader(program, vertex);
    ball->glAttachShader(program, fragment);
    ball->glBindAttribLocation(program, 0, "vertex");
    ball->glLinkProgram(program);
    GLint linked = GL_FALSE;
    ball->glGetProgramiv(program, GL_LINK_STATUS, &linked);
    if (!linked) {
        char log[512] = {0};
        ball->glGetProgramInfoLog(program, sizeof(log), NULL, log);
        __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR shader link failed: %s", log);
        return false;
    }

    float vertices[BALL_SEGMENTS + 2][2] = {{0, 0}};
    for (unsigned i = 0; i <= BALL_SEGMENTS; ++i) {
        const float angle = (float)i * (2.f * (float)M_PI / BALL_SEGMENTS);
        vertices[i + 1][0] = cosf(angle);
        vertices[i + 1][1] = sinf(angle);
    }
    GLuint vao = 0, vbo = 0;
    ball->glGenVertexArrays(1, &vao);
    ball->glBindVertexArray(vao);
    ball->glGenBuffers(1, &vbo);
    ball->glBindBuffer(GL_ARRAY_BUFFER, vbo);
    ball->glBufferData(GL_ARRAY_BUFFER, sizeof(vertices), vertices, GL_STATIC_DRAW);
    ball->glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, NULL);
    ball->glEnableVertexAttribArray(0);
    ball->glUseProgram(program);
    ball->pose = ball->glGetUniformLocation(program, "pose");
    ball->glViewport(0, 0, ball->width, ball->height);
    ball->glClearColor(.034f, .06f, .095f, 1.f);
    const GLenum error = ball->glGetError();
    if (error) __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR GL setup failed: 0x%x", error);
    return vao && vbo && ball->pose >= 0 && error == GL_NO_ERROR;
}

static float ball_position(size_t frame) {
    unsigned step = (unsigned)(frame % (2 * BALL_TRAVEL_FRAMES));
    if (step > BALL_TRAVEL_FRAMES) step = 2 * BALL_TRAVEL_FRAMES - step;
    return .76f * (2.f * (float)step / BALL_TRAVEL_FRAMES - 1.f);
}

static bool read_work(const char *path, ReplayFrame **frames, size_t *count) {
    FILE *input = fopen(path, "r");
    if (!input) return false;

    char *line = NULL;
    size_t line_capacity = 0, frame_capacity = 0;
    bool valid = false;

    for (;;) {
        const ssize_t length = getline(&line, &line_capacity, input);
        if (length < 0) {
            valid = feof(input) && !ferror(input) && *count >= WARMUP_FRAMES;
            break;
        }

        char *end;
        errno = 0;
        const long work_us = strtol(line, &end, 10);
        if (line == end || errno == ERANGE || work_us < 0 || work_us > UINT_MAX) break;
        while (isspace((unsigned char)*end)) ++end;
        if (end - line != length) break;
        if (*count == frame_capacity) {
            if (frame_capacity > SIZE_MAX / (2 * sizeof(**frames))) break;

            frame_capacity = frame_capacity ? frame_capacity * 2 : WARMUP_FRAMES;
            ReplayFrame *expanded = realloc(*frames, frame_capacity * sizeof(**frames));
            if (!expanded) break;

            *frames = expanded;
        }

        (*frames)[(*count)++].work_us = (unsigned)work_us;
    }

    free(line);

    return fclose(input) == 0 && valid;
}
#endif

// RenderSystem advances from the lesser of its vanilla deadline and the previous plan
// plus one period, with any repayment bounded to half a frame and a full panel beat.
static bool limit_after_swap(GLFWwindow *window, ReplayLimiter *limiter,
                             int64_t period_ns, int64_t panel_ns, bool tracing) {
    if (bambooGlfwFrameWasPaced(window)) {
        limiter->capped = false;
        limiter->last_draw_ns = bamboo_monotonic_ns();
        return limiter->last_draw_ns >= 0;
    }

    const int64_t vanilla = limiter->last_draw_ns + period_ns;
    if (limiter->capped) {
        int64_t advance = period_ns - panel_ns;
        if (advance < 0) advance = 0;
        if (advance > period_ns / 2) advance = period_ns / 2;

        limiter->planned_ns += period_ns;
        if (limiter->planned_ns > vanilla) limiter->planned_ns = vanilla;
        if (limiter->planned_ns < vanilla - advance) limiter->planned_ns = vanilla - advance;
    } else {
        limiter->planned_ns = vanilla;
        limiter->capped = true;
    }

    int64_t now = bamboo_monotonic_ns();
    if (now < 0) return false;
    if (now < limiter->planned_ns) {
        if (tracing) ATrace_beginSection("BFR post-swap wait");
        do {
            const double timeout = (double)(limiter->planned_ns - now) / (double)NS_PER_SECOND;
            glfwWaitEventsTimeout(timeout);
            now = bamboo_monotonic_ns();
        } while (now >= 0 && now < limiter->planned_ns && !glfwWindowShouldClose(window));

        if (tracing) ATrace_endSection();
    }

    if (now - limiter->planned_ns >= period_ns) limiter->capped = false;

    limiter->last_draw_ns = now;

    return now >= 0 && !glfwWindowShouldClose(window);
}

static const char *replay(GLFWwindow *window, const BallRenderer *ball, ReplayFrame *frames,
                          size_t count, BambooDisplayTiming display, ReplayMode mode, ReplayArm arm,
                          ReplayArmResult *result, int64_t *render_budget_ns) {
    const int64_t period_ns = NS_PER_SECOND / mode.target_fps;
    const int64_t panel_ns = NS_PER_SECOND * 1000 / display.physical_millihz;
    ReplayLimiter limiter = {.last_draw_ns = bamboo_monotonic_ns()};
    BambooReplayBeginState begin_state = {0};
    const bool begin_frame = arm == BEGIN_FRAME;
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
    BambooDrawPacing deadline_state = {0};
#endif
    const char *failure = NULL;
    bool tracing = false;
#if BAMBOO_ANDROID_BALL_GAME
    int64_t phase_start_ns = 0;
    BambooFilamentPacing filament_state = {0};
    bool filament_prepared = false, filament_tracing = false;
#endif
    ReplaySample sample;

    for (size_t i = 0; i < WARMUP_FRAMES + count; ++i) {
        const bool measured = i >= WARMUP_FRAMES;
        if (i == WARMUP_FRAMES && ATrace_isEnabled()) {
            ATrace_beginSection(arm_sections[arm]);
            tracing = true;
        }
        const size_t index = measured ? i - WARMUP_FRAMES : i;
        ReplayFrame *frame = &frames[index];
        sample = (ReplaySample){0};
        if (begin_frame) {
            if (tracing) ATrace_beginSection("BFR begin-frame wait");
            bool valid;
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
            if (mode.deadline) {
                if (mode.present_feedback) {
                    const BambooDrawFeedback feedback = bamboo_frame_ball_present_feedback();
                    if (feedback.sequence > deadline_state.feedback_sequence) {
                        bamboo_draw_note_present(&deadline_state, feedback, panel_ns);
                        sample.present_feedback_sequence = deadline_state.feedback_sequence;
                    }

                    sample.present_error_ns = deadline_state.present_error_ns;
                }

                const int64_t budget = bamboo_frame_ball_render_budget();
                BambooDrawPlan plan;
                bool waited = false;

                valid = budget > 0 &&
                    bamboo_draw_wait(&deadline_state, period_ns, panel_ns, display.revision,
                        budget + BAMBOO_DRAW_GUARD_NS, &plan, &waited);

                if (valid) {
                    sample.begin = (BambooReplayBeginFrame){plan.start_ns, plan.slot.observed_ns,
                        plan.slot.deadline_ns, plan.slot.present_ns, plan.slot.token,
                        plan.slot.revision};
                }
            } else
#endif
            {
                valid = bamboo_replay_wait_begin_frame(&begin_state, period_ns, panel_ns,
                                                      display.revision, &sample.begin);
            }
            if (tracing) ATrace_endSection();
            if (!valid) {
                failure = mode.deadline ? "no GPU budget or eligible draw deadline"
                    : "no eligible Android begin frame";
                break;
            }
        }
#if BAMBOO_ANDROID_BALL_GAME
        if (arm == FILAMENT_PACING) {
            if (tracing) {
                ATrace_beginSection("BFR filament frame");
                filament_tracing = true;
            }

            filament_prepared = bamboo_filament_prepare_frame(&filament_state, period_ns, panel_ns,
                display.revision, *render_budget_ns, tracing, &sample.filament);

            if (!filament_prepared) {
                failure = "no eligible Filament begin frame";
                break;
            }
        }
#endif

#if !BAMBOO_ANDROID_BALL_GAME
        const float position = ball_position(index);
#endif
        sample.work_start_ns = bamboo_monotonic_ns();
        if (sample.work_start_ns < 0) {
            failure = "monotonic clock unavailable";
            break;
        }
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
        if (mode.deadline) bamboo_frame_ball_draw_start(sample.work_start_ns);
#endif
#if BAMBOO_ANDROID_BALL_GAME
        if (i == 0 || i == WARMUP_FRAMES) phase_start_ns = sample.work_start_ns;
        const double elapsed = (double)(sample.work_start_ns - phase_start_ns) / NS_PER_SECOND;
        bamboo_ball_scene_prepare(ball->scene, elapsed, 0.f);
        sample.draw_start_ns = bamboo_monotonic_ns();
        if (sample.draw_start_ns < 0) {
            failure = "monotonic clock unavailable";
            break;
        }
        const BambooBallSceneGeometry submitted = bamboo_ball_scene_draw(ball->scene);
        if (measured) {
            result->submitted.draws += submitted.draws;
            result->submitted.triangles += submitted.triangles;
        }
#else
        const int64_t work_end_ns = sample.work_start_ns + (int64_t)frame->work_us * 1000;
        // Replay the pre-swap wall time as active render-thread work before drawing the ball.
        int64_t now = sample.work_start_ns;
        while (now >= 0 && now < work_end_ns) now = bamboo_monotonic_ns();
        if (now < 0) {
            failure = "monotonic clock unavailable";
            break;
        }
        sample.draw_start_ns = now;
        ball->glClear(GL_COLOR_BUFFER_BIT);
        ball->glUniform4f(ball->pose, position, 0.f, ball->radius_x, .14f);
        ball->glDrawArrays(GL_TRIANGLE_FAN, 0, BALL_SEGMENTS + 2);
#endif

        // Match the game's input poll between drawing the frame and offering the swap.
        glfwPollEvents();
        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        if (width != ball->width || height != ball->height ||
            display.revision != bamboo_display_revision() ||
            !glfwGetWindowAttrib(window, GLFW_FOCUSED) || glfwWindowShouldClose(window)) {
            failure = "window or display changed during replay";
            break;
        }
        if (arm == POST_SWAP && !mode.phase_only)
            bambooGlfwOfferFramePacing(window, (unsigned)mode.target_fps * 1000);

#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
        BambooBallPresentRequest request = {0};
        if (mode.present_feedback && begin_frame) {
            request.target_ns = sample.begin.present_ns;
            request.deadline_ns = sample.begin.deadline_ns;

            // The compositor accepts a request before its predicted present.
            // Put the timestamp between the previous beat and the target beat.
            request.requested_ns = request.target_ns - panel_ns / 2;
            bamboo_frame_ball_set_present_request(&request);
        }
#endif
        if (tracing) ATrace_beginSection("BFR ball swap");
        sample.swap_enter_ns = bamboo_monotonic_ns();
        glfwSwapBuffers(window);
        sample.swap_return_ns = bamboo_monotonic_ns();
        if (tracing) ATrace_endSection();
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
        if (request.requested_ns) {
            bamboo_frame_ball_set_present_request(NULL);

            if (!request.applied) {
                failure = "native EGL presentation request was not accepted";
                break;
            }
        }
#endif
#if BAMBOO_ANDROID_BALL_GAME
        if (filament_prepared) {
            const bool submitted = bamboo_filament_finish_frame(&filament_state, &sample.filament);
            filament_prepared = false;

            if (!submitted) {
                failure = "Filament native swap did not complete";
                break;
            }

            sample.begin.frame_time_ns = sample.filament.frame_time_ns;
            sample.begin.deadline_ns = sample.filament.planned_deadline_ns;
            sample.begin.present_ns = sample.filament.planned_present_ns;
        }
#endif
        if (sample.swap_enter_ns < 0 || sample.swap_return_ns < 0 ||
            glfwGetError(NULL) != GLFW_NO_ERROR || glfwWindowShouldClose(window)) {
            failure = "failed GLFW swap";
            break;
        }
        if (mode.filament) {
            // Seed C with A's measured CPU flip preparation, then adapt from the same
            // interval in C. An isolated scheduling stall cannot erase a cadence beat.
            int64_t observed = sample.swap_enter_ns - sample.work_start_ns;
            if (observed < 100000) observed = 100000;
            if (observed > panel_ns) observed = panel_ns;
            if (!*render_budget_ns) {
                *render_budget_ns = observed;
            } else {
                *render_budget_ns += (observed - *render_budget_ns) / 8;
            }
        }
        if (measured) {
            frame->samples[arm] = sample;
            ++result->completed;
        }
        if (!begin_frame && arm == POST_SWAP &&
            !limit_after_swap(window, &limiter, period_ns, panel_ns, tracing)) {
            failure = "failed GLFW event wait";
            break;
        }
#if BAMBOO_ANDROID_BALL_GAME
        if (filament_tracing) {
            ATrace_endSection();
            filament_tracing = false;
        }
#endif
    }

#if BAMBOO_ANDROID_BALL_GAME
    if (filament_prepared) (void)bamboo_filament_finish_frame(&filament_state, &sample.filament);
    if (filament_tracing) ATrace_endSection();
#endif
    if (tracing) ATrace_endSection();
    if (!failure) {
#if BAMBOO_ANDROID_BALL_GAME
        const GLenum error = bamboo_ball_scene_error(ball->scene);
#else
        const GLenum error = ball->glGetError();
#endif
        if (error != GL_NO_ERROR) {
            __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR GL draw failed: 0x%x", error);
            failure = "failed ball draw";
        }
    }
    return failure;
}

static bool wait_for_display(GLFWwindow *window, BambooDisplayTiming *display, ReplayMode mode) {
    const int64_t timeout = bamboo_monotonic_ns() + 5 * NS_PER_SECOND;
    const unsigned rate = (unsigned)mode.target_fps * 1000;
    const unsigned beats = PANEL_HZ / (unsigned)mode.target_fps;

    do {
        glfwPollEvents();
        *display = bamboo_pacing_display_timing();
        const BambooPresentTiming present = bamboo_present_timing(*display, 1, rate);
        const bool supported = mode.deadline
            ? abs(display->physical_millihz - PANEL_HZ * 1000) <= 200 &&
            abs(display->effective_millihz - PANEL_HZ * 1000) <= 200
            : display->physical_millihz > 0 && present.vblanks == beats &&
            bamboo_present_matches_rate(*display, present, rate);
        if (supported && glfwGetWindowAttrib(window, GLFW_FOCUSED)) return true;

        glfwWaitEventsTimeout(.05);
    } while (!glfwWindowShouldClose(window) && bamboo_monotonic_ns() < timeout);

    return false;
}

static bool write_report(FILE *report, const ReplayFrame *frames,
                         const ReplayArmResult results[ARM_COUNT], const BallRenderer *ball,
                         BambooDisplayTiming display, ReplayMode mode, const char *failure) {
    if (fputs("arm\tframe\twork_us\tbegin_frame_ns\tdeadline_ns\tpresent_ns\t"
              "work_start_ns\tdraw_start_ns\tswap_enter_ns\tswap_return_ns", report) < 0)
        return false;
#if BAMBOO_ANDROID_BALL_GAME
    if (mode.filament && fputs("\tc_preferred_deadline_ns\tc_preferred_present_ns"
                              "\tc_submitted_deadline_ns\tc_submitted_present_ns\tc_requested_ns"
                              "\tc_native_zero\tc_fallback\tc_retargeted\tc_waited",
                                  report) < 0) return false;
#endif
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
    if (mode.present_feedback && fputs("\tpresent_feedback_sequence\tpresent_error_ns", report) < 0)
        return false;
#endif
    if (fputc('\n', report) < 0) return false;
#if BAMBOO_ANDROID_BALL_GAME
    const bool heavy = mode.filament || mode.phase_only;
    if (fputs(heavy ? "# workload\t3d-heavy\n" : "# workload\t3d\n", report) < 0) return false;
    if (heavy) {
        const BambooBallSceneGeometry geometry = bamboo_ball_scene_geometry(ball->scene);
        if (fprintf(report, "# benchmark\t%s\t%d\n# geometry\t%u\t%u\n",
                    mode.present_feedback ? "present" : mode.deadline ? "deadline" :
                    mode.phase_only ? "begin-frame" : "filament", mode.target_fps,
                    geometry.triangles, geometry.draws) < 0) return false;

        const ReplayArm arms[] = {POST_SWAP, mode.phase_only ? BEGIN_FRAME : FILAMENT_PACING};
        for (size_t i = 0; i < sizeof(arms) / sizeof(arms[0]); ++i) {
            const ReplayArm arm = arms[i];
            if (fprintf(report, "# geometry\t%c\t%u\t%u\n", arm_names[arm],
                        results[arm].submitted.draws, results[arm].submitted.triangles) < 0)
                return false;
        }
    }
#else
    (void)mode;
#endif
    if (fprintf(report, "# display\t%dx%d\t%d\t%d\t%u\n", ball->width, ball->height,
                display.physical_millihz, display.effective_millihz, display.revision) < 0)
        return false;

    for (ReplayArm arm = POST_SWAP; arm < ARM_COUNT; ++arm) {
        for (size_t i = 0; i < results[arm].completed; ++i) {
            const ReplaySample *sample = &frames[i].samples[arm];
            if (fprintf(report, "%c\t%zu\t%u\t%" PRId64 "\t%" PRId64 "\t%" PRId64
                        "\t%" PRId64 "\t%" PRId64 "\t%" PRId64 "\t%" PRId64,
                        arm_names[arm], i, frames[i].work_us,
                        sample->begin.frame_time_ns, sample->begin.deadline_ns,
                            sample->begin.present_ns,
                        sample->work_start_ns, sample->draw_start_ns,
                        sample->swap_enter_ns, sample->swap_return_ns) < 0) return false;
#if BAMBOO_ANDROID_BALL_GAME
            const BambooFilamentFrame *c = &sample->filament;
            if (mode.filament && fprintf(report,
                "\t%" PRId64 "\t%" PRId64 "\t%" PRId64 "\t%" PRId64 "\t%" PRId64 "\t%d\t%d\t%d\t%d",
                                         c->preferred_deadline_ns, c->preferred_present_ns,
                                         c->submitted_deadline_ns, c->submitted_present_ns,
                                         c->requested_ns, c->native_zero, c->fallback,
                                         c->retargeted, c->waited) < 0)
                return false;
#endif
#if BAMBOO_ANDROID_BALL_GAME && BAMBOO_ANDROID_FRAME_TIMELINE
            if (mode.present_feedback && fprintf(report, "\t%" PRIu64 "\t%" PRId64,
                    sample->present_feedback_sequence, sample->present_error_ns) < 0) return false;
#endif
            if (fputc('\n', report) < 0) return false;
        }
    }

    return failure ? fprintf(report, "# status\terror\t%s\n", failure) >= 0
                   : fputs("# status\tok\n", report) >= 0;
}

static bool file_path(char path[PATH_MAX], const char *files, const char *name) {
    const int length = snprintf(path, PATH_MAX, "%s/%s", files, name);
    return length >= 0 && length < PATH_MAX;
}

static void log_glfw_error(int code, const char *message) {
    __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR GLFW error 0x%x: %s", code, message);
}

int bamboo_launch(ANativeActivity *activity) {
    const char *files = activity->internalDataPath;
    char source_path[PATH_MAX], report_path[PATH_MAX], done_path[PATH_MAX];
#if BAMBOO_ANDROID_BALL_GAME
    const char *source_name = "ball-benchmark";
#else
    const char *source_name = "mc-work-us.txt";
#endif
    if (!files || !file_path(source_path, files, source_name) ||
        !file_path(report_path, files, "ball-replay.tsv") ||
        !file_path(done_path, files, "ball-replay-done")) {
        __android_log_write(ANDROID_LOG_ERROR, TAG, "BFR Replay files directory unavailable");
        return 1;
    }

#if BAMBOO_ANDROID_BALL_GAME
    const bool benchmark = access(source_path, F_OK) == 0;
#else
    const bool benchmark = true;
#endif
    FILE *report = benchmark ? fopen(report_path, "w") : NULL;

    if (benchmark && !report) {
        __android_log_write(ANDROID_LOG_ERROR, TAG, "BFR Cannot open ball-replay.tsv");
        return 1;
    }

    GLFWwindow *window = NULL;
    BallRenderer ball = {0};
    BambooDisplayTiming display = {0};
    ReplayFrame *frames = NULL;
    size_t count = 0;
    ReplayArmResult results[ARM_COUNT] = {0};
    ReplayMode mode = {.target_fps = DEFAULT_FPS};
    int64_t render_budget_ns = 0;
    const char *failure = NULL;
    bool initialized = false;

#if BAMBOO_ANDROID_BALL_GAME
    if (benchmark) {
        if (!read_benchmark_mode(source_path, &mode)) {
            failure = "invalid ball-benchmark contents";
            goto finish;
        }

        count = MEASURED_FRAMES;
        frames = calloc(count, sizeof(*frames));

        if (!frames) {
            failure = "could not allocate frame samples";
            goto finish;
        }
    }
#else
    if (!read_work(source_path, &frames, &count)) {
        failure = "invalid or missing mc-work-us.txt";
        goto finish;
    }
#endif
    glfwSetErrorCallback(log_glfw_error);

    if (!bamboo_configure_mobilegl(files) || !glfwInit()) {
        failure = "could not initialize GLFW and MobileGL";
        goto finish;
    }

    initialized = true;
    bamboo_pacing_start(activity, BAMBOO_MOBILEGL_LIBRARY);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 2);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
#if BAMBOO_ANDROID_BALL_GAME
    glfwWindowHint(GLFW_DEPTH_BITS, 24);
    window = glfwCreateWindow(640, 360, "Bamboo 3D Ball", NULL, NULL);
#else
    window = glfwCreateWindow(640, 360, "Bamboo frame replay", NULL, NULL);
#endif
    if (!window) {
        failure = "could not create GLFW window";
        goto finish;
    }

    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);

    if (glfwGetCurrentContext() != window || glfwGetError(NULL) != GLFW_NO_ERROR) {
        failure = "could not bind the GLFW context and enable VSync";
        goto finish;
    }

    if (benchmark && !wait_for_display(window, &display, mode)) {
        failure = "focused 120 Hz display unavailable";
        goto finish;
    }
#if BAMBOO_ANDROID_BALL_GAME
    const bool have_ball = ball_init(&ball, window, mode.filament || mode.phase_only);
#else
    const bool have_ball = ball_init(&ball, window);
#endif
    if (!have_ball) {
        failure = "could not initialize the GL ball";
        goto finish;
    }
#if BAMBOO_ANDROID_BALL_GAME
    if (!benchmark) {
        failure = play(window, &ball);
        goto finish;
    }
#endif
#if BAMBOO_ANDROID_BALL_GAME
    // The light test runs untargeted BeginFrame first because Android keeps an
    // explicit presentation timestamp on the native window across swaps.
    const ReplayArm order[] = {
        mode.filament || mode.phase_only ? POST_SWAP : BEGIN_FRAME,
        mode.filament ? FILAMENT_PACING : mode.phase_only ? BEGIN_FRAME : POST_SWAP,
    };
#else
    const ReplayArm order[] = {POST_SWAP, BEGIN_FRAME};
#endif
    for (size_t i = 0; !failure && i < sizeof(order) / sizeof(order[0]); ++i) {
        const ReplayArm arm = order[i];
        failure = replay(window, &ball, frames, count, display, mode, arm, &results[arm],
                         &render_budget_ns);
    }

finish:
    if (report) {
        if (!write_report(report, frames, results, &ball, display, mode, failure)) {
            failure = "could not write ball-replay.tsv";
        }

        if (fclose(report) != 0) failure = "could not close ball-replay.tsv";
    }
    free(frames);

    if (failure) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "BFR failed: %s (A=%zu B=%zu C=%zu)",
                            failure, results[POST_SWAP].completed, results[BEGIN_FRAME].completed,
                            results[FILAMENT_PACING].completed);
    } else if (benchmark) {
        __android_log_print(ANDROID_LOG_INFO, TAG, "BFR complete: A=%zu %c=%zu", count,
                            mode.filament ? 'C' : 'B', count);

        // Leave the same layer and the final ball visible while the harness gathers its output.
        const int64_t timeout = bamboo_monotonic_ns() + 60 * NS_PER_SECOND;
        while (access(done_path, F_OK) != 0 && !glfwWindowShouldClose(window) &&
               bamboo_monotonic_ns() < timeout) {
            glfwWaitEventsTimeout(.05);
        }
    }
#if BAMBOO_ANDROID_BALL_GAME
    free(ball.scene);
#endif
    if (window) glfwDestroyWindow(window);
    if (initialized) {
        bamboo_pacing_stop();
        glfwTerminate();
    }

    return failure ? 1 : 0;
}
