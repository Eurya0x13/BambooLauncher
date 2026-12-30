use super::*;
use crate::design_system::chart::ChartPoint;

fn data() -> Vec<ChartSeries> {
    let series = |values: &[f64]| {
        let points = values
            .iter()
            .enumerate()
            .map(|(i, &v)| ChartPoint::new(i.to_string(), v))
            .collect();
        ChartSeries::new("", points)
    };
    vec![series(&[3., -4., 1., f64::NAN]), series(&[7., -2., -4.])]
}

#[test]
fn stacked_bars_separate_signs_and_pad_missing_categories() {
    let bars = BarChart::new("test", data()).arrangement(BarArrangement::Stacked);
    let frame = Frame::new(&bars.0);
    assert_eq!(frame.rows[0][3], 0.);
    assert_eq!(frame.rows[1][3], 0.);
    assert_eq!(frame.scale.max, 10.);
    assert!(frame.scale.min <= -6.);
    assert!(frame.scale.ticks.contains(&0.));
}

#[test]
fn category_centers_round_trip_in_both_directions() {
    for rtl in [true, false] {
        let plot = Plot {
            left: 10.,
            right: 150.,
            top: 0.,
            bottom: 80.,
            count: 7,
            rtl,
        };
        for i in 0..7 {
            assert_eq!(plot.index(plot.x(i)), Some(i));
        }
        assert_eq!(plot.index(-30.), Some(if rtl { 6 } else { 0 }));
        assert_eq!(plot.stride(81.), 5);
        assert_eq!(Plot { count: 0, ..plot }.index(0.), None);
    }
}

#[test]
fn monotone_curve_flattens_peaks_and_plateaus() {
    let slopes = model::tangents(&[1., 2., 40., 3., 3., 4.]);
    assert!(slopes[0].hypot(slopes[1]) <= 3.001);
    assert_eq!(&slopes[2..5], &[0.; 3]);
}

#[test]
fn retarget_uses_visible_values_and_reduced_motion_settles_immediately() {
    let frame = Frame::new(&BarChart::new("bars", data()).0);
    let now = Instant::now();
    let mut animation = Transition::new(frame.clone(), true, now);
    let time = now + MOTION_SETTLE / 4;
    let (shown, _, _) = animation.advance(frame.clone(), time, true);
    assert!(shown.rows[0][0] > 0. && shown.rows[0][0] < 3.);
    let mut next = frame;
    next.rows[0][0] = -1.;
    let (start, _, _) = animation.advance(next.clone(), time, true);
    assert_eq!(shown.rows, start.rows);
    let (end, _, moving) = animation.advance(next, time, false);
    assert!(!moving);
    assert_eq!(end.rows[0][0], -1.);
}

#[test]
fn removed_line_fades_without_duplicate_retained_series() {
    let frame = Frame::new(&LineChart::new("lines", data()).0);
    let now = Instant::now();
    let mut animation = Transition::new(frame.clone(), false, now);
    animation.advance(frame, now, false);
    let mut one = data();
    one.pop();
    let single = Frame::new(&LineChart::new("lines", one).0);
    let (start, replaced, _) = animation.advance(single.clone(), now, true);
    assert!(!replaced);
    assert_eq!(start.outgoing.unwrap().opacity, vec![0., 1.]);
    let (end, _, _) = animation.advance(single, now + MOTION_SETTLE, true);
    assert!(end.outgoing.is_none());
}

#[test]
fn flat_lines_and_empty_axes_have_finite_extent() {
    for value in [0., 3., -8., f64::MAX, f64::MIN] {
        let series = ChartSeries::new("", vec![ChartPoint::new("only", value)]);
        let frame = Frame::new(&LineChart::new("constant", vec![series]).0);
        assert!(frame.scale.min.is_finite() && frame.scale.min <= value);
        assert!(frame.scale.max.is_finite() && frame.scale.max >= value);
        assert!(frame.scale.max > frame.scale.min);
    }
    let empty = Frame::new(&LineChart::new("empty", vec![]).0);
    assert!(empty.scale.min < empty.scale.max);
}
