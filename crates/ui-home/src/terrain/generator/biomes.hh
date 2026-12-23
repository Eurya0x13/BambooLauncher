// Group a few landmarks into a single outcrop, with smaller satellites. Reserve
// a footprint in the ridge rather than planting tall shapes across the foreground.
struct Outcrop {
    int x, y, z;
};
Outcrop feature;
void chooseOutcrop(unsigned code) {
    feature = {};
    if (caldera())
        return;
    if (layout == FARMS && mode != 2 && mode != 5)
        return;
    if (layout == CAPE && (mode == 0 || autumn))
        return;
    if (autumn && site.bank != 1)
        return;
    if (mode == 0 && layout != GROVE && shape.form != 2)
        return;
    if ((snow || dry) && shape.form == 1 && layout != ALPINE)
        return;
    if (mode == 5 && shape.form == 2 && layout != CAPE)
        return;
    if (layout == GARDEN && mode == 0)
        return;
    if (layout == FALLS && mode != 5 && mode != 1)
        return;
    if (mode == 4 && layout == LAKE)
        return;
    if (mode == 3 && layout != ARCH && layout != GROVE && layout != ALPINE)
        return;
    int best = -10000;
    int ideal = site.bank % 2 ? 32 : 112;
    for (int i = 4; i <= 31; i++)
        for (int j = 19; j < 32; j++) {
            const int u = i * 4 + 2, v = j * 4 + 2, z = hmap[i][j];
            if (passage(u, v, 17))
                continue;
            if (z < 23 || z > 108 || gap[i][j] < 5)
                continue;
            if (built && abs(u - plan.cabin) < 34 && abs(v - plan.yard) < 30)
                continue;
            if (layout == GROVE && hypot(u - 72, v - 72) < 48)
                continue;
            if (layout == ARCH && v < 103)
                continue;
            if (layout == ALPINE && hypot(u - site.gx, v - site.gy) < 28)
                continue;
            if (layout == FALLS && abs(u - river(v)) < 24)
                continue;
            if (streamDistance(u, v) < 13)
                continue;
            if (abs(site.gx - u) < 24 && abs(site.gy - v) < 23)
                continue;
            int spread = 0;
            for (int dx : {-2, 2})
                for (int dy : {-2, 2}) {
                    spread += min(12, abs(hmap[i + dx][j + dy] - z));
                }
            const int local = (code ^ unsigned(31 * i + j * 15)) % 9;
            int score = z * 2 - abs(u - ideal) / 3 - abs(v - 108) - spread + local;
            if (score <= best)
                continue;
            best = score;
            feature = {u, v, z};
        }
}
void shard(int x, int y, int z, int r, int height, int lean, int hue) {
    int shadow = mix(hue, 0x453794, .39);
    if (snow)
        shadow = 0x409ccc;
    for (int h = 0; h < height; h += 3) {
        int w = min(r, 1 + (height - h) / 5);
        int cx = x + h * lean / 10;
        current = PROP;
        int main = mix(hue, 0xeafcff, h * .49f / height);
        box(cx - w, y - w, z + h, 2 * w, 2 * w, 3, main);
        box(cx + w - 1, y - w + 1, z + h, 1, w, 3, shadow);
        box(cx - w, y - w, z + h, 1, 2 * w, 3, mix(main, 0xffffff, .41f));
        if (h + 3 >= height)
            box(cx - w, y - w, z + h + 3, w * 2, w * 2, 1, 0xf0ffff);
    }
}
void mushroom(int x, int y, int z, int height, int w, int hue) {
    current = SIDING;
    box(x - 2, y - 2, z - 4, 5, 5, height + 5, 0xf2d2a5);
    current = LOG;
    box(x - 2, y - 2, z + height - 3, 6, 6, 2, 0xdb965c);
    for (int i = -w; i <= w; i++)
        for (int j = -w; j <= w; j++) {
            if (i * i + j * j > w * w + 1)
                continue;
            int d = max(abs(i), abs(j));
            int u = x + 4 * i - 2, v = y + 4 * j - 2, h = z + height + (w - d) * 3;
            current = PROP;
            box(u, v, h - 3, 4, 4, 3, 0xf5d9af);
            current = ROOF;
            box(u, v, h, 4, 4, 4, tint(hue, .88f + rn() * .22f));
            if (rr(4) == 0) {
                current = PROP;
                box(u + 1, v + 1, h + 3, 2, 2, 1, 0xfff1d3);
            }
        }
}
void summit() {
    if (!feature.z)
        return;
    auto [x, y, z] = feature;
    if (mode == 2) {
        for (int j = -2; j <= 2; j++)
            for (int i = -2; i <= 2; i++) {
                int u = x + i * 4, v = y + j * 4;
                int d = abs(i) + abs(j);
                if (d > 3)
                    continue;
                int h = hmap[u / 4][v / 4];
                if (gap[u / 4][v / 4] < 0 || h == 0)
                    continue;
                int crown = z + 36 - 4 * d - rr(3) * 3;
                current = SAND;
                for (int k = h; k < crown; k += 3) {
                    int belt = (k / 6) % 5;
                    int color = belt == 0   ? 0xffbd68
                                : belt == 1 ? 0xe08a45
                                : belt == 3 ? 0x9b4028
                                            : 0xbc5630;
                    box(u - 2, v - 2, k, 4, 4, min(crown - k, 3), tint(color, .91f + rn() * .12f));
                }
                if (crown >= h)
                    box(u - 2, v - 2, crown, 4, 4, 2, 0xffce7a);
            }
    } else if (snow || mode == 5) {
        for (int j = 0; j < 11; j++) {
            int u = x + (rr(7) - 3) * 3, v = y + (rr(7) - 3) * 3;
            if (!j) {
                u = x;
                v = y;
            }
            int h = hmap[u / 4][v / 4];
            if (h < 16 || gap[u / 4][v / 4] < 0)
                continue;
            int tall = j ? 10 + rr(17) : 35 + rr(10);
            int hue = snow ? j % 2 ? 0x65c7ee : 0x98dcff : j % 2 ? 0x8c55ed : 0x45d1da;
            shard(u, v, h - 3, j ? 2 + rr(2) : 4, tall, (u - x) / 4, hue);
        }
    } else if (pink) {
        tree(x, y, z, 49);
        current = LOG;
        box(x - 3, y - 3, z - 4, 7, 7, 18, 0x60323d);
        for (int side : {-1, 1}) {
            int u = x + side * 9;
            box(x + (side < 0 ? -10 : 0), y - 1, z + 11, 11, 3, 4, 0x694135);
            tree(u, y, z + 12, 26);
            current = LOG;
        }
    } else {
        mushroom(x, y, z, 21 + site.variant, 3, autumn ? 0xdf6a13 : 0xd73c2b);
        int h = hmap[(x - 10) / 4][(y - 9) / 4];
        if (h > 16)
            mushroom(x - 10, y - 9, h, 11, 1, 0xff9730);
    }
}
