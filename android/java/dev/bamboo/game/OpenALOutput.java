package dev.bamboo.game;

import android.content.Context;
import android.media.AudioManager;

/** Primary output hints for Oboe's OpenSL ES backend, before audio threads start. */
public final class OpenALOutput {
    private static boolean initialized;

    private OpenALOutput() {}

    public static synchronized void initialize(Context context) {
        if (initialized) return;

        AudioManager manager = context.getSystemService(AudioManager.class);
        if (manager != null) {
            setDefaults(positiveInt(manager.getProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE)),
                    positiveInt(manager.getProperty(
                            AudioManager.PROPERTY_OUTPUT_FRAMES_PER_BUFFER)));
        }

        initialized = true;
    }

    static int positiveInt(String property) {
        if (property == null) return 0;
        try {
            return Math.max(0, Integer.parseInt(property.trim()));
        } catch (NumberFormatException ignored) {
            return 0;
        }
    }

    private static native void setDefaults(int sampleRate, int framesPerBurst);
}
