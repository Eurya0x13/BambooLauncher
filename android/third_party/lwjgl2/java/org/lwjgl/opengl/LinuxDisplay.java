package org.lwjgl.opengl;

import java.awt.Canvas;
import java.nio.ByteBuffer;
import java.nio.FloatBuffer;
import java.nio.IntBuffer;
import org.lwjgl.LWJGLException;

/** Display delegate selected by stock LWJGL 2 in the Android game's JVM. */
final class LinuxDisplay implements DisplayImplementation {
    private final BambooInput input = new BambooInput();
    private DisplayPeer peer;
    private int width;
    private int height;
    private boolean resized;

    static final class DisplayPeer extends PeerInfo {
        long window;
        boolean ownsContext;

        DisplayPeer() {
            super(ByteBuffer.allocateDirect(1));
        }

        @Override protected void doLockAndInitHandle() {}
        @Override protected void doUnlock() {}
    }

    @Override
    public DisplayMode init() {
        measureWindow();
        return desktopMode(new DisplayMode(width, height, 24, 0));
    }

    @Override
    public PeerInfo createPeerInfo(PixelFormat format, ContextAttribs attributes) {
        return new DisplayPeer();
    }

    @Override
    public void createWindow(DrawableLWJGL drawable, DisplayMode requested, Canvas parent, int x, int y)
            throws LWJGLException {
        if (parent != null || !(drawable instanceof DrawableGL)) {
            throw new LWJGLException("Bamboo LWJGL 2 requires a top-level OpenGL window");
        }
        DisplayPeer requestedPeer = (DisplayPeer) ((DrawableGL) drawable).peer_info;
        if (requestedPeer.window == 0) {
            requestedPeer.window = BambooWindow.createWindow(requested.getWidth(), requested.getHeight());
            if (requestedPeer.window == 0) throw new LWJGLException("Could not create the Bamboo game window");
        }
        peer = requestedPeer;
        BambooWindow.setDisplay(this, input);
        measureWindow();
        resized = true;
    }

    @Override
    public void destroyWindow() {
        BambooWindow.setDisplay(null, null);
        if (peer != null && !peer.ownsContext) {
            BambooWindow.destroyWindow(peer.window);
            peer.window = 0;
        }
        peer = null;
    }

    @Override
    public void update() {
        BambooWindow.pollEvents(window());
    }

    private void measureWindow() {
        int[] size = BambooWindow.getWindowSize();
        resize(size[0], size[1]);
    }

    void resize(int width, int height) {
        if (width <= 0 || height <= 0 || (width == this.width && height == this.height)) return;
        this.width = width;
        this.height = height;
        input.setHeight(height);
        resized = true;
    }

    @Override
    public boolean wasResized() {
        boolean changed = resized;
        resized = false;
        return changed;
    }

    private long window() {
        return peer == null ? 0 : peer.window;
    }

    @Override
    public void grabMouse(boolean grab) {
        input.setGrabbed(grab);
        BambooWindow.grabMouse(window(), grab);
    }

    @Override
    public void setCursorPosition(int x, int y) {
        input.resetCursor();
        BambooWindow.setCursorPosition(window(), x, y);
    }

    @Override public boolean isCloseRequested() { return BambooWindow.shouldClose(window()); }
    @Override public boolean isActive() { return BambooWindow.isActive(window()); }
    @Override public boolean isVisible() { return window() != 0; }
    @Override public boolean isInsideWindow() { return isActive(); }
    @Override public int getWidth() { return width; }
    @Override public int getHeight() { return height; }
    @Override public int getX() { return 0; }
    @Override public int getY() { return 0; }
    @Override public float getPixelScaleFactor() { return 1f; }
    @Override
    public DisplayMode[] getAvailableDisplayModes() {
        int[] packed = BambooWindow.getDisplayModes(false);
        DisplayMode[] modes = new DisplayMode[packed.length / 3];
        for (int i = 0; i < modes.length; i++) {
            modes[i] = unpackDisplayMode(packed, i * 3);
        }
        return modes;
    }

    static DisplayMode desktopMode(DisplayMode initialMode) {
        int[] packed = BambooWindow.getDisplayModes(true);
        if (packed.length > 0) {
            return unpackDisplayMode(packed, 0);
        }
        return new DisplayMode(initialMode.getWidth(), initialMode.getHeight(), 24, 0);
    }

    private static DisplayMode unpackDisplayMode(int[] packed, int offset) {
        int refreshHz = Math.round(packed[offset + 2] / 1000f);
        return new DisplayMode(packed[offset], packed[offset + 1], 24, refreshHz);
    }

    @Override public void switchDisplayMode(DisplayMode requested) {}
    @Override public void resetDisplayMode() {}
    @Override public void setTitle(String title) {}
    @Override public void setResizable(boolean resizable) {}
    @Override public void reshape(int x, int y, int width, int height) {}
    @Override public boolean isDirty() { return false; }
    @Override public int setIcon(ByteBuffer[] icons) { return 0; }
    @Override public String getAdapter() { return null; }
    @Override public String getVersion() { return null; }
    @Override public int getGammaRampLength() { return 0; }

    @Override
    public void setGammaRamp(FloatBuffer ramp) throws LWJGLException {
        throw new LWJGLException("Bamboo does not change the Android display gamma");
    }

    @Override public int getPbufferCapabilities() { return 0; }
    @Override public boolean isBufferLost(PeerInfo handle) { throw pbufferUnavailable(); }
    @Override public void setPbufferAttrib(PeerInfo handle, int name, int value) { throw pbufferUnavailable(); }
    @Override public void bindTexImageToPbuffer(PeerInfo handle, int buffer) { throw pbufferUnavailable(); }
    @Override public void releaseTexImageFromPbuffer(PeerInfo handle, int buffer) { throw pbufferUnavailable(); }

    @Override
    public PeerInfo createPbuffer(int width, int height, PixelFormat format, ContextAttribs attributes,
            IntBuffer capabilities, IntBuffer bufferAttributes) {
        throw pbufferUnavailable();
    }

    private static UnsupportedOperationException pbufferUnavailable() {
        return new UnsupportedOperationException("Bamboo does not provide LWJGL 2 pbuffers");
    }

    @Override public boolean hasWheel() { return true; }
    @Override public int getButtonCount() { return BambooInput.BUTTON_COUNT; }
    @Override public void createMouse() { input.clearMouse(); }
    @Override public void destroyMouse() { input.clearMouse(); }
    @Override public void pollMouse(IntBuffer coordinates, ByteBuffer buttons) { input.pollMouse(coordinates, buttons); }
    @Override public void readMouse(ByteBuffer events) { input.readMouse(events); }
    @Override public void createKeyboard() { input.clearKeyboard(); }
    @Override public void destroyKeyboard() { input.clearKeyboard(); }
    @Override public void pollKeyboard(ByteBuffer keys) { input.pollKeyboard(keys); }
    @Override public void readKeyboard(ByteBuffer events) { input.readKeyboard(events); }
    @Override public int getNativeCursorCapabilities() { return 0; }
    @Override public int getMinCursorSize() { return 0; }
    @Override public int getMaxCursorSize() { return 0; }
    @Override public void destroyCursor(Object cursor) {}

    @Override
    public void setNativeCursor(Object cursor) throws LWJGLException {
        if (cursor != null) throw new LWJGLException("Bamboo does not provide custom native cursors");
    }

    @Override
    public Object createCursor(int width, int height, int x, int y, int count, IntBuffer images,
            IntBuffer delays) throws LWJGLException {
        throw new LWJGLException("Bamboo does not provide custom native cursors");
    }
}
