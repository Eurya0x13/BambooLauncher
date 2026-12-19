package dev.bamboo.audioqa;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTimestamp;
import android.media.MediaRecorder;
import android.os.Bundle;
import android.system.Os;
import android.util.Log;
import android.view.WindowManager;
import android.widget.Button;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.Locale;

public class ProbeActivity extends Activity {
    public static final class OpenSL extends ProbeActivity {}
    public static final class Oboe extends ProbeActivity {}
    public static final class BufferBaseline extends ProbeActivity {}
    public static final class AdaptiveBuffer extends ProbeActivity {}
    public static final class RouteBaseline extends ProbeActivity {}
    private static final String TAG = "BambooAudioQA";
    private static final int RATE = Pulse.RATE, PULSES = 12;
    private Button action;
    private boolean started, ready;
    private volatile boolean cancelled;
    private final boolean baseline = this instanceof OpenSL || this instanceof BufferBaseline ||
            this instanceof RouteBaseline;
    private final boolean compareBuffers = this instanceof BufferBaseline ||
            this instanceof AdaptiveBuffer;
    private final String backend = this instanceof OpenSL ? "opensl" : "oboe";
    private final String label = this instanceof RouteBaseline ? "Oboe SDK 默认"
            : compareBuffers ? (baseline ? "Oboe 请求 1920 帧" : "Oboe 自适应") : backend;

    private static native String openPlayer(short[] pcm, short[] bed);

    private static native long play();

    private static native void closePlayer();

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        action = new Button(this);
        setContentView(action);
        action.setText((this instanceof RouteBaseline ? "Oboe SDK 默认值与设备输出参数对照"
                : compareBuffers ? "Oboe 固定缓冲与自适应缓冲对照" : "OpenSL 与 Oboe 对照")
                + "\n在安静处点击开始，用本机扬声器和麦克风各测约 8 秒，不保存录音");
        action.setOnClickListener(view -> {
            if (checkSelfPermission(
                    Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                start();
            } else {
                requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, 1);
            }
        });
        ready = !baseline && state == null;

