#include "ball_scene.h"

#define GLFW_INCLUDE_NONE
#include <GLFW/glfw3.h>
#include <GLES3/gl3.h>
#include <android/log.h>
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdlib.h>

#define TAG "BambooGame"

enum {
    SPHERE_ROWS = 32,
    SPHERE_COLUMNS = 48,
    SPHERE_VERTICES = (SPHERE_ROWS + 1) * (SPHERE_COLUMNS + 1),
    SPHERE_INDICES = SPHERE_ROWS * SPHERE_COLUMNS * 6,
    TRACK_TILES = 13,
    TRACK_VERTICES = 6 * (1 + 4 * TRACK_TILES) + 36 * 10,
    SHADOW_VERTICES = 6,
    STAGE_ROWS = 3,
    STAGE_COLUMNS = 19,
    PANEL_ROWS = 24,
    PANEL_COLUMNS = 32,
    PANEL_VERTICES = (PANEL_ROWS + 1) * (PANEL_COLUMNS + 1),
    STAGE_VERTICES = STAGE_ROWS * STAGE_COLUMNS * PANEL_VERTICES,
    STAGE_INDICES = STAGE_ROWS * STAGE_COLUMNS * PANEL_ROWS * PANEL_COLUMNS * 6,
    TEXTURE_WIDTH = 256,
    TEXTURE_HEIGHT = 128,
    STAGE_TEXTURE_WIDTH = 512,
    STAGE_TEXTURE_HEIGHT = 256,
};

_Static_assert(SPHERE_VERTICES + TRACK_VERTICES + SHADOW_VERTICES + STAGE_VERTICES < 65536,
               "Scene meshes use 16-bit vertex indices");

static const float ball_radius = .76f;

typedef struct { float x, y, z; } Vec3;
typedef struct {
    Vec3 position, normal;
    float uv[2];
    Vec3 color;
} Vertex;

#define SCENE_GL_FUNCTIONS(X) \
    X(PFNGLCREATESHADERPROC, glCreateShader) \
    X(PFNGLSHADERSOURCEPROC, glShaderSource) \
    X(PFNGLCOMPILESHADERPROC, glCompileShader) \
    X(PFNGLGETSHADERIVPROC, glGetShaderiv) \
    X(PFNGLGETSHADERINFOLOGPROC, glGetShaderInfoLog) \
    X(PFNGLDELETESHADERPROC, glDeleteShader) \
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
    X(PFNGLENABLEPROC, glEnable) \
    X(PFNGLDISABLEPROC, glDisable) \
    X(PFNGLDEPTHMASKPROC, glDepthMask) \
    X(PFNGLBLENDFUNCPROC, glBlendFunc) \
    X(PFNGLUNIFORM1IPROC, glUniform1i) \
    X(PFNGLUNIFORM4FPROC, glUniform4f) \
    X(PFNGLUNIFORMMATRIX4FVPROC, glUniformMatrix4fv) \
    X(PFNGLGENTEXTURESPROC, glGenTextures) \
    X(PFNGLACTIVETEXTUREPROC, glActiveTexture) \
    X(PFNGLBINDTEXTUREPROC, glBindTexture) \
    X(PFNGLTEXIMAGE2DPROC, glTexImage2D) \
    X(PFNGLTEXPARAMETERIPROC, glTexParameteri) \
    X(PFNGLDRAWARRAYSPROC, glDrawArrays) \
    X(PFNGLDRAWELEMENTSPROC, glDrawElements) \
    X(PFNGLGETERRORPROC, glGetError)

struct BambooBallScene {
#define GL_FIELD(type, name) type name;
    SCENE_GL_FUNCTIONS(GL_FIELD)
#undef GL_FIELD
    GLint view_projection, pose, material;
    GLsizei track_count;
    bool heavy;
    float ball_x, ball_y, roll_cos, roll_sin;
};

