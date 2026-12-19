package dev.bamboo.audioqa;

final class Pulse {
    static final int RATE = 48000;
    final short[] pcm = new short[768];
    private double energy;

    Pulse() {
        // A distinctive 16 ms upward chirp, with short ramps to avoid clicks.
        for (int i = 0; i < pcm.length; i++) {
            double t = (double)i / RATE;
            double phase = 2 * Math.PI * (1500 * t + 0.5 * 187500 * t * t);
            double envelope = Math.min(1, Math.min(i, pcm.length - 1 - i) / 48.0);

            pcm[i] = (short)(25000 * envelope * Math.sin(phase));
            energy += (double)pcm[i] * pcm[i];
        }
    }

    static final class Peak {
        int frame;
        double correlation;
    }

    Peak match(short[] input, int count, int start, int end) {
        Peak best = new Peak();
        int lo = Math.max(0, start);
        int hi = Math.min(count - pcm.length, end);

        if (lo > hi) return best;

        double power = 0;
        for (int j = 0; j < pcm.length; j++) power += (double)input[lo+j] * input[lo+j];
        for (int i = lo; i <= hi; i++) {
            double dot = 0;
            for (int j = 0; j < pcm.length; j++) dot += (double)input[i+j] * pcm[j];

            double score = power > 0 ? Math.abs(dot) / Math.sqrt(power * energy) : 0;
            if (score > best.correlation) {
                best.frame = i;
                best.correlation = score;
            }

            if (i < hi) power += (double)input[i+pcm.length] * input[i+pcm.length] -
                    (double)input[i] * input[i];
        }

        return best;
    }
}
