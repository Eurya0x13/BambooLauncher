package dev.bamboo.game;

import android.view.animation.Interpolator;

// Keep native game overlays in step with design_system/spring.rs.
final class Motion {
    private Motion() {}

    static final Interpolator RESPONSE = Motion::response;
    static final Interpolator PHASE = Motion::phase;

    private static float response(float time) {
        float t = Math.max(0f, Math.min(1f, time));
        float x = 9.6f * t;
        float delta = (1f + x) * (float) Math.exp(-x);
        float u = Math.min(1f, (1f - t) * 4f);

        return 1f - delta * (u * u * (3f - 2f * u));
    }

    private static float phase(float time) {
        float t = Math.max(0f, Math.min(1f, time));
        float head = t * response(t * .5f);
        float tail = (1f - t) * response((1f - t) * .5f);

        return head / (head + tail);
    }
}