        if (state != null) {
            action.setEnabled(false);
            action.setText("测量已结束");
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] names, int[] results) {
        super.onRequestPermissionsResult(code, names, results);

        if (code == 1 && results.length == 1 && results[0] == PackageManager.PERMISSION_GRANTED) {
            ready = true;
            if (hasWindowFocus()) start();
        }
    }

    @Override
    public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (focus && ready) start();
    }

    @Override
    protected void onStop() {
        cancelled = true;
        super.onStop();
    }

    private void start() {
        if (started) return;

        started = true;
        cancelled = false;
        action.setEnabled(false);
        action.setText("正在测量 " + label);
        new Thread(() -> {
            try {
                // OpenAL reads its process-wide driver choice at first initialization.
                Os.setenv("ALSOFT_DRIVERS", backend, true);
                Os.setenv("ALSOFT_LOGLEVEL", "3", true);
                File streamLog = new File(getCacheDir(),
                        android.app.Application.getProcessName() + "-stream.log");
                Os.setenv("ALSOFT_LOGFILE", streamLog.getAbsolutePath(), true);

                if (this instanceof BufferBaseline) {
                    // Reproduce the previous V2239A buffer size. The candidate uses the route
                    // default.
                    File config = new File(getCacheDir(), "oboe-fixed.conf");
                    String options = "[general]\nperiod_size=480\nperiods=4\n";
                    Files.write(config.toPath(), options.getBytes(StandardCharsets.US_ASCII));
                    Os.setenv("ALSOFT_CONF", config.getAbsolutePath(), true);
                }

                System.loadLibrary("openal");
                if (!(this instanceof RouteBaseline)) dev.bamboo.game.OpenALOutput.initialize(this);

                System.loadLibrary("bamboo_audio_probe");
                String summary = measure() + streamProperties(streamLog);
                if (cancelled) return;

                runOnUiThread(() -> {
                    if (cancelled || isFinishing()) return;
                    if (baseline) {
                        Class<?> next = compareBuffers ? AdaptiveBuffer.class : Oboe.class;
                        startActivity(new Intent(this, next).putExtra("baseline", summary));
                        finish();
                    } else {
                        action.setText(getIntent().getStringExtra("baseline") + "\n" + summary);
                    }
                });
            } catch (Exception | LinkageError e) {
                Log.e(TAG, "Failed " + backend, e);
                runOnUiThread(() -> action.setText("测量中断 " + e.getMessage()));
            }
        }, "BambooAudioProbe").start();
    }

    private String streamProperties(File streamLog) {
        if (!backend.equals("oboe")) return "";

        String api = "", rate = "", burst = "";
        try {
            for (String line : Files.readAllLines(streamLog.toPath(), StandardCharsets.UTF_8)) {
                if (line.startsWith("API type: ")) api = line.substring("API type: ".length());
                if (line.startsWith("SampleRate: ")) rate = line.substring("SampleRate: ".length());
                if (line.startsWith("FramesPerBurst: "))
                    burst = line.substring("FramesPerBurst: ".length());
            }
        } catch (IOException error) {
            Log.w(TAG, "Cannot read stream properties", error);
        }

        AudioManager manager = getSystemService(AudioManager.class);
        if (manager != null) Log.i(TAG, "Output properties: "
                + manager.getProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE) + " Hz, "
                + manager.getProperty(AudioManager.PROPERTY_OUTPUT_FRAMES_PER_BUFFER) + " frames");

        if (api.isEmpty() || rate.isEmpty() || burst.isEmpty()) return "";

        String result = api + " · " + rate + " Hz · " + burst + " 帧/burst";
        Log.i(TAG, label + " " + result);

        return "\n" + result;
    }

    private String measure() throws Exception {
        Pulse pulse = new Pulse();
        short[] bed = new short[480];
        for (int i = 0; i < bed.length; i++) bed[i] = (short)(6000*Math.sin(2*Math.PI*i/240));

        long[] trigger = new long[PULSES];
        long[] offsets = new long[128];
        int anchors = 0, count = 0, sent = 0;
        short[] input = new short[RATE*8];

        try {
            String device = openPlayer(pulse.pcm, bed);
            if (device == null || !device.toLowerCase(Locale.ROOT).contains(backend)) {
                throw new IllegalStateException("Unexpected OpenAL device " + device);
            }

            int mono = AudioFormat.CHANNEL_IN_MONO, pcm = AudioFormat.ENCODING_PCM_16BIT;
            int minimum = AudioRecord.getMinBufferSize(RATE, mono, pcm);
            if (minimum <= 0) throw new IllegalStateException("No 48 kHz input");

            AudioRecord mic = new AudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION,
                    RATE, mono, pcm, Math.max(minimum * 2, 16384));

            try {
                if (mic.getState() != AudioRecord.STATE_INITIALIZED)
                    throw new IllegalStateException("Input unavailable");

                mic.startRecording();
                long start = System.nanoTime(), next = start + 1050000000L, stampAt = start;
                long lastFrame = -1;
                AudioTimestamp ts = new AudioTimestamp();
                AudioDeviceInfo route = mic.getRoutedDevice();

                Log.i(TAG, "BEGIN backend=" + backend + " name=" + device + " input=" +
                        (route == null ? "unknown" : route.getType() + "/" + route.getId()) +
                        " inputRate=" + mic.getSampleRate() + " voices=24 group=" + label);

                while (!cancelled && System.nanoTime() - start < 7400000000L &&
                        count < input.length) {
                    long now = System.nanoTime();
                    if (sent < PULSES && now >= next) {
                        trigger[sent] = play();
                        if (trigger[sent] == 0) throw new IllegalStateException("Playback failed");

                        next = now + 455000000L + (sent % 3) * 11000000L;
                        sent++;
                    }

                    int n = mic.read(input, count, Math.min(2048, input.length-count),
                            AudioRecord.READ_NON_BLOCKING);
                    if (n < 0) throw new IllegalStateException("Read failed " + n);

                    count += n;

                    if (now >= stampAt && anchors < offsets.length) {
                        stampAt = now + 80000000L;

                        if (mic.getTimestamp(ts,
                                AudioTimestamp.TIMEBASE_MONOTONIC) == AudioRecord.SUCCESS &&
                                ts.framePosition > lastFrame && ts.framePosition > 0 &&
                                now-start > 350000000L) {
                            offsets[anchors++] =
                                    ts.nanoTime - Math.round(ts.framePosition * (1.e9 / RATE));
                            lastFrame = ts.framePosition;
                        }
                    }

                    Thread.sleep(2);
                }
            } finally {
                if (mic.getRecordingState() == AudioRecord.RECORDSTATE_RECORDING) mic.stop();
                mic.release();
            }
        } finally { closePlayer(); }

        if (cancelled) return "";
        if (anchors < 5 || sent != PULSES)
            throw new IllegalStateException("Insufficient timestamps or triggers");

        Arrays.sort(offsets, 0, anchors);
        long origin = offsets[anchors / 2];
        double spreadMs = (offsets[anchors * 9 / 10] - offsets[anchors / 10]) / 1e6;
        Log.i(TAG, "CLOCK backend=" + backend + " anchors=" + anchors + " spreadMs=" + spreadMs);
        if (spreadMs > 5) throw new IllegalStateException("Unstable input timestamps");

        double[] delays = new double[sent];
        int validCount = 0;

        for (int k = 0; k < sent; k++) {
            int zero = (int)Math.round((trigger[k] - origin) * RATE / 1.e9);
            if (zero < RATE/7 || zero + RATE/3 + pulse.pcm.length > count)
                throw new IllegalStateException("Input timestamp outside recorded interval");

            Pulse.Peak noise = pulse.match(input, count, zero-RATE/7, zero-pulse.pcm.length);
            Pulse.Peak signal = pulse.match(input, count, zero, zero+RATE/3);
            boolean valid = signal.correlation >= Math.max(0.18, noise.correlation * 2);
            double delay = (signal.frame-zero)*1000.0/RATE;

            if (valid) delays[validCount++] = delay;

            Log.i(TAG, String.format(Locale.ROOT,
                    "PULSE backend=%s index=%d latencyMs=%.2f correlation=%.3f noise=%.3f valid=%s",
                    backend, k, delay, signal.correlation, noise.correlation, valid));
        }

        Arrays.fill(input, (short)0);
        Log.i(TAG, "END backend=" + backend);
        if (validCount < sent / 2 + 1) return label + " 有效短音不足";

        Arrays.sort(delays, 0, validCount);
        double median = (delays[(validCount-1)/2] + delays[validCount/2]) / 2;

        return String.format(Locale.ROOT, "%s  中位数 %.1f ms（%d/%d）", label, median, validCount,
                sent);
    }
}
