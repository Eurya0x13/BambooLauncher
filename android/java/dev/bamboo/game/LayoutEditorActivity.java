package dev.bamboo.game;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.widget.Toast;
import org.json.JSONObject;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Shader;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import java.io.File;

/**
 * Standalone landscape full-screen FPS touch layout editor launched from Launcher Settings.
 * The backdrop is local to Settings. The in-game panel keeps the live game surface.
 */
public final class LayoutEditorActivity extends Activity {
    public static final String EXTRA_CONTROLS_FILE = "dev.bamboo.game.CONTROLS_FILE";
    public static final String EXTRA_LANGUAGE = "dev.bamboo.game.LANGUAGE";

    private ControlEditorPanel panel;
    private Runnable removeBackCallback;
    private static final int IMPORT = 101, EXPORT = 102;
    private static final int MAX_BYTES = 128 * 1024;
    private static final String STATE_EXPORT_BYTES = "bambooExportBytes";
    private byte[] exportBytes;
    private boolean zh;

    void transfer(int action, ControlProfile.Profile profile) {
        try {
            if (action == 0) {
                startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE).setType("application/json"), IMPORT);
                return;
            }

            String json = profile.toJson().toString(2);
            if (action == 1) {
                exportBytes = json.getBytes(StandardCharsets.UTF_8);
                startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE).setType("application/json")
                        .putExtra(Intent.EXTRA_TITLE, "bamboo-controls.json"), EXPORT);
            } else {
                startActivity(Intent.createChooser(new Intent(Intent.ACTION_SEND)
                        .setType("text/plain").putExtra(Intent.EXTRA_TEXT, json),
                        zh ? "分享方案" : "Share profile"));
            }
        } catch (Exception error) {
            transferError();
        }
    }

    private void transferError() {
        if (isDestroyed() || isFinishing()) return;
        Toast.makeText(this, zh ? "无法导入或导出方案，请检查文件、授权及方案数量。"
                : "Check the profile file, document access and profile limit.", Toast.LENGTH_LONG)
                .show();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (result != RESULT_OK || (request != IMPORT && request != EXPORT)) return;

        Uri uri = data == null ? null : data.getData();
        if (uri == null || !"content".equals(uri.getScheme())) {
            transferError();
            return;
        }

        byte[] bytes = exportBytes;
        exportBytes = null;
        new Thread(() -> {
            try {
                if (request == EXPORT) {
                    if (bytes == null) throw new IOException("Missing profile");

                    try (OutputStream out = getContentResolver().openOutputStream(uri, "wt")) {
                        if (out == null) throw new IOException("No output");
                        out.write(bytes);
                    }
                    return;
                }

                ByteArrayOutputStream buffer = new ByteArrayOutputStream();
                try (InputStream in = getContentResolver().openInputStream(uri)) {
                    if (in == null) throw new IOException("No input");

                    byte[] block = new byte[4096];
                    for (int count; (count = in.read(block)) != -1;) {
                        if (buffer.size() + count > MAX_BYTES)
                            throw new IOException("Profile too large");
                        buffer.write(block, 0, count);
                    }
                }
                JSONObject profile = new JSONObject(buffer.toString("UTF-8"));
                runOnUiThread(() -> {
                    if (isDestroyed() || isFinishing()) return;
                    try { panel.importProfile(profile); }
                    catch (Exception error) { transferError(); }
                });
            } catch (Exception error) {
                runOnUiThread(this::transferError);
            }
        }, "TouchProfileIO").start();
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        if (panel != null) {
            panel.handleBack();
        } else {
            super.onBackPressed();
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        if (savedInstanceState != null) {
            exportBytes = savedInstanceState.getByteArray(STATE_EXPORT_BYTES);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(lp);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        }

        String path = getIntent().getStringExtra(EXTRA_CONTROLS_FILE);
        String language = getIntent().getStringExtra(EXTRA_LANGUAGE);
        zh = language == null || language.startsWith("zh");
        File file = path != null && !path.isEmpty() ? new File(path) : null;
        ControlProfile.Store store = ControlProfile.loadStoreFile(file, zh);

        int[] colors = getIntent().getIntArrayExtra(GameActivity.STARTUP_COLORS);
        FrameLayout root = new FrameLayout(this);
        PreviewBackdropView preview = new PreviewBackdropView(this, colors);

        root.addView(preview, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));

        panel = new ControlEditorPanel(this, store, zh, colors, new ControlEditorPanel.Callbacks() {
            @Override
            public void onTestModeChanged(boolean testing) {
                preview.testing = testing;
                preview.invalidate();
            }

            @Override
            public boolean onSave(ControlProfile.Store updated) {
                if (!ControlProfile.saveStoreFile(file, updated, zh)) return false;

                setResult(RESULT_OK);
                finish();
                return true;
            }

            @Override
            public void onCancel() {
                setResult(RESULT_CANCELED);
                finish();
            }
        });
        root.addView(panel, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));

        setContentView(root);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
            OnBackInvokedCallback callback = this::onBackPressed;
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                    callback);
            removeBackCallback = () -> dispatcher.unregisterOnBackInvokedCallback(callback);
        }

        hideSystemBars();
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        if (exportBytes != null) outState.putByteArray(STATE_EXPORT_BYTES, exportBytes);
    }

    @Override
    protected void onResume() {
        super.onResume();
        hideSystemBars();
    }

    @Override
    protected void onDestroy() {
        if (removeBackCallback != null) removeBackCallback.run();
        super.onDestroy();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) hideSystemBars();
    }

    @SuppressWarnings("deprecation")
    private void hideSystemBars() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                controller.hide(WindowInsets.Type.systemBars());
                controller.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
        }
    }

    /** Static drawing commands are retained by Android until the mode or viewport changes. */
    private static final class PreviewBackdropView extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path face = new Path();
        private final float density;
        private final int canvasColor, guideColor;
        private final boolean dark;
        private boolean testing;
        private Shader layoutGradient, sky, floor;
        private float horizon, focal;

        PreviewBackdropView(Context context, int[] colors) {
            super(context);
            density = context.getResources().getDisplayMetrics().density;
            canvasColor = colors != null && colors.length >= 4 ? colors[0] : 0xff111111;
            guideColor = colors != null && colors.length >= 4 ? colors[3] : 0xff9b9b9b;
            dark = Color.valueOf(canvasColor).luminance() < 0.35f;
        }

        @Override
        protected void onSizeChanged(int w, int h, int oldW, int oldH) {
            if (w <= 0 || h <= 0) return;

            horizon = h * 0.5f;
            focal = Math.min(w * 0.53f, h * 0.94f);
            layoutGradient = new LinearGradient(0, 0, w * 0.45f, h, canvasColor,
                    dark ? 0xff222e31 : 0xffd3e1e0, Shader.TileMode.CLAMP);
            sky = new LinearGradient(0, 0, 0, horizon, dark ? 0xff182c40 : 0xff7cbbdc,
                    dark ? 0xff6a8793 : 0xffe4f4fb, Shader.TileMode.CLAMP);
            floor = new LinearGradient(0, horizon, 0, h, dark ? 0xff415565 : 0xffc6d6de,
                    dark ? 0xff213240 : 0xff8298a7, Shader.TileMode.CLAMP);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            float cx = getWidth() / 2f;
            paint.setStyle(Paint.Style.FILL);

            if (testing) {
                drawRange(canvas);
            } else {
                paint.setShader(layoutGradient);
                canvas.drawPaint(paint);
                paint.setShader(null);
                float slot = Math.min(26f * density, getWidth() / 14f);
                float top = getHeight() - slot - 10f * density;
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(Math.max(1f, density));
                paint.setColor(guideColor);
                canvas.drawRect(cx - slot * 4.5f, top, cx + slot * 4.5f, top + slot, paint);

                for (int i = 1; i < 9; i++) {
                    float x = cx + (i - 4.5f) * slot;
                    canvas.drawLine(x, top, x, top + slot, paint);
                }
            }

            paint.setColor(testing ? (dark ? Color.WHITE : 0xff162b36) : guideColor);
            paint.setStrokeWidth(2f * density);
            float arm = 7f * density;
            canvas.drawLine(cx - arm, horizon, cx + arm, horizon, paint);
            canvas.drawLine(cx, horizon - arm, cx, horizon + arm, paint);
        }

        // A level camera 1.6 units above a square grid. All faces share the same vanishing point.
        private float x(float side, float depth) {
            return getWidth() / 2f + focal * side / depth;
        }

        private float y(float height,
                float depth) {
            return horizon + focal * (1.6f - height) / depth;
        }

        private void drawRange(Canvas canvas) {
            paint.setShader(sky);
            canvas.drawRect(0, 0, getWidth(), horizon, paint);
            paint.setShader(floor);
            canvas.drawRect(0, horizon, getWidth(), getHeight(), paint);
            paint.setShader(null);
            float far = 16f;
            float base = y(0, far);
            float top = y(5, far);

            paint.setColor(dark ? 0xff394d5b : 0xffbccdd7);
            canvas.drawRect(0, top, getWidth(), base, paint);
            paint.setColor(dark ? 0xff658491 : 0xffedf9fe);
            canvas.drawRect(0, top, getWidth(), top + density * 2f, paint);
            paint.setColor(dark ? 0x30233645 : 0x30506778);
            paint.setStrokeWidth(Math.max(1f, density * 0.55f));

            for (int i = -24; i <= 24; i++) {
                float edge = x(i, far);
                canvas.drawLine(edge, top, edge, base, paint);
                canvas.drawLine(edge, base, x(i, 1f), y(0, 1f), paint);
            }

            for (int i = 0; i < 5; i++) {
                canvas.drawLine(0, y(i, far), getWidth(), y(i, far), paint);
            }

            for (int i = 1; i < far; i++) {
                canvas.drawLine(0, y(0, i), getWidth(), y(0, i), paint);
            }

            // Back to front, with an open center lane for testing the crosshair.
            block(canvas, -9, -6, 12, 15, 5.5f);
            block(canvas, 5, 8, 11, 15, 4.5f);
            block(canvas, -4, -1, 10, 13, 1.1f);
            block(canvas, 2, 4, 9, 11, 1.8f);
            block(canvas, -6, -3, 6, 9, 2.3f);
            block(canvas, 4, 7, 5, 8, 1.25f);
            block(canvas, -3, -1.6f, 4, 5.5f, 0.8f);
        }

        private void block(Canvas canvas, float left, float right, float near, float far,
                float height) {
            float l = x(left, near), r = x(right, near);
            float t = y(height, near), b = y(0, near);
            float side = left > 0 ? left : right;
            float sx = x(side, near), back = x(side, far);
            float backTop = y(height, far);

            paint.setColor(0x3023313d);
            canvas.drawRect(l - density, b, r + density, b + focal * 0.06f / near, paint);
            paint.setColor(dark ? 0xff293c4b : 0xff77909f);
            face.rewind();
            face.moveTo(sx, t);
            face.lineTo(back, backTop);
            face.lineTo(back, y(0, far));
            face.lineTo(sx, b);
            face.close();
            canvas.drawPath(face, paint);

            if (height < 1.6f) {
                paint.setColor(dark ? 0xff7694a4 : 0xfff1f8fb);
                face.rewind();
                face.moveTo(l, t);
                face.lineTo(x(left, far), backTop);
                face.lineTo(x(right, far), backTop);
                face.lineTo(r, t);
                face.close();
                canvas.drawPath(face, paint);
            }

            paint.setColor(dark ? 0xff526a7a : 0xffdce7ed);
            canvas.drawRect(l, t, r, b, paint);
            paint.setColor(dark ? 0xff54c3ce : 0xff429ead);
            canvas.drawRect(l, t, r, t + focal * 0.07f / near, paint);
        }
    }
}
