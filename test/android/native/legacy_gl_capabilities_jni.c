#include <EGL/egl.h>
#include <GL/gl.h>
#include <assert.h>
#include <jni.h>
#include <stdint.h>
#include <string.h>
#include "compat.h"

// JNI adapters for the few LWJGL operations used by the desktop test.
static EGLDisplay display;
static EGLContext context;
static EGLSurface surface;
static bool reject_draw;
static jint draws;
static bool gpu_query_ready = true;
static bool gpu_query_active;
static GLuint gpu_query_id;
static jint gpu_begins;
static jint gpu_ends;
static jint gpu_polls;
static jint gpu_reads;

static void count_draw_arrays(GLenum mode, GLint first, GLsizei count) {
    draws++;
    glDrawArrays(mode, first, count);
}

static void count_draw_elements(GLenum mode, GLsizei count, GLenum type, const void *indices) {
    draws++;
    glDrawElements(mode, count, type, indices);
}

static BambooLegacyGlProc resolve(const char *name) {
    if (strcmp(name, "glDrawArrays") == 0) return (BambooLegacyGlProc)count_draw_arrays;
    if (strcmp(name, "glDrawElements") == 0) return (BambooLegacyGlProc)count_draw_elements;
    return (BambooLegacyGlProc)eglGetProcAddress(name);
}

JNIEXPORT jint JNICALL Java_org_lwjgl_DefaultSysImplementation_getJNIVersion(JNIEnv *env,
                                                                             jobject self) {
    return 19;
}

JNIEXPORT jint JNICALL Java_org_lwjgl_DefaultSysImplementation_getPointerSize(JNIEnv *env,
                                                                              jobject self) {
    return sizeof(void *);
}

JNIEXPORT void JNICALL Java_org_lwjgl_DefaultSysImplementation_setDebug(JNIEnv *env, jobject self,
                                                                        jboolean debug) {}

