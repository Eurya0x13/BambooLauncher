//! Read-only projection of ControlOverlayView.publishDisplay. All positions
//! already include window insets; the native view owns input and visibility.
use super::*;
#[cfg(target_os = "android")]
use bamboo_core::touch_controls::TouchProfile;

const STRIDE: usize = 11;
// Same hit geometry as ControlOverlayView.SPRINT_TARGET_DP, independent of text scale.
#[cfg(target_os = "android")]
const SPRINT_TARGET_DP: f32 = 13.;

// Reserve controls from both layers so the counter stays put when opening a menu.
pub(crate) fn hud_room(data: &[f32], density: f32, width: f32, bottom: f32, usable: f32) -> f32 {
    let center = width * 0.5;
    let mut room = usable;
    for rect in data.chunks_exact(STRIDE) {
        if rect[2] >= bottom * density || rect[3] <= 0. {
            continue;
        }
        let left = rect[1] / density;
        let right = (rect[1] + rect[3]) / density;
        let gap = (left - center).max(center - right) - logical::SPACE_S1;
        if gap > 0. {
            room = room.min(2. * gap);
        }
    }
    room
}

struct Sample {
    face: Face,
    sprint: Option<(f32, bool)>,
}

impl Sample {
    fn read(row: &[f32], density: f32) -> Option<Self> {
        let &[
            visible,
            x,
            y,
            width,
            height,
            down,
            toggled,
            dx,
            dy,
            sprint,
            target_y,
        ] = row
        else {
            return None;
        };
        if visible != 1. || width <= 0. || height <= 0. || !row.iter().all(|v| v.is_finite()) {
            return None;
        }
        let rect = Rect {
            x: x / density,
            y: y / density,
            width: width / density,
            height: height / density,
        };
        Some(Self {
            face: Face {
                rect,
                selected: false,
                down: down == 1. || toggled == 1. || sprint == 2.,
                knob: (dx / density, dy / density),
            },
            sprint: (sprint > 0.).then_some((target_y / density, sprint == 2.)),
        })
    }
}

fn target(index: usize, count: usize) -> Target {
    if index < count {
        Target::Widget(index)
    } else if index == count {
        Target::Input
    } else {
        Target::Settings
    }
}

// Validate the layout and project visible faces in one pass. An empty
// iterator never enables input, even if the metrics HUD already presented.
fn faces(data: &[f32], count: usize, density: f32) -> impl Iterator<Item = (Target, Sample)> + '_ {
    let valid = data.len() == (count + 2) * STRIDE && density.is_finite() && density > 0.;
    let rows = if valid { data } else { &[] };
    rows.chunks_exact(STRIDE)
        .enumerate()
        .filter_map(move |(index, row)| Some((target(index, count), Sample::read(row, density)?)))
}

#[cfg(target_os = "android")]
pub(super) fn draw(
    profile: &TouchProfile,
    data: &[f32],
    window: &Window,
    theme: Palette,
) -> (Div, bool) {
    let board = div().relative().size_full().overflow_hidden();
    let count = profile.widgets.len();
    let density = window.scale_factor();
    // A stable dark backing and a bright rim survive bright sky and dark caves.
    // Pressed keys keep the launcher's accessible accent / foreground pair.
    let colors = Palette {
        accent: theme.accent,
        on_accent: theme.on_accent,
        ..crate::design_system::Appearance::Dark.default_palette()
    };
    let input = profile.input_button.unwrap_or_default();
    let keyboard = TouchWidget {
        opacity: input.opacity,
        shape: input.shape,
        ..Default::default()
    };
    let gear = TouchWidget {
        opacity: 1.,
        shape: WidgetShape::Circle,
        ..Default::default()
    };

    let mut board = board;
    let mut drawn = false;
    for (key, sample) in faces(data, count, density) {
        drawn = true;
        let widget = match key {
            Target::Widget(i) => &profile.widgets[i],
            Target::Input => &keyboard,
            Target::Settings => &gear,
        };
        if widget.kind == WidgetKind::Joystick
            && let Some((y, lit)) = sample.sprint
        {
            board = board.child(sprint_target(
                sample.face.rect,
                y,
                lit,
                widget.opacity,
                colors,
                window,
            ));
        }
        board = board.child(sample.face.draw(key, widget, colors, Some(window)));
    }
    (board, drawn)
}

