#include "watershed.hh"
#include "hollows.hh"
// Exposed layers are painted after erosion so the same strata wrap around corners.
void geology() {
    const int basalt = mode == 5 ? 0x36465a : dry ? 0x7a4837 : snow ? 0x556575 : 0x4d5358;
    const int stone = mode == 5 ? 0x677381 : dry ? 0xca7242 : snow ? 0xaebdcb : 0x868379;
    const int ore = mode == 5 ? 0x52d3ca : dry ? 0xf8bd5c : snow ? 0xe0f5ff : 0xd5aa7b;
    for (int j = 0; j < 36; j++)
        for (int i = 0; i < 36; i++) {
            int z = hmap[i][j];
            if (!z || gap[i][j] < 0)
                continue;
            int low = z;
            for (int d : {-1, 1}) {
                low = min(low, i + d < 0 || i + d >= 36 ? 0 : hmap[i + d][j]);
                low = min(low, j + d < 0 || j + d >= 36 ? 0 : hmap[i][j + d]);
            }
            if (low >= z - 3)
                continue;
            int x = 4 * i, y = 4 * j;
            float wave = sin(i * .46 + plan.phase) + cos(j * .55 + plan.phase);
            int base = 7 + int(1.5 * wave);
            int rockLine = max(base, z - 9 - int(wave * 2));
            if (low > 0 && z - low < 13)
                rockLine = low;
            if (rockLine < low)
                continue;
            for (int h = low; h < rockLine; h += 5) {
                int distance = h - int(2 * wave);
                int color = h < base ? basalt : distance % 13 < 4 ? mix(basalt, stone, .49) : stone;
                if (dry && h > base && distance % 19 < 6)
                    color = 0xe8a768;
                int height = min(5, rockLine - h);
                current = ROCK;
                box(x, y, h, 4, 4, height, tint(color, .938 + rn() * .10));
                if (h >= base && rr(46) == 0) {
                    for (int n = 0; n < 3; n++) {
                        const int ox = x + rr(4);
                        const int oy = y + rr(4);
                        const int oz = h + rr(height);
                        box(ox, oy, oz, 1, 1, 1,
                            tint(ore, .8 + rn() * .2));
                    }
                }
            }
            if (low > 0 && z - low >= 12 && !passage(x, y, 4) && rr(10) == 0) {
                int w = 1 + rr(3);
                for (int c = 0; c < w; c++) {
                    int drop = min(z - low - 1, 4 + rr(9));
                    current = snow ? SNOW : dry ? SAND : LEAVES;
                    int hue = snow ? 0xbfeaff : dry ? 0xd99755 : c ? 0x5f853f : 0x739541;
                    if (i + 1 < 36 && hmap[i + 1][j] + drop < z)
                        box(x + 4, y + c, z - drop, 1, 1, drop, hue);
                    if (j > 0 && hmap[i][j - 1] + drop < z)
                        box(x + c, y - 1, z - drop, 1, 1, drop, hue);
                }
            }
        }
}
void channelDetail() {
    if (!source())
        return;
    for (int j = 1; j < 35; j++) {
        int y = j * 4;
        int top = course(y), bottom = course(y - 1);
        if (top <= bottom || y >= source())
            continue;
        for (int i = 1; i < 35; i++) {
            if (gap[i][j] >= 0 || hmap[i][j] != top)
                continue;
            if (gap[i][j - 1] >= 0 || hmap[i][j - 1] != bottom)
                continue;
            for (int k = 0; k < 4; k++) {
                int x = 4 * i + k, spread = 1 + rr(2);
                current = WATER;
                int c = tint(snow ? 0x429fce : 0x219fa9, .95 + rn() * .2);
                box(x, y - spread, bottom, 1, spread + 1, top - bottom, c);
                current = FOAM;
                if (rr(3) == 0)
                    box(x, y - spread, top - 1, 1, 1, 1, 0xc4fffb);
                const int depth = 1 + rr(2);
                box(x, y - spread - 2, bottom, 1, depth, 1 + rr(2), 0xb9eff0);
            }
        }
    }
}
void sandstone(int x, int y, int z) {
    const int shade = 0xb35230;
    const int sand = 0xffc273;
    int height = 6 + rr(5);
    for (int h = 0; h < height; h++) {
        int r = h < height - 3 ? 5 : 3;
        current = SAND;
        int color = h == height - 1 ? sand : h % 3 ? 0xcd6837 : shade;
        box(x - r, y - r, z + h * 3, 2 * r, 2 * r, 3, tint(color, .95 + rn() * .1));
    }
}
void detailsOnBanks() {
    seed = (seed ^ 0xe497abd1u) | 1;
    watershed();
    geology();
    channelDetail();
    geode();
    shoreline();
    for (int i = 1; i < 35; i++)
        for (int j = 1; j < 35; j++) {
            int x = 4 * i + 2, y = 4 * j + 2, z = hmap[i][j];
            if (!z || passage(x, y, 4) || site.meadow(x, y) || site.pasture(x, y) ||
                site.channel(x, y))
                continue;
            if (built && abs(x - plan.cabin) < 20 && abs(y - plan.yard) < 24)
                continue;
            if (layout == GROVE && hypot(x - 72, y - 72) < 30)
                continue;
            if (layout == CAPE && y < 43 && x >= 26 && x <= 88)
                continue;
            if (layout == FALLS && abs(y - plan.bridge) < 11)
                continue;
            if (layout == LAKE && x < 81 && y < 57)
                continue;
            int mat = work->kinds[z - 1][y][x];
            if (mat == WATER) {
                bool bank = gap[i + 1][j] >= 0 || gap[i - 1][j] >= 0 || gap[i][j + 1] >= 0 ||
                            gap[i][j - 1] >= 0;
                if (!bank || rr(3))
                    continue;
                if (layout == CAPE || snow || dry) {
                    current = ROCK;
                    box(x - 2, y - 1, z, 4, 3, 1 + rr(3),
                        snow  ? 0xbae6f2
                        : dry ? 0xcd8951
                              : 0x64737b);
                    current = FOAM;
                    box(x - 1, y - 2, z, 3, 1, 1, 0xc8f0e7);
                } else {
                    current = LEAVES;
                    for (int n = 0; n < 3; n++) {
                        int h = 3 + rr(4);
                        box(x + n - 1, y + rr(2), z, 1, 1, h, 0x699441);
                    }
                }
                continue;
            }
            if (z < 50 || work->a[z][y][x] || rr(19))
                continue;
            if (dry && z < 66 && x < 42 && y > 90 && rr(4) == 0) {
                sandstone(x, y, z);
                continue;
            }
            if (z >= 64 && layout == ALPINE) {
                current = ROCK;
                int h = rr(4) + 2;
                box(x - 2, y - 2, z, 4, 4, h, mode == 5 ? 0x495665 : 0x798189);
                current = snow || !dry ? SNOW : SAND;
                box(x - 2, y - 2, z + h, 4, 4, 2, dry ? 0xf6a74b : 0xf4ffff);
            }
        }
}
