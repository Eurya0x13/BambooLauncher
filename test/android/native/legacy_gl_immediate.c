#define GL_GLEXT_PROTOTYPES 1
#include <EGL/egl.h>
#include <GL/gl.h>
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "compat.h"

static unsigned writes;
static GLsizeiptr bytes;

static void count_subdata(GLenum target, GLintptr offset, GLsizeiptr size, const void *data) {
    if (target == GL_ARRAY_BUFFER) {
        writes++;
        bytes += size;
    }

    glBufferSubData(target, offset, size, data);
}

static BambooLegacyGlProc resolve(const char *name) {
    if (strcmp(name, "glBufferStorage") == 0) return NULL;
    if (strcmp(name, "glBufferSubData") == 0) return (BambooLegacyGlProc)count_subdata;
    return (BambooLegacyGlProc)eglGetProcAddress(name);
}

static void expect_pixel(int x, int y, int r, int g, int b) {
    GLubyte pixel[4];
    glReadPixels(x, y, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, pixel);

    if (abs(pixel[0] - r) > 1 || abs(pixel[1] - g) > 1 || abs(pixel[2] - b) > 1 ||
        pixel[3] != 255) {
        fprintf(stderr, "pixel %d,%d expected %d,%d,%d and got %u,%u,%u,%u\n",
                x, y, r, g, b, pixel[0], pixel[1], pixel[2], pixel[3]);
        abort();
    }
}

static void emit_quad(void (*vertex)(GLfloat, GLfloat, GLfloat), GLfloat x0, GLfloat y0, GLfloat x1,
                      GLfloat y1) {
    vertex(x0, y0, 0);
    vertex(x1, y0, 0);
    vertex(x1, y1, 0);
    vertex(x0, y1, 0);
}

static void expect_upload(GLsizeiptr size) {
    if (writes != 1 || bytes != size) {
        fprintf(stderr, "expected one upload of %td bytes and got %u uploads of %td bytes\n", size,
                writes, bytes);
        abort();
    }

    writes = 0;
    bytes = 0;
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
    const EGLint size_attrs[] = {EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE};
    EGLSurface surface = eglCreatePbufferSurface(display, config, size_attrs);
    assert(context != EGL_NO_CONTEXT && surface != EGL_NO_SURFACE);
    assert(eglMakeCurrent(display, surface, surface, context) &&
           bambooLegacyGlBind(context, resolve));

    LOAD(void, glBegin, (GLenum));
    LOAD(void, glEnd, (void));
    LOAD(void, glVertex3f, (GLfloat, GLfloat, GLfloat));
    LOAD(void, glColor4f, (GLfloat, GLfloat, GLfloat, GLfloat));
    LOAD(void, glTexCoord2f, (GLfloat, GLfloat));
    LOAD(void, glShadeModel, (GLenum));
    LOAD(void, glEnable, (GLenum));
    LOAD(void, glDisable, (GLenum));
    LOAD(GLenum, glGetError, (void));

    glViewport(0, 0, 16, 16);
    glClearColor(0, 0, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);

    glBegin(GL_QUADS);
    glColor4f(1, 0, 0, 1);
    glVertex3f(-1, -1, 0);
    glColor4f(0, 0, 1, 1);
    glColor4f(1, 0, 0, 1);
    glVertex3f(1, -1, 0);
    glVertex3f(1, 1, 0);
    glVertex3f(-1, 1, 0);
    glColor4f(0, 1, 0, 1);
    glEnd();
    expect_upload(4 * 3 * sizeof(GLfloat));
    expect_pixel(8, 8, 255, 0, 0);

    glBegin(GL_QUADS);
    emit_quad(glVertex3f, -1, -1, 1, 1);
    glEnd();
    expect_upload(4 * 3 * sizeof(GLfloat));
    expect_pixel(8, 8, 0, 255, 0);

    glShadeModel(GL_FLAT);
    glBegin(GL_QUADS);
    glVertex3f(-1, -1, 0);
    glVertex3f(1, -1, 0);
    glVertex3f(1, 1, 0);
    glColor4f(0, 0, 1, 1);
    glVertex3f(-1, 1, 0);
    glEnd();
    expect_upload(4 * (3 + 4) * sizeof(GLfloat));
    expect_pixel(4, 4, 0, 0, 255);
    expect_pixel(12, 12, 0, 0, 255);

    GLuint texture;
    glGenTextures(1, &texture);
    glBindTexture(GL_TEXTURE_2D, texture);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    const GLubyte texels[] = {255, 0, 0, 255, 0, 255, 0, 255};
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 2, 1, 0, GL_RGBA, GL_UNSIGNED_BYTE, texels);
    glEnable(GL_TEXTURE_2D);
    glShadeModel(GL_SMOOTH);
    glClear(GL_COLOR_BUFFER_BIT);
    glColor4f(1, 1, 1, 1);
    glTexCoord2f(.25f, .5f);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, -1, -1, 0, 0);
    glTexCoord2f(.75f, .5f);
    emit_quad(glVertex3f, 0, -1, 1, 0);
    glColor4f(.5f, .5f, .5f, 1);
    emit_quad(glVertex3f, -1, 0, 0, 1);
    glEnd();
    expect_upload(12 * (3 + 2 + 4) * sizeof(GLfloat));
    expect_pixel(4, 4, 255, 0, 0);
    expect_pixel(12, 4, 0, 255, 0);
    expect_pixel(4, 12, 0, 128, 0);
    expect_pixel(12, 12, 0, 0, 0);

    glDisable(GL_TEXTURE_2D);
    glColor4f(0, 1, 0, 1);
    glBegin(GL_QUADS);
    emit_quad(glVertex3f, -1, -1, 1, 1);
    glEnd();
    expect_upload(4 * 3 * sizeof(GLfloat));
    expect_pixel(12, 12, 0, 255, 0);
    assert(glGetError() == GL_NO_ERROR);

    bambooLegacyGlDestroy(context);
    eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroySurface(display, surface);
    eglDestroyContext(display, context);
    eglTerminate(display);
    puts("Legacy immediate positions, constant attributes, packed format growth and "
         "flat quad pixels passed");
}
