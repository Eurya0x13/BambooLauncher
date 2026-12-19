#include "host/render_scale.h"
#include <assert.h>
#include <math.h>

int main(void) {
    assert(bamboo_buffer_position(1200, 2400, 1920) == 960);
    assert(bamboo_buffer_position(540, 1080, 864) == 432);
    assert(bamboo_buffer_position(100, 0, 0) == 100);
    assert(bamboo_view_bottom(-1, 1080, 864) == -1);
    assert(bamboo_view_bottom(INT_MAX, 1080, 864) == INT_MAX);
    assert(bamboo_view_bottom(432, 1080, 864) == 540);

    for (int i = 0; i < 1081; i++) {
        double y = bamboo_buffer_position(i, 1081, 811);
        assert(fabs(y * 1081 / 811 - i) < 1e-8);
        int anchor = bamboo_view_bottom((int)y, 1081, 811);
        assert(anchor <= i && i - anchor <= 1);
    }

    return 0;
}