static bool load_gl(BambooBallScene *scene) {
#define GL_LOAD(type, name) \
    scene->name = (type)glfwGetProcAddress(#name); \
    if (!scene->name) { \
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Ball scene GL function unavailable: %s", \
                            #name); \
        return false; \
    }
    SCENE_GL_FUNCTIONS(GL_LOAD)
#undef GL_LOAD
    return true;
}

static GLuint compile_shader(const BambooBallScene *scene, GLenum type, const char *extra,
                             const char *source) {
    const GLuint shader = scene->glCreateShader(type);
    if (!shader) return 0;

    const char *sources[] = {"#version 150\n", extra, source};
    scene->glShaderSource(shader, 3, sources, NULL);
    scene->glCompileShader(shader);
    GLint compiled = GL_FALSE;
    scene->glGetShaderiv(shader, GL_COMPILE_STATUS, &compiled);
    if (compiled) return shader;

    char log[512] = {0};
    scene->glGetShaderInfoLog(shader, sizeof(log), NULL, log);
    __android_log_print(ANDROID_LOG_ERROR, TAG, "Ball scene shader compilation failed: %s", log);
    scene->glDeleteShader(shader);

    return 0;
}

static bool setup_program(BambooBallScene *scene) {
    static const char vertex_source[] =
        "in vec3 position;\n"
        "in vec3 normal;\n"
        "in vec2 uv;\n"
        "in vec3 color;\n"
        "uniform mat4 view_projection;\n"
        "uniform vec4 pose;\n"
        "out vec3 world_position;\n"
        "out vec3 world_normal;\n"
        "out vec2 surface_uv;\n"
        "out vec3 tint;\n"
        "void main() {\n"
        "    mat2 roll = mat2(pose.z, pose.w, -pose.w, pose.z);\n"
        "    world_position = vec3(roll * position.xy + pose.xy, position.z);\n"
        "    world_normal = vec3(roll * normal.xy, normal.z);\n"
        "    surface_uv = uv;\n"
        "    tint = color;\n"
        "    gl_Position = view_projection * vec4(world_position, 1.0);\n"
        "}\n";
    static const char stage_lighting[] =
        "#define STAGE_LIGHTING\n"
        "uniform sampler2D stage_texture;\n"
        "vec3 shade_stage(vec3 p, vec3 n, vec3 v, vec2 uv, vec3 tint) {\n"
        "    vec4 broad = texture(stage_texture, uv * vec2(1.7, 1.0));\n"
        "    vec4 fine = texture(stage_texture, uv * vec2(6.5, 4.0) + vec2(0.17, 0.42));\n"
        "    vec3 albedo = tint * (0.40 + 0.62 * broad.a + 0.20 * fine.a);\n"
        "    n = normalize(n + vec3(0.32 * (broad.rg - 0.5) + 0.17 * (fine.rg - 0.5), 0.0));\n"
        "    float roughness = 0.23 + 0.42 * broad.b;\n"
        "    float a2 = roughness * roughness;\n"
        "    a2 *= a2;\n"
        "    float k = (roughness + 1.0) * (roughness + 1.0) / 8.0;\n"
        "    float facing = max(dot(n, v), 0.0);\n"
        "    float view_mask = facing / (facing * (1.0 - k) + k);\n"
        "    const vec3 lamps[6] = vec3[6](vec3(-8.0, 3.8, -1.5), vec3(-5.0, 0.4, -2.2),\n"
        "        vec3(-1.7, 3.5, -1.4), vec3(1.8, 0.6, -2.0), vec3(5.1, 3.4, -1.4),\n"
        "        vec3(8.2, 1.0, -2.2));\n"
        "    const vec3 radiance[6] = vec3[6](vec3(1.9, 3.8, 4.5), vec3(4.4, 2.4, 1.4),\n"
        "        vec3(2.5, 4.5, 5.4), vec3(4.8, 3.0, 1.9), vec3(1.9, 4.0, 4.8),\n"
        "        vec3(3.8, 2.5, 1.7));\n"
        "    vec3 total = 0.32 * albedo;\n"
        "    vec3 base_reflectance = mix(vec3(0.04), albedo, 0.45);\n"
        "    for (int i = 0; i < 6; ++i) {\n"
        "        vec3 direction = lamps[i] - p;\n"
        "        float distance2 = dot(direction, direction);\n"
        "        vec3 l = direction * inversesqrt(max(0.001, distance2));\n"
        "        vec3 half_direction = normalize(v + l);\n"
        "        float lit = max(dot(n, l), 0.0);\n"
        "        float nh = max(dot(n, half_direction), 0.0);\n"
        "        float vh = clamp(dot(v, half_direction), 0.0, 1.0);\n"
        "        float spread = nh * nh * (a2 - 1.0) + 1.0;\n"
        "        float distribution = a2 / (3.14159 * spread * spread);\n"
        "        float light_mask = lit / (lit * (1.0 - k) + k);\n"
        "        float grazing = pow(1.0 - vh, 5.0);\n"
        "        vec3 fresnel = base_reflectance + (1.0 - base_reflectance) * grazing;\n"
        "        vec3 reflection = distribution * view_mask * light_mask * fresnel /\n"
        "            max(0.01, 4.0 * facing * lit);\n"
        "        vec3 diffuse = 0.31831 * (1.0 - fresnel) * albedo;\n"
        "        total += (diffuse + reflection) * lit * radiance[i] / (0.65 + 0.58 * distance2);\n"
        "    }\n"
        "    return sqrt(total / (1.0 + total));\n"
        "}\n";
    static const char fragment_source[] =
        "in vec3 world_position;\n"
        "in vec3 world_normal;\n"
        "in vec2 surface_uv;\n"
        "in vec3 tint;\n"
        "uniform int material;\n"
        "uniform sampler2D ball_texture;\n"
        "out vec4 fragment_color;\n"
        "void main() {\n"
        "    if (material == 2) {\n"
        "        float radius = length(2.0 * surface_uv - 1.0);\n"
        "        float opacity = 0.59 * (1.0 - smoothstep(0.05, 1.0, radius));\n"
        "        fragment_color = vec4(0.008, 0.016, 0.03, opacity);\n"
        "        return;\n"
        "    }\n"
        "    vec3 light = normalize(vec3(-0.45, 0.78, 0.44));\n"
        "    vec3 normal = normalize(world_normal);\n"
        "    vec3 to_camera = vec3(0.0, 5.4, 11.4) - world_position;\n"
        "#ifdef STAGE_LIGHTING\n"
        "    if (material == 3) {\n"
        "        fragment_color = vec4(shade_stage(world_position, normal, normalize(to_camera),\n"
        "                                          surface_uv, tint), 1.0);\n"
        "        return;\n"
        "    }\n"
        "#endif\n"
        "    vec3 half_direction = normalize(light + normalize(to_camera));\n"
        "    float diffuse = 0.42 + 0.58 * max(dot(light, normal), 0.0);\n"
        "    float gloss = pow(max(dot(half_direction, normal), 0.0), 28.0);\n"
        "    vec3 albedo = tint;\n"
        "    float reflectance = 0.06;\n"
        "    if (material == 1) {\n"
        "        albedo = texture(ball_texture, surface_uv).rgb;\n"
        "        reflectance = 0.28;\n"
        "    }\n"
        "    vec3 lit = albedo * diffuse + gloss * reflectance;\n"
        "    float fog = smoothstep(13.0, 35.0, length(to_camera));\n"
        "    fragment_color = vec4(mix(lit, vec3(0.031, 0.050, 0.075), fog), 1.0);\n"
        "}\n";
    const GLuint vertex = compile_shader(scene, GL_VERTEX_SHADER, "", vertex_source);
    const GLuint fragment = compile_shader(scene, GL_FRAGMENT_SHADER,
                                           scene->heavy ? stage_lighting : "", fragment_source);
    const GLuint program = scene->glCreateProgram();

    if (!vertex || !fragment || !program) return false;

    scene->glAttachShader(program, vertex);
    scene->glAttachShader(program, fragment);
    scene->glBindAttribLocation(program, 0, "position");
    scene->glBindAttribLocation(program, 1, "normal");
    scene->glBindAttribLocation(program, 2, "uv");
    scene->glBindAttribLocation(program, 3, "color");
    scene->glLinkProgram(program);
    scene->glDeleteShader(vertex);
    scene->glDeleteShader(fragment);
    GLint linked = GL_FALSE;
    scene->glGetProgramiv(program, GL_LINK_STATUS, &linked);

    if (!linked) {
        char log[512] = {0};
        scene->glGetProgramInfoLog(program, sizeof(log), NULL, log);
        __android_log_print(ANDROID_LOG_ERROR, TAG, "Ball scene shader link failed: %s", log);
        return false;
    }

    scene->glUseProgram(program);
    scene->view_projection = scene->glGetUniformLocation(program, "view_projection");
    scene->pose = scene->glGetUniformLocation(program, "pose");
    scene->material = scene->glGetUniformLocation(program, "material");
    const GLint sampler = scene->glGetUniformLocation(program, "ball_texture");
    scene->glUniform1i(sampler, 0);

    if (scene->heavy) {
        const GLint stage_sampler = scene->glGetUniformLocation(program, "stage_texture");
        if (stage_sampler < 0) return false;
        scene->glUniform1i(stage_sampler, 1);
    }

    return scene->view_projection >= 0 && scene->pose >= 0 && scene->material >= 0 && sampler >= 0;
}

static void build_sphere(Vertex *vertices, GLushort *indices) {
    for (unsigned row = 0; row <= SPHERE_ROWS; ++row) {
        const float v = (float)row / SPHERE_ROWS;
        const float phi = (float)M_PI * v;
        const float ring = sinf(phi), height = cosf(phi);

        for (unsigned column = 0; column <= SPHERE_COLUMNS; ++column) {
            const float u = (float)column / SPHERE_COLUMNS;
            const float theta = 2.f * (float)M_PI * u;
            const Vec3 normal = {ring * cosf(theta), height, ring * sinf(theta)};

            *vertices++ = (Vertex){
                .position = {ball_radius * normal.x, ball_radius * normal.y,
                    ball_radius * normal.z},.normal = normal,.uv = {u, v},
            };
        }
    }

    for (unsigned row = 0; row < SPHERE_ROWS; ++row) {
        for (unsigned column = 0; column < SPHERE_COLUMNS; ++column) {
            const unsigned top = row * (SPHERE_COLUMNS + 1) + column;
            const unsigned bottom = top + SPHERE_COLUMNS + 1;
            *indices++ = (GLushort)top;
            *indices++ = (GLushort)bottom;
            *indices++ = (GLushort)(top + 1);
            *indices++ = (GLushort)(top + 1);
            *indices++ = (GLushort)bottom;
            *indices++ = (GLushort)(bottom + 1);
        }
    }
}

static void quad(Vertex **cursor, Vec3 a, Vec3 b, Vec3 c, Vec3 d, Vec3 normal, Vec3 color) {
    const Vec3 positions[] = {a, b, c, d};
    static const float uv[][2] = {{0, 0}, {1, 0}, {1, 1}, {0, 1}};
    static const unsigned order[] = {0, 1, 2, 0, 2, 3};

    for (unsigned i = 0; i < 6; ++i) {
        const unsigned point = order[i];
        *(*cursor)++ = (Vertex){positions[point], normal, {uv[point][0], uv[point][1]}, color};
    }
}

static void top_face(Vertex **cursor, float x0, float x1, float y, float z0, float z1, Vec3 tint) {
    quad(cursor, (Vec3){x0, y, z0}, (Vec3){x1, y, z0},
         (Vec3){x1, y, z1}, (Vec3){x0, y, z1}, (Vec3){0, 1, 0}, tint);
}

static void box(Vertex **cursor, Vec3 lo, Vec3 hi, Vec3 tint) {
    const Vec3 left_back = {lo.x, hi.y, lo.z}, right_back = {hi.x, hi.y, lo.z};
    const Vec3 left_front = {lo.x, lo.y, hi.z}, right_front = {hi.x, lo.y, hi.z};
    const Vec3 top_left_front = {lo.x, hi.y, hi.z}, top_right_front = hi;
    const Vec3 bottom_left_back = lo, bottom_right_back = {hi.x, lo.y, lo.z};

    top_face(cursor, lo.x, hi.x, hi.y, lo.z, hi.z, tint);
    quad(cursor, left_front, right_front, bottom_right_back, bottom_left_back, (Vec3){0, -1, 0},
         tint);
    quad(cursor, left_front, right_front, top_right_front, top_left_front, (Vec3){0, 0, 1}, tint);
    quad(cursor, bottom_left_back, bottom_right_back, right_back, left_back, (Vec3){0, 0, -1},
         tint);
    quad(cursor, bottom_left_back, left_front, top_left_front, left_back, (Vec3){-1, 0, 0}, tint);
    quad(cursor, bottom_right_back, right_front, top_right_front, right_back, (Vec3){1, 0, 0},
         tint);
}

static GLsizei build_track(Vertex *vertices) {
    Vertex *next = vertices;
    const Vec3 rails = {.15f, .39f, .43f}, charcoal = {.095f, .15f, .21f};
    const Vec3 steel = {.16f, .24f, .32f}, amber = {.84f, .46f, .20f};
    const Vec3 tick = {.42f, .62f, .63f}, dash = {.30f, .49f, .52f};
    const Vec3 tiles[] = {{.20f, .31f, .40f}, {.23f, .34f, .43f}};

    top_face(&next, -45.f, 45.f, -.60f, -50.f, 40.f, (Vec3){.045f, .069f, .10f});
    box(&next, (Vec3){-6.72f, -.58f, -2.f}, (Vec3){6.72f, -.24f, 2.f}, charcoal);
    box(&next, (Vec3){-6.60f, -.24f, -1.84f}, (Vec3){6.60f, -.035f, 1.84f}, steel);
    box(&next, (Vec3){-6.57f, -.04f, -1.82f}, (Vec3){6.57f, .11f, -1.69f}, rails);
    box(&next, (Vec3){-6.57f, -.04f, 1.69f}, (Vec3){6.57f, .11f, 1.82f}, rails);

    for (unsigned i = 0; i < TRACK_TILES; ++i) {
        const float x = (float)i - (TRACK_TILES - 1) / 2.f;
        top_face(&next, x - .487f, x + .487f, 0.f, -1.66f, 1.66f, tiles[i % 2]);
        top_face(&next, x - .023f, x + .023f, .006f, 1.14f, 1.54f, tick);
        top_face(&next, x - .023f, x + .023f, .006f, -1.54f, -1.14f, tick);
        top_face(&next, x - .24f, x + .24f, .006f, -.023f, .023f, dash);
    }

    for (int end = -1; end <= 1; end += 2) {
        const float x = 6.40f * (float)end;
        box(&next, (Vec3){x - .095f, 0.f, -1.67f}, (Vec3){x + .095f, .21f, 1.67f}, amber);
        box(&next, (Vec3){x - .16f, .02f, -1.87f}, (Vec3){x + .16f, .44f, -1.60f}, rails);
        box(&next, (Vec3){x - .16f, .02f, 1.60f}, (Vec3){x + .16f, .44f, 1.87f}, rails);
    }

    return (GLsizei)(next - vertices);
}

static void build_stage(Vertex *vertices, GLushort *indices, unsigned stage_start) {
    const float pi = (float)M_PI, panel_width = 1.01f, panel_height = 1.42f;
    const float corrugation = 7.f * pi;
    const Vec3 colors[] = {{.086f, .19f, .23f}, {.11f, .22f, .25f}, {.16f, .25f, .27f}};
    unsigned first = stage_start;

    for (unsigned row = 0; row < STAGE_ROWS; ++row) {
        for (unsigned column = 0; column < STAGE_COLUMNS; ++column) {
            const float x = ((float)column - (STAGE_COLUMNS - 1) / 2.f) * 1.045f;
            const float y = -.53f + (float)row * 1.46f;
            const float z = -4.27f + .007f * x * x;
            const Vec3 color = colors[(row + column) % 3];

            for (unsigned j = 0; j <= PANEL_ROWS; ++j) {
                const float v = (float)j / PANEL_ROWS;
                const float rise = sinf(pi * v), slope = pi * cosf(pi * v) / panel_height;

                for (unsigned i = 0; i <= PANEL_COLUMNS; ++i) {
                    const float u = (float)i / PANEL_COLUMNS;
                    const float arch = .17f * sinf(pi * u) + .047f * cosf(corrugation * u);
                    const float tangent = (.17f * pi * cosf(pi * u) -.047f * corrugation * sinf(
                        corrugation * u)) / panel_width;
                    const float nx = -rise * tangent, ny = -slope * arch;
                    const float normal_scale = 1.f / sqrtf(nx * nx + ny * ny + 1.f);

                    *vertices++ = (Vertex){
                        .position = {x + (u - .5f) * panel_width, y + v * panel_height,
                            z + rise * arch},.normal = {nx * normal_scale, ny * normal_scale,
                                normal_scale},.uv = {u + .13f * (float)column,
                                    v + .23f * (float)row},.color = color,
                    };
                }
            }

            for (unsigned j = 0; j < PANEL_ROWS; ++j) {
                for (unsigned i = 0; i < PANEL_COLUMNS; ++i) {
                    const unsigned bottom = first + j * (PANEL_COLUMNS + 1) + i;
                    const unsigned top = bottom + PANEL_COLUMNS + 1;
                    *indices++ = (GLushort)bottom;
                    *indices++ = (GLushort)(bottom + 1);
                    *indices++ = (GLushort)top;
                    *indices++ = (GLushort)(bottom + 1);
                    *indices++ = (GLushort)(top + 1);
                    *indices++ = (GLushort)top;
                }
            }

            first += PANEL_VERTICES;
        }
    }
}

static bool setup_geometry(BambooBallScene *scene) {
    const unsigned stage_vertices = scene->heavy ? STAGE_VERTICES : 0;
    const unsigned index_count = SPHERE_INDICES + (scene->heavy ? STAGE_INDICES : 0);
    Vertex *vertices = malloc((SPHERE_VERTICES + TRACK_VERTICES + SHADOW_VERTICES +
                               stage_vertices) * sizeof(*vertices));
    GLushort *indices = malloc(index_count * sizeof(*indices));

    if (!vertices || !indices) {
        free(vertices);
        free(indices);
        return false;
    }

    build_sphere(vertices, indices);
    scene->track_count = build_track(vertices + SPHERE_VERTICES);
    Vertex *shadow = vertices + SPHERE_VERTICES + scene->track_count;
    top_face(&shadow, -1.06f, 1.06f, .019f, -.66f, .96f, (Vec3){0, 0, 0});
    const unsigned stage_start = SPHERE_VERTICES + (unsigned)scene->track_count + SHADOW_VERTICES;
    if (scene->heavy) build_stage(vertices + stage_start, indices + SPHERE_INDICES, stage_start);

    GLuint vao = 0, vbo = 0, index_buffer = 0;
    scene->glGenVertexArrays(1, &vao);
    scene->glBindVertexArray(vao);
    scene->glGenBuffers(1, &vbo);
    scene->glBindBuffer(GL_ARRAY_BUFFER, vbo);
    const size_t vertex_count = stage_start + stage_vertices;
    scene->glBufferData(GL_ARRAY_BUFFER, vertex_count * sizeof(*vertices), vertices,
                        GL_STATIC_DRAW);
    scene->glGenBuffers(1, &index_buffer);
    scene->glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, index_buffer);
    scene->glBufferData(GL_ELEMENT_ARRAY_BUFFER, index_count * sizeof(*indices), indices,
                        GL_STATIC_DRAW);
    free(vertices);
    free(indices);

    static const struct { GLint size; size_t offset; } attributes[] = {
        {3, offsetof(Vertex, position)}, {3, offsetof(Vertex, normal)},
        {2, offsetof(Vertex, uv)}, {3, offsetof(Vertex, color)},
    };

    for (GLuint i = 0; i < sizeof(attributes) / sizeof(attributes[0]); ++i) {
        scene->glVertexAttribPointer(i, attributes[i].size, GL_FLOAT, GL_FALSE, sizeof(Vertex),
                                     (const void *)attributes[i].offset);
        scene->glEnableVertexAttribArray(i);
    }

    return vao && vbo && index_buffer;
}

static bool upload_texture(const BambooBallScene *scene, GLenum unit, GLsizei width, GLsizei height,
                           GLenum wrap_t, const GLubyte *pixels) {
    GLuint texture = 0;
    scene->glActiveTexture(unit);
    scene->glGenTextures(1, &texture);
    scene->glBindTexture(GL_TEXTURE_2D, texture);
    scene->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    scene->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    scene->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
    scene->glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, wrap_t);
    scene->glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, width, height, 0, GL_RGBA, GL_UNSIGNED_BYTE,
                        pixels);
    scene->glActiveTexture(GL_TEXTURE0);

    return texture != 0;
}

