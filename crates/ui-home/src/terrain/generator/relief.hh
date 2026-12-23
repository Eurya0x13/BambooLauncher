// The island cut is fixed, while the drainages move with the seed. Contours are
// evaluated before tree placement and a stream is cut all the way to its mouth.
int runoff(int y) {
    const float wave = sin(y * .067 + plan.phase);
    const float meander = sin(.123 * y - plan.phase * .66);
    switch (layout) {
    case GARDEN:
        return site.trail + int(wave * 6);
    case FARMS:
        return plan.cabin - 15 + int(wave * 5);
    case ARCH:
        return 62 + int(wave * 7 + meander * 3);
    case ALPINE:
        return 36 + int(wave * 5 + meander * 4);
    case GROVE:
        return 34 + int(wave * 7 + meander * 2);
    case LAKE:
        return 79 + int(wave * 9);
    default:
        return -100;
    }
}
int course(int y) {
    switch (layout) {
    case GARDEN:
        return y < 40 ? 20 : y < 56 ? 26 : y < 72 ? 34 : 40;
    case FARMS:
        return y < 32 ? 15 : y < 56 ? 23 : y < 68 ? 31 : 39;
    case ARCH:
        return y < 51 ? 15 : y < 103 ? 18 : y < 116 ? 29 : 40;
    case ALPINE:
        return y < 32 ? 16 : y < 48 ? 22 : y < 68 ? 31 : y < 80 ? 46 : y < 92 ? 58 : 72;
    case GROVE:
        return y < 40 ? 20 : y < 56 ? 28 : 36;
    case LAKE:
        return y < 96 ? 15 : y < 108 ? 24 : y < 120 ? 34 : 40;
    default:
        return 0;
    }
}
int source() {
    switch (layout) {
    case GARDEN:
        return 76;
    case FARMS:
        return 76;
    case ARCH:
        return 128;
    case ALPINE:
        return 100;
    case GROVE:
        return 62;
    case LAKE:
        return 128;
    default:
        return 0;
    }
}
float streamDistance(int x, int y) {
    if (!source() || y >= source())
        return 100;
    float v = abs(x - runoff(y));
    float width = 4 + site.bank * .5f;
    if (layout == GARDEN) {
        if (y < 16)
            return 100;
        width += 10 * hill(x, y, runoff(34), 34, 27);
    }
    if (layout == GROVE) {
        if (y < 16)
            return 100;
        width += 6 * hill(x, y, runoff(36), 36, 20);
    }
    if (layout == ARCH)
        width += y < 92 ? 5 : 1;
    if (layout == ALPINE)
        width += y < 32 ? 4 : 0;
    if (layout == LAKE && y < 76)
        return 100;
    if (layout == FARMS)
        width = 3;
    return v - width;
}
void relief(int x, int y, int &shore, int &z, float &peaks) {
    if (!z)
        return;
    const float riverEdge = streamDistance(x, y);
    if (riverEdge < 12) {
        int level = course(y);
        if (riverEdge <= 0) {
            z = level;
            shore = min(-1, int(riverEdge));
        } else if (shore >= 0) {
            int bank = level + 2 + (int(riverEdge) / 4) * 4;
            if (layout == ALPINE || layout == ARCH)
                bank += int(riverEdge) * 2;
            z = clamp(z, level + 1, bank);
            shore = min(shore, int(riverEdge));
        }
    }
    if (layout == CAPE && hypot(x - site.gx, y - site.gy) < 12) {
        z = 16;
        shore = 1;
    }
    if (site.meadow(x, y)) {
        z = site.z;
        peaks = 0;
        shore = 12;
    }
    if (layout == ALPINE) {
        float ridge = hill(x, y, site.gx, site.gy, 27);
        if (ridge > 0) {
            int shoulder = int(22 + ridge * (site.gz - 16)) / 4 * 4;
            z = max(z, shoulder);
            if (y < site.gy)
                z = min(z, site.gz - 4);
        }
    }
    if (site.pasture(x, y)) {
        z = site.gz;
        peaks = 0;
        shore = site.guest == FROG || site.guest == TURTLE ? 1 : 11;
    }
    if (layout == ALPINE && x >= 80 && x < 116 && y >= 20 && y <= 50)
        z = 24;
    if (layout == LAKE && y >= 38 && y < 54 && x >= 44 && x < 77) {
        z = 15;
        shore = -4;
    }
    if (layout == LAKE && site.channel(x, y)) {
        z = 15;
        shore = -12;
    }
}
