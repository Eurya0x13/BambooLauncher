package dev.bamboo.game;

import org.lwjgl.Version;
import org.lwjgl.glfw.GLFW;
import org.lwjgl.glfw.GLFWFramebufferSizeCallback;
import org.lwjgl.glfw.GLFWIMEStatusCallback;
import org.lwjgl.glfw.GLFWMouseButtonCallback;
import org.lwjgl.glfw.GLFWPreeditCallback;
import org.lwjgl.glfw.GLFWVidMode;
import org.lwjgl.glfw.GLFWWindowSizeCallback;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.Arrays;
import java.util.StringJoiner;

public final class SurfaceProbe {
    private static native String draw(int color, boolean getVersion);

    private static void record(String value) throws Exception {
        Files.writeString(Path.of("surface-probe.log"), value + "\n",
                StandardOpenOption.CREATE, StandardOpenOption.APPEND);
    }

    private record MonitorMode(long monitor, int width, int height, int refreshRate) {
        static MonitorMode read() {
            long monitor = GLFW.glfwGetPrimaryMonitor();
            GLFWVidMode mode = monitor == 0 ? null : GLFW.glfwGetVideoMode(monitor);

            return mode == null ? new MonitorMode(monitor, 0, 0, 0)
                    : new MonitorMode(monitor, mode.width(), mode.height(), mode.refreshRate());
        }

        void recordModes(long window) throws Exception {
            StringJoiner supported = new StringJoiner(",", "[", "]");
            GLFWVidMode.Buffer modes = monitor == 0 ? null : GLFW.glfwGetVideoModes(monitor);

            if (modes != null) {
                for (int index = modes.position(); index < modes.limit(); index++) {
                    GLFWVidMode mode = modes.get(index);
                    supported.add(mode.width() + "x" + mode.height() + "@" + mode.refreshRate());
                }
            }

            int[] w = new int[1];
            int[] h = new int[1];
            GLFW.glfwGetWindowSize(window, w, h);
            String windowSize = w[0] + "x" + h[0];
            GLFW.glfwGetFramebufferSize(window, w, h);
            record("BAMBOO_GLFW_MODES current=" + width + "x" + height + "@" + refreshRate
                    + " supported=" + supported + " window=" + windowSize
                    + " framebuffer=" + w[0] + "x" + h[0]);
        }
    }

