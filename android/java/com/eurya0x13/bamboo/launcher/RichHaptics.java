package com.eurya0x13.bamboo.launcher;

import android.content.ContentResolver;
import android.content.Context;
import android.database.ContentObserver;
import android.media.AudioAttributes;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.VibrationAttributes;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.provider.Settings;
import android.view.View;

import static android.os.VibrationEffect.Composition.PRIMITIVE_CLICK;
import static android.os.VibrationEffect.Composition.PRIMITIVE_LOW_TICK;
import static android.os.VibrationEffect.Composition.PRIMITIVE_THUD;
import static android.os.VibrationEffect.Composition.PRIMITIVE_TICK;

/**
 * Hardware primitive haptics for launcher semantics 0..13 (IosLike and Rich).
 *
 * Uses VibrationEffect.Composition only when the HAL reports real short LRA primitive
 * durations (API 31+). On HALs that report 100 ms placeholders (e.g. OriginOS, ColorOS)
 * or lack composition support, slots stay null so LauncherActivity delegates to
 * View.performHapticFeedback, which OEM ROMs route directly to their tuned LRA tables
 * (e.g. OplusPrebakedSegment / TEXTURE_TICK) without raw OneShot or 108 ms EFFECT_TICK buzz.
 */
final class RichHaptics {
    static final int SEMANTIC_COUNT = 14;

    private static final int TICK_LIMIT_MS = 20;
    private static final int CLICK_LIMIT_MS = 28;
    private static final int THUD_LIMIT_MS = 40;
    private static final int REJECT_GAP_IOS_MS = 34;
    private static final int REJECT_GAP_RICH_MS = 36;

    private final Vibrator vibrator;
    private final VibrationEffect[] effects = new VibrationEffect[SEMANTIC_COUNT];
    private final ContentObserver settingObserver;
    private boolean observing;
    private boolean systemEnabled;

    RichHaptics(Context context) {
        Context app = context.getApplicationContext();
        vibrator = Build.VERSION.SDK_INT >= 31 ? Api31.defaultVibrator(app) : null;
        settingObserver = new ContentObserver(new Handler(Looper.getMainLooper())) {
            @Override
            public void onChange(boolean selfChange) {
                refreshSystemEnabled(app);
            }
        };
        refreshSystemEnabled(app);

        if (vibrator == null || !vibrator.hasVibrator() || Build.VERSION.SDK_INT < 31) {
            return;
        }

        int[] primitives = Api31.usablePrimitives(vibrator);
        int click = primitives[0];
        int tick = primitives[1];
        int thud = primitives[2];
        int lowTick = primitives[3];

        // IosLike ("轻柔"): restrained, crisp micro-detents and clean discrete snaps.
        effects[0] = single(tick, 0.42f);
        effects[1] = single(tick, 0.45f);
        effects[2] = single(click, 0.62f);
        effects[3] = single(lowTick != 0 ? lowTick : tick, lowTick != 0 ? 0.50f : 0.42f);
        effects[4] = single(thud != 0 ? thud : click, thud != 0 ? 0.68f : 0.72f);
        effects[5] = single(click, 0.58f);
        effects[6] = reject(click, 0.58f, 0.68f, REJECT_GAP_IOS_MS);
        effects[7] = single(click != 0 ? click : tick, click != 0 ? 0.50f : 0.60f);

        // Rich ("丰富"): fuller tactile texture while staying strictly on verified primitives.
        effects[8] = single(tick != 0 ? tick : click, tick != 0 ? 0.56f : 0.46f);
        effects[9] = single(tick != 0 ? tick : click, tick != 0 ? 0.76f : 0.52f);
        effects[10] = single(click, 0.88f);
        effects[11] = single(thud != 0 ? thud : click, thud != 0 ? 0.92f : 0.95f);
        effects[12] = reject(click, 0.80f, 0.95f, REJECT_GAP_RICH_MS);
        effects[13] = single(click, 0.80f);
    }

