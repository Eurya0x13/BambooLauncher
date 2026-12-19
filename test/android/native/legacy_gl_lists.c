#define GL_GLEXT_PROTOTYPES 1
#include <EGL/egl.h>
#include <GL/gl.h>
#include <assert.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include "compat.h"

static unsigned uploads;
static unsigned copies;
static unsigned list_vbos;
static unsigned driver_draws;
static GLsizeiptr supplied_bytes;
static GLsizeiptr copied_bytes;
static GLuint uploaded_vbo;
static GLintptr upload_offset;
static bool reject_page;

enum { PAGE_BYTES = 128 * 1024, SNAPSHOT_BYTES = PAGE_BYTES / 4, PAGE_LIMIT = 64 };

static void count_data(GLenum target, GLsizeiptr size, const void *data, GLenum usage) {
    uploads++;

    if (target == GL_ARRAY_BUFFER && usage == GL_STATIC_DRAW) {
        list_vbos++;
        if (reject_page && size == PAGE_BYTES && !data) return;
    }

    if (target == GL_ARRAY_BUFFER && data) supplied_bytes += size;

    glBufferData(target, size, data, usage);
}

static void count_sub_data(GLenum target, GLintptr offset, GLsizeiptr size, const void *data) {
    uploads++;

    if (target == GL_ARRAY_BUFFER) {
        GLint bound;
        glGetIntegerv(GL_ARRAY_BUFFER_BINDING, &bound);
        uploaded_vbo = (GLuint)bound;
        upload_offset = offset;
        supplied_bytes += size;
    }

    glBufferSubData(target, offset, size, data);
}

static void count_copy(GLenum read, GLenum write, GLintptr from, GLintptr to, GLsizeiptr size) {
    copies++;
    copied_bytes += size;
    glCopyBufferSubData(read, write, from, to, size);
}

static void count_draw_arrays(GLenum mode, GLint first, GLsizei count) {
    driver_draws++;
    glDrawArrays(mode, first, count);
}

static void count_draw_elements(GLenum mode, GLsizei count, GLenum kind, const void *indices) {
    driver_draws++;
    glDrawElements(mode, count, kind, indices);
}

static BambooLegacyGlProc resolve(const char *name) {
    if (strcmp(name, "glBufferData") == 0) return (BambooLegacyGlProc)count_data;
    if (strcmp(name, "glBufferSubData") == 0) return (BambooLegacyGlProc)count_sub_data;
    if (strcmp(name, "glCopyBufferSubData") == 0) return (BambooLegacyGlProc)count_copy;
    if (strcmp(name, "glDrawArrays") == 0) return (BambooLegacyGlProc)count_draw_arrays;
    if (strcmp(name, "glDrawElements") == 0) return (BambooLegacyGlProc)count_draw_elements;

    return (BambooLegacyGlProc)eglGetProcAddress(name);
}

static void expect_pixel(int x, int y, int red, int green, int blue) {
    GLubyte pixel[4];
    glReadPixels(x, y, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, pixel);

    if (pixel[0] != red || pixel[1] != green || pixel[2] != blue || pixel[3] != 255) {
        fprintf(stderr, "pixel %d,%d was %u %u %u %u\n", x, y, pixel[0], pixel[1], pixel[2],
                pixel[3]);
        assert(0);
    }
}

static void emit_quad(void (*vertex)(GLfloat, GLfloat, GLfloat), const GLfloat corners[8]) {
    for (int i = 0; i < 8; i += 2) vertex(corners[i], corners[i + 1], 0);
}

