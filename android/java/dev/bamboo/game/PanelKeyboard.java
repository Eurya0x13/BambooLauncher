package dev.bamboo.game;

/** GPUI reads the attachment token before posting. Only the UI thread changes ownership. */
final class PanelKeyboard {
    private volatile Object attachment;
    private long lastSession;
    private Runnable release;

    void attach() {
        if (attachment == null) attachment = new Object();
    }

    Object token() {
        return attachment;
    }

    boolean owned() {
        return release != null;
    }

    boolean show(Object token, long session, Runnable hide) {
        if (token == null || token != attachment || session <= lastSession) return false;

        lastSession = session;
        release = hide;
        return true;
    }

    boolean hide(Object token, long session) {
        if (token == null || token != attachment || session < lastSession) return false;

        lastSession = session;
        boolean active = owned();
        release = null;
        return active;
    }

    void detach() {
        attachment = null;
        Runnable hide = release;
        release = null;
        if (hide != null) hide.run();
    }
}