static bool setup_ball_texture(const BambooBallScene *scene) {
    GLubyte *pixels = malloc(TEXTURE_WIDTH * TEXTURE_HEIGHT * 4);
    if (!pixels) return false;

    static const GLubyte colors[][3] = {
        {28, 172, 160}, {27, 108, 150}, {230, 226, 197}, {237, 134, 76}, {17, 50, 68},
    };

    for (unsigned y = 0; y < TEXTURE_HEIGHT; ++y) {
        const unsigned band = y * 7 / TEXTURE_HEIGHT;
        for (unsigned x = 0; x < TEXTURE_WIDTH; ++x) {
            const unsigned along = (x * 12 +
                                    (band % 2) * (TEXTURE_WIDTH / 2)) % (TEXTURE_WIDTH * 12);
            const unsigned panel = along / TEXTURE_WIDTH;
            unsigned color = (panel + band) % 2;

            if ((panel + 2 * band) % 5 == 0) color = 2;
            if (band == 3 && panel % 3 == 0) color = 3;
            if (along % TEXTURE_WIDTH < 16 || (y * 7) % TEXTURE_HEIGHT < 12) color = 4;

            const size_t pixel = 4 * (y * TEXTURE_WIDTH + x);
            for (unsigned channel = 0; channel < 3; ++channel) {
                const unsigned grain = (x * 17 + y * 29) % 4;
                pixels[pixel + channel] = (GLubyte)(colors[color][channel] + grain);
            }

            pixels[pixel + 3] = 255;
        }
    }

    const bool ok = upload_texture(scene, GL_TEXTURE0, TEXTURE_WIDTH, TEXTURE_HEIGHT,
                                   GL_CLAMP_TO_EDGE, pixels);
    free(pixels);

    return ok;
}

