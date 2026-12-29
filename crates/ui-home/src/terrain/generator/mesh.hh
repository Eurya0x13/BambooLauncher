// Same 17-byte face layout as the five baked worlds.
unsigned char packed[180000 * 17];
int length;
// The first 19 entries are world-space camera and light anchors. The rest are
// local simulation coordinates; the renderer mirrors the whole rig at its root.
int targets[57];
extern "C" unsigned char *bamboo_island_faces() {
    return packed;
}
extern "C" int *bamboo_island_markers() {
    return targets;
}
// One bit per exposed cell. Iterate the voxel storage once in row order,
// then enumerate only visible cells in the same plane order as the demo.
struct Row {
    using Word = unsigned long long;
    Word bits[(H + 63) / 64];

    void set(int u) {
        bits[u / 64] |= Word(1) << (u % 64);
    }

    bool test(int u) const {
        return bits[u / 64] & (Word(1) << (u % 64));
    }

    void erase(int u) {
        bits[u / 64] &= ~(Word(1) << (u % 64));
    }
};

// The camera stays above the horizon. Keep cave roofs in the voxel field
// for lighting, but never build their downward-facing surfaces.
struct Exposure {
    Row sides[4][S][H];
    Row roof[H][S];

    void collect() {
        std::memset(this, 0, sizeof(*this));
        for (int z = 0; z < activeZ; z++) {
            for (int y = 0; y < S; y++) {
                const OccWord *row = occ[z][y];
                if (!(row[0] | row[1] | row[2]))
                    continue;
                const OccWord *ym = y > 0 ? occ[z][y - 1] : nullptr;
                const OccWord *yp = y + 1 < S ? occ[z][y + 1] : nullptr;
                const OccWord *zp = z + 1 < activeZ ? occ[z + 1][y] : nullptr;

                for (int w = 0; w < 3; w++) {
                    const OccWord cur = row[w];
                    if (!cur)
                        continue;
                    const int base = w << 6;
                    roof[z][y].bits[w] = cur & ~(zp ? zp[w] : 0ULL);

                    const OccWord prevBit = w > 0 ? (row[w - 1] >> 63) : 0ULL;
                    OccWord expXm = cur & ~((cur << 1) | prevBit);
                    while (expXm) {
                        sides[0][base + std::countr_zero(expXm)][z].set(y);
                        expXm &= expXm - 1;
                    }

                    const OccWord nextBit = w < 2 ? (row[w + 1] << 63) : 0ULL;
                    OccWord expXp = cur & ~((cur >> 1) | nextBit);
                    while (expXp) {
                        sides[1][base + std::countr_zero(expXp)][z].set(y);
                        expXp &= expXp - 1;
                    }

                    OccWord expYm = cur & ~(ym ? ym[w] : 0ULL);
                    while (expYm) {
                        sides[2][y][base + std::countr_zero(expYm)].set(z);
                        expYm &= expYm - 1;
                    }

                    OccWord expYp = cur & ~(yp ? yp[w] : 0ULL);
                    while (expYp) {
                        sides[3][y][base + std::countr_zero(expYp)].set(z);
                        expYp &= expYp - 1;
                    }
                }
            }
        }
    }
};

