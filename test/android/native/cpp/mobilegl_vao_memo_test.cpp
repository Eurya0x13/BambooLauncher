#include <EGL/egl.h>
#include <GLES3/gl3.h>

#include <array>
#include <cstdio>
#include <cstdlib>

namespace {
constexpr std::size_t vao_count = 640;
using Pixel = std::array<GLubyte, 4>;
constexpr Pixel red{255, 0, 0, 255};
constexpr Pixel green{0, 255, 0, 255};

void check(bool ok, const char* operation) {
    if (!ok) {
        std::fprintf(stderr, "%s failed (GL %#x, EGL %#x)\n", operation, glGetError(),
                     eglGetError());
        std::exit(EXIT_FAILURE);
    }
}

GLuint compile(GLenum type, const char* source) {
    const GLuint shader = glCreateShader(type);
    glShaderSource(shader, 1, &source, nullptr);
    glCompileShader(shader);
    GLint compiled = 0;
    glGetShaderiv(shader, GL_COMPILE_STATUS, &compiled);

    if (!compiled) {
        char log[2048]{};
        glGetShaderInfoLog(shader, sizeof(log), nullptr, log);
        std::fprintf(stderr, "%s\n", log);
    }

    check(compiled == GL_TRUE, "glCompileShader");

    return shader;
}

GLuint use_program() {
    const GLuint vs = compile(GL_VERTEX_SHADER, R"glsl(#version 330 core
layout(location = 0) in vec2 position;
layout(location = 1) in vec3 color;
out vec3 vertexColor;
void main() {
    gl_Position = vec4(position, 0, 1);
    vertexColor = color;
}
)glsl");
    const GLuint fs = compile(GL_FRAGMENT_SHADER, R"glsl(#version 330 core
in vec3 vertexColor;
out vec4 pixelColor;
void main() {
    pixelColor = vec4(vertexColor, 1);
}
)glsl");
    const GLuint program = glCreateProgram();

    glAttachShader(program, vs);
    glAttachShader(program, fs);
    glLinkProgram(program);
    GLint linked = 0;
    glGetProgramiv(program, GL_LINK_STATUS, &linked);
    check(linked == GL_TRUE, "glLinkProgram");
    glUseProgram(program);
    glDeleteShader(vs);
    glDeleteShader(fs);

    return program;
}

void configure_array(GLuint vao, GLuint vbo, GLuint ebo) {
    glBindVertexArray(vao);
    glBindBuffer(GL_ARRAY_BUFFER, vbo);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, ebo);
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 5 * sizeof(GLfloat), nullptr);
    glVertexAttribPointer(1, 3, GL_FLOAT, GL_FALSE, 5 * sizeof(GLfloat),
                          reinterpret_cast<const void*>(2 * sizeof(GLfloat)));
    glEnableVertexAttribArray(0);
    glEnableVertexAttribArray(1);
}

void expect_color(GLuint vao, const Pixel& want) {
    glBindVertexArray(vao);
    glClearColor(0, 0, 0, 0);
    glClear(GL_COLOR_BUFFER_BIT);
    glDrawElements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, nullptr);
    Pixel actual{};
    glReadPixels(1, 1, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, actual.data());

    if (actual != want) {
        std::fprintf(stderr, "VAO %u produced %u %u %u %u, expected %u %u %u %u\n", vao, actual[0],
                     actual[1], actual[2], actual[3], want[0], want[1], want[2], want[3]);
    }

    check(actual == want && glGetError() == GL_NO_ERROR, "VAO pixel readback");
}

