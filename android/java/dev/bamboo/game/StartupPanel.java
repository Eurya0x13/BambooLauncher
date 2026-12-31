package dev.bamboo.game;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.os.Build;
import android.util.Log;
import android.view.DisplayCutout;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.TextView;

import com.eurya0x13.bamboo.launcher.R;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;
import java.util.Locale;

/** A non-focusable host. The native game alone decides when a game frame is ready. */
final class StartupPanel extends FrameLayout {
    // Matches BambooStartupStage. SPLASH is a handoff, never a progress label.
    private static final int WAITING_FOR_SURFACE = 1;
    private static final int RESOURCES = 5;
    private static final int WAITING_FOR_FRAME = 6;
    static final int READY = 7;
    static final int SPLASH = 8;
    private static final int[] STAGE_LABEL = {0, R.string.startup_preparing_window,
            R.string.startup_starting_java, R.string.startup_starting_minecraft,
            R.string.startup_constructing_mods, R.string.startup_applying_resources,
            R.string.startup_waiting_for_frame, R.string.startup_window_ready};

    private final Context strings;
    private final boolean reduce;
    private final WindowManager manager;
    private GamePanel display;
    private ValueAnimator fade;
    private Insets safe = Insets.NONE;
    private int stage = WAITING_FOR_SURFACE;
    private int completed, total, milestones, plan;

    StartupPanel(GameActivity owner, Intent launch) {
        super(owner);
        strings = localizedContext(owner, launch);
        manager = owner.getWindowManager();
        reduce = launch.getBooleanExtra(GameActivity.REDUCE_MOTION, false)
                || !ValueAnimator.areAnimatorsEnabled();
        int[] colors = launch.getIntArrayExtra(GameActivity.STARTUP_COLORS);
        if (colors == null) colors = new int[0];

        // A synchronous first paint also covers unavailable GPU/host startup.
        setBackgroundColor(colors.length >= 8 ? colors[0] : android.graphics.Color.BLACK);
        TextView title = new TextView(strings);
        title.setText(R.string.startup_wordmark);
        title.setTextColor(colors.length >= 8 ? colors[4] : android.graphics.Color.WHITE);
        title.setGravity(Gravity.CENTER);
        title.setAccessibilityHeading(true);
        addView(title);

        try {
            String language = launch.getStringExtra(GameActivity.STARTUP_LANGUAGE);
            JSONObject startup = new JSONObject()
                    .put("title", strings.getString(R.string.startup_wordmark))
                    .put("overall", strings.getString(R.string.startup_overall_progress))
                    .put("detail", strings.getString(R.string.startup_stage_progress))
                    .put("copyright", strings.getString(R.string.startup_copyright))
                    .put("affiliation", strings.getString(R.string.startup_affiliation))
                    .put("colors", new JSONArray(colors))
                    .put("padding", launch.getFloatExtra(GameActivity.STARTUP_PADDING, 12f))
                    .put("track", launch.getFloatExtra(GameActivity.STARTUP_TRACK_HEIGHT, 6f))
                    .put("progress", snapshot());
            display = new GamePanel(owner, null, new JSONObject()
                    .put("startup", startup).put("reduce", reduce)
                    .put("zh", language == null || language.startsWith("zh")));
            addView(display);
        } catch (JSONException | RuntimeException | UnsatisfiedLinkError error) {
            Log.e("BambooGame", "Cannot open startup overlay", error);
            close();
        }
    }

    @Override public boolean onInterceptTouchEvent(MotionEvent event) {
        return true;
    }