extern "C" int bamboo_island_mesh(unsigned code, int biome, bool excavate,
                                  const int (*shop)[8], int count) {
    animated = true;
    std::memset(a, 0, sizeof(a));
    std::memset(kinds, 0, sizeof(kinds));
    mode = biome;
    build(code);
    decorate(shop, count);
    cave = {};
    if (excavate)
        cutaway(code);
    if (plan.mirror) {
        if (cave.width)
            cave.reflect();
        for (int z = 0; z < H; z++)
            for (int y = 0; y < S; y++)
                for (int x = 0; x < S - y - 1; x++) {
                    int &la = a[z][y][x];
                    int &ra = a[z][S - 1 - x][S - 1 - y];
                    if (!(la | ra))
                        continue;
                    int ta = la;
                    la = ra;
                    ra = ta;
                    unsigned char &lk = kinds[z][y][x];
                    unsigned char &rk = kinds[z][S - 1 - x][S - 1 - y];
                    unsigned char tk = lk;
                    lk = rk;
                    rk = tk;
                }
    }
    gatherLight();

    std::memset(targets, 0, sizeof(targets));
    auto point = [](int k, int x, int y, int z) {
        targets[k] = plan.mirror ? S - y : x;
        targets[k + 1] = plan.mirror ? S - x : y;
        targets[k + 2] = z;
    };
    point(0, site.x, site.y, site.z);
    point(6, plan.cabin, plan.yard, platform + (site.home == 2 ? 38 : site.home == 5 ? 22 : 12));
    if (layout == GROVE)
        point(6, 72, 72, 41);
    if (layout == ALPINE)
        point(6, 100, 36, 36);
    if (layout == ARCH)
        point(6, 72, 72, 62);
    point(9, plan.cabin, plan.yard - 10, platform + 7);
    if (site.home == 2)
        point(9, plan.cabin, plan.yard, platform + 44);
    if (layout == GROVE)
        point(9, 72, 72, 47);
    if (layout == ALPINE)
        point(9, 107, 23, 29);
    if (layout == ARCH)
        point(9, 72, 62, 53);
    const int field[] = {plan.mirror,
                         site.home,
                         site.variant,
                         plan.cabin,
                         plan.yard,
                         platform,
                         site.x,
                         site.y,
                         site.z,
                         site.species,
                         site.roam,
                         site.pondX,
                         site.pondY,
                         site.swim,
                         site.guest,
                         site.gx,
                         site.gy,
                         site.gz,
                         int(code % 6283),
                         plan.lower,
                         plan.upper,
                         river(plan.lower),
                         river(plan.upper),
                         plan.crest};
    static_assert(sizeof(field) == 24 * sizeof(int));
    std::memcpy(targets + 19, field, sizeof(field));
    targets[12] = layout;
    targets[43] = cave.start;
    targets[44] = cave.east;
    targets[45] = built;
    targets[46] = cave.width;
    targets[47] = cave.height;
    targets[48] = cave.depth;
    for (int n = 0; n < 2; n++) {
        auto light = cave.lights[n];
        int k = 49 + n * 4;
        targets[k] = light.x;
        targets[k + 1] = light.y;
        targets[k + 2] = light.z;
        targets[k + 3] = light.tone;
    }
    for (int j = 0; j < 2; j++) {
        int x = j < lampCount ? lightX[j] : river(plan.bridge) + (j ? 19 : -19);
        int y = j < lampCount ? lightY[j] : plan.bridge + bridgeSide;
        int z = j < lampCount ? lightZ[j] : layout == FALLS ? 37 : -200;
        point(13 + j * 3, x, y, z);
    }
    length = 0;
    static Exposure visible;
    visible.collect();

    const int dims[] = {S, S, activeZ};
    for (int face : {0, 1, 2, 3, 5}) {
        const int axis = face / 2, b = (axis + 1) % 3, d = (axis + 2) % 3;
        const int sign = face % 2 ? 1 : -1;
        for (int k = 0; k < dims[axis]; k++) {
            Row *plane = face == 5 ? visible.roof[k] : visible.sides[face][k];
            int p[3];
            p[axis] = k;

            auto value = [&](int u, int v) {
                p[b] = u;
                p[d] = v;
                int x = p[0], y = p[1], z = p[2];
                return unsigned(a[z][y][x]) | (unsigned(kinds[z][y][x]) << 24);
            };
            for (int v = 0; v < dims[d]; v++) {
                int base = 0;
                for (auto &word : plane[v].bits) {
                    while (word) {
                        const int u = base + std::countr_zero(word);
                        const unsigned c = value(u, v);
                        int w = 1, h = 1;
                        while (w < 4 && u + w < dims[b] && plane[v].test(u + w) &&
                               value(u + w, v) == c)
                            w++;
                        while (h < 4 && v + h < dims[d]) {
                            int i = 0;
                            while (i < w && plane[v + h].test(u + i) && value(u + i, v + h) == c)
                                i++;
                            if (i < w)
                                break;
                            h++;
                        }
                        for (int j = 0; j < h; j++) {
                            for (int i = 0; i < w; i++)
                                plane[v + j].erase(u + i);
                        }

                        if (length + 17 > int(sizeof(packed)))
                            return 0;
                        auto out = packed + length;
                        length += 17;
                        out[axis] = k + (sign > 0);
                        out[b] = u;
                        out[d] = v;
                        out[3] = face + 8 * (c >> 24);
                        out[4] = w;
                        out[5] = h;
                        out[6] = c >> 16;
                        out[7] = c >> 8;
                        out[8] = c;
                        for (int j = 0; j < 4; j++) {
                            p[b] = u + (j & 1 ? w - 1 : 0);
                            p[d] = v + (j & 2 ? h - 1 : 0);
                            int x = p[0], y = p[1], z = p[2];
                            int sun = 0;
                            for (int t = 0; t < 3; t++) {
                                int dz =
                                    sunMap[t][y + int(ly[t] * z + .5f)][x + int(lx[t] * z + .5f)] -
                                    z;
                                if (dz < 2)
                                    sun += face == 5 ? 62 : face == 2 ? 47 : face == 0 ? 33 : 0;
                            }
                            out[9 + j * 2] = 255 * ambient(x, y, z, axis, sign);
                            out[10 + j * 2] = sun;
                        }
                    }
                    base += 64;
                }
            }
        }
    }
    if (caldera())
        point(3, 72 + site.bank * 4, 110, 91 + site.variant * 2);
    else
        targets[5] = -200;
    return length;
}

// Routes stay in actor-local space, even when the island was mirrored for display.
// Two short trails and a byte per terrain column travel with the mesh, never per frame.
extern "C" unsigned char *bamboo_island_paths() {
    static unsigned char data[80 + 36 * 36];
    std::memset(data, 0, 80);

    auto pack = [](const Hike &trail, unsigned char *p) {
        p[0] = trail.count;
        p[1] = trail.start;
        p[2] = trail.radius;
        for (int i = 0; i < trail.count; i++) {
            auto [x, y, z, action] = trail.nodes[i];
            int k = 4 + 4 * i;
            p[k] = x;
            p[k + 1] = y;
            p[k + 2] = z;
            p[k + 3] = action;
        }
    };
    pack(lowerPath, data);
    pack(upperPath, data + 40);
    for (int j = 0; j < 36; j++)
        for (int i = 0; i < 36; i++) {
            data[80 + i + 36 * j] = hmap[i][j];
        }
    return data;
}
