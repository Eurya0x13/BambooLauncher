// Design the island and its inhabitants together. Each pair of adjacent stops
// defines one continuous shelf or one climb. The two ends are feeding places,
// lookouts or a shallow landing. Positions are in island space before mirroring.
enum Activity { LOOK, FORAGE, DRINK, PERCH, NEST, PADDLE };
struct Stop {
    int x, y, z, activity;
};
struct Hike {
    Stop nodes[9];
    int count, start, radius;
    void add(int x, int y, int z, int action = LOOK) {
        nodes[count++] = {x, y, z, action};
    }
    void origin(int x, int y, int z) {
        start = count;
        add(x, y, z, NEST);
    }
    struct Sample {
        float distance;
        int height;
    };
    Sample sample(float x, float y) const {
        float d = 1e6;
        int z = 0;
        for (int k = 1; k < count; k++) {
            auto p = nodes[k - 1], q = nodes[k];
            float dx = q.x - p.x, dy = q.y - p.y;
            float t = clamp(((x - p.x) * dx + (y - p.y) * dy) / (dx * dx + dy * dy), 0.f, 1.f);
            float u = x - p.x - dx * t, v = y - p.y - dy * t;
            float r = u * u + v * v;
            if (r >= d)
                continue;
            d = r;
            z = t < .5f ? p.z : q.z;
        }
        return {sqrtf(d) - radius, z};
    }
};
Hike lowerPath, upperPath;

void footpaths() {
    lowerPath = {};
    upperPath = {};
    auto &a = lowerPath;
    auto &b = upperPath;
    a.radius = site.species == PANDA ? 11 : 9;
    b.radius = 8;
    int x = site.x, y = site.y;
    int v = site.variant % 3 - 1, d = site.bank;
    int h = site.gx;
    bool turtle = site.guest == TURTLE;
    switch (layout) {
    case FARMS:
        a.add(19 + 2 * v, 15, 20, FORAGE);
        a.add(26, 28, 20);
        a.origin(x, y, 24);
        a.add(25, 60, 28);
        a.add(20 + 2 * d, 76, 32, PERCH);
        b.add(88 + 2 * v, 16, 20, FORAGE);
        b.add(98, 26, 20);
        b.origin(h, site.gy, 24);
        b.add(112 + v * 3, 54, 28);
        b.add(122, 63 + d * 2, 28, FORAGE);
        break;
    case GARDEN: {
        int bank = min(x - 30, max(site.trail + 24, x - 36));
        a.add(bank, 26 + v * 2, 24, FORAGE);
        a.add(x - 17, 31, 28);
        a.origin(x, y, 28);
        a.add(x + 21, 39 + v * 2, 32, PERCH);
        if (x < 79)
            a.add(x + 34, 34, 32, FORAGE);
        int east = min(123, h + 14);
        b.add(east, 58, 28, FORAGE);
        b.origin(h, 68, 28);
        b.add(h + v * 3, 83, 32);
        // Allow a full turn even on the plots with the cabin furthest east.
        b.add(max(h - 4, plan.cabin + 28), 100 + d, 36, PERCH);
        break;
    }
    case CAPE:
        b.add(95, 18 + d * 2, turtle ? 15 : 16, turtle ? PADDLE : DRINK);
        b.add(102, 29, turtle ? 15 : 16, turtle ? PADDLE : LOOK);
        b.origin(h, 42, 16);
        b.add(121 + v * 3, 54, turtle ? 18 : 20);
        b.add(124, 69, turtle ? 20 : 24, PERCH);
        break;
    case FALLS:
        a.radius = 7;
        a.add(x - 40, y - 14 + d, 32, FORAGE);
        a.add(x - 30, y, 28);
        a.add(x - 16, y, 29);
        a.origin(x, y, 29);
        a.add(x + 16, y, 29);
        a.add(x + 30, y, 28);
        a.add(x + 42, y - 13 - v * 3, 32, PERCH);
        break;
    case GROVE:
        b.add(51, 31 + d, 24, DRINK);
        b.add(69, 25, 28);
        b.origin(h, site.gy, 32);
        b.add(102, 34, 32);
        b.add(114 + 2 * v, 48, 36, PERCH);
        break;
    case LAKE:
        b.add(95, 31, 16, DRINK);
        b.origin(h, 45, 16);
        b.add(118, 48 + v * 2, 20);
        b.add(125, 69 + d * 2, 24, PERCH);
        break;
    case ALPINE: {
        a.add(44, 14 + d, 20, DRINK);
        a.origin(x, y, 24);
        a.add(68, 38, 28);
        a.add(62 + 3 * v, 52, 32);
        a.add(55 + 2 * d, 66, 36, PERCH);
        int step = site.guest == GOAT ? 6 : 4;
        b.add(131, 32 + v * 2, 56 - step * 4, FORAGE);
        b.add(126, 49, 56 - step * 3);
        b.add(124, 66, 56 - step * 2);
        b.add(114, 74, 56 - step);
        b.origin(h, 76, 56);
        b.add(81 - 2 * v, 72, 56 + step, PERCH);
        break;
    }
    case ARCH:
        a.add(81, 21 + d * 2, 16, DRINK);
        a.origin(x, y, 20);
        a.add(116, 30, 24);
        a.add(127, 44 + v * 2, 28, PERCH);
        b.add(42 + v * 2, 16, 16, DRINK);
        b.add(45, 35, 20);
        b.origin(h, 49, 24);
        b.add(18, 43, 28);
        b.add(13 + d, 28, 32, PERCH);
        break;
    }
}

// The same mask keeps the ground under the hooves, and the canopy above the ears.
// Store it once per terrain cell for the plant and outcrop passes.
struct Easement {
    float edge;
    int z;
    bool upper;
} corridor[36][36];
bool passage(int x, int y, float distance = 0) {
    return corridor[clamp(x / 4, 0, 35)][clamp(y / 4, 0, 35)].edge <= distance;
}
void layPaths() {
    footpaths();
    for (int i = 0; i < 36; i++)
        for (int j = 0; j < 36; j++) {
            int x = i * 4 + 2, y = j * 4 + 2;
            auto p = lowerPath.sample(x, y);
            auto q = upperPath.sample(x, y);
            bool upper = q.distance < p.distance;
            auto r = upper ? q : p;
            corridor[i][j] = {r.distance, r.height, upper};
        }
}
