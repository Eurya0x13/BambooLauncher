// The terrain grid uses four units to a grass block. Keep leaves and logs legible
// at the same scale as the stream banks, even on the narrow instance strip.
void tree(int x, int y, int z, int height) {
    const bool cherry = pink && rr(8);
    const bool corridor = x >= 26 && x <= 65 && y <= 58;
    const bool deciduous = cherry || (autumn && rr(5)) ||
                           (!snow && !dry && (corridor || (x <= 40 && y <= 30) || rr(4) == 1));
    const bool birch = !pink && !autumn && deciduous && rr(2);
    const int wood = cherry      ? 0x522f37
                     : dry       ? 0x855038
                     : birch     ? 0xe4ddbb
                     : deciduous ? 0x71442a
                                 : 0x603c29;
    const int pine[] = {0x2e7753, 0x246658, 0x327f5c, 0x437449, 0x286a56};
    const int greens[] = {0x679843, 0x5c923d, 0x459151, 0x6da441};
    const int maple[] = {0xea6822, 0xf69d1d, 0xe94f1c, 0xf6b62e};
    const int sakura[] = {0xfd9aaa, 0xffbdca, 0xff9ebd, 0xffc5cd};
    const auto leaves = cherry ? sakura : deciduous && autumn ? maple : deciduous ? greens : pine;
    const int leaf = dry ? 0x938f46 : leaves[rr(4)];
    const int crown = max(13, height);
    const int trunk = dry ? 3 : height < 21 ? 3 : 4;

    auto limb = [&](int u, int v, int base, int h) {
        current = LOG;
        box(x + u - trunk / 2, y + v - trunk / 2, base, trunk, trunk, h, wood);
        if (birch && h > 8) {
            for (int q = 4; q < h; q += 4 + rr(4)) {
                box(x + u - 2, y + v - 2, base + q, 1 + rr(2), 1, 1, 0x3d3631);
                box(x + u + trunk - 3, y + v - 1, base + q - 2, 1, 1 + rr(2), 1, 0x41342b);
            }
        }
    };

    // Solid stepped whorls. A few trimmed corners describe a bough at icon size.
    auto tier = [&](int u, int v, int base, int r, int size, int h, float tone) {
        current = deciduous || dry ? LEAVES : NEEDLES;
        for (int a = -r; a <= r; a++)
            for (int b = -r; b <= r; b++) {
                if (r && abs(a) + abs(b) == r * 2 && (r >= 2 || rr(5) < 3))
                    continue;
                if (r >= 2 && abs(a) + abs(b) == r * 2 - 1 && rr(8) == 1)
                    continue;
                int px = x + u + a * size - size / 2, py = y + v + b * size - size / 2;
                box(px, py, base, size, size, h, tint(leaf, tone * (.955f + rn() * .10f)));
                if (snow) {
                    current = SNOW;
                    box(px, py, base + h, size, size, 1, 0xecf6ff);
                    current = NEEDLES;
                }
            }
    };
    if (dry) {
        if (rr(3)) {
            const int h = 7 + rr(3) * 4;
            current = CACTUS;
            box(x - 2, y - 2, z, 4, 4, h, 0x518548);
            if (h >= 11) {
                int dx = rr(2) ? 1 : -1;
                // Prefer the seeded side, but keep the whole branch out of the trail.
                auto clear = [=](int side) {
                    for (int i = 2; i < 8; i++)
                        for (int j = -2; j <= 0; j++)
                            if (passage(x + (side > 0 ? i : -i - 1), y + j, 5))
                                return false;
                    return true;
                };
                if (!clear(dx))
                    dx = -dx;
                if (clear(dx)) {
                    box(x + (dx > 0 ? 2 : -5), y - 2, z + 4, 3, 3, 4, 0x6e9441);
                    box(x + (dx > 0 ? 5 : -8), y - 2, z + 4, 3, 3, 7, 0x668d43);
                }
            }
            if (rr(2)) {
                current = BLOOM;
                box(x - 1, y - 1, z + h, 2, 2, 1, 0xff6736);
            }
        } else {
            limb(0, 0, z, 9);
            limb(3, 0, z + 6, 9);
            limb(-3, 0, z + 6, 6);
            tier(-5, 0, z + 11, 1, 4, 4, .95);
            tier(5, 1, z + 14, 2, 3, 3, 1.11);
            tier(4, 0, z + 17, 1, 3, 2, 1.16);
        }
        return;
    }
    if (deciduous) {
        const int base = z + clamp(int(crown * .57), 10, 18);
        const int spread = height >= 22 || cherry ? 4 : 3;
        limb(0, 0, z, base - z + 3);
        if (cherry || (autumn && height > 21)) {
            // Broad canopies, supported by crooked dark branches.
            int sign = x > 116 ? 1 : rr(2) ? 1 : -1;
            limb(4 * sign, 0, base - 6, 8);
            limb(-4 * sign, 0, base - 8, 7);
            limb(-8 * sign, 0, base - 5, 6);
            tier(-7 * sign, 0, base - 4, 1, 5, 4, .90);
            tier(0, 0, base - 2, 2, 4, 5, .96);
            tier(-7 * sign, 0, base, 1, 5, 5, 1.02);
            tier(5 * sign, 1, base, 2, 4, 6, 1.00);
            tier(4 * sign, 1, base + 6, 1, 5, 4, 1.105);
            tier(-2 * sign, -2, base + 5, 1, 4, 3, 1.04);
            tier(1, -5, base + 2, 1, 4, 4, 1.06);
        } else {
            tier(0, 0, base - 4, 2, spread, 4, .92);
            tier(0, 0, base, 2, spread, 4, 1.00);
            tier(0, 0, base + 4, 1, spread, 4, 1.09);
            tier(0, 0, base + 8, 1, spread, 3, 1.15);
        }
        return;
    }

    const int size = crown >= 34 ? 5 : 4;
    const int layers = clamp((crown - 4) / 4, 4, 8);
    const int bottom = z + max(5, crown - 4 * layers - 2);
    limb(0, 0, z, bottom - z + 4);
    for (int i = 0; i < layers; i++) {
        const int level = layers - i;
        int branch = level == 1 ? 0 : 1;
        int width = level >= 6 ? size : level >= 4 ? 4 : 3;
        if (level >= 5 && (level & 1)) {
            branch = 2;
            width = level == 5 ? 3 : level == 7 ? size : 4;
        }
        if (level == 2)
            width = 3;
        if (level == 3 && layers <= 4)
            width = 4;
        if (level == 3 && layers > 4)
            width = 4;
        // Paired shelves, full through the lower whorl with a tapered top.
        const int rise = level >= 4 && (level % 2) ? 5 : 4;
        tier(0, 0, bottom + 4 * i, branch, width, rise, .88f + i * .057);
    }
    if (crown > 27)
        tier(0, 0, bottom + 4 * layers, 0, 3, 2, 1.24);
}