JNIEXPORT jlong JNICALL Java_org_lwjgl_BufferUtils_getBufferAddress(JNIEnv *env, jclass type,
                                                                    jobject buffer) {
    return (jlong)(intptr_t)(*env)->GetDirectBufferAddress(env, buffer);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GLContext_nLoadOpenGLLibrary(JNIEnv *env,
                                                                          jclass type) {
    display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    assert(display != EGL_NO_DISPLAY && eglInitialize(display, NULL, NULL));
    assert(eglBindAPI(EGL_OPENGL_API));
    const EGLint formats[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE,
        EGL_OPENGL_BIT, EGL_NONE};
    EGLConfig format;
    EGLint count;

    assert(eglChooseConfig(display, formats, &format, 1, &count) && count == 1);
    const EGLint attrs[] = {
        EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 3,
        EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT, EGL_NONE,
    };
    context = eglCreateContext(display, format, EGL_NO_CONTEXT, attrs);
    const EGLint size[] = {EGL_WIDTH, 4, EGL_HEIGHT, 4, EGL_NONE};
    surface = eglCreatePbufferSurface(display, format, size);
    assert(context != EGL_NO_CONTEXT && surface != EGL_NO_SURFACE);
    assert(eglMakeCurrent(display, surface, surface, context));
    assert(bambooLegacyGlBind(context, resolve));
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GLContext_nUnloadOpenGLLibrary(JNIEnv *env,
                                                                            jclass type) {
    bambooLegacyGlDestroy(context);
    eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroySurface(display, surface);
    eglDestroyContext(display, context);
    eglTerminate(display);
}

JNIEXPORT jlong JNICALL Java_org_lwjgl_opengl_GLContext_ngetFunctionAddress(JNIEnv *env,
                                                                            jclass type,
                                                                            jlong text) {
    const char *name = (const char *)(intptr_t)text;
    if (reject_draw && strcmp(name, "glDrawArrays") == 0) return 0;
    return (jlong)(intptr_t)bambooLegacyGlGetProcAddress(name);
}

JNIEXPORT jstring JNICALL Java_org_lwjgl_opengl_GL11_nglGetString(JNIEnv *env, jclass type,
                                                                  jint pname, jlong address) {
    const GLubyte *(*get_string)(GLenum) = (void *)(intptr_t)address;
    return (*env)->NewStringUTF(env, (const char *)get_string(pname));
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglGetIntegerv(JNIEnv *env, jclass type,
                                                                 jint pname, jlong buffer,
                                                                 jlong address) {
    void (*get_integer)(GLenum, GLint *) = (void *)(intptr_t)address;
    get_integer(pname, (GLint *)(intptr_t)buffer);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglTranslatef(JNIEnv *env, jclass type, jfloat x,
                                                                jfloat y, jfloat z, jlong address) {
    void (*translate)(GLfloat, GLfloat, GLfloat) = (void *)(intptr_t)address;
    translate(x, y, z);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglGetFloatv(JNIEnv *env, jclass type, jint pname,
                                                             jlong buffer, jlong address) {
    void (*get_float)(GLenum, GLfloat *) = (void *)(intptr_t)address;
    get_float(pname, (GLfloat *)(intptr_t)buffer);
}

JNIEXPORT void JNICALL Java_LegacyGlCapabilitiesTest_rejectDrawArrays(JNIEnv *env, jclass type) {
    reject_draw = true;
}

// Control timer readiness independently of Mesa's execution time.
JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL15_nglGetQueryiv(JNIEnv *env, jclass type,
                                                                jint target, jint pname,
                                                                jlong value, jlong address) {
    assert(address && target == GL_TIME_ELAPSED && pname == GL_QUERY_COUNTER_BITS);
    *(GLint *)(intptr_t)value = 64;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL15_nglGenQueries(JNIEnv *env, jclass type,
                                                                jint count, jlong ids,
                                                                jlong address) {
    assert(address && count == 1 && !gpu_query_active);
    *(GLuint *)(intptr_t)ids = ++gpu_query_id;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL15_nglBeginQuery(JNIEnv *env, jclass type,
                                                              jint target, jint id, jlong address) {
    assert(address && target == GL_TIME_ELAPSED && (GLuint)id == gpu_query_id && !gpu_query_active);
    gpu_query_active = true;
    gpu_begins++;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL15_nglEndQuery(JNIEnv *env, jclass type, jint target,
                                                              jlong address) {
    assert(address && target == GL_TIME_ELAPSED && gpu_query_active);
    gpu_query_active = false;
    gpu_ends++;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL15_nglGetQueryObjectiv(JNIEnv *env, jclass type,
                                                                      jint id, jint pname,
                                                                      jlong value, jlong address) {
    assert(address && (GLuint)id == gpu_query_id && pname == GL_QUERY_RESULT_AVAILABLE &&
           !gpu_query_active);
    *(GLint *)(intptr_t)value = gpu_query_ready;
    gpu_polls++;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL33_nglGetQueryObjectui64v(
        JNIEnv *env, jclass type, jint id, jint pname, jlong value, jlong address) {
    assert(address && (GLuint)id == gpu_query_id && pname == GL_QUERY_RESULT_NO_WAIT &&
           gpu_query_ready);
    *(GLuint64 *)(intptr_t)value = 8000000; // 8 ms
    gpu_reads++;
}

JNIEXPORT void JNICALL Java_LegacyGlCapabilitiesTest_setGpuQueryReady(JNIEnv *env, jclass type,
                                                                      jboolean ready) {
    gpu_query_ready = ready;
}

JNIEXPORT jintArray JNICALL Java_LegacyGlCapabilitiesTest_gpuQueryCalls(JNIEnv *env, jclass type) {
    jint counts[] = {(jint)gpu_query_id, gpu_begins, gpu_ends, gpu_polls, gpu_reads};
    jintArray array = (*env)->NewIntArray(env, 5);
    if (array) (*env)->SetIntArrayRegion(env, array, 0, 5, counts);

    return array;
}

JNIEXPORT jlong JNICALL Java_org_lwjgl_opengl_BambooWindow_getProcessCpuTime(JNIEnv *env,
                                                                             jclass type) {
    return 0;
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglBegin(JNIEnv *env, jclass type, jint mode,
                                                           jlong address) {
    void (*begin)(GLenum) = (void *)(intptr_t)address;
    begin(mode);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglEnd(JNIEnv *env, jclass type, jlong address) {
    void (*end)(void) = (void *)(intptr_t)address;
    end();
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglTexCoord2f(JNIEnv *env, jclass type,
                                                               jfloat u, jfloat v, jlong address) {
    void (*tex_coord)(GLfloat, GLfloat) = (void *)(intptr_t)address;
    tex_coord(u, v);
}

JNIEXPORT void JNICALL Java_org_lwjgl_opengl_GL11_nglVertex3f(JNIEnv *env, jclass type, jfloat x,
                                                              jfloat y, jfloat z, jlong address) {
    void (*vertex)(GLfloat, GLfloat, GLfloat) = (void *)(intptr_t)address;
    vertex(x, y, z);
}

JNIEXPORT void JNICALL Java_LegacyGlCapabilitiesTest_prepareText(JNIEnv *env, jclass type) {
    void (*identity)(void) = (void *)bambooLegacyGlGetProcAddress("glLoadIdentity");
    void (*bind_texture)(GLenum, GLuint) = (void *)bambooLegacyGlGetProcAddress("glBindTexture");
    void (*enable)(GLenum) = (void *)bambooLegacyGlGetProcAddress("glEnable");
    const GLubyte texels[] = {255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255};
    GLuint texture;

    glGenTextures(1, &texture);
    bind_texture(GL_TEXTURE_2D, texture);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 2, 2, 0, GL_RGBA, GL_UNSIGNED_BYTE, texels);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    identity();
    enable(GL_TEXTURE_2D);
    glViewport(0, 0, 4, 4);
}

JNIEXPORT void JNICALL Java_LegacyGlCapabilitiesTest_clearText(JNIEnv *env, jclass type) {
    draws = 0;
    glClearColor(0, 0, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);
}

JNIEXPORT jintArray JNICALL Java_LegacyGlCapabilitiesTest_readText(JNIEnv *env, jclass type) {
    jint output[17] = {draws};
    glReadPixels(0, 0, 4, 4, GL_RGBA, GL_UNSIGNED_BYTE, output + 1);
    jintArray result = (*env)->NewIntArray(env, 17);
    if (result) (*env)->SetIntArrayRegion(env, result, 0, 17, output);

    return result;
}
