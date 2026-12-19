#define GL_GLEXT_PROTOTYPES 1
#include <EGL/egl.h>
#include <GL/gl.h>
#include <assert.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "compat.h"

typedef struct {
    GLfloat position[3];
    GLubyte color[4];
    GLfloat uv[2];
    GLshort light_uv[2];
} Vertex;
_Static_assert(sizeof(Vertex) == 28, "Minecraft chunk vertex layout");

static unsigned buffer_uploads;
static unsigned attribute_formats;
static unsigned vertex_buffer_binds;
static unsigned attribute_enables;
static unsigned array_buffer_binds;
static unsigned vertex_array_binds;
static unsigned mutable_allocations;
static unsigned immutable_allocations;
static unsigned upload_maps;
static unsigned subdata_uploads;
static GLuint position_buffer;
static GLintptr position_offset;
static enum { MAPPING_AVAILABLE, MAPPING_UNAVAILABLE, MAPPING_FAILS } mapping_mode;

static void count_buffer_data(GLenum target, GLsizeiptr size, const void *data, GLenum usage) {
    buffer_uploads++;
    if (target == GL_ARRAY_BUFFER && !data) mutable_allocations++;
    glBufferData(target, size, data, usage);
}

static void count_buffer_storage(GLenum target, GLsizeiptr size, const void *data,
                                 GLbitfield flags) {
    assert(target == GL_ARRAY_BUFFER && data == NULL);
    immutable_allocations++;
    glBufferStorage(target, size, data, flags);
}

static void *count_buffer_map(GLenum target, GLintptr offset, GLsizeiptr size, GLbitfield access) {
    assert(target == GL_ARRAY_BUFFER && offset == 0);
    assert(access == (GL_MAP_WRITE_BIT | GL_MAP_PERSISTENT_BIT | GL_MAP_COHERENT_BIT));
    upload_maps++;
    if (mapping_mode == MAPPING_FAILS) return NULL;

    return glMapBufferRange(target, offset, size, access);
}

static void count_subdata(GLenum target, GLintptr offset, GLsizeiptr size, const void *data) {
    if (target == GL_ARRAY_BUFFER) subdata_uploads++;
    glBufferSubData(target, offset, size, data);
}

static void count_attribute_format(GLuint index, GLint size, GLenum type, GLboolean normalize,
                                   GLuint relative_offset) {
    attribute_formats++;
    glVertexAttribFormat(index, size, type, normalize, relative_offset);
}

static void count_vertex_buffer(GLuint binding, GLuint buffer, GLintptr offset, GLsizei stride) {
    vertex_buffer_binds++;

    if (binding == 0) {
        position_buffer = buffer;
        position_offset = offset;
    }

    glBindVertexBuffer(binding, buffer, offset, stride);
}

static void count_attribute_enable(GLuint index) {
    attribute_enables++;
    glEnableVertexAttribArray(index);
}

static void count_buffer_bind(GLenum target, GLuint buffer) {
    if (target == GL_ARRAY_BUFFER) array_buffer_binds++;
    glBindBuffer(target, buffer);
}

static void count_vertex_array(GLuint array) {
    vertex_array_binds++;
    glBindVertexArray(array);
}

static BambooLegacyGlProc resolve(const char *name) {
    if (strcmp(name, "glBufferData") == 0) return (BambooLegacyGlProc)count_buffer_data;
    if (strcmp(name, "glBufferStorage") == 0)
        return mapping_mode == MAPPING_UNAVAILABLE ? NULL
       : (BambooLegacyGlProc)count_buffer_storage;

    if (strcmp(name, "glMapBufferRange") == 0) return (BambooLegacyGlProc)count_buffer_map;
    if (strcmp(name, "glBufferSubData") == 0) return (BambooLegacyGlProc)count_subdata;
    if (strcmp(name, "glBindBuffer") == 0) return (BambooLegacyGlProc)count_buffer_bind;
    if (strcmp(name, "glBindVertexArray") == 0) return (BambooLegacyGlProc)count_vertex_array;
    if (strcmp(name, "glBindVertexBuffer") == 0) return (BambooLegacyGlProc)count_vertex_buffer;
    if (strcmp(name, "glEnableVertexAttribArray") == 0)
        return (BambooLegacyGlProc)count_attribute_enable;

    if (strcmp(name, "glVertexAttribFormat") == 0)
        return (BambooLegacyGlProc)count_attribute_format;

    return (BambooLegacyGlProc)eglGetProcAddress(name);
}

