#ifndef BAMBOO_TEST_GLFW_H
#define BAMBOO_TEST_GLFW_H
typedef struct GLFWwindow GLFWwindow;
#define GLFW_KEY_T 84
#define GLFW_KEY_LEFT 263
#define GLFW_KEY_LEFT_SHIFT 340
#define GLFW_KEY_LEFT_CONTROL 341
#define GLFW_KEY_LAST 348
#define GLFW_MOUSE_BUTTON_LAST 7
#define GLFW_MOD_SHIFT 1
#define GLFW_MOD_CONTROL 2
#define GLFW_FOCUSED 0x00020001
GLFWwindow *glfwGetCurrentContext(void);
int glfwWindowShouldClose(GLFWwindow *window);
int glfwGetWindowAttrib(GLFWwindow *window, int attribute);
void glfwWaitEventsTimeout(double seconds);
#endif
