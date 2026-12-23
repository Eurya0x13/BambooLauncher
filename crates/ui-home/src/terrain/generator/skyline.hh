// Independent ridge seeds vary the silhouette without displacing the main subject.
float shoulders(int x, int y) {
    float west = hill(x, y, 19 + site.bank * 4, 94 + site.variant * 3, 40 + site.bank * 2);
    float east = hill(x, y, 112 + site.bank * 4, 113 - site.variant * 2, 35 + site.variant);
    if (layout == CAPE) {
        return east * 28;
    }
    if (layout == FALLS || layout == ALPINE)
        return 0;
    float back = hill(x, y, 60 + site.variant * 6, 126, 43);
    if (layout == FARMS) {
        if (y < 82)
            return 0;
        return (site.bank == 3 ? east : west) * 27;
    }
    if (layout == ARCH)
        return (site.variant % 2 ? west : east) * 39;
    float high = site.bank % 2 ? west : east;
    float low = site.bank % 2 ? east : west;
    return high * (22 + site.variant * 6) + low * (8 + site.bank * 4) +
           back * (site.variant % 3) * 10;
}
float columns(int x, int y, float h) {
    if (h < 33)
        return h;
    float noise = sin(.12 * x + .29 * y + plan.phase) * 3 + cos(.21 * x + .14 * y) * 2;
    float weight = clamp((h - 32) / 23.f, 0.f, 1.f);
    if (dry) {
        float step = int((h + noise) / 12) * 12;
        return h + (step - h) * weight * .92f;
    }
    if (mode == 5) {
        float rise = 6 + 5 * sin(.38 * x - .21 * y) + 4 * cos(.35 * y + .56 * x + plan.phase);
        return h + (noise + rise) * weight;
    }
    if (snow && h > 45)
        return h + weight * (noise * 1.56f + 6);
    return h + noise * weight;
}
void contour(int x, int y, int &shore, float &h) {
    if (shore < 0)
        return;
    if (layout == CAPE && y < 56 && x <= 50) {
        h -= 7;
        if (site.variant % 3 == 0)
            h += hill(x, y, 19 + site.variant * 2, 48 + shape.form * 3, 12) * 31;
    }
    float rise = shape.spur(x, y);
    if (layout == FARMS)
        rise *= .61f;
    if (layout == CAPE || layout == LAKE)
        rise *= clamp(shore / 14.f, 0.f, 1.f);
    if (layout == GROVE)
        rise *= clamp((hypot(x - 72, y - 72) - 30) / 19, 0.f, 1.f);
    h = columns(x, y, h + shoulders(x, y) + rise);
}
