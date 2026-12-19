package dev.bamboo.probe;

import java.io.BufferedWriter;
import java.io.IOException;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;

/** Changes the real vanilla framerate option only in an explicitly selected QA world. */
final class PacingScenario {
    private final BufferedWriter report;
    private Field world, options;
    private Method getOption, setOption, readOption;
    private Object option;
    private int previousCap, frame, offered, effective, waits;
    private long beginNs;
    private double deadline, updatedClock;
    private boolean recording, paced, focused, done;

    static PacingScenario fromProperty() {
        String path = System.getProperty("bamboo.probe.pacingScenario");
        if (path == null) return null;
        try { return new PacingScenario(Path.of(path)); }
        catch (IOException e) { throw new IllegalStateException(
                "Cannot create pacing scenario report", e); }
    }

    private PacingScenario(Path path) throws IOException {
        report = Files.newBufferedWriter(path, StandardOpenOption.CREATE_NEW,
                StandardOpenOption.WRITE);
        report.write("frame\tphase\toffered\teffective\tpaced\twaits\tfocused\tvanilla_" +
                "deadline\tvanilla_clock\tbegin_monotonic_ns\tend_monotonic_ns\n");
        report.flush();
    }

    void begin(Object client) {
        if (done) return;
        try {
            if (world == null) {
                world = client.getClass().getField("s");
                options = client.getClass().getField("n");
                getOption = options.getType().getMethod("h");
                setOption = getOption.getReturnType().getMethod("a", Object.class);
                readOption = getOption.getReturnType().getMethod("c");
            }

            recording = world.get(client) != null;
            if (!recording) return;
            if (option == null) {
                option = getOption.invoke(options.get(client));
                previousCap = (int)readOption.invoke(option);
            }

            switch (frame) {
                case 0 -> set(30);
                case 60 -> set(60);
                case 120 -> set(90);
                case 240 -> set(120);
                case 350 -> set(260);
                case 410 -> set(30);
            }

            offered = effective = -1;
            beginNs = System.nanoTime();
            deadline = updatedClock = Double.NaN;
            waits = 0;
            paced = focused = false;
        } catch (ReflectiveOperationException e) { throw new IllegalStateException(e); }
    }

    private void set(int fps) {
        try { setOption.invoke(option, fps); }
        catch (ReflectiveOperationException e) { throw new IllegalStateException(e); }
    }

    void swapped(int fps, boolean receipt, boolean focus) {
        if (!recording) return;

        offered = fps;
        paced = receipt;
        focused = focus;

        // Deliberately put one real option change between swap and the game's final read.
        if (frame == 299) set(30);
    }

    void effective(int fps) {
        if (recording) effective = fps;
    }

    void deadline(double value) {
        if (recording) deadline = value;
    }

    void updatedClock(double value) {
        if (recording) updatedClock = value;
    }

    void waited() {
        if (recording) ++waits;
    }

    void finish() {
        if (!recording) return;

        String phase = frame < 60 ? "30" : frame < 120 ? "60" : frame < 240 ? "90"
                : frame < 299 ? "120" : frame == 299 ? "post_swap_30"
                : frame < 350 ? "30_after_swap" : frame < 410 ? "unlimited" : "focus_30";

        try {
            report.write(frame + "\t" + phase + "\t" + offered + "\t" + effective + "\t" + (paced
                    ? 1 : 0) + "\t" + waits + "\t" + (focused ? 1 : 0) + "\t" + deadline + "\t" +
                    updatedClock + "\t" + beginNs + "\t" + System.nanoTime() + "\n");
            if (++frame % 8 == 0) report.flush();
            if (frame == 830) {
                set(previousCap);
                report.close();
                done = true;
            }
        } catch (IOException e) { throw new IllegalStateException(e); }

        recording = false;
    }
}
