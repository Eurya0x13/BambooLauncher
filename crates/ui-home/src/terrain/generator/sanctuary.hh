void grove() {
    int base = snow ? 0x536987 : dry ? 0x98482f : 0x3e5053;
    int rim = snow ? 0xade5fb : dry ? 0xffba67 : mode == 5 ? 0x70dfcd : 0x96ada5;
    int moss = snow ? 0xeaffff : dry ? 0xe99948 : pink ? 0xcd7799 : 0x598446;
    int rune = mode == 5 || snow ? 0x91fcff : 0xffd77b;
    // A ruined processional pavement. Leave gaps for moss and exposed soil.
    for (int i = -7; i <= 7; i++)
        for (int j = -7; j <= 7; j++) {
            int r = i * i + j * j;
            if (r > 41 || r < 16 || rr(6) == 0)
                continue;
            current = ROCK;
            box(70 + 4 * i, 70 + 4 * j, 27, 4, 4, 2, tint(r > 30 ? base : rim, .64 + rn() * .33));
            if (!dry && rr(5) == 0) {
                current = snow ? SNOW : LEAVES;
                box(70 + 4 * i, 70 + 4 * j, 29, 2 + rr(3), 2, 1, moss);
            }
        }
    for (int k = 0; k < 10; k++) {
        float angle = k * 6.283f / 10;
        int x = 72 + int(25 * cos(angle)), y = 72 + int(25 * sin(angle));
        int height = x - y > 16 ? 3 + rr(6) : 13 + rr(16);
        if (k == 3) {
            height = 34;
            for (int u = x - 8; u <= x + 8; u += 4)
                for (int v = y - 8; v <= y + 8; v += 4) {
                    height = max(height, min(77, hmap[u / 4][v / 4] - 36));
                }
        }
        if (k == 6 && site.variant % 2)
            height = 7;
        current = ROCK;
        box(x - 6, y - 6, 23, 12, 12, 8, base);
        box(x - 5, y - 5, 31, 10, 10, 2, rim);
        for (int i = 0; i < height; i += 4) {
            box(x - 4, y - 4, 33 + i, 8, 8, 4, tint(rim, .63 + rn() * .2));
            box(x - 3, y - 3, 33 + i, 6, 6, 4, base);
            for (int a : {-4, 2})
                for (int b : {-4, 2}) {
                    box(x + a, y + b, 33 + i, 2, 2, 4, tint(base, .97 + rn() * .22));
                }
        }
        int crown = 33 + 4 * ((height + 3) / 4);
        current = METAL;
        box(x - 5, y - 5, crown, 10, 10, 2, base);
        current = ROCK;
        box(x - 6, y - 6, crown + 2, 12, 12, 2, tint(rim, .91));
        current = snow ? SNOW : dry ? SAND : LEAVES;
        box(x - 5, y - 5, crown + 4, 10, 10, 2, moss);
        if (k == 3) {
            site.x = x;
            site.y = y;
            site.z = crown + 6;
        }
        if (height > 11) {
            int h = crown - 8;
            current = METAL;
            box(x + 4, y - 2, h - 3, 1, 4, 8, base);
            box(x - 2, y - 5, h - 3, 4, 1, 8, base);
            current = EMBER;
            box(x + 5, y - 1, h - 2, 1, 2, 5, rune);
            box(x + 5, y - 2, h + 2, 1, 2, 1, rune);
            box(x + 5, y, h - 2, 1, 2, 1, rune);
            box(x - 1, y - 6, h - 2, 2, 1, 5, rune);
            box(x - 2, y - 6, h + 2, 2, 1, 1, rune);
            box(x, y - 6, h - 2, 2, 1, 1, rune);
            if (!dry && !snow) {
                for (int t = 0; t < 4; t++) {
                    current = LEAVES;
                    int d = 2 + rr(height - 2);
                    box(x - 5 + t, y - 6, crown + 5 - d, 1, 1, d, t % 2 ? 0x4a813f : 0x8daa42);
                }
            }
        }
    }
    // A bronze-lined hearth. Its flames are articulated separately on the home screen.
    current = ROCK;
    for (int j = 0; j < 4; j++) {
        box(61 + j, 61 + j, 28 + 2 * j, 22 - j * 2, 22 - j * 2, 2, j % 2 ? base : rim);
    }
    current = METAL;
    box(66, 66, 36, 12, 12, 4, 0x45404a);
    box(65, 65, 39, 14, 14, 2, 0xb6783a);
    box(66, 66, 41, 12, 12, 1, 0x512e30);
    current = EMBER;
    box(67, 67, 42, 10, 10, 1, 0xff9231);
    if (animated)
        return;
    for (int i = 0; i < 15; i++) {
        const int sx = 67 + rr(8);
        const int sy = 67 + rr(8);
        box(sx, sy, 43, 3, 3, 3 + rr(9), i % 3 ? 0xff8129 : 0xffce52);
    }
}
void pendants() {
    for (int i = -8; i < 9; i++) {
        int x = 72 + 4 * i, y = 62;
        int s = 26;
        while (s < 90 && !work->a[s][y][x])
            s++;
        if (s >= 89 || s < 40 || rr(4) == 0)
            continue;
        int length = min(s - 25, 6 + rr(18));
        for (int k = 0; k < length; k++) {
            current = dry ? SAND : snow ? SNOW : LEAVES;
            int hue = dry ? 0xcc7843 : snow ? 0xaff2ff : k % 3 ? 0x507f33 : 0x83a744;
            box(x, y, s - k - 1, 1, 2, 1, hue);
            if (k % 4 == 1)
                box(x + (k % 8 == 1 ? 1 : -1), y, s - k - 2, 1, 2, 2, hue);
        }
        if (i % 3 == 0) {
            current = METAL;
            box(x - 1, y - 1, s - length - 1, 3, 3, 1, 0x504339);
            current = EMBER;
            box(x - 1, y - 1, s - length - 4, 3, 3, 3, 0xffbf56);
            current = METAL;
            box(x - 1, y - 1, s - length - 5, 3, 3, 1, 0x504339);
        }
    }
}
void harvest() {
    // Two split rails leave the route to the upper pasture open.
    int x = site.x + 13, y = site.y - 10;
    for (int k = 0; k < 4; k++) {
        int u = x + (k == 3 ? -8 : 0), v = y + min(k, 2) * 10;
        int z = hmap[u / 4][v / 4];
        current = LOG;
        box(u, v, z - 4, 2, 2, 10, 0x674530);
        box(u, v, z + 6, 2, 2, 1, 0xe4b878);
        current = TIMBER;
        for (int h : {2, 4}) {
            if (k < 2)
                box(u, v, site.z + h, 1, 11, 1, 0xbf8651);
            if (k == 3)
                box(u, v, site.z + h, 8, 1, 1, 0xb67644);
        }
    }
    for (int i = 0; i < 3; i++) {
        int u = site.x - 20 + (i == 1 ? 5 : i == 2 ? 2 : 0);
        int v = site.y - 1;
        int z = hmap[(u + 2) / 4][v / 4] + (i == 2 ? 4 : 0);
        current = HERB;
        box(u, v, z, 5, 5, 4, 0xe7b447);
        current = TIMBER;
        box(u + 2, v, z, 1, 5, 4, 0xa15c28);
    }
}
