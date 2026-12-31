// A feeding panda reaches beyond its front paws. A turning fox sweeps its
// tail past the end of the trail. Limit the extra clearance to those stops.
bool turningSpace(int u, int v) {
    if (!lowerPath.count)
        return false;

    int reach;
    switch (site.species) {
    case PANDA:
        reach = 16;
        break;
    case ARCTIC:
    case FENNEC:
    case RED:
        reach = 12;
        break;
    default:
        return false;
    }

    auto close = [=](Stop p) {
        float dx = u + .5f - p.x, dy = v + .5f - p.y;
        return dx * dx + dy * dy <= reach * reach;
    };
    return close(lowerPath.nodes[0]) || close(lowerPath.nodes[lowerPath.count - 1]);
}

// Clip low foliage around the *whole* path. A sloping shelf can be higher than
// the starting point, so start at each column's own top, including its snow cap.
void prune() {
    for (int v = 0; v < S; v++)
        for (int u = 0; u < S; u++) {
            auto [edge, level, second] = corridor[u / 4][v / 4];
            if (edge > 3 && (edge > 8 || !turningSpace(u, v)))
                continue;
            int z = hmap[u / 4][v / 4];
            if (!z)
                continue;
            if (layout == FALLS && abs(u - site.x) < 24 && abs(v - site.y) <= bridgeSide)
                z = 29;
            bool panda = site.species == PANDA && !second;
            for (int h = z; h < min(H, z + (panda ? 24 : 18)); h++) {
                if (!work->a[h][v][u])
                    continue;
                int mat = work->kinds[h][v][u];
                if (mat == LOG || mat == LEAVES || mat == NEEDLES || mat == BLOOM || mat == HERB ||
                    mat == SNOW) {
                    work->a[h][v][u] = 0;
                    work->kinds[h][v][u] = ROCK;
                }
            }
        }
    if (site.home == 5 && animated) {
        // Include the outer corners of the sails, even when the rotor is diagonal.
        for (int dx = -24; dx <= 24; dx++)
            for (int dz = -24; dz <= 24; dz++) {
                if (dx * dx + dz * dz > 24 * 24)
                    continue;
                int u = plan.cabin + dx, v = plan.yard - 19, h = platform + 24 + dz;
                box(u, v - 1, h, 1, 3, 1, 0);
            }
    }
}