void run_draws(bool reverse_colors) {
    glViewport(0, 0, 4, 4);
    const GLuint program = use_program();
    constexpr std::array<GLfloat, 15> red_vertices{-1, -1, 1, 0, 0, 3, -1, 1, 0, 0, -1, 3, 1, 0, 0};
    constexpr std::array<GLfloat, 15> green_vertices{-1, -1, 0, 1, 0, 3, -1, 0, 1, 0, -1, 3, 0, 1,
        0};
    constexpr std::array<GLushort, 3> indices{0, 1, 2};
    const std::array vertices{red_vertices, green_vertices};
    const std::array colors{red, green};
    std::array<GLuint, 2> vertex_buffers{};

    glGenBuffers(vertex_buffers.size(), vertex_buffers.data());
    GLuint index_buffer = 0;
    glGenBuffers(1, &index_buffer);
    glBindBuffer(GL_ARRAY_BUFFER, index_buffer);
    glBufferData(GL_ARRAY_BUFFER, sizeof(indices), indices.data(), GL_STATIC_DRAW);

    for (std::size_t i = 0; i < vertex_buffers.size(); ++i) {
        glBindBuffer(GL_ARRAY_BUFFER, vertex_buffers[i]);
        glBufferData(GL_ARRAY_BUFFER, sizeof(vertices[i]), vertices[i].data(), GL_STATIC_DRAW);
    }

    std::array<GLuint, vao_count> arrays{};
    glGenVertexArrays(arrays.size(), arrays.data());

    for (std::size_t i = 0; i < arrays.size(); ++i) {
        const auto index = (i + reverse_colors) % colors.size();
        configure_array(arrays[i], vertex_buffers[index], index_buffer);
        expect_color(arrays[i], colors[index]);
    }

    const auto red_array = reverse_colors ? 1 : 0;
    expect_color(arrays[red_array], red);
    glBindBuffer(GL_ARRAY_BUFFER, vertex_buffers[0]);
    glBufferSubData(GL_ARRAY_BUFFER, 0, sizeof(green_vertices), green_vertices.data());
    expect_color(arrays[red_array], green);
    glBufferSubData(GL_ARRAY_BUFFER, 0, sizeof(red_vertices), red_vertices.data());
    expect_color(arrays[red_array], red);

    // Deletion can move entries for other arrays. Reuse the names with the opposite buffers.
    for (std::size_t i = 0; i < arrays.size(); i += 3) {
        glDeleteVertexArrays(1, &arrays[i]);
        glGenVertexArrays(1, &arrays[i]);
        configure_array(arrays[i], vertex_buffers[(i + reverse_colors + 1) % colors.size()],
                        index_buffer);
    }

    for (std::size_t i = arrays.size(); i-- > 0;) {
        const auto index = (i + reverse_colors + (i % 3 == 0)) % colors.size();
        expect_color(arrays[i], colors[index]);
    }

    glDeleteVertexArrays(arrays.size(), arrays.data());
    glDeleteBuffers(vertex_buffers.size(), vertex_buffers.data());
    glDeleteBuffers(1, &index_buffer);
    glDeleteProgram(program);
}
} // namespace

int main() {
    EGLDisplay display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    check(display != EGL_NO_DISPLAY && eglInitialize(display, nullptr, nullptr), "eglInitialize");
    check(eglBindAPI(EGL_OPENGL_API), "eglBindAPI");
    constexpr std::array<EGLint, 13> config_attributes{
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_RED_SIZE, 8,
        EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8, EGL_NONE};
    EGLConfig config{};
    EGLint count = 0;

    check(eglChooseConfig(display, config_attributes.data(), &config, 1, &count) && count > 0,
          "eglChooseConfig");
    constexpr EGLint surface_attributes[]{EGL_WIDTH, 4, EGL_HEIGHT, 4, EGL_NONE};
    EGLSurface surface = eglCreatePbufferSurface(display, config, surface_attributes);
    check(surface != EGL_NO_SURFACE, "eglCreatePbufferSurface");
    constexpr EGLint context_attributes[]{EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION,
        3, EGL_NONE};
    for (bool reverse_colors : {false, true}) {
        EGLContext context = eglCreateContext(display, config, EGL_NO_CONTEXT, context_attributes);
        check(context != EGL_NO_CONTEXT, "eglCreateContext");
        check(eglMakeCurrent(display, surface, surface, context), "eglMakeCurrent");
        run_draws(reverse_colors);
        check(eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT),
              "eglMakeCurrent without context");
        check(eglDestroyContext(display, context), "eglDestroyContext");
    }
    check(eglDestroySurface(display, surface), "eglDestroySurface");
    check(eglTerminate(display), "eglTerminate");
    std::puts("VAO memo growth, buffer edits, deletion, name reuse and context recreation passed");
}
