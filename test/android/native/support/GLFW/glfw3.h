#ifndef BAMBOO_TEST_GLFW_H
#define BAMBOO_TEST_GLFW_H
typedef struct GLFWwindow GLFWwindow;
#define GLFW_FOCUSED 0x00020001
GLFWwindow *glfwGetCurrentContext(void);
int glfwWindowShouldClose(GLFWwindow *window);
int glfwGetWindowAttrib(GLFWwindow *window, int attribute);
void glfwWaitEventsTimeout(double seconds);
#endif
