// Shop coordinates are local until mesh extraction reflects the entire island.
namespace market {
float center[3];

extern "C" const float *bamboo_island_market() {
    return center;
}

struct Plot {
    int x, y, z;
    int cost = 100000;
};

// A timber platform can span a few steps. Keep the river, trails and existing
// buildings intact, and prefer the two near banks over the ridge behind the house.
Plot locate(int w, int d) {
    Plot best{};
    for (int y = d; y <= S - d; y += 4) {
        for (int x = w; x <= S - w; x += 4) {
            // The cape has a small western skerry across from the boat. Let
            // the edge of its dock project over water, anchored to dry shore.
            bool dock = layout == CAPE && x <= 42 && y >= 36 && y <= 72;
            int cost = layout == CAPE ? abs(x - 34) + abs(y - 44) : abs(x - 102) + abs(y - 38);
            // Leave the boat and its foredeck visible from both mirrored views.
            if (layout == CAPE && y < 40 && x < 92 && x > 40)
                continue;
            if (cost >= best.cost || (built && abs(x - plan.cabin) < 32 &&
                                      abs(y - plan.yard) < 36))
                continue;

            int low = H, high = 0, land = 0;
            bool clear = true;
            for (int u = x - w; clear && u < x + w; u += 4) {
                for (int v = y - d; v < y + d; v += 4) {
                    int z = hmap[u / 4][v / 4];
                    if (z < 15 || z > 72 || passage(u, v, 4) || site.channel(u, v) ||
                        site.meadow(u, v) || site.pasture(u, v) || turningSpace(u, v)) {
                        clear = false;
                        break;
                    }
                    if (work->kinds[z - 1][v][u] != WATER)
                        land++;
                    low = min(low, z);
                    high = max(high, z);
                }
            }
            cost += (high - low) * 9 + high;
            if (!clear || land < 2 || cost >= best.cost || high - low > 12)
                continue;

            for (int v = y - d; clear && v < y + d; v++) {
                for (int u = x - w; clear && u < x + w; u++) {
                    int level = hmap[u / 4][v / 4];
                    int m = work->kinds[level - 1][v][u];
                    if (!work->a[level - 1][v][u] ||
                        !(m == GRASS || m == SNOW || m == SAND || m == SOIL || m == ROCK ||
                          (dock && m == WATER))) {
                        clear = false;
                        break;
                    }
                    for (int h = level; h < high + 18; h++) {
                        if (!work->a[h][v][u])
                            continue;
                        int material = work->kinds[h][v][u];
                        if (material == HERB || material == BLOOM || material == SNOW ||
                            material == LEAVES || material == NEEDLES)
                            continue;
                        clear = false;
                        break;
                    }
                }
            }
            if (clear)
                best = {x, y, high, cost};
        }
    }
    return best;
}

void build(const int (*parts)[8], int count) {
    // A half-scale stall fits on a narrow ledge in the alpine and cape layouts.
    Plot plot = locate(10, 8);
    bool small = !plot.z;
    if (small)
        plot = locate(6, 4);

    auto [x, y, z, cost] = plot;
    int w = small ? 5 : 10;
    int d = small ? 4 : 7;
    if (!z) {
        center[2] = 0;
        return;
    }

    for (int v = y - d; v < y + d; v++)
        for (int u = x - w; u < x + w; u++) {
            int ground = hmap[u / 4][v / 4];
            box(u, v, ground, 1, 1, z + 18 - ground, 0);
            if ((u == x - w + 1 || u == x + w - 2 || u == x) &&
                (v == y - d + 1 || v == y + d - 2)) {
                current = TIMBER;
                box(u, v, ground, 1, 1, z - ground, 0x80492b);
            }
        }

    for (int i = 0; i < count; i++) {
        auto p = parts[i];
        current = Surface(p[7]);
        if (small) {
            int u = (p[0] + 10) / 2 - 5;
            int v = (p[1] + 7) / 2 - 4;
            box(x + u, y + v, z + p[2] / 2, max(1, p[3] / 2), max(1, p[4] / 2),
                max(1, (p[5] + 1) / 2), p[6]);
        } else {
            box(x + p[0], y + p[1], z + p[2], p[3], p[4], p[5], p[6]);
        }
    }
    center[0] = plan.mirror ? S - y : x;
    center[1] = plan.mirror ? S - x : y;
    center[2] = z + (small ? 4 : 7);
}
} // namespace market
