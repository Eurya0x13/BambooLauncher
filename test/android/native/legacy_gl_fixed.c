#define GL_GLEXT_PROTOTYPES 1
#include <EGL/egl.h>
#include <GL/gl.h>
#include <assert.h>
#include <float.h>
#include <math.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "compat.h"

static unsigned alpha_updates;
static unsigned vector_updates;
static unsigned program_binds;
static unsigned specialized_attempts;
static unsigned generic_attempts;
static bool reject_variant;

static void count_uniform_scalar(GLint location, GLfloat value) {
    alpha_updates++;
    glUniform1f(location, value);
}

static void count_uniform_vectors(GLint location, GLsizei count, const GLfloat *values) {
    vector_updates++;
    glUniform4fv(location, count, values);
}

static void count_program(GLuint program) {
    program_binds++;
    glUseProgram(program);
}

static void count_shader_source(GLuint shader, GLsizei count, const GLchar *const *strings,
                                const GLint *sizes) {
    assert(count == 3);
    GLint type;
    glGetShaderiv(shader, GL_SHADER_TYPE, &type);

    if (type == GL_VERTEX_SHADER) {
        if (strstr(strings[1], "BAMBOO_SPECIALIZED")) {
            specialized_attempts++;

            if (reject_variant) {
                reject_variant = false;
                const GLchar *invalid = "invalid shader";
                glShaderSource(shader, 1, &invalid, NULL);
                return;
            }
        } else {
            generic_attempts++;
        }
    }

    glShaderSource(shader, count, strings, sizes);
}

static BambooLegacyGlProc resolve(const char *name) {
    if (strcmp(name, "glUniform1f") == 0) return (BambooLegacyGlProc)count_uniform_scalar;
    if (strcmp(name, "glUniform4fv") == 0) return (BambooLegacyGlProc)count_uniform_vectors;
    if (strcmp(name, "glUseProgram") == 0) return (BambooLegacyGlProc)count_program;
    if (strcmp(name, "glShaderSource") == 0) return (BambooLegacyGlProc)count_shader_source;

    return (BambooLegacyGlProc)eglGetProcAddress(name);
}

static void expect_center_rgba(int r, int g, int b, int a) {
    const int expected[] = {r, g, b, a};
    GLubyte pixel[4];
    glReadPixels(8, 8, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, pixel);

    for (int i = 0; i < 4; ++i) {
        if (abs((int)pixel[i] - expected[i]) > 1) {
            fprintf(stderr, "expected %d %d %d %d, saw %u %u %u %u\n", r, g, b, a, pixel[0],
                    pixel[1], pixel[2], pixel[3]);
            abort();
        }
    }
}

static void expect_center(int r, int g, int b) {
    expect_center_rgba(r, g, b, 255);
}

static GLuint shader(GLenum kind, const GLchar *source) {
    GLuint object = glCreateShader(kind);
    glShaderSource(object, 1, &source, NULL);
    glCompileShader(object);
    GLint status;
    glGetShaderiv(object, GL_COMPILE_STATUS, &status);
    assert(status);

    return object;
}