static bool setup_stage_texture(const BambooBallScene *scene) {
    GLubyte *pixels = malloc(STAGE_TEXTURE_WIDTH * STAGE_TEXTURE_HEIGHT * 4);
    if (!pixels) return false;
    for (unsigned y = 0; y < STAGE_TEXTURE_HEIGHT; ++y) {
        const float v = 2.f * (float)M_PI * (float)y / STAGE_TEXTURE_HEIGHT;
        for (unsigned x = 0; x < STAGE_TEXTURE_WIDTH; ++x) {
            const float u = 2.f * (float)M_PI * (float)x / STAGE_TEXTURE_WIDTH;
            const float waves = sinf(9.f * u + .54f * cosf(7.f * v)) * cosf(7.f * v);
            const float grain = cosf(43.f * u + 29.f * v) * sinf(31.f * v - 19.f * u);
            const size_t pixel = 4 * (y * STAGE_TEXTURE_WIDTH + x);

            pixels[pixel] = (GLubyte)(127.f + 75.f * waves + 24.f * grain);
            pixels[pixel + 1] = (GLubyte)(127.f + 62.f * cosf(13.f * u - 9.f * v) + 21.f * grain);
            pixels[pixel + 2] = (GLubyte)(128.f + 66.f * sinf(11.f * u + 7.f * v) + 27.f * grain);
            pixels[pixel + 3] = (GLubyte)(141.f + 59.f * waves + 40.f * grain);
        }
    }

    const bool ok = upload_texture(scene, GL_TEXTURE1, STAGE_TEXTURE_WIDTH, STAGE_TEXTURE_HEIGHT,
                                   GL_REPEAT, pixels);
    free(pixels);

    return ok;
}

