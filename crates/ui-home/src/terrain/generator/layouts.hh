enum Layout { FARMS, GARDEN, CAPE, FALLS, GROVE, LAKE, ALPINE, ARCH };
Layout layout;
int platform, peakX, peakY;
bool built;
#include "habitat.hh"
#include "hikes.hh"
#include "sculpture.hh"
#include "relief.hh"
#include "skyline.hh"
void planScene(unsigned code) {
    layout = Layout((code >> 21) & 7);
    peakX = 40 + rr(27);
    peakY = 83 + rr(24);
    plan.cabin = 40 + rr(54);
    plan.yard = 82 + rr(29);
    platform = 36;
    built = layout != ALPINE && layout != ARCH && layout != GROVE;
    switch (layout) {
    case FARMS:
        plan.cabin = 54 + rr(37);
        plan.yard = 103;
        platform = 56;
        break;
    case GARDEN:
        plan.cabin = 53 + rr(35);
        plan.yard = 79 + rr(10);
        break;
    case CAPE:
        plan.cabin = 64 + rr(27);
        plan.yard = 82;
        platform = 59;
        break;
    case FALLS:
        plan.cabin = 104 + rr(15);
        plan.yard = max(plan.upper + 6, 96 + rr(20));
        plan.bridge = min(plan.bridge, plan.yard - 32);
        platform = plan.crest + (snow ? 40 : dry ? 31 : pink ? 24 : autumn ? 28 : 34);
        break;
    case LAKE:
        plan.cabin = 29 + rr(18);
        plan.yard = 70 + rr(26);
        platform = 32;
        break;
    default:
        break;
    }
    locate(code);
    shape.set(code);
    layPaths();
}
void shapeLand(int x, int y, float n, int &shore, int &z, float &peaks) {
    float d = hypot(x - plan.cabin, y - plan.yard);
    const float p = plan.phase;
    float rough = sin(.07 * y + p) + cos(.078 * x - .045 * y);
    float dist = hypot(x - 72, y - 72);
    float edge = dist - 67 - rough * 1.95f;
    float g = 0;
    shore = 40;
    switch (layout) {
    case FARMS: {
        // Arced contours around the farm on the upper terrace.
        float slope = hypot((x - plan.cabin) * .86f, y - 115 + rough * 4);
        g = clamp(64.f - 8 * float(int(slope / 15)), 15.f, 64.f);
        if (slope < 23)
            g = 56;
        if (y < 80) {
            float band = y < 24 ? 20 : y < 48 ? 24 : y < 68 ? 32 : 40;
            g = band + min(2.f, abs(x - plan.cabin) / 40.f);
        }
        break;
    }
    case GARDEN: {
        g = 27 + hill(x, y, site.trail, 78, 34) * 24 + 10 * hill(x, y, plan.cabin, plan.yard, 57) +
            14 * hill(x, y, 31, 118, 45) + n * .84f + rough;
        break;
    }
    case CAPE: {
        // Two spits and a sheltered channel of open sea.
        float spit = 49 - hypot(x - plan.cabin, y - 95) + .7f * (y - 96);
        int skerry = 19 + site.variant * 2;
        float stack = 13 + site.bank - hypot(x - skerry, y - (48 + shape.form * 3));
        float shelf = 19 - hypot(x - 119, y - 63);
        shore = int(max(spit, max(stack, shelf)) + rough * 4 + shape.inlet(x, y));
        g = 20 + min(36.f, shore * 1.8f) + n;
        if (shore > 2 && d < 33)
            g = max(g, 55.f - d * .4f + n);
        break;
    }
    case GROVE:
        g = 24 + min(dist, 60.f) * .23f + n * .63f + rough;
        g += hill(x, y, site.crest, 108, 44) * (30 + site.bank * 6);
        if (dist < 27)
            g = 28;
        break;
    case LAKE: {
        float basin = hypot((x - 83) * .86f, y - 58);
        shore = int(basin - 35 + rough * 2.1 + shape.basin(x, y));
        g = 19 + min(26.f, shore * .5f) + n + hill(x, y, 84, 121, 43) * (30 + site.bank * 6);
        if (site.channel(x, y))
            shore = -12;

        break;
    }
    case ALPINE: {
        float spine = hill(x, y, peakX, peakY, 60);
        float crest = hill(x, y, peakX + 18, peakY + 10, 44);
        float massif = min(1.f, max(1.17f * spine, .87f * crest));
        g = 20 + massif * (76 + site.variant * 5) + hill(x, y, 99, 108, 35) * 62 +
            hill(x, y, 33, 44, 30) * 38 + n * .7f;
        if (x > 74 && y < 62)
            g = 23 + n * .5;
        g += hill(x, y, 106, 80, 30) * 21;
        break;
    }
    case ARCH: {
        g = 22 + n + min(52.f, hill(x, y, 24, 115, 38) * 95) +
            min(35.f, hill(x, y, 124, 94, 27) * 55);
        if (abs(y - 76) < 12 && x > 25 && x < 115)
            g = 24;
        break;
    }
    default:
        return;
    }
    contour(x, y, shore, g);
    if (built) {
        float w = clamp((32 - d) / 13, 0.f, 1.f);
        g = g * (1 - w) + platform * w;
        if (d < 19)
            shore = max(shore, 4);
    }
    z = shore < 0 ? 15 : clamp(4 * int(g / 4), 16, 116);
    peaks = (layout == ALPINE || layout == CAPE || layout == ARCH) ? z - 24 : 0;
    if (layout == CAPE && z > 23)
        peaks += 12;
    if (layout == CAPE) {
        // Both banks share one convex outline. No independent noise cut on the last rows.
        if (y <= 38 && x >= 26 && x <= 88) {
            z = 15;
            shore = min(-6, shore);
        }
    }
    if ((layout == GROVE || layout == GARDEN) && edge > 3)
        z = 0;

    if (shape.margin(x, y) < 0)
        z = 0;
    if (layout == FARMS && x > 110 && y < 32 && x - y > 116 + n)
        z = 0;
    relief(x, y, shore, z, peaks);
}
bool reserve(int x, int y) {
    if (passage(x, y, 7))
        return true;
    if (built && abs(x - plan.cabin) < 33 && abs(y - plan.yard + 19) < 9)
        return true;
    if (abs(x - site.x) < site.roam + 17 && abs(y - site.y) < 19)
        return true;
    if (site.channel(x, y) || streamDistance(x, y) < 4)
        return true;
    if (site.guest >= 0 && abs(x - site.gx) < 19 && abs(y - site.gy) < 18)
        return true;
    switch (layout) {
    case GARDEN:
        return hypot(x - plan.cabin, y - plan.yard) < 28 || y < 60;
    case LAKE:
        return x < 65 && y < 83;
    case CAPE:
        return y < 88 || x > 103;
    case GROVE:
        return hypot(x - 72, y - 72) < 37 || x - y > 26;
    case ALPINE:
        return x > 72 && y < 66;
    case FARMS:
        return y < 90 && x > 23;
    case ARCH:
        return y < 81;
    default:
        return false;
    }
}