    private static VibrationEffect single(int primitive, float scale) {
        if (primitive == 0 || Build.VERSION.SDK_INT < 30) {
            return null;
        }
        return Api30.composeSingle(primitive, scale);
    }

    private static VibrationEffect reject(int click, float firstScale, float secondScale,
            int gapMs) {
        if (click == 0 || Build.VERSION.SDK_INT < 30) {
            return null;
        }
        return Api30.composeDouble(click, firstScale, secondScale, gapMs);
    }

    void refreshSystemEnabled(Context context) {
        systemEnabled = Settings.System.getInt(
                context.getContentResolver(),
                Settings.System.HAPTIC_FEEDBACK_ENABLED, 1) != 0;
    }

    void startObserving(Context context) {
        refreshSystemEnabled(context);
        if (observing) {
            return;
        }
        ContentResolver resolver = context.getApplicationContext().getContentResolver();
        resolver.registerContentObserver(
                Settings.System.getUriFor(Settings.System.HAPTIC_FEEDBACK_ENABLED),
                false,
                settingObserver);
        observing = true;
    }

    void stopObserving(Context context) {
        if (!observing) {
            return;
        }
        context.getApplicationContext().getContentResolver()
                .unregisterContentObserver(settingObserver);
        observing = false;
    }

    /**
     * Returns 1 when played, 0 when explicitly silenced by user/view preferences,
     * or -1 to request View.performHapticFeedback fallback.
     */
    @SuppressWarnings("deprecation")
    int play(View view, int semantic) {
        if (semantic < 0 || semantic >= effects.length || effects[semantic] == null) {
            return -1;
        }
        if (!view.isHapticFeedbackEnabled() || !systemEnabled) {
            return 0;
        }
        if (Build.VERSION.SDK_INT >= 33) {
            Api33.vibrate(vibrator, effects[semantic]);
        } else {
            vibrator.vibrate(effects[semantic], Sonification.ATTRIBUTES);
        }
        return 1;
    }

    private static final class Api30 {
        static VibrationEffect composeSingle(int primitive, float scale) {
            return VibrationEffect.startComposition()
                    .addPrimitive(primitive, scale)
                    .compose();
        }

        static VibrationEffect composeDouble(int primitive, float first, float second, int gapMs) {
            return VibrationEffect.startComposition()
                    .addPrimitive(primitive, first)
                    .addPrimitive(primitive, second, gapMs)
                    .compose();
        }
    }

    private static final class Api31 {
        static Vibrator defaultVibrator(Context context) {
            VibratorManager manager = context.getSystemService(VibratorManager.class);
            return manager == null ? null : manager.getDefaultVibrator();
        }

        static int[] usablePrimitives(Vibrator vibrator) {
            int[] ids = {PRIMITIVE_CLICK, PRIMITIVE_TICK, PRIMITIVE_THUD, PRIMITIVE_LOW_TICK};
            int[] limits = {CLICK_LIMIT_MS, TICK_LIMIT_MS, THUD_LIMIT_MS, TICK_LIMIT_MS};
            boolean[] supported = vibrator.arePrimitivesSupported(ids);
            int[] durations = vibrator.getPrimitiveDurations(ids);
            int[] usable = new int[ids.length];
            for (int i = 0; i < ids.length; i++) {
                if (supported[i] && durations[i] > 0 && durations[i] <= limits[i]) {
                    usable[i] = ids[i];
                }
            }
            return usable;
        }
    }

    private static final class Api33 {
        private static final VibrationAttributes TOUCH = new VibrationAttributes.Builder()
                .setUsage(VibrationAttributes.USAGE_TOUCH)
                .build();

        static void vibrate(Vibrator vibrator, VibrationEffect effect) {
            vibrator.vibrate(effect, TOUCH);
        }
    }

    private static final class Sonification {
        private static final AudioAttributes ATTRIBUTES = new AudioAttributes.Builder()
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                .build();
    }
}