void bamboo_ball_scene_resize(BambooBallScene *scene, int width, int height) {
    const float aspect = (float)width / (float)height;
    const float scale = 1.f / fmaxf(.30f, .67f / aspect);
    const float camera_y = 5.4f, camera_z = 11.4f, look_y = .35f;
    const float distance = hypotf(camera_y - look_y, camera_z);
    const float sine = (camera_y - look_y) / distance, cosine = camera_z / distance;
    const float view[] = {
        1.f, 0.f, 0.f, 0.f,
        0.f, cosine, sine, 0.f,
        0.f, -sine, cosine, 0.f,
        0.f, -cosine * camera_y + sine * camera_z, -sine * camera_y - cosine * camera_z, 1.f,
    };
    const float near = .1f, far = 65.f;
    const float projection[] = {
        scale / aspect, 0.f, 0.f, 0.f,
        0.f, scale, 0.f, 0.f,
        0.f, 0.f, (far + near) / (near - far), -1.f,
        0.f, 0.f, 2.f * far * near / (near - far), 0.f,
    };
    float combined[16] = {0};

    for (unsigned column = 0; column < 4; ++column) {
        for (unsigned row = 0; row < 4; ++row) {
            for (unsigned i = 0; i < 4; ++i) {
                combined[column * 4 + row] += projection[i * 4 + row] * view[column * 4 + i];
            }
        }
    }

    scene->glViewport(0, 0, width, height);
    scene->glUniformMatrix4fv(scene->view_projection, 1, GL_FALSE, combined);
}

