// Low frequencies define the silhouette. The fixed high bits of the seed choose a
// family of contours independently of the weather, landmarks and random planting.
struct Sculpture {
    int form, lean, amplitude;
    float phase;
    void set(unsigned code) {
        form = (code >> 24) & 3;
        lean = (code & (1 << 26)) ? -1 : 1;
        amplitude = 20 + ((code >> 27) & 15);
        phase = plan.phase * 1.67f;
    }
    int margin(int x, int y) const {
        const int u = min(x, S - x), v = min(y, S - y);
        int clip = 8 + form * 4;
        if (layout == CAPE)
            clip = 16 + 4 * (site.variant % 3);
        else if (form == 2)
            clip += min(10, abs(x - y) / 9);
        else if (form == 3 && x + y > 144)
            clip += 8;
        else if (form == 0)
            clip = 0;
        return u + v - clip;
    }
    float spur(int x, int y) const {
        const float flutes = sin(.16 * x - .22 * y + phase);
        const float fold = sin(.11 * y + phase) * 6;
        const int u = lean > 0 ? x : 144 - x;
        const float ramp = hill(u, y, 29, 106, 48);
        if (form == 0)
            return 0;
        if (form == 1) {
            // Parallel rock fins separated by a long inclined saddle.
            float line = abs(u - 27 + .28f * (y - 108) + fold);
            float fins = max(0.f, 1 - line * .067f) + max(0.f, 1 - abs(line - 23) * .11f) * .64f;
            return (fins * (.82f + flutes * .16f) - .11f) * amplitude * ramp;
        }
        if (form == 2) {
            // Jointed pinnacles, broad at the foot and narrow at the crest.
            float a = hill(u, y, 21 + site.variant * 2, 108, 19);
            float b = hill(u, y, 49, 122 - site.bank * 5, 14);
            float c = hill(u, y, 14, 84 + site.bank * 4, 12);
            return (min(1.f, a * 1.72f) + min(.78f, b * 1.46f) + min(.65f, c * 1.62f)) * amplitude;
        }
        // A fault folds back on itself, leaving a high crescent around the hollow.
        float ring = hypot(u - 41, (y - 97) * 1.18f);
        float wall = max(0.f, 1 - abs(ring - 31 + fold * .5f) * .064f);
        float bowl = max(0.f, 1 - ring * .053f);
        return (.79f * wall - .73f * bowl) * amplitude * clamp((y - 75.f) / 36, 0.f, 1.f);
    }
    float inlet(int x, int y) const {
        if (!form)
            return 0;
        float mark = site.bank * 4.f;
        if (form == 1) {
            return 7 * hill(x, y, 44, 64, 26) - 15 * hill(x, y, 107, 63, 26);
        }
        if (form == 2) {
            return 15 * hill(x, y, 55, 105, 24) - 20 * hill(x, y, 108, 90 + mark, 23);
        }
        return 10 * hill(x, y, 23, 53, 26) - 14 * hill(x, y, 121, 78, 31) +
               16 * hill(x, y, 112, 69, 13);
    }
    float basin(int x, int y) const {
        const float lobe = hill(x, y, 99, 82, 31);
        if (form == 1)
            return 16 * lobe - 19 * hill(x, y, 117, 63, 32);
        if (form == 2)
            return 13 * hill(x, y, 64, 75, 19) - 19 * hill(x, y, 71, 33, 23);
        if (form == 3)
            return 25 * hill(x, y, 109, 73, 27) - 17 * hill(x, y, 87, 31, 25);
        return 0;
    }
} shape;
