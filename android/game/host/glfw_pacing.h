#ifndef BAMBOO_GLFW_PACING_H
#define BAMBOO_GLFW_PACING_H
#include <GLFW/glfw3.h>
#ifdef __cplusplus
extern "C" {
#endif
// Offer just the next frame, then query immediately after glfwSwapBuffers.
// True means Swappy took ownership of the wait, including a failed swap.
// The host handles submission errors separately. False leaves the client
// responsible for its own absolute frame deadline.
GLFWAPI void bambooGlfwOfferFramePacing(GLFWwindow *window, unsigned target_millihz);
GLFWAPI int bambooGlfwFrameWasPaced(GLFWwindow *window);
#ifdef __cplusplus
}
#endif
#endif