int main(void) {
    EGLDisplay display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    assert(display != EGL_NO_DISPLAY && eglInitialize(display, NULL, NULL));
    assert(eglBindAPI(EGL_OPENGL_API));
    const EGLint config_attrs[] = {
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT,
        EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8, EGL_NONE,
    };
    EGLConfig config;
    EGLint configs;

    assert(eglChooseConfig(display, config_attrs, &config, 1, &configs) && configs >= 1);
    const EGLint context_attrs[] = {
        EGL_CONTEXT_MAJOR_VERSION, 4, EGL_CONTEXT_MINOR_VERSION, 3,
        EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT, EGL_NONE,
    };
    EGLContext context = eglCreateContext(display, config, EGL_NO_CONTEXT, context_attrs);
    const EGLint size_attrs[] = { EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE };
    EGLSurface surface = eglCreatePbufferSurface(display, config, size_attrs);

    assert(context != EGL_NO_CONTEXT && surface != EGL_NO_SURFACE);
    assert(eglMakeCurrent(display, surface, surface, context) &&
           bambooLegacyGlBind(context, resolve));

    void (*enable)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress("glEnable");
    void (*disable)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress("glDisable");
    PFNGLACTIVETEXTUREPROC active = (PFNGLACTIVETEXTUREPROC)bambooLegacyGlGetProcAddress(
        "glActiveTexture");
    PFNGLUSEPROGRAMPROC use = (PFNGLUSEPROGRAMPROC)bambooLegacyGlGetProcAddress("glUseProgram");
    void (*shade)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress("glShadeModel");
    void (*draw)(GLenum, GLint, GLsizei) = (void (*)(GLenum,
                                                     GLint, GLsizei))bambooLegacyGlGetProcAddress(
                                                         "glDrawArrays");
    void (*pointer)(GLint, GLenum, GLsizei, const void *) = (void (*)(GLint, GLenum, GLsizei,
        const void *))bambooLegacyGlGetProcAddress("glVertexPointer");
    void (*array)(GLenum) = (void (*)(GLenum))bambooLegacyGlGetProcAddress("glEnableClientState");
    void (*color)(GLfloat, GLfloat, GLfloat, GLfloat) =
        (void (*)(GLfloat, GLfloat, GLfloat, GLfloat))bambooLegacyGlGetProcAddress("glColor4f");
    void (*alpha)(GLenum, GLfloat) = (void (*)(GLenum,
                                               GLfloat))bambooLegacyGlGetProcAddress("glAlphaFunc");
    void (*fogi)(GLenum, GLint) = (void (*)(GLenum, GLint))bambooLegacyGlGetProcAddress("glFogi");
    void (*fogf)(GLenum, GLfloat) = (void (*)(GLenum,
                                              GLfloat))bambooLegacyGlGetProcAddress("glFogf");
    void (*fogfv)(GLenum, const GLfloat *) =
        (void (*)(GLenum, const GLfloat *))bambooLegacyGlGetProcAddress("glFogfv");
    void (*normal)(GLfloat, GLfloat, GLfloat) =
        (void (*)(GLfloat, GLfloat, GLfloat))bambooLegacyGlGetProcAddress("glNormal3f");
    void (*light)(GLenum, GLenum, const GLfloat *) =
        (void (*)(GLenum, GLenum, const GLfloat *))bambooLegacyGlGetProcAddress("glLightfv");
    void (*ambient)(GLenum, const GLfloat *) =
        (void (*)(GLenum, const GLfloat *))bambooLegacyGlGetProcAddress("glLightModelfv");
    void (*texenv)(GLenum, GLenum, GLint) =
        (void (*)(GLenum, GLenum, GLint))bambooLegacyGlGetProcAddress("glTexEnvi");
    void (*material)(GLenum,
                     GLenum) = (void (*)(GLenum,
                         GLenum))bambooLegacyGlGetProcAddress("glColorMaterial");

    GLenum (*error)(void) = (GLenum (*)(void))bambooLegacyGlGetProcAddress("glGetError");
    assert(enable && disable && active && use && shade && draw && pointer && array && color &&
           alpha && fogi && fogf && fogfv && normal && light && ambient && texenv && material &&
           error);

    static const GLfloat quad[] = { -1, -1, -.5f, 1, -1, -.5f, 1, 1, -.5f, -1, 1, -.5f };
    pointer(3, GL_FLOAT, 0, quad);
    array(GL_VERTEX_ARRAY);
    glViewport(0, 0, 16, 16);
    glClearColor(0, 0, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);

    enable(GL_ALPHA_TEST);
    alpha(GL_GREATER, .5f);
    color(1, 1, 1, .25f);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 0, 0);
    assert(alpha_updates == 1 && vector_updates == 0 && specialized_attempts == 1 &&
           generic_attempts == 0);
    GLint alpha_program;
    glGetIntegerv(GL_CURRENT_PROGRAM, &alpha_program);
    alpha(GL_GREATER, .125f);
    draw(GL_QUADS, 0, 4);
    expect_center_rgba(255, 255, 255, 64);
    assert(alpha_updates == 2 && vector_updates == 0 && specialized_attempts == 1);
    fogi(GL_FOG_MODE, GL_EXP2);
    texenv(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_REPLACE);
    alpha(GL_GREATER, .125f);
    draw(GL_QUADS, 0, 4);
    assert(alpha_updates == 2 && vector_updates == 0 && specialized_attempts == 1);
    texenv(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_MODULATE);
    assert(program_binds == 1);
    use(0);
    assert(program_binds == 1);
    color(1, 1, 1, 1);
    draw(GL_QUADS, 0, 4);
    expect_center(255, 255, 255);
    disable(GL_ALPHA_TEST);
    draw(GL_QUADS, 0, 4);
    assert(specialized_attempts == 2);
    alpha(GL_GREATER, .75f);
    enable(GL_ALPHA_TEST);
    glClear(GL_COLOR_BUFFER_BIT);
    color(1, 1, 1, .5f);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 0, 0);
    GLint reselected;
    glGetIntegerv(GL_CURRENT_PROGRAM, &reselected);
    assert(reselected == alpha_program && alpha_updates == 3 && specialized_attempts == 2);
    alpha(GL_LESS, .75f);
    draw(GL_QUADS, 0, 4);
    expect_center_rgba(255, 255, 255, 128);
    assert(alpha_updates == 3 && specialized_attempts == 2);
    disable(GL_ALPHA_TEST);
    color(1, 1, 1, 1);

    GLuint textures[2];
    glGenTextures(2, textures);
    const GLubyte texels[][4] = { {255, 128, 64, 255}, {128, 128, 128, 255} };
    for (unsigned unit = 0; unit < 2; ++unit) {
        active(GL_TEXTURE0 + unit);
        enable(GL_TEXTURE_2D);
        glBindTexture(GL_TEXTURE_2D, textures[unit]);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 1, 1, 0, GL_RGBA, GL_UNSIGNED_BYTE, texels[unit]);
    }

    draw(GL_QUADS, 0, 4);
    expect_center(128, 64, 32);
    texenv(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_REPLACE);
    draw(GL_QUADS, 0, 4);
    expect_center(128, 128, 128);
    disable(GL_TEXTURE_2D);
    active(GL_TEXTURE0);
    disable(GL_TEXTURE_2D);

    enable(GL_FOG);
    fogi(GL_FOG_MODE, GL_LINEAR);
    fogf(GL_FOG_START, 0);
    fogf(GL_FOG_END, 1);
    fogfv(GL_FOG_COLOR, (const GLfloat[]){ 0, 0, 1, 1 });
    color(1, 0, 0, 1);
    draw(GL_QUADS, 0, 4);
    expect_center(128, 0, 128);
    const unsigned fog_uploads = vector_updates;
    fogi(GL_FOG_MODE, GL_LINEAR);
    fogf(GL_FOG_END, 1);
    draw(GL_QUADS, 0, 4);
    assert(vector_updates == fog_uploads);

    fogf(GL_FOG_START, .5f);
    fogf(GL_FOG_END, .5f);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 0, 255);
    fogf(GL_FOG_START, .75f);
    fogf(GL_FOG_END, .75f);
    draw(GL_QUADS, 0, 4);
    expect_center(255, 0, 0);
    fogf(GL_FOG_START, 2);
    fogf(GL_FOG_END, 0);
    draw(GL_QUADS, 0, 4);
    expect_center(64, 0, 191);
    fogf(GL_FOG_START, nextafterf(.5f, 0));
    fogf(GL_FOG_END, nextafterf(.5f, 1));
    draw(GL_QUADS, 0, 4);
    expect_center(170, 0, 85);

    fogi(GL_FOG_MODE, GL_EXP);
    fogf(GL_FOG_DENSITY, 2);
    draw(GL_QUADS, 0, 4);
    expect_center(94, 0, 161);
    fogf(GL_FOG_DENSITY, 0);
    draw(GL_QUADS, 0, 4);
    expect_center(255, 0, 0);
    const GLfloat near_quad[] = { -1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0 };
    pointer(3, GL_FLOAT, 0, near_quad);
    fogf(GL_FOG_DENSITY, FLT_MAX);
    draw(GL_QUADS, 0, 4);
    expect_center(255, 0, 0);
    pointer(3, GL_FLOAT, 0, quad);
    disable(GL_FOG);

    enable(GL_LIGHTING);
    enable(GL_LIGHT0);
    enable(GL_COLOR_MATERIAL);
    material(GL_FRONT_AND_BACK, GL_AMBIENT_AND_DIFFUSE);
    ambient(GL_LIGHT_MODEL_AMBIENT, (const GLfloat[]){ 0, 0, 0, 1 });
    light(GL_LIGHT0, GL_POSITION, (const GLfloat[]){ 0, 0, 1, 0 });
    normal(0, 0, 1);
    color(0, 1, 0, 1);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 255, 0);
    void (*push_matrix)(void) = (void (*)(void))bambooLegacyGlGetProcAddress("glPushMatrix");
    void (*pop_matrix)(void) = (void (*)(void))bambooLegacyGlGetProcAddress("glPopMatrix");
    void (*scale)(GLfloat, GLfloat, GLfloat) = (void (*)(GLfloat, GLfloat,
                                                         GLfloat))bambooLegacyGlGetProcAddress(
                                                             "glScalef");
    void (*push_attrib)(GLbitfield) = (void (*)(GLbitfield))bambooLegacyGlGetProcAddress(
        "glPushAttrib");
    void (*pop_attrib)(void) = (void (*)(void))bambooLegacyGlGetProcAddress("glPopAttrib");

    assert(push_matrix && pop_matrix && scale && push_attrib && pop_attrib);
    push_matrix();
    scale(2, 1, 1);
    light(GL_LIGHT0, GL_POSITION, (const GLfloat[]){ 1, 0, 1, 0 });
    pop_matrix();
    draw(GL_QUADS, 0, 4);
    expect_center(0, 114, 0); // The direction was transformed and normalized when set.
    push_attrib(GL_ENABLE_BIT | GL_LIGHTING_BIT);
    light(GL_LIGHT0, GL_POSITION, (const GLfloat[]){ 0, 0, 0, 0 });
    light(GL_LIGHT0, GL_AMBIENT, (const GLfloat[]){ .25f, .25f, .25f, 1 });
    draw(GL_QUADS, 0, 4);
    expect_center(0, 64, 0); // Zero direction leaves ambient lighting.
    pop_attrib();
    draw(GL_QUADS, 0, 4);
    expect_center(0, 114, 0);
    light(GL_LIGHT0, GL_POSITION, (const GLfloat[]){ 0, 0, 1, 0 });
    material(GL_FRONT, GL_AMBIENT);
    draw(GL_QUADS, 0, 4);
    expect_center(204, 204, 204);
    material(GL_FRONT_AND_BACK, GL_AMBIENT_AND_DIFFUSE);
    normal(0, 0, -1);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 0, 0);

    enable(GL_BLEND);
    push_attrib(GL_ENABLE_BIT | GL_LIGHTING_BIT);
    disable(GL_BLEND);
    enable(GL_DEPTH_TEST);
    disable(GL_LIGHTING);
    assert(!glIsEnabled(GL_BLEND) && glIsEnabled(GL_DEPTH_TEST));
    pop_attrib();
    assert(glIsEnabled(GL_BLEND) && !glIsEnabled(GL_DEPTH_TEST));
    draw(GL_QUADS, 0, 4);
    expect_center(0, 0, 0);
    disable(GL_LIGHTING);
    disable(GL_BLEND);

    GLuint vertex = shader(GL_VERTEX_SHADER,
        "#version 330 core\nlayout(location=0) in vec4 p; void main(){ gl_Position=p; }");
    GLuint fragment = shader(GL_FRAGMENT_SHADER,
        "#version 330 core\nuniform vec4 tint; out vec4 c; void main(){ c=tint; }");
    GLuint program = glCreateProgram();

    glAttachShader(program, vertex);
    glAttachShader(program, fragment);
    glLinkProgram(program);
    const GLint tint = glGetUniformLocation(program, "tint");
    assert(tint >= 0);
    void (*query)(GLenum,
                  GLint *) = (void (*)(GLenum,
                      GLint *))bambooLegacyGlGetProcAddress("glGetIntegerv");
    PFNGLUNIFORM4FVPROC uniform = (PFNGLUNIFORM4FVPROC)bambooLegacyGlGetProcAddress(
        "glUniform4fvARB");
    PFNGLUSEPROGRAMPROC use_arb = (PFNGLUSEPROGRAMPROC)bambooLegacyGlGetProcAddress(
        "glUseProgramObjectARB");

    assert(query && uniform && use_arb);
    GLuint unlinked = glCreateProgram();
    use(unlinked);
    glDeleteProgram(unlinked);
    assert(error() == GL_INVALID_OPERATION);
    const unsigned binds = program_binds;
    GLint current_program = -1;
    query(GL_CURRENT_PROGRAM, &current_program);
    assert(current_program == 0 && program_binds == binds);
    const GLfloat cyan[] = {0, 1, 1, 1};
    uniform(tint, 1, cyan);
    assert(error() == GL_INVALID_OPERATION && program_binds == binds + 1);
    draw(GL_QUADS, 0, 4);
    assert(program_binds == binds + 2);
    expect_center(0, 255, 0);
    use_arb(program);
    query(GL_CURRENT_PROGRAM, &current_program);
    assert((GLuint)current_program == program);
    uniform(tint, 1, cyan);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 255, 255);
    use(0);
    draw(GL_QUADS, 0, 4);
    expect_center(0, 255, 0);
    assert(error() == GL_NO_ERROR);

    const unsigned attempts = specialized_attempts;
    enable(GL_FOG);
    fogi(GL_FOG_MODE, GL_EXP2);
    fogf(GL_FOG_DENSITY, 2);
    color(1, 0, 0, 1);
    reject_variant = true;
    draw(GL_QUADS, 0, 4);
    expect_center(94, 0, 161);
    assert(!reject_variant && specialized_attempts == attempts + 1 && generic_attempts == 1);
    GLint fallback_program;
    glGetIntegerv(GL_CURRENT_PROGRAM, &fallback_program);
    disable(GL_FOG);
    draw(GL_QUADS, 0, 4);
    expect_center(255, 0, 0);
    enable(GL_FOG);
    draw(GL_QUADS, 0, 4);
    expect_center(94, 0, 161);
    assert(specialized_attempts == attempts + 1 && generic_attempts == 1);

    const GLenum fog_modes[] = {GL_EXP, GL_EXP, GL_EXP2, GL_LINEAR};
    for (unsigned key = 0; key < 32; ++key) {
        const unsigned mode = key & 3;
        (mode ? enable : disable)(GL_FOG);
        fogi(GL_FOG_MODE, (GLint)fog_modes[mode]);
        (key & 4 ? enable : disable)(GL_LIGHTING);
        shade(key & 8 ? GL_FLAT : GL_SMOOTH);
        (key & 16 ? enable : disable)(GL_ALPHA_TEST);
        draw(GL_QUADS, 0, 4);
    }

    assert(specialized_attempts == 24 && generic_attempts == 1);
    glGetIntegerv(GL_CURRENT_PROGRAM, &reselected);
    assert(reselected == fallback_program);
    disable(GL_FOG);
    disable(GL_LIGHTING);
    disable(GL_ALPHA_TEST);
    shade(GL_SMOOTH);
    draw(GL_QUADS, 0, 4);
    expect_center(255, 0, 0);
    glGetIntegerv(GL_CURRENT_PROGRAM, &reselected);
    assert(reselected != fallback_program && error() == GL_NO_ERROR);

    bambooLegacyGlDestroy(context);
    eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroySurface(display, surface);
    eglDestroyContext(display, context);
    eglTerminate(display);
    puts("Legacy fixed pipeline pixels, derived fog and light parameters, variant reuse and "
         "bounded fallback passed");
}