#[cfg(target_os = "android")]
fn sprint_target(
    rect: Rect,
    y: f32,
    lit: bool,
    opacity: f32,
    colors: Palette,
    window: &Window,
) -> Div {
    let (x, cy) = rect.center();
    let edge = cy - rect.width.min(rect.height) * 0.5;
    let radius = SPRINT_TARGET_DP;
    let diameter = radius * 2.;
    let ink = if lit { colors.on_accent } else { colors.text };
    let marker = row()
        .absolute()
        .left(px(x - radius))
        .top(px(y - radius))
        .size(px(diameter))
        .rounded_full()
        .border(STROKE_CONTROL)
        .border_color(ink)
        .bg(if lit { colors.accent } else { colors.surface })
        .justify_center()
        .text_color(ink)
        .child(TEXT_MICRO.label_scaled(
            div().whitespace_nowrap(),
            tr!("跑"),
            1. / rem_scale(window),
        ));
    let line = div()
        .absolute()
        .left(px(x) - STROKE_CONTROL * 0.5)
        .top(px(y + radius))
        .w(STROKE_CONTROL)
        .h(px((edge - y - radius).max(0.)))
        .bg(ink);
    div()
        .absolute()
        .inset_0()
        .opacity(opacity)
        .child(line)
        .child(marker)
}

#[cfg(test)]
mod tests {
    #[test]
    fn hud_reserves_hidden_menu_buttons_only_at_the_top() {
        let mut frame = [0.; STRIDE * 2];
        frame[1..4].copy_from_slice(&[1800., 0., 150.]);
        frame[STRIDE + 1..STRIDE + 4].copy_from_slice(&[900., 120., 120.]);
        assert_eq!(hud_room(&frame, 3., 800., 24., 740.), 392.);
        frame[0] = 1.;
        assert_eq!(hud_room(&frame, 3., 800., 24., 740.), 392.);
        assert_eq!(hud_room(&[], 3., 800., 24., 740.), 740.);
    }

    use super::*;

    #[test]
    fn input_requires_the_current_layout_and_at_least_one_drawn_control() {
        let mut data = [0.; STRIDE * 3];
        assert_eq!(faces(&[], 1, 2.).count(), 0);
        assert_eq!(faces(&data, 1, 2.).count(), 0);
        data[STRIDE..STRIDE + 5].copy_from_slice(&[1., 10., 10., 80., 80.]);
        assert_eq!(faces(&data, 0, 2.).count(), 0);
        assert_eq!(faces(&data, 1, 0.).count(), 0);
        assert_eq!(faces(&data, 1, 2.).next().unwrap().0, Target::Input);
        data[STRIDE + 1] = f32::NAN;
        assert_eq!(faces(&data, 1, 2.).count(), 0);

        // Menu assistance may hide every user-defined control.
        for row in data[STRIDE..].chunks_exact_mut(STRIDE) {
            row[..5].copy_from_slice(&[1., 10., 10., 80., 80.]);
        }
        let keys: Vec<_> = faces(&data, 1, 2.).map(|(key, _)| key).collect();
        assert_eq!(keys, [Target::Input, Target::Settings]);
    }

    #[test]
    fn floating_stick_and_locked_target_share_one_surface_coordinate_system() {
        let row = [1., 180., 330., 300., 300., 0., 0., 0., -117., 2., 153.];
        let sample = Sample::read(&row, 3.).unwrap();
        assert_eq!(sample.face.rect.center(), (110., 160.));
        assert_eq!(sample.face.knob, (0., -39.));
        assert!(sample.face.down);
        assert_eq!(sample.sprint, Some((51., true)));
    }

    #[test]
    fn a_pressed_stick_uses_the_native_offset_and_unarmed_target() {
        let row = [1., 90., 180., 240., 180., 1., 0., -30., 15., 1., 90.];
        let sample = Sample::read(&row, 1.5).unwrap();
        assert_eq!(sample.face.bounds(false).width, 160.);
        let circle = sample.face.bounds(true);
        assert_eq!(circle.center(), (140., 180.));
        assert_eq!(circle.width, 120.);
        assert_eq!(circle.height, 120.);
        assert_eq!(sample.face.knob, (-20., 10.));
        assert!(sample.face.down);
        assert_eq!(sample.sprint, Some((60., false)));
    }

    #[test]
    fn a_hidden_or_invalid_sample_is_skipped_without_reindexing_the_fixed_buttons() {
        assert_eq!(target(0, 1), Target::Widget(0));
        assert_eq!(target(1, 1), Target::Input);
        assert_eq!(target(2, 1), Target::Settings);
        let mut row = [0., 20., 20., 80., 80., 0., 1., 0., 0., 0., 0.];
        assert!(Sample::read(&row, 2.).is_none());
        row[0] = 1.;
        let key = Sample::read(&row, 2.).unwrap();
        assert!(key.face.down);
        assert!(key.sprint.is_none());
        row[3] = f32::NAN;
        assert!(Sample::read(&row, 2.).is_none());
        assert!(Sample::read(&row[..10], 2.).is_none());
    }
}
