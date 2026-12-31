package dev.bamboo.game;

import android.app.Application;
import android.content.Intent;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.Toast;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import com.eurya0x13.bamboo.launcher.BambooGpuiActivity;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/** Android window, lifecycle and document access only. GPUI owns the editor and its draft. */
public final class LayoutEditorActivity extends BambooGpuiActivity {
    public static final String EXTRA_CONTROLS_FILE = "dev.bamboo.game.CONTROLS_FILE";
    public static final String EXTRA_LANGUAGE = "dev.bamboo.game.LANGUAGE";

    private static final int IMPORT = 101, EXPORT = 102, SHARE = 103;
    private static final int MAX_BYTES = 128 * 1024;
    private static final String STATE_EXPORT_BYTES = "bambooExportBytes";
    private byte[] exportBytes;
    private Runnable removeBackCallback;
    private boolean writing;
    private Runnable afterWrite;

    private static native void nativeBack();
    private static native void nativeImport(String json);

    public String bambooEditorFile() {
        return getIntent().getStringExtra(EXTRA_CONTROLS_FILE);
    }

    public String bambooEditorLanguage() {
        return getIntent().getStringExtra(EXTRA_LANGUAGE);
    }

    public void bambooFinishEditor(boolean saved) {
        runOnUiThread(() -> {
            if (isDestroyed() || isFinishing()) return;
            if (writing) {
                if (afterWrite == null) afterWrite = () -> bambooFinishEditor(saved);
                return;
            }
            setResult(saved ? RESULT_OK : RESULT_CANCELED);
            finish();
        });
    }

    public void bambooTransferProfile(int action, String json) {
        runOnUiThread(() -> {
            if (isDestroyed() || isFinishing()) return;
            if (writing || exportBytes != null) {
                transferError();
                return;
            }
            try {
                if (action == IMPORT) {
                    startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                            .addCategory(Intent.CATEGORY_OPENABLE)
                            .setType("application/json"), IMPORT);
                } else if (action == EXPORT) {
                    byte[] bytes = json.getBytes(StandardCharsets.UTF_8);
                    if (bytes.length > MAX_BYTES) throw new IOException("Profile too large");
                    exportBytes = bytes;
                    startActivityForResult(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                            .addCategory(Intent.CATEGORY_OPENABLE).setType("application/json")
                            .putExtra(Intent.EXTRA_TITLE, "bamboo-controls.json"), EXPORT);
                } else if (action == SHARE) {
                    startActivity(Intent.createChooser(new Intent(Intent.ACTION_SEND)
                            .setType("text/plain").putExtra(Intent.EXTRA_TEXT, json),
                            chinese() ? "分享方案" : "Share profile"));
                }
            } catch (Exception error) {
                exportBytes = null;
                transferError();
            }
        });
    }

    private boolean chinese() {
        String language = bambooEditorLanguage();
        return language == null || language.startsWith("zh");
    }

    private void transferError() {
        if (isDestroyed() || isFinishing()) return;
        Toast.makeText(this, chinese() ? "无法导入或导出方案，请检查文件、授权及方案数量。"
                : "Check the profile file, document access and profile limit.", Toast.LENGTH_LONG)
                .show();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != IMPORT && request != EXPORT) return;
        byte[] bytes = exportBytes;
        exportBytes = null;
        if (result != RESULT_OK) return;

        Uri uri = data == null ? null : data.getData();
        if (uri == null || !"content".equals(uri.getScheme())) {
            transferError();
            return;
        }

        writing = request == EXPORT;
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
                String json = buffer.toString("UTF-8");
                runOnUiThread(() -> {
                    if (!isDestroyed() && !isFinishing()) nativeImport(json);
                });
            } catch (Exception error) {
                runOnUiThread(this::transferError);
            } finally {
                if (request == EXPORT) runOnUiThread(() -> {
                    writing = false;
                    if (afterWrite != null) afterWrite.run();
                    afterWrite = null;
                });
            }
        }, "TouchProfileIO").start();
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        if (resumed && !isFinishing()) nativeBack();
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (state != null) exportBytes = state.getByteArray(STATE_EXPORT_BYTES);
        WindowManager.LayoutParams lp = getWindow().getAttributes();
        lp.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        getWindow().setAttributes(lp);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        }
        getWindow().getDecorView().requestApplyInsets();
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
    protected Insets safeArea(WindowInsets insets, Insets defaults) {
        // Match the live game even when mandatory gestures exceed the hidden bottom bar.
        return StartupPanel.controlInsets(insets);
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        if (exportBytes != null) outState.putByteArray(STATE_EXPORT_BYTES, exportBytes);
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
        hideSystemBars();
    }

    @Override
    protected void onPause() {
        resumed = false;
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (removeBackCallback != null) removeBackCallback.run();
        super.onDestroy();
        // NativeActivity has now joined android_main. Its AndroidApp and looper live
        // in OnceLocks, so a later session needs a fresh, editor-only process.
        if ((getPackageName() + ":editor").equals(Application.getProcessName())) {
            Process.killProcess(Process.myPid());
        }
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
}
