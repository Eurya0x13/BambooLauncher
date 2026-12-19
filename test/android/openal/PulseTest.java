package dev.bamboo.audioqa;

import java.util.Random;

public final class PulseTest {
    public static void main(String[] args) {
        Pulse pulse = new Pulse();
        short[] input = new short[16000];
        Random noise = new Random(729);

        for (int i = 0; i < input.length; i++) input[i] = (short)(noise.nextInt(101) - 50);

        int trigger = 4000;
        int arrival = trigger + 1200; // 25 ms after trigger, including inverted polarity.
        for (int i = 0; i < pulse.pcm.length; i++) input[arrival+i] -= pulse.pcm[i]/20;

        Pulse.Peak before = pulse.match(input, input.length, 0, 3000);
        Pulse.Peak hit = pulse.match(input, input.length, trigger, 15000);

        if (before.correlation >= 0.18 || hit.frame != arrival || hit.correlation < 0.98)
            throw new AssertionError("Failed to isolate test signal");

        if (pulse.match(new short[1000], 1000, 0, 232).correlation != 0)
            throw new AssertionError("Silence cannot be a hit");

        System.out.println("Playback pulse detector passed");
    }
}
