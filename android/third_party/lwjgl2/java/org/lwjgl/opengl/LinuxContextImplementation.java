package org.lwjgl.opengl;

import java.nio.ByteBuffer;
import java.nio.IntBuffer;
import org.lwjgl.LWJGLException;

/** ContextGL delegate selected by stock LWJGL 2 on Linux-based hosts. */
final class LinuxContextImplementation implements ContextImplementation {
    private final ThreadLocal<Long> currentWindow = new ThreadLocal<>();

    @Override
    public ByteBuffer create(PeerInfo info, IntBuffer attributes, ByteBuffer shared)
            throws LWJGLException {
        LinuxDisplay.DisplayPeer peer = (LinuxDisplay.DisplayPeer) info;
        if (shared != null || attributes != null || peer.ownsContext || peer.window == 0) {
            throw new LWJGLException("Bamboo LWJGL 2 requires a single default window context");
        }
        ByteBuffer handle = ByteBuffer.allocateDirect(Long.BYTES);
        handle.putLong(0, peer.window);
        peer.ownsContext = true;
        return handle;
    }

    @Override
    public void makeCurrent(PeerInfo info, ByteBuffer handle) throws LWJGLException {
        long window = handle.getLong(0);
        BambooWindow.makeCurrent(window);
        if (!BambooWindow.isCurrent(window)) throw new LWJGLException("Could not bind the Bamboo game context");
        currentWindow.set(window);
    }

    @Override
    public boolean isCurrent(ByteBuffer handle) {
        return BambooWindow.isCurrent(handle.getLong(0));
    }

    @Override
    public void releaseCurrentContext() throws LWJGLException {
        BambooWindow.makeCurrent(0);
        currentWindow.remove();
    }

    @Override
    public void swapBuffers() throws LWJGLException {
        Long window = currentWindow.get();
        if (window == null) throw new LWJGLException("No Bamboo context is current");
        BambooWindow.swapBuffers(window);
    }

    @Override
    public void setSwapInterval(int interval) {
        BambooWindow.setSwapInterval(interval);
    }

    @Override
    public void destroy(PeerInfo info, ByteBuffer handle) {
        ((LinuxDisplay.DisplayPeer) info).ownsContext = false;
    }

    @Override public void releaseDrawable(ByteBuffer handle) {}
    @Override public void update(ByteBuffer handle) {}
}
