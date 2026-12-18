#include "present/present_timing.h"

#include <assert.h>
#include <limits.h>

static void expect(int physical, int effective, int interval, unsigned ceiling,
                   unsigned vblanks, uint64_t period_ns) {
    const BambooDisplayTiming display = {.physical_millihz = physical,
        .effective_millihz = effective};
    const BambooPresentTiming target = bamboo_present_timing(display, interval, ceiling);
    assert(target.vblanks == vblanks);
    assert(target.period_ns == period_ns);
}

int main(void) {
    expect(120000, 120000, 1, 0, 1, 8333333);
    expect(120000, 120000, 2, 0, 2, 16666666);
    expect(120000, 120000, 1, 60000, 2, 16666666);
    expect(120000, 120000, 1, 30000, 4, 33333332);
    expect(90000, 90000, 1, 60000, 2, 22222222);

    expect(120000, 60000, 1, 0, 2, 16666666);
    expect(120000, 59940, 1, 0, 2, 16666666);
    expect(60000, 59940, 1, 0, 1, 16666666);
    expect(59940, 60000, 1, 0, 1, 16683350);
    expect(119881, 59940, 1, 0, 2, 16683210);
    expect(120001, 120001, 1, 120000, 1, 8333263);
    expect(120001, 120001, 1, 60000, 2, 16666526);
    expect(120000, 120000, 1, 59940, 2, 16666666);
    expect(120000, 120000, 1, 59000, 3, 24999999);
    expect(90000, 60000, 1, 0, 2, 22222222);
    expect(90000, 0, 1, 0, 1, 11111111);
    expect(0, 90000, 1, 0, 1, 11111111);

    expect(120000, 120000, 0, 60000, 0, 0);
    expect(120000, 120000, -1, 60000, 0, 0);
    expect(0, 0, 1, 0, 0, 0);
    expect(1, 0, INT_MAX, 0, 0, 0);
}