static void expect_pixel(int x, int y, int r, int g, int b, int a) {
    GLubyte pixel[4];
    glReadPixels(x, y, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, pixel);

    if (pixel[0] != r || pixel[1] != g || pixel[2] != b || pixel[3] != a) {
        fprintf(stderr, "pixel %d,%d was %u %u %u %u\n", x, y, pixel[0], pixel[1], pixel[2],
                pixel[3]);
        assert(0);
    }
}

static void stamp_quad(GLfloat (*positions)[2], GLubyte (*colors)[4], GLfloat x, GLfloat y,
                       const GLubyte color[4]) {
    static const GLfloat corners[6][2] = {
        {-.25f, -.25f}, {.25f, -.25f}, {.25f, .25f},
        {-.25f, -.25f}, {.25f, .25f}, {-.25f, .25f},
    };

    for (unsigned i = 0; i < 6; ++i) {
        positions[i + 1][0] = x + corners[i][0];
        positions[i + 1][1] = y + corners[i][1];
        memcpy(colors[i + 1], color, sizeof(colors[0]));
    }
}

int main(int argc, char **argv) {
    assert(argc <= 2);

    if (argc == 2) {
        if (strcmp(argv[1], "--fail-map") == 0) {
            mapping_mode = MAPPING_FAILS;
        } else {
            assert(strcmp(argv[1], "--no-map") == 0);
            mapping_mode = MAPPING_UNAVAILABLE;
        }
    }

    EGLDisplay display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    assert(display != EGL_NO_DISPLAY && eglInitialize(display, NULL, NULL));
    assert(eglBindAPI(EGL_OPENGL_API));
    static const EGLint config_attrs[] = {
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT,
        EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8, EGL_NONE,
    };
    EGLConfig config;
    EGLint configs;

    assert(eglChooseConfig(display, config_attrs, &config, 1, &configs) && configs >= 1);
    static const EGLint attrs[] = {
        EGL_CONTEXT_MAJOR_VERSION, 4, EGL_CONTEXT_MINOR_VERSION, 3,
        EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT, EGL_NONE,
    };
    EGLContext context = eglCreateContext(display, config, EGL_NO_CONTEXT, attrs);
    assert(context != EGL_NO_CONTEXT);
    static const EGLint pbuffer_attrs[] = {EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE};
    EGLSurface surface = eglCreatePbufferSurface(display, config, pbuffer_attrs);
    assert(surface != EGL_NO_SURFACE && eglMakeCurrent(display, surface, surface, context));
    assert(bambooLegacyGlBind(context, resolve));

    PFNGLBINDBUFFERPROC bind_buffer =
        (PFNGLBINDBUFFERPROC)bambooLegacyGlGetProcAddress("glBindBuffer");
    PFNGLBINDFRAMEBUFFERPROC bind_fbo =
        (PFNGLBINDFRAMEBUFFERPROC)bambooLegacyGlGetProcAddress("glBindFramebuffer");
    void (*enable)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress("glEnable");
    void (*disable)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress("glDisable");
    void (*enable_array)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress(
        "glEnableClientState");
    void (*disable_array)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress(
        "glDisableClientState");
    void (*client_texture)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress(
        "glClientActiveTexture");
    void (*vertex)(GLint, GLenum, GLsizei, const void *) = (void (*)(GLint, GLenum, GLsizei,
        const void *))bambooLegacyGlGetProcAddress("glVertexPointer");
    void (*color)(GLint, GLenum, GLsizei, const void *) = (void (*)(GLint, GLenum, GLsizei,
        const void *))bambooLegacyGlGetProcAddress("glColorPointer");
    void (*uv)(GLint, GLenum, GLsizei, const void *) = (void (*)(GLint, GLenum, GLsizei,
        const void *))bambooLegacyGlGetProcAddress("glTexCoordPointer");
    void (*draw)(GLenum, GLint, GLsizei) =
        (void (*)(GLenum, GLint, GLsizei))bambooLegacyGlGetProcAddress("glDrawArrays");
    void (*solid_color)(GLfloat, GLfloat, GLfloat, GLfloat) =
        (void (*)(GLfloat, GLfloat, GLfloat, GLfloat))bambooLegacyGlGetProcAddress("glColor4f");

    GLenum (*get_error)(void) = (GLenum (*)(void))bambooLegacyGlGetProcAddress("glGetError");
    assert(bind_buffer && bind_fbo && enable && disable && enable_array && disable_array &&
           client_texture && vertex && color && uv && draw && solid_color && get_error);

    GLuint textures[2], fbo, buffers[3];
    glGenTextures(2, textures);
    glBindTexture(GL_TEXTURE_2D, textures[0]);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 16, 16, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
    glGenFramebuffers(1, &fbo);
    bind_fbo(GL_FRAMEBUFFER, fbo);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, textures[0], 0);
    assert(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);

    const uint8_t texels[] = {255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255};
    glBindTexture(GL_TEXTURE_2D, textures[1]);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 2, 2, 0, GL_RGBA, GL_UNSIGNED_BYTE, texels);
    enable(GL_TEXTURE_2D);
    glViewport(0, 0, 16, 16);
    glClearColor(0, 0, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);

    static const Vertex quad[] = {
        {{-3, -3, 0}, {0, 0, 0, 255}, {0, 0}, {0, 0}},
        {{-.75f, -.75f, 0}, {128, 255, 255, 255}, {0, 0}, {16, 32}},
        {{ .75f, -.75f, 0}, {128, 255, 255, 255}, {1, 0}, {16, 32}},
        {{ .75f,  .75f, 0}, {128, 255, 255, 255}, {1, 1}, {16, 32}},
        {{-.75f,  .75f, 0}, {128, 255, 255, 255}, {0, 1}, {16, 32}},
    };
    glGenBuffers(3, buffers);
    bind_buffer(GL_ARRAY_BUFFER, buffers[2]);
    glBufferData(GL_ARRAY_BUFFER, sizeof(quad), quad, GL_STATIC_DRAW);
    bind_buffer(GL_ARRAY_BUFFER, buffers[0]);
    glBufferData(GL_ARRAY_BUFFER, sizeof(quad), quad, GL_STATIC_DRAW);
    vertex(3, GL_FLOAT, sizeof(Vertex), (const void *)offsetof(Vertex, position));
    color(4, GL_UNSIGNED_BYTE, sizeof(Vertex), (const void *)offsetof(Vertex, color));
    uv(2, GL_FLOAT, sizeof(Vertex), (const void *)offsetof(Vertex, uv));
    enable_array(GL_VERTEX_ARRAY);
    enable_array(GL_COLOR_ARRAY);
    enable_array(GL_TEXTURE_COORD_ARRAY);
    client_texture(GL_TEXTURE1);
    uv(2, GL_SHORT, sizeof(Vertex), (const void *)offsetof(Vertex, light_uv));
    enable_array(GL_TEXTURE_COORD_ARRAY);
    client_texture(GL_TEXTURE0);
    bind_buffer(GL_ARRAY_BUFFER, buffers[1]);
    const unsigned binds_before_draw = array_buffer_binds;
    void (*get_integer)(GLenum,
                        GLint *) = (void (*)(GLenum,
                            GLint *))bambooLegacyGlGetProcAddress("glGetIntegerv");
    assert(get_integer);

    draw(GL_QUADS, 1, 4);
    assert(get_error() == GL_NO_ERROR);
    assert(buffer_uploads == 1 && attribute_formats == 4 && vertex_buffer_binds == 1);
    assert(position_buffer == buffers[0] && position_offset == sizeof(Vertex));
    assert(attribute_enables == 4 && array_buffer_binds == binds_before_draw);
    draw(GL_QUADS, 1, 4);
    assert(get_error() == GL_NO_ERROR);
    assert(buffer_uploads == 1 && attribute_formats == 4 && vertex_buffer_binds == 1);
    assert(attribute_enables == 4 && array_buffer_binds == binds_before_draw);
    assert(vertex_array_binds == 1);
    GLint binding;
    glGetIntegerv(GL_ARRAY_BUFFER_BINDING, &binding);
    assert((GLuint) binding == buffers[1]);
    get_integer(GL_VERTEX_ARRAY_BINDING, &binding);
    assert(binding == 0 && vertex_array_binds == 1);
    expect_pixel(4, 4, 128, 0, 0, 255);
    expect_pixel(12, 4, 0, 255, 0, 255);
    expect_pixel(4, 12, 0, 0, 255, 255);
    expect_pixel(12, 12, 128, 255, 255, 255);
    expect_pixel(0, 0, 0, 0, 0, 255);

    bind_buffer(GL_ARRAY_BUFFER, buffers[2]);
    vertex(3, GL_FLOAT, sizeof(Vertex), (const void *)offsetof(Vertex, position));
    color(4, GL_UNSIGNED_BYTE, sizeof(Vertex), (const void *)offsetof(Vertex, color));
    uv(2, GL_FLOAT, sizeof(Vertex), (const void *)offsetof(Vertex, uv));
    client_texture(GL_TEXTURE1);
    uv(2, GL_SHORT, sizeof(Vertex), (const void *)offsetof(Vertex, light_uv));
    client_texture(GL_TEXTURE0);
    bind_buffer(GL_ARRAY_BUFFER, buffers[1]);
    glClear(GL_COLOR_BUFFER_BIT);
    draw(GL_QUADS, 1, 4);
    assert(get_error() == GL_NO_ERROR);
    assert(buffer_uploads == 1 && attribute_formats == 4 && vertex_buffer_binds == 2);
    assert(position_buffer == buffers[2] && position_offset == sizeof(Vertex));
    assert(attribute_enables == 4 && array_buffer_binds == binds_before_draw + 2);
    assert(vertex_array_binds == 1);
    expect_pixel(4, 4, 128, 0, 0, 255);

    get_integer(GL_ELEMENT_ARRAY_BUFFER_BINDING, &binding);
    assert(binding == 0 && vertex_array_binds == 2);
    draw(GL_QUADS, 1, 4);
    assert(vertex_array_binds == 3 && buffer_uploads == 1);
    assert(get_error() == GL_NO_ERROR);
    expect_pixel(4, 4, 128, 0, 0, 255);

    glClear(GL_COLOR_BUFFER_BIT);
    client_texture(GL_TEXTURE1);
    disable_array(GL_TEXTURE_COORD_ARRAY);
    client_texture(GL_TEXTURE0);
    bind_buffer(GL_ARRAY_BUFFER, 0);
    vertex(2, GL_FLOAT, sizeof(Vertex), quad[0].position);
    color(4, GL_UNSIGNED_BYTE, sizeof(Vertex), quad[0].color);
    uv(2, GL_FLOAT, sizeof(Vertex), quad[0].uv);
    const unsigned binds_before_client = vertex_buffer_binds;
    draw(GL_QUADS, 1, 4);
    assert(get_error() == GL_NO_ERROR);
    assert(vertex_buffer_binds == binds_before_client + 1);
    const GLuint initial_upload = position_buffer;
    assert(initial_upload != 0 && position_offset == 0);
    const unsigned formats_before_repeat = attribute_formats;
    for (unsigned i = 0; i < 64; ++i) {
        const GLintptr previous_offset = position_offset;
        draw(GL_QUADS, 1, 4);
        assert(position_buffer == initial_upload && position_offset > previous_offset);
    }

    assert(vertex_buffer_binds == binds_before_client + 65 &&
           attribute_formats == formats_before_repeat);
    const bool mapped = mapping_mode == MAPPING_AVAILABLE;
    assert(mutable_allocations == (mapped ? 0 : 1));
    assert(subdata_uploads == (mapped ? 0 : 65));
    assert(immutable_allocations == (mapping_mode == MAPPING_UNAVAILABLE ? 0 : 1));
    assert(upload_maps == immutable_allocations);
    assert(get_error() == GL_NO_ERROR);
    expect_pixel(4, 4, 128, 0, 0, 255);
    expect_pixel(12, 12, 128, 255, 255, 255);

    glClear(GL_COLOR_BUFFER_BIT);
    disable(GL_TEXTURE_2D);
    disable_array(GL_COLOR_ARRAY);
    disable_array(GL_TEXTURE_COORD_ARRAY);
    bind_buffer(GL_ARRAY_BUFFER, 0);
    vertex(2, GL_FLOAT, sizeof(Vertex), quad[0].position);
    solid_color(1, 0, 1, 1);
    draw(GL_TRIANGLE_FAN, 1, 4);
    assert(get_error() == GL_NO_ERROR);
    expect_pixel(8, 8, 255, 0, 255, 255);

    // All three client draws queue before any readback. Each draw is 360000 bytes,
    // so the position array of the third fits in the tail of the arena by itself.
    enum { LARGE_DRAW = 90000, PLANAR_DRAW = 30000 };
    static GLfloat positions[LARGE_DRAW + 1][2];
    static GLubyte colors[LARGE_DRAW + 1][4];
    for (unsigned i = 0; i <= LARGE_DRAW; ++i) positions[i][0] = positions[i][1] = -3;

    vertex(2, GL_FLOAT, 0, positions);
    color(4, GL_UNSIGNED_BYTE, 0, colors);
    enable_array(GL_COLOR_ARRAY);
    glClear(GL_COLOR_BUFFER_BIT);
    const unsigned maps_before_rollover = upload_maps;
    const unsigned allocs_before_rollover = mutable_allocations;
    const unsigned uploads_before_rollover = subdata_uploads;

    stamp_quad(positions, colors, -.5f, -.5f, (const GLubyte[]){255, 0, 0, 255});
    draw(GL_TRIANGLES, 1, PLANAR_DRAW);
    const GLintptr first_offset = position_offset;
    stamp_quad(positions, colors, .5f, -.5f, (const GLubyte[]){0, 255, 0, 255});
    draw(GL_TRIANGLES, 1, PLANAR_DRAW);
    assert(position_buffer == initial_upload && position_offset > first_offset);
    stamp_quad(positions, colors, -.5f, .5f, (const GLubyte[]){0, 0, 255, 255});
    draw(GL_TRIANGLES, 1, PLANAR_DRAW);
    assert(position_offset == 0);
    assert((position_buffer != initial_upload) == mapped);
    assert(upload_maps == maps_before_rollover + (mapped ? 1 : 0));
    assert(mutable_allocations == allocs_before_rollover + (mapped ? 0 : 1));
    assert(subdata_uploads == uploads_before_rollover + (mapped ? 0 : 6));
    const GLuint rollover_buffer = position_buffer;
    expect_pixel(4, 4, 255, 0, 0, 255);
    expect_pixel(12, 4, 0, 255, 0, 255);
    expect_pixel(4, 12, 0, 0, 255, 255);

    // Larger draws get temporary storage. The next small draw reuses the arena.
    stamp_quad(positions, colors, .5f, .5f, (const GLubyte[]){255, 255, 0, 255});
    draw(GL_TRIANGLES, 1, LARGE_DRAW);
    assert(position_offset == 0 && position_buffer != rollover_buffer);
    expect_pixel(12, 12, 255, 255, 0, 255);
    draw(GL_TRIANGLES, 1, 6);
    assert(position_buffer == rollover_buffer && position_offset > 0);
    expect_pixel(12, 12, 255, 255, 0, 255);
    assert(get_error() == GL_NO_ERROR);

    static const GLubyte magenta[5][4] = {
        {0, 0, 0, 0}, {255, 0, 255, 255}, {255, 0, 255, 255}, {255, 0, 255, 255}, {255, 0, 255,
            255},
    };
    bind_buffer(GL_ARRAY_BUFFER, buffers[0]);
    vertex(2, GL_FLOAT, sizeof(Vertex), (const void *)offsetof(Vertex, position));
    bind_buffer(GL_ARRAY_BUFFER, 0);
    color(4, GL_UNSIGNED_BYTE, 0, magenta);
    bind_buffer(GL_ARRAY_BUFFER, buffers[1]);
    draw(GL_QUADS, 1, 4);
    expect_pixel(8, 8, 255, 0, 255, 255);
    glGetIntegerv(GL_ARRAY_BUFFER_BINDING, &binding);
    assert((GLuint)binding == buffers[1] && get_error() == GL_NO_ERROR);

    void (*gen_texture)(GLsizei, GLuint *) =
        (void (*)(GLsizei, GLuint *))bambooLegacyGlGetProcAddress("glGenTextures");
    void (*delete_texture)(GLsizei, const GLuint *) =
        (void (*)(GLsizei, const GLuint *))bambooLegacyGlGetProcAddress("glDeleteTextures");
    void (*bind_texture)(GLenum, GLuint) =
        (void (*)(GLenum, GLuint))bambooLegacyGlGetProcAddress("glBindTexture");
    void (*tex_param)(GLenum, GLenum, GLint) =
        (void (*)(GLenum, GLenum, GLint))bambooLegacyGlGetProcAddress("glTexParameteri");
    PFNGLFRAMEBUFFERTEXTURE2DPROC attach_texture =
        (PFNGLFRAMEBUFFERTEXTURE2DPROC)bambooLegacyGlGetProcAddress("glFramebufferTexture2DEXT");

    assert(gen_texture && delete_texture && bind_texture && tex_param && attach_texture &&
           get_integer);
    GLuint texture_name;
    gen_texture(1, &texture_name);
    assert(texture_name != 0);

    // Vanilla 1.12.2 deletes an allocated name before recreating its storage.
    delete_texture(1, &texture_name);
    bind_texture(GL_TEXTURE_2D, texture_name);
    get_integer(GL_TEXTURE_BINDING_2D, &binding);
    assert((GLuint)binding == texture_name);
    glGetIntegerv(GL_TEXTURE_BINDING_2D, &binding);

    // Raw names 1 and 2 are already occupied.
    assert(binding != 0 && (GLuint)binding != texture_name);
    tex_param(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP);
    tex_param(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 16, 16, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
    attach_texture(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture_name, 0);
    assert(glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE);
    glClearColor(0, 1, 1, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    expect_pixel(8, 8, 0, 255, 255, 255);
    delete_texture(1, &texture_name);
    get_integer(GL_TEXTURE_BINDING_2D, &binding);
    assert(binding == 0 && get_error() == GL_NO_ERROR);

    bambooLegacyGlDestroy(context);
    eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroySurface(display, surface);
    eglDestroyContext(display, context);
    eglTerminate(display);
    const char *path = mapped ? "coherent mapping" : (mapping_mode == MAPPING_FAILS
                                                      ? "failed-map fallback" : "mutable fallback");
    printf("Legacy VBO, indexed quads, FBO and client upload reuse, rollover and "
           "oversize passed (%s)\n",
           path);
}
