// A cliff can drop into water, but a pool cannot have a lower dry tile next to it.
// Resolve constraints from fixed foundations and animal paths before adding banks.
bool protectedSite(int x, int y) {
    if (passage(x, y, 3.5f) || site.meadow(x, y) || site.pasture(x, y))
        return true;
    if (layout == ALPINE && x >= 80 && x < 116 && y >= 20 && y <= 50)
        return true;
    if (layout == FALLS && abs(y - plan.bridge) < 8 && abs(x - site.x) < 26)
        return true;
    if (layout == GROVE && hypot(x - 72, y - 72) < 28)
        return true;
    return built && abs(x - plan.cabin) <= 17 && y >= plan.yard - 21 && y <= plan.yard + 14;
}
void sculptShore(int i, int j, int level, bool wet) {
    int z = hmap[i][j];
    int x = i * 4, y = j * 4;
    if (level <= 0 || z == level)
        return;
    if (wet) {
        int color = work->a[z - 1][y][x];
        current = WATER;
        box(x, y, level, 4, 4, z - level, 0);
        box(x, y, level - 4, 4, 4, 4, color);
    } else {
        current = ROCK;
        int c = snow ? 0x93a9bb : dry ? 0xcd7642 : mode == 5 ? 0x495067 : 0x898579;
        box(x, y, z - 2, 4, 4, level - z + 1, tint(c, .92f + rn() * .14f));
        current = snow ? SNOW : dry ? SAND : GRASS;
        box(x, y, level - 1, 4, 4, 1,
            snow     ? 0xe7f8ff
            : dry    ? 0xffbe78
            : autumn ? 0xb99a42
                     : 0x819e47);
    }
    hmap[i][j] = level;
}
void watershed() {
    for (int i = 0; i < 36; i++)
        for (int j = 0; j < 36; j++) {
            int level = hmap[i][j];
            if (gap[i][j] >= 0 || !level)
                continue;
            auto adjacent = [&](int u, int v) {
                if (unsigned(u) >= 36 || unsigned(v) >= 36 || gap[u][v] < 0)
                    return;
                int bank = hmap[u][v];
                if (bank >= level)
                    return;
                if (protectedSite(u * 4 + 2, v * 4 + 2))
                    level = bank - 1;
                else
                    sculptShore(u, v, level + 1, false);
            };
            adjacent(i - 1, j);
            adjacent(i + 1, j);
            adjacent(i, j - 1);
            adjacent(i, j + 1);
            sculptShore(i, j, level, true);
        }
}
