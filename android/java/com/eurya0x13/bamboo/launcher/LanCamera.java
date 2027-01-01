package com.eurya0x13.bamboo.launcher;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.pm.PackageManager;
import android.graphics.ImageFormat;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Size;
import android.view.Gravity;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.widget.FrameLayout;

import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.List;

/** Camera2 owns the preview. Only tightly packed luminance reaches the LAN invitation decoder. */
final class LanCamera {
    private static final int REQUEST_CAMERA = 0x4c41;
    private static final int CANCELLED = 0;
    private static final int DENIED = 1;
    private static final int UNAVAILABLE = 2;
    private static final int START_TIMEOUT_MS = 10000;
    private static final int FRAME_INTERVAL_MS = 150;
    private static final int MAX_PIXELS = 1280 * 720;

    private static native boolean nativeFrame(long id, byte[] luma, int width, int height);
    private static native void nativeEnd(long id, int reason);

    private final Activity owner;
    private final Handler main = new Handler(Looper.getMainLooper());
    private boolean resumed;
    private boolean requesting;
    private Scan current;

    LanCamera(Activity owner) {
        this.owner = owner;
    }

    void start(long id, String title, String cancel) {
        if (current != null && current.id == id) return;
        cancel();
        if (!resumed || owner.isFinishing() || owner.isDestroyed()) {
            nativeEnd(id, CANCELLED);
            return;
        }

        current = new Scan(id, title, cancel);
        if (requesting) return;
        if (permitted()) {
            current.show();
            return;
        }

        requesting = true;
        try {
            owner.requestPermissions(new String[]{Manifest.permission.CAMERA}, REQUEST_CAMERA);
        } catch (RuntimeException error) {
            requesting = false;
            if (current != null) current.finish(DENIED);
        }
    }

    private boolean permitted() {
        return owner.checkSelfPermission(Manifest.permission.CAMERA)
                == PackageManager.PERMISSION_GRANTED;
    }

    boolean permissionResult(int requestCode) {
        if (requestCode != REQUEST_CAMERA) return false;
        if (!requesting) return true;
        requesting = false;

        if (current != null) {
            if (!permitted()) current.finish(DENIED);
            else if (resumed) current.show();
        }
        return true;
    }

    void resume() {
        resumed = true;
        if (!requesting && current != null && current.dialog == null) current.show();
    }

    void pause() {
        resumed = false;
        // Android may pause NativeActivity while its own permission prompt is on screen.
        if (!requesting) cancel();
    }

    void cancel() {
        if (current != null) current.finish(CANCELLED);
    }

    private final class Scan extends CameraDevice.StateCallback implements SurfaceHolder.Callback {
        final long id;
        final String title;
        final String cancelLabel;
        final Runnable timeout = () -> finish(UNAVAILABLE);
        AlertDialog dialog;
        String cameraId;
        Size size;
        boolean continuousFocus;
        Surface preview;
        CameraDevice camera;
        CameraCaptureSession session;
        Handler worker;
        ImageReader reader;
        volatile boolean closed;
        volatile boolean accepted;
        // Only accessed by the frame worker.
        byte[] luma;
        long nextFrame;

        Scan(long id, String title, String cancelLabel) {
            this.id = id;
            this.title = title;
            this.cancelLabel = cancelLabel;
        }

        void show() {
            if (owner.isFinishing() || owner.isDestroyed()) {
                finish(CANCELLED);
                return;
            }

            try {
                CameraManager manager = owner.getSystemService(CameraManager.class);
                int rotation = owner.getWindowManager().getDefaultDisplay().getRotation() * 90;
                int sensor = selectCamera(manager);
                if (size == null) {
                    finish(UNAVAILABLE);
                    return;
                }

                // SurfaceView applies camera orientation. Match its layout to the rotated buffer.
                boolean swap = (sensor - rotation) % 180 != 0;
                int width = swap ? size.getHeight() : size.getWidth();
                int height = swap ? size.getWidth() : size.getHeight();
                FrameLayout content = new FrameLayout(owner);
                SurfaceView view = new SurfaceView(owner) {
                    @Override
                    protected void onMeasure(int w, int h) {
                        int x = MeasureSpec.getSize(w);
                        int y = MeasureSpec.getSize(h);
                        setMeasuredDimension(Math.min(x, y * width / height),
                                Math.min(y, x * height / width));
                    }
                };
                view.setContentDescription(title);
                view.getHolder().setFixedSize(size.getWidth(), size.getHeight());
                view.getHolder().addCallback(this);
                content.addView(view, new FrameLayout.LayoutParams(
                        FrameLayout.LayoutParams.MATCH_PARENT,
                        FrameLayout.LayoutParams.MATCH_PARENT, Gravity.CENTER));
                dialog = new AlertDialog.Builder(owner)
                        .setTitle(title)
                        .setView(content)
                        .setNegativeButton(cancelLabel, (d, button) -> finish(CANCELLED))
                        .setOnCancelListener(d -> finish(CANCELLED))
                        .create();
                main.postDelayed(timeout, START_TIMEOUT_MS);
                dialog.show();
            } catch (CameraAccessException | RuntimeException error) {
                finish(UNAVAILABLE);
            }
        }