    @Override public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        Insets next = safeInsets(insets);
        if (!safe.equals(next)) {
            safe = next;
            publish();
        }
        return insets;
    }

    private JSONObject snapshot() throws JSONException {
        String count = "";
        if (total > 0) {
            count = stage == RESOURCES || stage == READY
                    ? strings.getString(R.string.startup_stage_percent, 100L * completed / total)
                    : strings.getString(R.string.startup_stage_count, completed, total);
        }
        String stages = plan > 0
                ? strings.getString(R.string.startup_stages_complete, milestones, plan) : "";
        return new JSONObject().put("stage", stage)
                .put("label", strings.getString(STAGE_LABEL[stage]))
                .put("completed", completed).put("total", total).put("count", count)
                .put("milestones", milestones).put("plan", plan).put("stages", stages)
                .put("safe", new JSONArray().put(safe.left).put(safe.top)
                        .put(safe.right).put(safe.bottom));
    }

    private void publish() {
        if (display == null) return;
        try {
            display.startup(snapshot());
        } catch (JSONException error) {
            Log.e("BambooGame", "Cannot publish startup progress", error);
        }
    }

    void update(int next, int done, int max, int finished, int planned) {
        if (next < WAITING_FOR_SURFACE || next > READY) return;
        if (stage == next && completed == done && total == max
                && milestones == finished && plan == planned) return;
        stage = next;
        completed = done;
        total = max;
        milestones = finished;
        plan = planned;
        publish();
    }

    void awaitSurface() {
        update(WAITING_FOR_FRAME, 0, 0, Math.max(0, Math.min(milestones, plan - 1)), plan);
    }

    void presented(long token) {
        if (display != null) display.presented(token);
    }

    void failed(GamePanel panel) {
        if (panel == display) {
            panel.close();
            display = null;
            removeView(panel);
        }
    }

    void close() {
        // Removing a successfully faded window must not flash its backing view.
        stopFade();
        if (display != null) display.close();
        display = null;
    }

    // Window alpha covers the child SurfaceView even before Android 14.
    private void alpha(float value) {
        if (!isAttachedToWindow()) return;
        WindowManager.LayoutParams params = (WindowManager.LayoutParams) getLayoutParams();
        if (params.alpha == value) return;
        params.alpha = value;
        manager.updateViewLayout(this, params);
    }

    void fadeOut(Runnable handoff) {
        if (reduce) {
            handoff.run();
            return;
        }
        fade = ValueAnimator.ofFloat(1f, 0f);
        fade.setDuration(180);
        fade.setInterpolator(Motion.PHASE);
        fade.addUpdateListener(animation -> alpha((float) animation.getAnimatedValue()));
        fade.addListener(new AnimatorListenerAdapter() {
            @Override public void onAnimationEnd(Animator animation) {
                if (fade != animation) return;
                fade = null;
                handoff.run();
            }
        });
        fade.start();
    }

    void cancelFade() {
        stopFade();
        alpha(1f);
    }

    private void stopFade() {
        ValueAnimator active = fade;
        fade = null;
        if (active != null) active.cancel();
    }

    static Context localizedContext(Context context, Intent launch) {
        String language = launch.getStringExtra(GameActivity.STARTUP_LANGUAGE);
        if (language == null) return context;

        Configuration configuration = new Configuration(context.getResources().getConfiguration());
        configuration.setLocale(Locale.forLanguageTag(language));

        return context.createConfigurationContext(configuration);
    }

    static Insets safeInsets(WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            return insets.getInsets(WindowInsets.Type.systemBars() |
                    WindowInsets.Type.displayCutout());
        }

        return cutoutInsets(insets);
    }

    // Gesture navigation can reserve a larger bottom band than the visible bar.
    // Keep the editor and live controls in the same coordinates, without moving the game.
    @SuppressWarnings("deprecation")
    static Insets controlInsets(WindowInsets insets) {
        if (insets == null) return Insets.NONE;

        Insets safe = safeInsets(insets);
        Insets gestures = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                ? insets.getInsets(WindowInsets.Type.mandatorySystemGestures())
                : insets.getMandatorySystemGestureInsets();
        int bottom = Math.max(safe.bottom, gestures.bottom);

        return Insets.of(safe.left, safe.top, safe.right, bottom);
    }

    static Insets cutoutInsets(WindowInsets insets) {
        if (insets == null) return Insets.NONE;

        DisplayCutout cutout = insets.getDisplayCutout();

        return cutout == null ? Insets.NONE : Insets.of(cutout.getSafeInsetLeft(),
                cutout.getSafeInsetTop(), cutout.getSafeInsetRight(), cutout.getSafeInsetBottom());
    }
}