#define LOAD(result, name, arguments) \
    result (APIENTRY *name) arguments = \
        (result (APIENTRY *) arguments)bambooLegacyGlGetProcAddress(#name); \
    assert(name)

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
    assert(context != EGL_NO_CONTEXT);
    const EGLint pbuffer_attrs[] = {EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE};
    EGLSurface surface = eglCreatePbufferSurface(display, config, pbuffer_attrs);
    assert(surface != EGL_NO_SURFACE && eglMakeCurrent(display, surface, surface, context));
    assert(bambooLegacyGlBind(context, resolve));

    LOAD(GLuint, glGenLists, (GLsizei));
    LOAD(void, glNewList, (GLuint, GLenum));
    LOAD(void, glEndList, (void));
    LOAD(void, glCallList, (GLuint));
    LOAD(void, glCallLists, (GLsizei, GLenum, const void *));
    LOAD(void, glListBase, (GLuint));
    LOAD(void, glDeleteLists, (GLuint, GLsizei));
    LOAD(void, glBegin, (GLenum));
    LOAD(void, glEnd, (void));
    LOAD(void, glVertex3f, (GLfloat, GLfloat, GLfloat));
    LOAD(void, glColor4f, (GLfloat, GLfloat, GLfloat, GLfloat));
    LOAD(void, glColor3f, (GLfloat, GLfloat, GLfloat));
    LOAD(void, glVertexPointer, (GLint, GLenum, GLsizei, const void *));
    LOAD(void, glColorPointer, (GLint, GLenum, GLsizei, const void *));
    LOAD(void, glEnableClientState, (GLenum));
    LOAD(void, glDisableClientState, (GLenum));
    LOAD(void, glDrawArrays, (GLenum, GLint, GLsizei));
    LOAD(void, glPushMatrix, (void));
    LOAD(void, glPopMatrix, (void));
    LOAD(void, glTranslatef, (GLfloat, GLfloat, GLfloat));
    LOAD(void, glGetFloatv, (GLenum, GLfloat *));
    LOAD(void, glGetIntegerv, (GLenum, GLint *));
    LOAD(void, glBindBuffer, (GLenum, GLuint));
    LOAD(GLenum, glGetError, (void));

    glViewport(0, 0, 16, 16);
    glClearColor(0, 0, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    const GLuint lists = glGenLists(7);
    assert(lists != 0 && glGenLists(1) > lists + 6);

    const GLfloat left[] = {-.9f, -.5f, -.1f, -.5f, -.1f, .5f, -.9f, .5f};
    const GLfloat right[] = {.1f, -.5f, .9f, -.5f, .9f, .5f, .1f, .5f};
    GLfloat client[8];
    memcpy(client, left, sizeof(client));
    glVertexPointer(2, GL_FLOAT, 0, client);
    glEnableClientState(GL_VERTEX_ARRAY);
    glNewList(lists, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, 4);
    glEndList();
    expect_pixel(4, 8, 0, 0, 0);
    assert(list_vbos == 1 && supplied_bytes == sizeof(client) && copies == 0);
    memcpy(client, right, sizeof(client));

    glNewList(lists + 1, GL_COMPILE);
    glPushMatrix();
    glTranslatef(1, 0, 0);
    glCallList(lists);
    glPopMatrix();
    glEndList();
    expect_pixel(12, 8, 0, 0, 0);
    glColor4f(1, 0, 0, 1);
    glCallList(lists + 1);
    expect_pixel(4, 8, 0, 0, 0);
    expect_pixel(12, 8, 255, 0, 0);
    GLfloat matrix[16];
    glGetFloatv(GL_MODELVIEW_MATRIX, matrix);
    assert(matrix[12] == 0);

    glClear(GL_COLOR_BUFFER_BIT);
    const unsigned uploads_after_first_replay = uploads;
    glColor4f(0, 1, 0, 1);
    glCallList(lists);
    glCallList(lists);
    assert(uploads == uploads_after_first_replay && copies == 0);
    expect_pixel(4, 8, 0, 255, 0);
    expect_pixel(12, 8, 0, 0, 0);

    GLuint source;
    glGenBuffers(1, &source);
    glBindBuffer(GL_ARRAY_BUFFER, source);
    glBufferData(GL_ARRAY_BUFFER, sizeof(right), right, GL_STATIC_DRAW);
    glVertexPointer(2, GL_FLOAT, 0, NULL);
    glNewList(lists, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, 4);
    glEndList();
    assert(copies == 1);
    glBufferSubData(GL_ARRAY_BUFFER, 0, sizeof(left), left);
    glBindBuffer(GL_ARRAY_BUFFER, 0);
    glDeleteBuffers(1, &source);
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(lists);
    expect_pixel(4, 8, 0, 0, 0);
    expect_pixel(12, 8, 0, 255, 0);

    glDeleteLists(lists, 2);
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(lists);
    glCallList(lists + 1);
    expect_pixel(12, 8, 0, 0, 0);

    glNewList(lists + 2, GL_COMPILE_AND_EXECUTE);
    glBegin(GL_QUADS);
    glColor4f(0, 0, 1, 1);
    emit_quad(glVertex3f, left);
    glEnd();
    glEndList();
    expect_pixel(4, 8, 0, 0, 255);
    glClear(GL_COLOR_BUFFER_BIT);
    const unsigned uploads_after_begin = uploads;
    glCallList(lists + 2);
    assert(uploads == uploads_after_begin && copies == 1);
    expect_pixel(4, 8, 0, 0, 255);

    typedef struct {
        GLubyte color[4];
        GLfloat position[2];
    } Vertex;
    Vertex interleaved[5] = {0};
    for (int i = 1; i <= 4; ++i) {
        interleaved[i].color[0] = 255;
        interleaved[i].color[3] = 255;
        memcpy(interleaved[i].position, &left[(i - 1) * 2], sizeof(interleaved[i].position));
    }
    glVertexPointer(2, GL_FLOAT, sizeof(Vertex), interleaved[0].position);
    glColorPointer(4, GL_UNSIGNED_BYTE, sizeof(Vertex), interleaved[0].color);
    glEnableClientState(GL_COLOR_ARRAY);
    unsigned upload_count = uploads;
    GLsizeiptr before_bytes = supplied_bytes;
    glNewList(lists + 3, GL_COMPILE);
    glDrawArrays(GL_QUADS, 1, 4);
    glEndList();
    assert(uploads == upload_count + 1 && supplied_bytes - before_bytes == 4 * sizeof(Vertex));
    GLuint interleaved_buffer, saved_binding;
    glGenBuffers(1, &interleaved_buffer);
    glGenBuffers(1, &saved_binding);
    glBindBuffer(GL_ARRAY_BUFFER, interleaved_buffer);
    glBufferData(GL_ARRAY_BUFFER, sizeof(interleaved), interleaved, GL_STATIC_DRAW);
    glVertexPointer(2, GL_FLOAT, sizeof(Vertex), (const void *)offsetof(Vertex, position));
    glColorPointer(4, GL_UNSIGNED_BYTE, sizeof(Vertex), NULL);
    glBindBuffer(GL_COPY_READ_BUFFER, saved_binding);
    glBufferData(GL_COPY_READ_BUFFER, sizeof(right), right, GL_STATIC_DRAW);
    const GLsizeiptr before_copy_bytes = copied_bytes;
    const unsigned before_copies = copies;
    glNewList(lists + 4, GL_COMPILE);
    glDrawArrays(GL_QUADS, 1, 4);
    glEndList();
    assert(copies == before_copies + 1 && copied_bytes - before_copy_bytes == 4 * sizeof(Vertex));
    GLfloat readback[8];
    glCopyBufferSubData(GL_COPY_READ_BUFFER, GL_ARRAY_BUFFER, 0, 0, sizeof(readback));
    glGetBufferSubData(GL_ARRAY_BUFFER, 0, sizeof(readback), readback);
    assert(memcmp(readback, right, sizeof(readback)) == 0);
    glBindBuffer(GL_ARRAY_BUFFER, 0);
    glBindBuffer(GL_COPY_READ_BUFFER, 0);
    glDeleteBuffers(1, &interleaved_buffer);
    glDeleteBuffers(1, &saved_binding);
    memset(interleaved, 0, sizeof(interleaved));
    glDisableClientState(GL_COLOR_ARRAY);
    upload_count = uploads;
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(lists + 3);
    expect_pixel(4, 8, 255, 0, 0);
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(lists + 4);
    expect_pixel(4, 8, 255, 0, 0);
    assert(uploads == upload_count && copies == before_copies + 1);

    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(1, 0, 0, 1);
    glNewList(lists + 5, GL_COMPILE);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, left);
    glEnd();
    glEndList();
    expect_pixel(4, 8, 0, 0, 0);
    glColor4f(0, 1, 0, 1);
    upload_count = uploads;
    glCallList(lists + 5);
    expect_pixel(4, 8, 0, 255, 0);
    assert(uploads == upload_count);

    glNewList(lists + 6, GL_COMPILE);
    glColor4f(0, 0, 1, 1);
    glEndList();
    glNewList(lists + 5, GL_COMPILE_AND_EXECUTE);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, left);
    const GLint color_list[] = {(GLint)(lists + 6)};
    glCallLists(1, GL_INT, color_list);
    emit_quad(glVertex3f, right);
    glColor4f(1, 0, 1, 1);
    glEnd();
    glEndList();
    expect_pixel(4, 8, 0, 255, 0);
    expect_pixel(12, 8, 0, 0, 255);
    glNewList(lists + 6, GL_COMPILE);
    glColor4f(0, 1, 1, 1);
    glEndList();
    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(1, 1, 0, 1);
    glCallList(lists + 5);
    expect_pixel(4, 8, 255, 255, 0);
    expect_pixel(12, 8, 0, 255, 255);

    glClear(GL_COLOR_BUFFER_BIT);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, right);
    glEnd();
    expect_pixel(12, 8, 255, 0, 255); // Attribute after the last recorded vertex survives replay.

    glNewList(lists + 5, GL_COMPILE);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, left);
    glColor4f(0, 1, 0, 1);
    emit_quad(glVertex3f, right);
    glEnd();
    glEndList();
    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(1, 0, 0, 1);
    glCallList(lists + 5);
    expect_pixel(4, 8, 255, 0, 0);
    expect_pixel(12, 8, 0, 255, 0);
    glDeleteLists(lists + 2, 5);
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(lists + 5);
    expect_pixel(12, 8, 0, 0, 0);

    const GLuint batch = glGenLists(3);
    glNewList(batch, GL_COMPILE);
    glColor3f(1, 0, 0);
    glEndList();
    glNewList(batch + 1, GL_COMPILE);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, left);
    glEnd();
    glEndList();
    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(0, 1, 0, 0);
    glCallLists(2, GL_UNSIGNED_INT, (const GLuint[]){batch, batch + 1});
    expect_pixel(4, 8, 255, 0, 0);

    glClear(GL_COLOR_BUFFER_BIT);
    GLint offsets[] = {-1, 0, 22};
    glNewList(batch + 2, GL_COMPILE);
    glCallLists(3, GL_INT, offsets);
    glEndList();
    memset(offsets, 0, sizeof(offsets));
    expect_pixel(4, 8, 0, 0, 0);
    glListBase(batch + 1);
    GLint base;
    glGetIntegerv(GL_LIST_BASE, &base);
    assert((GLuint)base == batch + 1);
    glColor4f(0, 1, 0, 1);
    glCallList(batch + 2);
    expect_pixel(4, 8, 255, 0, 0);
    glClear(GL_COLOR_BUFFER_BIT);
    glListBase(batch);
    glCallLists(1, GL_3_BYTES, (const GLubyte[]){0, 0, 1});
    expect_pixel(4, 8, 255, 0, 0);
    glDeleteLists(batch, 3);

    glCallLists(0, GL_INT, NULL);
    assert(glGetError() == GL_NO_ERROR);
    glCallLists(-1, GL_INT, NULL);
    assert(glGetError() == GL_INVALID_VALUE);
    glCallLists(1, GL_DOUBLE, offsets);
    assert(glGetError() == GL_INVALID_ENUM);

    // Identical state and a shared vertex layout allow one submission.
    const GLuint run = glGenLists(9);
    glListBase(0);
    glVertexPointer(2, GL_FLOAT, sizeof(Vertex), interleaved[0].position);
    glColorPointer(4, GL_UNSIGNED_BYTE, sizeof(Vertex), interleaved[0].color);
    glEnableClientState(GL_COLOR_ARRAY);
    for (GLuint i = 0; i < 3; ++i) {
        const GLfloat *corners = i == 1 ? right : left;
        for (size_t j = 0; j < 4; ++j) {
            memset(interleaved[j].color, 0, 4);
            interleaved[j].color[i] = interleaved[j].color[3] = 255;
            memcpy(interleaved[j].position, corners + 2 * j, sizeof(interleaved[j].position));
        }

        glNewList(run + i, GL_COMPILE);
        glDrawArrays(GL_QUADS, 0, 4);
        glEndList();
    }
    GLubyte reference[16 * 16 * 4], result[sizeof(reference)];
    glClear(GL_COLOR_BUFFER_BIT);
    unsigned before_draws = driver_draws;
    for (GLuint i = 0; i < 3; ++i) glCallList(run + i);
    assert(driver_draws - before_draws == 3);
    glReadPixels(0, 0, 16, 16, GL_RGBA, GL_UNSIGNED_BYTE, reference);
    glClear(GL_COLOR_BUFFER_BIT);
    before_draws = driver_draws;
    const unsigned before_batch_uploads = uploads;
    glCallLists(3, GL_UNSIGNED_INT, (const GLuint[]){run, run + 1, run + 2});
    assert(driver_draws - before_draws == 1 && uploads == before_batch_uploads);
    glReadPixels(0, 0, 16, 16, GL_RGBA, GL_UNSIGNED_BYTE, result);
    assert(memcmp(reference, result, sizeof(reference)) == 0);

    // Calls are resolved at replay. Reversed order crosses nested list boundaries.
    glNewList(run + 3, GL_COMPILE);
    glCallList(run + 2);
    glCallLists(2, GL_UNSIGNED_INT, (const GLuint[]){run + 1, run});
    glEndList();
    glClear(GL_COLOR_BUFFER_BIT);
    for (int i = 2; i >= 0; --i) glCallList(run + (GLuint)i);
    glReadPixels(0, 0, 16, 16, GL_RGBA, GL_UNSIGNED_BYTE, reference);
    glClear(GL_COLOR_BUFFER_BIT);
    before_draws = driver_draws;
    glCallList(run + 3);
    assert(driver_draws - before_draws == 1);
    glReadPixels(0, 0, 16, 16, GL_RGBA, GL_UNSIGNED_BYTE, result);
    assert(memcmp(reference, result, sizeof(reference)) == 0);
    expect_pixel(4, 8, 255, 0, 0);
    expect_pixel(12, 8, 0, 255, 0);

    // A programmable restart index applies to each original index range.
    void (APIENTRY *restart_index)(GLuint) = (void (APIENTRY *)(GLuint))resolve(
        "glPrimitiveRestartIndex");
    assert(restart_index);
    const GLenum primitive_restart = 0x8F9D;
    glEnable(primitive_restart);
    restart_index(3);
    glClear(GL_COLOR_BUFFER_BIT);
    before_draws = driver_draws;
    glCallLists(2, GL_UNSIGNED_INT, (const GLuint[]){run, run + 1});
    assert(driver_draws - before_draws == 2);
    expect_pixel(4, 8, 0, 0, 0);
    expect_pixel(12, 8, 0, 0, 0);
    glDisable(primitive_restart);

    glDisableClientState(GL_COLOR_ARRAY);
    glVertexPointer(2, GL_FLOAT, 0, left);
    glNewList(run + 4, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, 4);
    glEndList();
    glNewList(run + 5, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, 3);
    glDrawArrays(GL_QUADS, 3, 1);
    glEndList();
    glNewList(run + 6, GL_COMPILE);
    glCallList(run + 4);
    glColor3f(0, 1, 0);
    glPushMatrix();
    glTranslatef(1, 0, 0);
    glCallList(run + 4);
    glPopMatrix();
    glEndList();
    glClear(GL_COLOR_BUFFER_BIT);
    glColor3f(1, 0, 0);
    before_draws = driver_draws;
    glCallList(run + 5);
    assert(driver_draws == before_draws);
    expect_pixel(4, 8, 0, 0, 0);
    glCallList(run + 6);
    assert(driver_draws - before_draws == 2);
    expect_pixel(4, 8, 255, 0, 0);
    expect_pixel(12, 8, 0, 255, 0);

    glNewList(run + 7, GL_COMPILE);
    glDrawArrays(GL_TRIANGLE_FAN, 0, 4);
    glDrawArrays(GL_TRIANGLE_FAN, 0, 4);
    glEndList();
    before_draws = driver_draws;
    glCallLists(3, GL_UNSIGNED_INT, (const GLuint[]){run, run + 4, run + 7});
    assert(driver_draws - before_draws == 4); // A layout mismatch and two independent fans.

    glNewList(run + 8, GL_COMPILE_AND_EXECUTE);
    glClear(GL_COLOR_BUFFER_BIT);
    before_draws = driver_draws;
    glCallList(run + 3);
    expect_pixel(4, 8, 255, 0, 0); // Submission finishes before the public call returns.
    assert(driver_draws - before_draws == 1);
    glEndList();
    glDeleteLists(run, 9);
    assert(glGetError() == GL_NO_ERROR);
    puts("Adjacent display-list draws 3 -> 1, contiguous and reversed nested indices "
         "matched every pixel");

    // Fill one page, then start another. Each draw owns a frozen slice.
    GLfloat vertices[SNAPSHOT_BYTES / sizeof(GLfloat)] = {0};
    const GLsizei count = sizeof(vertices) / (2 * sizeof(GLfloat));
    const GLuint shared = glGenLists(5);
    const unsigned before_vbos = list_vbos;
    GLuint first_page = 0, second_page = 0;
    glVertexPointer(2, GL_FLOAT, 0, vertices);
    for (GLuint i = 0; i < 5; ++i) {
        memcpy(vertices, i % 2 ? right : left, sizeof(left));
        glNewList(shared + i, GL_COMPILE);
        glDrawArrays(GL_QUADS, 0, count);
        glEndList();
        if (i == 0) first_page = uploaded_vbo;
        if (i == 4) second_page = uploaded_vbo;

        assert(uploaded_vbo == (i < 4 ? first_page : second_page));
        assert(upload_offset == (GLintptr)(i % 4) * SNAPSHOT_BYTES);
    }
    assert(first_page != second_page && list_vbos - before_vbos == 2);
    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(0, 1, 0, 1);
    before_draws = driver_draws;
    glCallLists(2, GL_UNSIGNED_INT, (const GLuint[]){shared + 3, shared + 4});
    assert(driver_draws - before_draws == 2);
    expect_pixel(4, 8, 0, 255, 0);
    expect_pixel(12, 8, 0, 255, 0);

    memcpy(vertices, right, sizeof(right));
    glNewList(shared, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, count);
    glEndList();
    assert(uploaded_vbo == second_page && upload_offset == SNAPSHOT_BYTES);
    assert(glIsBuffer(first_page) && glIsBuffer(second_page));
    memset(vertices, 0, sizeof(vertices));
    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(0, 1, 0, 1);
    glCallList(shared);
    expect_pixel(4, 8, 0, 0, 0);
    expect_pixel(12, 8, 0, 255, 0);

    // Unbinding the Surface keeps the same Context and both pages.
    assert(bambooLegacyGlBind(NULL, NULL));
    assert(eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT));
    assert(eglMakeCurrent(display, surface, surface, context));
    assert(bambooLegacyGlBind(context, resolve));
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(shared + 2);
    expect_pixel(4, 8, 0, 255, 0);
    expect_pixel(12, 8, 0, 0, 0);
    glDeleteLists(shared + 1, 3);
    assert(!glIsBuffer(first_page) && glIsBuffer(second_page));
    glDeleteLists(shared, 1);
    assert(glIsBuffer(second_page));
    glDeleteLists(shared + 4, 1);
    assert(!glIsBuffer(second_page));

    // At the page cap the next small snapshot uses its own storage.
    const GLsizei pooled_draws = PAGE_LIMIT * (PAGE_BYTES / SNAPSHOT_BYTES);
    const GLuint many = glGenLists(pooled_draws + 1);
    const unsigned vbos_at_start = list_vbos;
    for (GLsizei i = 0; i <= pooled_draws; ++i) {
        glNewList(many + (GLuint)i, GL_COMPILE);
        glDrawArrays(GL_QUADS, 0, count);
        glEndList();
    }
    assert(list_vbos - vbos_at_start == PAGE_LIMIT + 1);
    glDeleteLists(many, pooled_draws + 1);

    GLfloat large[SNAPSHOT_BYTES / sizeof(GLfloat) + 8] = {0};
    memcpy(large, right, sizeof(right));
    glVertexPointer(2, GL_FLOAT, 0, large);
    const GLuint oversized = glGenLists(1);
    const unsigned vbos_before_large = list_vbos;
    glNewList(oversized, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, count + 4);
    glEndList();
    assert(list_vbos - vbos_before_large == 1);
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(oversized);
    expect_pixel(12, 8, 0, 255, 0);
    glDeleteLists(oversized, 1);

    // A failed page allocation keeps the original standalone snapshot path.
    const unsigned vbos_before_rejection = list_vbos;
    reject_page = true;
    glVertexPointer(2, GL_FLOAT, 0, left);
    const GLuint fallback = glGenLists(1);
    glNewList(fallback, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, 4);
    glEndList();
    reject_page = false;
    assert(list_vbos - vbos_before_rejection == 2);
    glClear(GL_COLOR_BUFFER_BIT);
    glCallList(fallback);
    expect_pixel(4, 8, 0, 255, 0);
    assert(glGetError() == GL_NO_ERROR);
    printf("%d retained draws used %d shared VBOs before standalone fallback\n", pooled_draws,
           PAGE_LIMIT);

    const GLuint pending = glGenLists(1);
    glNewList(pending, GL_COMPILE);
    glDrawArrays(GL_QUADS, 0, 4);
    const GLuint context_page = uploaded_vbo;
    assert(glIsBuffer(context_page));
    bambooLegacyGlDestroy(context);
    // The EGL Context owns the GPU storage at teardown, even for an unfinished list.
    assert(glIsBuffer(context_page));
    eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroySurface(display, surface);
    eglDestroyContext(display, context);
    eglTerminate(display);
    puts("Legacy list snapshots, inherited attributes, ordered batches, offsets, nested replay "
         "and lifetime passed");
}
