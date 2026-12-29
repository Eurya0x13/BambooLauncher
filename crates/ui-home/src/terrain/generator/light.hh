// Static orthographic pass. Draw exposed faces back to front, then resolve four samples.
constexpr int W = 768, T = 720, SS = 2;
int widthPx, heightPx;
unsigned buffer[T * W * SS * SS], pixels[T * W];
unsigned char sunMap[3][340][310];
int tops[S][S];
float ox, oy, scale, rx, ry, sx, sy, sz;
bool dark;
int bridgeX;
using OccWord = unsigned long long;
OccWord occ[H][S][3];
int activeZ;

inline bool solid(int x, int y, int z) {
    return unsigned(x) < S && unsigned(y) < S && unsigned(z) < H && a[z][y][x];
}
inline bool solidOcc(int x, int y, int z) {
    return unsigned(x) < S && unsigned(y) < S && unsigned(z) < unsigned(activeZ) &&
           ((occ[z][y][x >> 6] >> (x & 63)) & 1ULL);
}
inline unsigned hash(unsigned x) {
    x ^= x >> 16;
    x *= 0x7feb352d;
    x ^= x >> 15;
    x *= 0x846ca68b;
    return x ^ (x >> 16);
}
constexpr float lx[] = {.52, .42, .62}, ly[] = {.75, .81, .69};
void gatherLight() {
    float upper = 0, bottom = 999, left = 999, right = 0;
    std::memset(sunMap, 0, sizeof(sunMap));
    std::memset(tops, 0, sizeof(tops));
    if (animated) {
        std::memset(occ, 0, sizeof(occ));
        activeZ = 0;
        // Build an L2-resident 1-bit occupancy grid while sweeping rays upward.
        for (int k = 0; k < H; k++) {
            int dx[3], dy[3];
            for (int j = 0; j < 3; j++) {
                dx[j] = int(lx[j] * k + .5f);
                dy[j] = int(ly[j] * k + .5f);
            }

            bool anyInSlice = false;
            for (int y = 0; y < S; y++) {
                const int *row = a[k][y];
                OccWord words[3] = {0, 0, 0};
                for (int x = 0; x < S; x += 4) {
                    int r0 = row[x], r1 = row[x + 1], r2 = row[x + 2], r3 = row[x + 3];
                    if (!(r0 | r1 | r2 | r3))
                        continue;
                    OccWord m = (OccWord(r0 != 0)) | (OccWord(r1 != 0) << 1) |
                                (OccWord(r2 != 0) << 2) | (OccWord(r3 != 0) << 3);
                    words[x >> 6] |= m << (x & 63);
                }
                if (!(words[0] | words[1] | words[2]))
                    continue;

                anyInSlice = true;
                occ[k][y][0] = words[0];
                occ[k][y][1] = words[1];
                occ[k][y][2] = words[2];

                for (int wi = 0; wi < 3; wi++) {
                    OccWord word = words[wi];
                    while (word) {
                        int x = (wi << 6) + std::countr_zero(word);
                        word &= word - 1;
                        tops[y][x] = k + 1;
                        if (k + 1 < H && x && y && a[k + 1][y][x] && a[k][y - 1][x] &&
                            a[k][y][x - 1])
                            continue;

                        for (int j = 0; j < 3; j++)
                            sunMap[j][y + dy[j]][x + dx[j]] = k;
                    }
                }
            }
            if (anyInSlice)
                activeZ = k + 1;
        }
        return;
    }

    for (int k = 0; k < H; k++) {
        int dx[3], dy[3];
        for (int j = 0; j < 3; j++) {
            dx[j] = int(lx[j] * k + .5f);
            dy[j] = int(ly[j] * k + .5f);
        }

        for (int y = 0; y < S; y++) {
            for (int x = 0; x < S; x++) {
                if (!a[k][y][x])
                    continue;
                tops[y][x] = k + 1;
                if (k + 1 < H && x && y && a[k + 1][y][x] && a[k][y - 1][x] && a[k][y][x - 1])
                    continue;

                for (int j = 0; j < 3; j++)
                    sunMap[j][y + dy[j]][x + dx[j]] = k;
            }
        }
    }

    for (int y = 0; y < S; y++) {
        for (int x = 0; x < S; x++) {
            if (!tops[y][x])
                continue;
            left = min(left, rx * x + ry * y);
            right = max(right, rx * (x + 1) + ry * (y + 1));
            upper = max(upper, sy * (y + 1) + sx * x + sz * tops[y][x]);
            bottom = min(bottom, sy * y + sx * (x + 1));
        }
    }

    scale = SS * min(widthPx * .965f / (right - left), heightPx * .95f / (upper - bottom));
    ox = (widthPx * SS - (right + left) * scale) * .5f;
    oy = (heightPx * SS + (upper + bottom) * scale) * .5f;
}
template <bool UseOcc>
inline float ambientImpl(int x, int y, int z, int axis, int sign) {
    const int ax = axis == 0, ay = axis == 1, az = axis == 2;
    float shade = 0;
    for (int d : {1, 3, 7, 14}) {
        int u = x + (sign ? sign : 1) * ax * (1 + d / 2);
        int v = y + (sign ? sign : -1) * ay * (1 + d / 2);
        int w = z + (sign < 0 ? -az : az) * (1 + d / 2);
        int n = 0;
        for (int f : {-1, 1}) {
            if constexpr (UseOcc) {
                n += solidOcc(u + d * f * (1 - ax), v + d * f * ax, w);
                n += solidOcc(u, v + d * f * az, w + d * f * (1 - az));
            } else {
                n += solid(u + d * f * (1 - ax), v + d * f * ax, w);
                n += solid(u, v + d * f * az, w + d * f * (1 - az));
            }
        }
        shade += n * (d == 1 ? .074f : d == 3 ? .057f : d == 7 ? .045f : .027f);
    }
    return max(.16f, 1 - shade);
}
float ambient(int x, int y, int z, int axis, int sign = 0) {
    return animated ? ambientImpl<true>(x, y, z, axis, sign)
                    : ambientImpl<false>(x, y, z, axis, sign);
}
inline unsigned byte(float n) {
    return unsigned(clamp(n, 0.f, 255.f));
}
unsigned shade(int x, int y, int z, int axis) {
    int m = kinds[z][y][x];
    V albedo = rgb(a[z][y][x]);
    float noise = (hash((z * S + y) * S + x) & 1023) / 1024.f - .5f;
    float sky = ambient(x, y, z, axis);
    float sun = 0;
    if (axis) {
        for (int j = 0; j < 3; j++) {
            int dz = sunMap[j][y + int(ly[j] * z + .5f)][x + int(lx[j] * z + .5f)] - z;
            sun += dz < 2 ? 1.f : dz < 4 ? .2f : 0.f;
        }
        sun *= axis == 2 ? .245f : .18f;
    }
    float top = axis == 2 ? 1.f : .735f;
    V ambientLight = V{.116, .106, .112} + V{.379, .491, .616} * (sky * .71f + sqrtf(sky) * .29f);
    V day = albedo * (ambientLight * top + V{.836, .712, .51} * sun) + V{4, 7, 11};
    V night =
        albedo * (ambientLight * V{.53, .67, .86} * top + V{.17, .29, .49} * sun) + V{3, 7, 16};
    V c = dark ? night : day;
    if (m == SNOW && axis == 2)
        c = c * .95f;
    if (m == WATER) {
        float streak = (hash(x * 17) & 255) / 255.f;
        c = dark ? night * .78f + V{1, 28, 43}
                 : day * .32f + albedo * V{.54, .64, .67} + V{4, 14, 22};
        if (axis == 2) {
            float wave = sin(x * .73 + y * 1.2) + cos(y * 1.74 - x * .53);
            c = c * (.975f + wave * .059f);
            if (wave > 1.77)
                c = c + V{45, 64, 72} * (dark ? .47f : .94f);
        } else if (layout == CAPE) {
            c = c * (.64f + z * .025f) + V{2, 11, 14};
            if (z == 14)
                c = c + V{37, 59, 70};
        } else {
            c = c * (.83f + .24f * streak) +
                V{32, 57, 74} * float(max(0., sin(z * .72 + streak * 13)));
        }
    } else if (m == GLOW) {
        c = albedo * (dark ? 1.13f : 1.f) + V{16, 6, 1};
    } else if (m == LAMP || m == EMBER) {
        c = dark ? V{255, 197, 78} : V{255, 205, 115};
        if (axis == 1 && z > 54 && (x % 6 == 0 || z % 6 == 0))
            c = c * .37f;
    } else if (m == FOAM)
        c = c * .54f + albedo * (dark ? .25f : .48f);
    else if (m == LEAVES || m == NEEDLES)
        c = c * V{1.045, 1.04, .97} * (1 + noise * .28f);
    else if (m == HERB && !axis)
        c = c * V{1.03, .78, .9};
    else if (m == ROOF)
        c = c * ((x % 4 == 0) ? .90f : 1.04f);
    else if (m == CREATURE)
        c = albedo * (.4f * top) + c * .65f;
    if (dark) {
        const int dx = x - bridgeX;
        const int dy = y - plan.bridge;
        int bx = x - plan.cabin, by = y - plan.yard + 10, bz = z - platform - 7;
        if (layout == GROVE) {
            bx = x - 72;
            by = y - 72;
            bz = z - 41;
        }
        if (layout == ALPINE) {
            bx = x - 106;
            by = y - 24;
            bz = z - 29;
        }
        if (layout == ARCH) {
            bx = x - 75;
            by = y - 66;
            bz = z - 33;
        }
        if (layout == CAPE)
            bz = z - platform - 45;
        const float g = 1.f / (1 + .024f * (bx * bx + by * by + bz * bz));
        const int u = abs(dx) - 19, v = dy - bridgeSide, h = z - 37;
        const float lamp = layout == FALLS ? 1.f / (1 + .05f * (u * u + v * v + h * h)) : 0;
        c = c + V{222, 114, 28} * (g + lamp);
        for (int i = 0; i < lampCount; i++) {
            int u = x - lightX[i], v = y - lightY[i], w = z - lightZ[i];
            int d = u * u + v * v + w * w;
            if (d < 625)
                c = c + V{200, 113, 30} * (1.f / (1 + .031f * d) - .049f);
        }
    }
    if (dark && m == PROP)
        c = c + V{46, 58, 34};
    if (dark && m == LAMP)
        c = c + V{18, 9, 1};
    if (cave.contains(x, y, z)) {
        if (m == GLOW || m == LAMP)
            c = albedo;
        for (int i = 0; i < 2; i++) {
            auto source = cave.lights[i];
            if (!source.tone)
                continue;
            int dx = x - source.x;
            int dy = y - source.y;
            int dz = z - source.z;
            float r = (dx * dx + dy * dy + dz * dz) / (i ? 81.f : 169.f);
            if (r >= 1.f)
                continue;

            V hue = source.tone == 1 ? V{1.f, .45f, .105f}
                    : source.tone == -1 ? V{.18f, .69f, 1.f}
                                        : V{.72f, .27f, 1.f};
            float energy = (dark ? 144.f : 70.f) * (i ? .48f : 1.f);
            c = c + hue * (energy * (1 - r) * (1 - r) / (1 + 5.f * r));
        }
    }
    c = c * (1 + noise * .082f);
    return byte(c.x) | (byte(c.y) << 8) | (byte(c.z) << 16) | 0xff000000u;
}
struct Edge {
    float x, y;
};
inline void quad(float u, float v, Edge a, Edge b, unsigned color) {
    float det = 1.f / (a.x * b.y - a.y * b.x);
    float dx = b.y * det, dy = -b.x * det, ex = -a.y * det, ey = a.x * det;
    int x0 = max(0, int(u)), x1 = min(widthPx * SS, int(u + a.x + b.x + 1));
    int y0 = max(0, int(v + min(a.y, 0.f) + min(b.y, 0.f)));
    int y1 = min(heightPx * SS, int(v + max(a.y, 0.f) + max(b.y, 0.f) + 1));
    for (int y = y0; y < y1; y++) {
        float p = (x0 + .5f - u) * dx + (y + .5f - v) * dy;
        float q = (x0 + .5f - u) * ex + (y + .5f - v) * ey;
        for (int x = x0; x < x1; x++, p += dx, q += ex) {
            if (p >= -.0001f && p <= 1.0001f && q >= -.0001f && q <= 1.0001f)
                buffer[y * widthPx * SS + x] = color;
        }
    }
}
void draw() {
    float yaw = .69f + (plan.phase - 3.14f) * .038f;
    float tilt = .52f;
    rx = sin(yaw);
    ry = cos(yaw);
    sx = -ry * sin(tilt);
    sy = rx * sin(tilt);
    sz = cos(tilt);
    gatherLight();
    Edge X{rx * scale, -sx * scale}, Y{ry * scale, -sy * scale}, Z{0, -sz * scale};
    // Ordinary thumbnails only touch the first quarter of the large scratch buffer.
    std::memset(buffer, 0, sizeof(unsigned) * widthPx * heightPx * SS * SS);
    for (int y = S - 1; y >= 0; y--)
        for (int x = 0; x < S; x++) {
            float u = ox + x * X.x + y * Y.x;
            float t = oy + x * X.y + y * Y.y;
            for (int z = 0; z < tops[y][x]; z++) {
                if (!a[z][y][x])
                    continue;
                float v = t + z * Z.y;
                if (!solid(x + 1, y, z))
                    quad(u + X.x, v + X.y, Y, Z, shade(x, y, z, 0));
                if (!solid(x, y - 1, z))
                    quad(u, v, X, Z, shade(x, y, z, 1));
                if (!solid(x, y, z + 1))
                    quad(u, v + Z.y, X, Y, shade(x, y, z, 2));
            }
        }
    for (int y = 0; y < heightPx; y++)
        for (int x = 0; x < widthPx; x++) {
            int r = 0, g = 0, b = 0, count = 0;
            for (int i = 0; i < SS; i++)
                for (int j = 0; j < SS; j++) {
                    unsigned c = buffer[((y * SS + j) * widthPx + x) * SS + i];
                    if (!c)
                        continue;
                    r += c & 255;
                    g += (c >> 8) & 255;
                    b += (c >> 16) & 255;
                    count++;
                }
            int at = y * widthPx + (plan.mirror ? widthPx - 1 - x : x);
            pixels[at] = count ? unsigned(r / count) | (unsigned(g / count) << 8) |
                                     (unsigned(b / count) << 16) |
                                     (unsigned(count * 255 / (SS * SS)) << 24)
                               : 0;
        }
}
extern "C" unsigned *bamboo_island_paint(unsigned code, int b, int night, int large,
                                         const int (*shop)[8], int count) {
    widthPx = large ? W : W / 2;
    heightPx = large ? T : T / 2;
    animated = false;
    std::memset(a, 0, sizeof(a));
    std::memset(kinds, 0, sizeof(kinds));
    mode = b;
    dark = night;
    build(code);
    bridgeX = river(plan.bridge);
    decorate(shop, count);
    cutaway(code);
    populate(dark);
    draw();
    return pixels;
}
