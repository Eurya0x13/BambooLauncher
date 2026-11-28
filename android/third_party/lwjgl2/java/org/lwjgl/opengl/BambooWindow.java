package org.lwjgl.opengl;

import org.lwjgl.LWJGLException;

/** The window operations backed by the Android game host. */
final class BambooWindow {
    private static LinuxDisplay display;
    private static BambooInput input;

    private BambooWindow() {}

    static native int[] getWindowSize();
    static native int[] getDisplayModes(boolean currentOnly);
    static native long getProcessCpuTime();
    static native long createWindow(int width, int height) throws LWJGLException;
    static native void destroyWindow(long window);
    static native void pollEvents(long window);
    static native boolean shouldClose(long window);
    static native boolean isActive(long window);
    static native void grabMouse(long window, boolean grab);
    static native void setCursorPosition(long window, int x, int y);
    static native void makeCurrent(long window) throws LWJGLException;
    static native boolean isCurrent(long window);
    static native void swapBuffers(long window) throws LWJGLException;
    static native void setSwapInterval(int interval);

    static void setDisplay(LinuxDisplay target, BambooInput targetInput) {
        display = target;
        input = targetInput;
    }

    private static void onWindowSize(int width, int height) {
        if (display != null) display.resize(width, height);
    }

    private static void onCursor(double x, double y, long nanos) {
        if (input != null) input.cursor(x, y, nanos);
    }

    private static void onMouseButton(int button, boolean pressed, long nanos) {
        if (input != null) input.button(button, pressed, nanos);
    }

    private static void onScroll(double y, long nanos) {
        if (input != null) input.scroll(y, nanos);
    }

    private static void onKey(int key, boolean pressed, boolean repeat, long nanos) {
        if (input != null) input.key(key, pressed, repeat, nanos);
    }

    private static void onChar(int codePoint, long nanos) {
        if (input != null) input.character(codePoint, nanos);
    }
}