    private static void checkCompatibility(long window, int width, int height) {
        boolean[] resized = {false};
        int[] reportedSize = {0, 0, 0};
        GLFW.glfwPollEvents();
        try (GLFWFramebufferSizeCallback resize = GLFWFramebufferSizeCallback.create(
                (handle, w, h) -> resized[0] = true);
                GLFWWindowSizeCallback size = GLFWWindowSizeCallback.create((handle, w, h) -> {
                    reportedSize[0]++;
                    reportedSize[1] = w;
                    reportedSize[2] = h;
                });
                GLFWPreeditCallback preedit = GLFWPreeditCallback.create((handle, count, text,
                        blocks, sizes, focused, caret) -> {});
                GLFWIMEStatusCallback ime = GLFWIMEStatusCallback.create(handle -> {})) {
            GLFW.glfwSetFramebufferSizeCallback(window, resize);
            GLFW.glfwSetWindowSizeCallback(window, size);
            GLFW.glfwSetPreeditCallback(window, preedit);
            GLFW.glfwSetIMEStatusCallback(window, ime);

            try {
                GLFW.glfwSetWindowSizeLimits(window, GLFW.GLFW_DONT_CARE, GLFW.GLFW_DONT_CARE,
                        width * 2, height * 2);
                int[] actualWidth = new int[1];
                int[] actualHeight = new int[1];
                GLFW.glfwGetFramebufferSize(window, actualWidth, actualHeight);
                GLFW.glfwPollEvents();
                GLFW.glfwPollEvents();

                if (resized[0] || actualWidth[0] != width || actualHeight[0] != height ||
                        reportedSize[0] != 1 || reportedSize[1] != width ||
                        reportedSize[2] != height ||
                        GLFW.glfwGetInputMode(window, GLFW.GLFW_IME) != GLFW.GLFW_FALSE) {
                    throw new IllegalStateException("Unexpected Android GLFW surface or IME state");
                }
            } finally {
                GLFW.glfwSetFramebufferSizeCallback(window, null);
                GLFW.glfwSetWindowSizeCallback(window, null);
                GLFW.glfwSetPreeditCallback(window, null);
                GLFW.glfwSetIMEStatusCallback(window, null);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        System.load(args[0]);
        record("Java " + Runtime.version() + " - LWJGL " + Version.getVersion());
        GLFW.glfwSetErrorCallback((error,
                description) -> System.err.println("GLFW " + Integer.toHexString(error) + ": " +
                    org.lwjgl.system.MemoryUtil.memUTF8(description)));

        if (!GLFW.glfwInit()) {
            throw new IllegalStateException("Unable to initialize GLFW");
        }

        GLFW.glfwWindowHint(GLFW.GLFW_CLIENT_API, GLFW.GLFW_OPENGL_API);
        GLFW.glfwWindowHint(GLFW.GLFW_CONTEXT_VERSION_MAJOR, 3);
        GLFW.glfwWindowHint(GLFW.GLFW_CONTEXT_VERSION_MINOR, 2);
        GLFW.glfwWindowHint(GLFW.GLFW_OPENGL_PROFILE, GLFW.GLFW_OPENGL_CORE_PROFILE);
        long window = GLFW.glfwCreateWindow(800, 360, "Bamboo", 0, 0);
        if (window == 0) {
            throw new IllegalStateException("Unable to create the Android window");
        }

        GLFWMouseButtonCallback pointer = null;
        try {
            GLFW.glfwMakeContextCurrent(window);
            GLFW.glfwSwapInterval(1);
            int[] width = new int[1];
            int[] height = new int[1];
            GLFW.glfwGetFramebufferSize(window, width, height);

            if (width[0] < 1 || height[0] < 1) {
                throw new IllegalStateException("Framebuffer is unavailable");
            }

            checkCompatibility(window, width[0], height[0]);
            String version = draw(0x245B46, true);
            if (version == null) {
                throw new IllegalStateException("EGL context is unavailable");
            }

            record(version + " - framebuffer " + width[0] + " × " + height[0]);

            int[] touches = {0};
            int[] written = {0};
            pointer = GLFWMouseButtonCallback.create((handle, button, action, mods) -> {
                if (button == GLFW.GLFW_MOUSE_BUTTON_LEFT && action == GLFW.GLFW_PRESS) {
                    touches[0]++;
                }
            });
            GLFW.glfwSetMouseButtonCallback(window, pointer);
            long last = System.nanoTime();
            long nextModeCheck = last;
            MonitorMode lastMode = null;
            long[] samples = new long[120];
            int sample = 0;
            long frames = 0;

            while (!GLFW.glfwWindowShouldClose(window)) {
                draw(touches[0] % 2 == 0 ? 0x245B46 : 0x60792D, false);
                GLFW.glfwSwapBuffers(window);
                GLFW.glfwPollEvents();
                frames++;
                long now = System.nanoTime();
                if (now - nextModeCheck >= 0) {
                    nextModeCheck = now + 250_000_000L;
                    MonitorMode mode = MonitorMode.read();
                    if (!mode.equals(lastMode)) {
                        mode.recordModes(window);
                        lastMode = mode;
                    }
                }

                if (sample < samples.length) {
                    samples[sample++] = now - last;

                    if (sample == samples.length) {
                        Arrays.sort(samples);
                        record(String.format("Presented %d frames - median %.2f ms - p95 %.2f ms",
                                frames, samples[59] / 1e6, samples[113] / 1e6));
                    }
                }

                last = now;

                if (written[0] != touches[0]) {
                    record("Pointer press " + touches[0]);
                    written[0] = touches[0];
                }
            }
        } finally {
            if (pointer != null) {
                GLFW.glfwSetMouseButtonCallback(window, null);
                pointer.free();
            }

            GLFW.glfwDestroyWindow(window);
            GLFW.glfwTerminate();
            record("Window closed");
        }
    }
}
