// Find a continuous exposed wall on one of the two visible edges. Cut into dry
// stone only, keeping a complete roof, a rock floor and the back of the cavern.
void geode() {
    if (layout == CAPE || layout == FARMS || shape.form == 0)
        return;
    int side = 0, at = 0, size = 0, score = 0;
    for (int k = 0; k < 2; k++)
        for (int i = 4; i < 32; i++) {
            int z = 70;
            for (int j = i - 3; j <= i + 3; j++)
                for (int d = 0; d < 4; d++) {
                    const int u = k ? 35 - d : j, v = k ? j : d;
                    if (gap[u][v] < 0)
                        z = 0;
                    z = min(z, hmap[u][v]);
                }
            if (z < 23)
                continue;
            int rank = min(z, 41) + i * (k ? -1 : 1) / 6 + (shape.lean > 0 ? 4 * k : -4 * k);
            if (rank <= score)
                continue;
            score = rank;
            side = k;
            at = 4 * i + 2;
            size = min(z - 9, 22);
        }
    if (!score)
        return;
    const int stone = dry ? 0x864031 : snow ? 0x506e8a : mode == 5 ? 0x302946 : 0x3e4958;
    const int rim = dry ? 0xc47348 : snow ? 0x93c0de : mode == 5 ? 0x615285 : 0x757e92;
    const int crystal = dry ? 0xffb043 : snow ? 0x88e7ff : mode == 5 ? 0xb68cff : 0x59ded2;
    auto tile = [&](int u, int depth, int z, int w, int d, int h, int c) {
        if (side)
            box(S - depth - d, at + u, z, d, w, h, c);
        else
            box(at + u, depth, z, w, d, h, c);
    };
    for (int i = -6; i <= 5; i++)
        for (int j = 0; j < 6; j++) {
            int r = i < 0 ? -i - 1 : i;
            const int fall = r * r / 4 + j / 2;
            int height = size - 2 * fall;
            if (height < 3 || j > 5 - r / 2)
                continue;
            const int root = 4 + (r > 3 ? 2 : 0);
            current = ROCK;
            tile(i * 2, j * 2, root, 2, 2, height, 0);
            tile(i * 2, j * 2, root - 2, 2, 2, 2, tint(stone, .88 + rn() * .29));
            tile(i * 2, j * 2, root + height, 2, 2, 2, tint(j ? stone : rim, .88 + rn() * .23));
            if (j == 5 - r / 2)
                tile(i * 2, 2 * j + 2, root, 2, 2, height, tint(stone, .84 + rn() * .23));
        }
    // One crooked vein and a few smaller translucent crystal points.
    for (int n = 0; n < 7; n++) {
        const int u = n * 2 - 7;
        int h = min(size - 4, 2 + rr(n == 1 || n == 5 ? 10 : 5));
        int depth = 2 + rr(4);
        current = PROP;
        tile(u, depth, 4, 2, 2, h, tint(crystal, .47 + rn() * .22));
        current = GLOW;
        tile(u, depth - 1, 5, 1, 1, h - 1, crystal);
        tile(u, depth, 4 + h, 1, 1, 1, mix(crystal, 0xffffff, .68));
    }
}
void shoreline() {
    if (layout != LAKE && layout != CAPE)
        return;
    for (int i = 2; i < 34; i++)
        for (int j = 2; j < 34; j++) {
            int u = 4 * i, v = 4 * j;
            if (hmap[i][j] != 15 || gap[i][j] >= 0)
                continue;
            if (passage(u + 2, v + 2, 3))
                continue;
            if (site.channel(u + 2, v + 2) || site.pasture(u + 2, v + 2))
                continue;
            if (layout == CAPE && v < 42 && u > 22 && u < 90)
                continue;
            if (layout == LAKE && u < 82 && v < 58)
                continue;
            if (gap[i][j] < -11 || rr(5))
                continue;
            if (work->a[15][v + 2][u + 2])
                continue;
            if (snow) {
                current = PROP;
                box(u - 1, v, 15, 6, 4, 1, 0x90cbec);
                current = SNOW;
                box(u, v, 16, 4, 4, 1, 0xddf8ff);
                if (rr(2))
                    box(u + 2, v + 2, 17, 2, 2, 1, 0xf5ffff);
            } else if (layout == LAKE && !dry) {
                current = LEAVES;
                box(u, v, 15, 4, 2, 1, 0x437a52);
                box(u, v + 2, 15, 3, 2, 1, 0x508f4e);
                if (!rr(3)) {
                    current = BLOOM;
                    box(u + 1, v + 1, 16, 2, 2, 1, 0xff92c8);
                    box(u + 1, v + 1, 17, 1, 1, 1, 0xffebae);
                }
            }
        }
}
