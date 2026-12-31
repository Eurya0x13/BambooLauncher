// Contiguous furrows read as a field at card scale. Keep the grain heads
// level along a row and let whole beds ripen together.
void cropland() {
    int plots[36][20] = {};
    const int grain[] = {0xde9824, 0xf5c64c, 0x99b638, 0x73a740, 0xde7725};
    for (int j = 1; j < 19; j++)
        for (int i = 3; i < 34; i++) {
            int x = 4 * i, y = 4 * j, z = hmap[i][j];
            if (!z || gap[i][j] < 0 || work->a[z][y + 2][x + 2] || passage(x + 2, y + 2, 3))
                continue;
            int path = plan.cabin + int(6 * sin(y * .056 + plan.phase));
            if (abs(x - path) < 5) {
                current = PLANK;
                box(x, y, z - 1, 4, 4, 1, tint(0xbf8d5a, .93 + rn() * .11));
                continue;
            }
            if (i % 10 == 3 || j % 6 == 0 || i == 33)
                continue;
            plots[i][j] = z;
        }

    for (int j = 1; j < 19; j++)
        for (int i = 3; i < 34;) {
            int z = plots[i][j], end = i + 1;
            while (end < 34 && plots[end][j] == z)
                end++;
            if (z && end - i >= 3) {
                int variety = (i / 10 + 2 * (j / 6) + plan.shape) % 5;
                int c = grain[variety];
                if (pink)
                    c = j < 8 ? 0xe88899 : 0xb998d9;
                if (snow)
                    c = 0x527e78;
                int x = i * 4, y = j * 4, w = (end - i) * 4;
                current = SOIL;
                box(x, y, z - 1, w, 4, 1, 0x6e492c);
                current = BLOOM;
                int h = 2 + (j + variety) % 2;
                int sun = tint(c, .93f + rn() * .11f);
                box(x, y, z, w, 3, h, tint(c, .82f));
                box(x, y, z + h - 1, w, 3, 1, sun);
                if (snow) {
                    current = SNOW;
                    box(x, y, z + h, w, 3, 1, 0xf8ffff);
                } else {
                    for (int t = 1; t < w - 1; t += 3)
                        box(x + t, y, z + h - 1, 1, 2, 1, tint(sun, 1.10f));
                }
            }
            i = end;
        }
}
void sail(int x, int y) {
    current = TIMBER;
    for (int j = 0; j < 3; j++) {
        box(x - 9 - j, y - 3 - j, 15 + j, 18 + j * 2, 7 + j * 2, 1, j == 2 ? 0xc66b30 : 0x653c31);
    }
    box(x - 1, y, 18, 2, 2, 26, 0x603d30);
    current = PROP;
    for (int j = 0; j < 10; j++) {
        box(x - 11 + j, y, 20 + 2 * j, 10 - j, 1, 2, j < 2 ? 0xd45d32 : 0xffedc6);
        box(x + 2, y, 20 + 2 * j, 10 - j, 1, 2, 0xfff5d7);
    }
    box(x, y, 41, 8, 1, 4, 0xd74132);
}
void arches() {
    // Two irregular buttresses joined by a weathered stone arch.
    const int c = dry ? 0xc9713e : mode == 5 ? 0x515766 : 0x888480;
    const int r = 26 + rr(7) + shape.form;
    const int crown = 76 + 4 * shape.form;
    const int tilt = shape.lean * (site.variant % 3);
    for (int i = -12; i <= 12; i++)
        for (int j = -3; j <= 3; j++) {
            const int x = 70 + i * 4, y = 74 + j * 4;
            float d = abs(i) * 4;
            int floor = d < r ? int(35 + sqrtf(max(0.f, r * r - d * d))) : 14;
            int roof = int(crown - abs(i) * 1.35f - abs(j) * 2) + i * tilt / 2;
            floor = floor / 4 * 4;
            if (shape.form == 2)
                roof += max(0, 4 - abs(i - 5)) * 3;
            roof = max(floor + 5, roof);
            if (abs(i) > 9)
                roof = max(floor + 4, roof - (abs(i) - 9) * 6);
            roof = (roof + 3) / 4 * 4;
            if (abs(j) == 3 && abs(i) < 6)
                continue;
            for (int h = floor; h < roof; h += 4) {
                current = ROCK;
                box(x, y, h, 4, 4, 4, tint(c, .91f + .11f * ((h / 12) % 2) + rn() * .067f));
            }
            current = snow ? SNOW : dry ? SAND : GRASS;
            box(x, y, floor + 4 * ((roof - floor + 3) / 4), 4, 4, 2,
                snow  ? 0xffffff
                : dry ? 0xfcb875
                      : 0x8da54a);
        }
}
#include "sanctuary.hh"
void camp() {
    // Canvas A-frame, guy poles, pennant and a split log seat.
    current = TIMBER;
    box(80, 20, 16, 35, 33, 9, 0x6a4833);
    for (int n = 0; n < 11; n++) {
        current = PLANK;
        box(80, 20 + n * 3, 25, 35, 3, 1, n % 2 ? 0x91603a : 0x9a6843);
    }
    box(81, 21, 26, 10, 3, 3, 0x5f4835);
    current = LOG;
    box(83, 21, 29, 6, 3, 1, 0xb17346);
    current = METAL;
    for (int dx : {0, 13})
        box(101 + dx, 21, 26, 1, 4, 1, 0x574b42);
    for (int k = 0; k < 10; k++) {
        current = PROP;
        box(84 + k, 26, 26 + k * 2, 25 - 2 * k, 24, 2, k > 7 ? 0xffbe6b : 0xe16c2b);
        current = LOG;
        box(84 + k, 25, 26 + k * 2, 2, 2, 2, 0x77462b);
        box(107 - k, 25, 26 + k * 2, 2, 2, 2, 0x77462b);
        if (k < 6)
            box(90 + k, 25, 26 + k * 2, 13 - 2 * k, 2, 2, 0x452d2d);
    }
    current = TIMBER;
    box(112, 44, 26, 1, 1, 31, 0x493731);
    current = PROP;
    if (!animated)
        box(113, 44, 51, 10, 1, 6, 0xe84932);
    current = LOG;
    box(114, 30, 20, 4, 12, 7, 0x7d5238);
    current = EMBER;
    box(104, 20, 26, 6, 4, 1, 0xff9226);
    if (!animated)
        box(106, 21, 27, 3, 3, 5, 0xffad34);
}
int lampCount, lightX[8], lightY[8], lightZ[8];
void trailLight(int x, int y, int z) {
    // The pair of lights on the new landing replaces the last garden path lamp.
    if (layout == GARDEN && y >= plan.yard - 32 && abs(x - plan.cabin) <= 22)
        return;
    if (site.home == 5 && abs(x - plan.cabin) < 25 && abs(y - plan.yard + 19) < 6)
        return;
    if (passage(x, y, 5) || lampCount >= 8 || z <= 0 || site.meadow(x, y) || site.pasture(x, y))
        return;
    if (gap[x / 4][y / 4] < 0 && layout != LAKE)
        return;
    current = LOG;
    box(x - 1, y - 1, z - 3, 2, 2, 10, 0x77442b);
    current = METAL;
    box(x - 2, y - 2, z + 7, 4, 4, 1, 0x3e3331);
    current = LAMP;
    box(x - 2, y - 2, z + 8, 4, 4, 4, 0xffb83d);
    current = METAL;
    box(x - 3, y - 3, z + 12, 6, 6, 1, 0x3e3331);
    box(x - 2, y - 2, z + 13, 4, 4, 1, 0x513b38);
    lightX[lampCount] = x;
    lightY[lampCount] = y;
    lightZ[lampCount++] = z + 9;
}
void gardenPath() {
    for (int j = 4; j < (plan.yard - 14) / 4; j++) {
        int x = plan.cabin + int(9 * sin((j - 4) * .35));
        for (int k = -1; k <= 1; k++) {
            int i = x / 4 + k, h = hmap[i][j];
            if (h < 4 || gap[i][j] < 0 || site.meadow(i * 4 + 2, j * 4 + 2))
                continue;
            current = ROCK;
            box(i * 4, j * 4, h - 1, 4, 4, 1, rr(3) ? 0xb99a6b : 0x998167);
            box(i * 4, j * 4, h, 4, 4, 7, 0);
        }
        if (j % 6 == 4) {
            int i = x / 4 + (j % 12 < 6 ? 2 : -2);
            trailLight(i * 4 + 2, j * 4 + 2, hmap[i][j]);
        }
    }
}
void localities() {
    lampCount = 0;
    if (layout == GARDEN)
        gardenPath();
    if (layout == FARMS) {
        cropland();
        harvest();
        for (int j : {6, 12, 18}) {
            int i = (plan.cabin + int(8 * sin(j * 4 * .067 + plan.phase))) / 4 + 2;
            trailLight(i * 4 + 1, j * 4 + 1, hmap[i][j]);
        }
    }
    if (layout == CAPE && !animated)
        sail(66, 27);
    if (layout == ARCH) {
        arches();
        pendants();
        for (int i : {14, 23})
            trailLight(i * 4 + 1, 65, hmap[i][16]);
    }
    if (layout == GROVE)
        grove();
    if (layout == ALPINE)
        camp();
    if (layout == LAKE) {
        trailLight(49, 47, 20);
        current = LOG;
        for (int x : {56, 74})
            for (int y : {40, 51})
                box(x, y, 10, 2, 2, 12, 0x62402e);
        current = PLANK;
        for (int i = 0; i < 11; i++)
            box(43 + i * 3, 40, 18, 3, 13, 2, tint(0xae6839, .87 + rn() * .24));
        current = TIMBER;
        box(71, 40, 20, 2, 2, 12, 0x5e402f);
        current = LAMP;
        box(70, 39, 32, 4, 4, 5, 0xffbf44);
        current = METAL;
        box(69, 38, 37, 6, 6, 2, 0x362734);
    }
}