BambooBallScene *bamboo_ball_scene_create(int width, int height, bool heavy) {
    BambooBallScene *scene = calloc(1, sizeof(*scene));
    if (!scene) return NULL;

    scene->heavy = heavy;

    if (!load_gl(scene) || !setup_program(scene) || !setup_geometry(scene) ||
        !setup_ball_texture(scene) || (heavy && !setup_stage_texture(scene))) {
        free(scene);
        return NULL;
    }

    bamboo_ball_scene_resize(scene, width, height);
    scene->glClearColor(.031f, .05f, .075f, 1.f);
    scene->glEnable(GL_DEPTH_TEST);
    scene->glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
    const GLenum error = scene->glGetError();
    if (error == GL_NO_ERROR) return scene;

    __android_log_print(ANDROID_LOG_ERROR, TAG, "Ball scene GL setup failed: 0x%x", error);
    free(scene);

    return NULL;
}

void bamboo_ball_scene_prepare(BambooBallScene *scene, double elapsed_seconds, float jump_height) {
    const double track_half = 5.47, speed = 4.6;
    double distance = fmod(elapsed_seconds * speed, 4. * track_half);
    if (distance > 2. * track_half) distance = 4. * track_half - distance;

    const float angle = -(float)distance / ball_radius;
    scene->ball_x = (float)(distance - track_half);
    scene->ball_y = ball_radius + jump_height;
    scene->roll_cos = cosf(angle);
    scene->roll_sin = sinf(angle);
}

