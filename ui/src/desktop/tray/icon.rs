//! Pixel coverage of the Bamboo mark at the tray's physical pixel size.
//! Produce an opaque tile so the same mark works on light and dark panels.
fn mark(x: f32, y: f32) -> bool {
    let stem = 0.25 + (0.91 - y) * 0.28;
    if (stem..=stem + 0.11).contains(&x)
        && ((0.12..0.29).contains(&y) || (0.34..0.53).contains(&y) || (0.58..0.91).contains(&y))
    {
        return true;
    }
    for (x0, y0, x1, y1) in [
        (0.47, 0.43, 0.09, 0.23),
        (0.45, 0.51, 0.91, 0.28),
        (0.39, 0.69, 0.74, 0.62),
    ] {
        let t = (x - x0) / (x1 - x0);
        if (y - (y0 + (y1 - y0) * t)).abs() < 0.25 * t * (1. - t) {
            return true;
        }
    }
    false
}

pub(super) fn argb(size: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(size * size * 4);
    for row in 0..size {
        for col in 0..size {
            let hits = (0..16)
                .filter(|i| {
                    let at = |v: usize| (v as f32 + 0.5) / (size * 4) as f32;
                    mark(at(col * 4 + i % 4), at(row * 4 + i / 4))
                })
                .count();
            data.extend([
                255,
                (19 + 8 * hits) as u8,
                (51 + 11 * hits) as u8,
                (45 + 9 * hits) as u8,
            ]);
        }
    }
    data
}