        private int selectCamera(CameraManager manager) throws CameraAccessException {
            int sensor = 0;
            for (String id : manager.getCameraIdList()) {
                CameraCharacteristics info = manager.getCameraCharacteristics(id);
                StreamConfigurationMap map = info.get(
                        CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
                if (map == null) continue;

                Size candidate = previewSize(map);
                if (candidate == null) continue;
                cameraId = id;
                size = candidate;
                Integer orientation = info.get(CameraCharacteristics.SENSOR_ORIENTATION);
                sensor = orientation == null ? 0 : orientation;
                int[] modes = info.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES);
                int focus = CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE;
                continuousFocus = modes != null && Arrays.stream(modes).anyMatch(m -> m == focus);
                if (Integer.valueOf(CameraCharacteristics.LENS_FACING_BACK)
                        .equals(info.get(CameraCharacteristics.LENS_FACING))) break;
            }
            return sensor;
        }

        @Override
        public void surfaceCreated(SurfaceHolder holder) {
            if (closed) return;
            try {
                preview = holder.getSurface();
                HandlerThread thread = new HandlerThread("BambooLanQR");
                thread.start();
                worker = new Handler(thread.getLooper());
                reader = ImageReader.newInstance(size.getWidth(), size.getHeight(),
                        ImageFormat.YUV_420_888, 2);
                reader.setOnImageAvailableListener(this::frame, worker);
                owner.getSystemService(CameraManager.class).openCamera(cameraId, this, main);
            } catch (CameraAccessException | RuntimeException error) {
                finish(UNAVAILABLE);
            }
        }

        @Override
        public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {}

        @Override
        public void surfaceDestroyed(SurfaceHolder holder) {
            finish(CANCELLED);
        }

        @Override
        public void onOpened(CameraDevice device) {
            if (closed) {
                device.close();
                return;
            }

            camera = device;
            try {
                Surface frames = reader.getSurface();
                CaptureRequest.Builder builder = device.createCaptureRequest(
                        CameraDevice.TEMPLATE_PREVIEW);
                builder.addTarget(preview);
                builder.addTarget(frames);
                if (continuousFocus) {
                    builder.set(CaptureRequest.CONTROL_AF_MODE,
                            CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
                }

                CaptureRequest request = builder.build();
                device.createCaptureSession(Arrays.asList(preview, frames),
                        new CameraCaptureSession.StateCallback() {
                            @Override
                            public void onConfigured(CameraCaptureSession ready) {
                                if (closed) {
                                    ready.close();
                                    return;
                                }

                                session = ready;
                                try {
                                    ready.setRepeatingRequest(request, null, main);
                                } catch (CameraAccessException | RuntimeException error) {
                                    finish(UNAVAILABLE);
                                }
                            }

                            @Override
                            public void onConfigureFailed(CameraCaptureSession failed) {
                                finish(UNAVAILABLE);
                            }
                        }, main);
            } catch (CameraAccessException | RuntimeException error) {
                finish(UNAVAILABLE);
            }
        }

        @Override
        public void onDisconnected(CameraDevice device) {
            if (device != camera) device.close();
            finish(UNAVAILABLE);
        }

        @Override
        public void onError(CameraDevice device, int error) {
            onDisconnected(device);
        }

        private void frame(ImageReader source) {
            if (closed || accepted) return;
            try {
                int width;
                int height;
                try (Image image = source.acquireLatestImage()) {
                    long now = SystemClock.uptimeMillis();
                    if (image == null || now < nextFrame) return;
                    nextFrame = now + FRAME_INTERVAL_MS;
                    width = image.getWidth();
                    height = image.getHeight();
                    if (luma == null) {
                        main.removeCallbacks(timeout);
                        luma = new byte[width * height];
                    }

                    Image.Plane y = image.getPlanes()[0];
                    copyRows(y.getBuffer(), y.getRowStride(), width, height, luma);
                }
                if (!closed && nativeFrame(id, luma, width, height)) {
                    accepted = true;
                    main.post(this::close);
                }
            } catch (RuntimeException error) {
                main.post(() -> finish(UNAVAILABLE));
            }
        }

        void finish(int reason) {
            if (closed) return;
            close();
            if (!accepted) nativeEnd(id, reason);
        }

        private void close() {
            if (closed) return;
            closed = true;
            current = null;
            main.removeCallbacks(timeout);
            if (dialog != null) dialog.dismiss();
            if (session != null) session.close();
            if (camera != null) camera.close();
            if (worker != null) {
                // Close on the reader's own queue, after any acquired image has been released.
                worker.post(() -> {
                    if (reader != null) reader.close();
                    worker.getLooper().quitSafely();
                });
            }
        }
    }

    private static Size previewSize(StreamConfigurationMap map) {
        Size[] yuv = map.getOutputSizes(ImageFormat.YUV_420_888);
        Size[] surfaces = map.getOutputSizes(SurfaceHolder.class);
        if (yuv == null || surfaces == null) return null;
        List<Size> previews = Arrays.asList(surfaces);
        Size best = null;
        for (Size size : yuv) {
            if (size.getWidth() > 1280 || size.getHeight() > 1280
                    || size.getWidth() * size.getHeight() > MAX_PIXELS
                    || !previews.contains(size)) {
                continue;
            }
            if (best == null || size.getWidth() * size.getHeight()
                    > best.getWidth() * best.getHeight()) best = size;
        }
        return best;
    }

    // Android guarantees a pixel stride of one for plane zero of YUV_420_888.
    static void copyRows(ByteBuffer source, int stride, int width, int height, byte[] output) {
        int offset = source.position();
        for (int row = 0; row < height; row++) {
            source.position(offset + row * stride);
            source.get(output, row * width, width);
        }
    }
}