static void draw_arrays(const BambooBallScene *scene, BambooBallSceneGeometry *submitted,
                        GLint first, GLsizei vertices) {
    scene->glDrawArrays(GL_TRIANGLES, first, vertices);
    ++submitted->draws;
    submitted->triangles += (unsigned)vertices / 3;
}

static void draw_elements(const BambooBallScene *scene, BambooBallSceneGeometry *submitted,
                          GLsizei indices, const void *offset) {
    scene->glDrawElements(GL_TRIANGLES, indices, GL_UNSIGNED_SHORT, offset);
    ++submitted->draws;
    submitted->triangles += (unsigned)indices / 3;
}

BambooBallSceneGeometry bamboo_ball_scene_draw(const BambooBallScene *scene) {
    BambooBallSceneGeometry submitted = {0};
    scene->glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    scene->glUniform4f(scene->pose, 0.f, 0.f, 1.f, 0.f);

    if (scene->heavy) {
        scene->glUniform1i(scene->material, 3);
        draw_elements(scene, &submitted, STAGE_INDICES,
                      (const void *)(SPHERE_INDICES * sizeof(GLushort)));
    }

    scene->glUniform1i(scene->material, 0);
    draw_arrays(scene, &submitted, SPHERE_VERTICES, scene->track_count);

    scene->glEnable(GL_BLEND);
    scene->glDepthMask(GL_FALSE);
    scene->glUniform4f(scene->pose, scene->ball_x, 0.f, 1.f, 0.f);
    scene->glUniform1i(scene->material, 2);
    draw_arrays(scene, &submitted, SPHERE_VERTICES + scene->track_count, SHADOW_VERTICES);
    scene->glDepthMask(GL_TRUE);
    scene->glDisable(GL_BLEND);

    scene->glUniform4f(scene->pose, scene->ball_x, scene->ball_y, scene->roll_cos, scene->roll_sin);
    scene->glUniform1i(scene->material, 1);
    draw_elements(scene, &submitted, SPHERE_INDICES, NULL);

    return submitted;
}

unsigned bamboo_ball_scene_error(const BambooBallScene *scene) {
    return scene->glGetError();
}

BambooBallSceneGeometry bamboo_ball_scene_geometry(const BambooBallScene *scene) {
    if (!scene) return (BambooBallSceneGeometry){0};

    return (BambooBallSceneGeometry){
        .triangles = (SPHERE_INDICES + (unsigned)scene->track_count + SHADOW_VERTICES +
                      (scene->heavy ? STAGE_INDICES : 0)) / 3,
        .draws = scene->heavy ? 4 : 3,
    };
}
