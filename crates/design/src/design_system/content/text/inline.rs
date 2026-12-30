//! A single shaped row with independently keyed fields. Static runs have no animation state.
use super::*;
use crate::design_system::{MotionPreset, MotionSpring};
use gpui_kit::{Bounds, Hsla, ShapedLine, size};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Literal,
    Field(&'static str),
    Number(&'static str, u64),
    Progress(u64),
    Prefix(&'static str),
    Suffix(&'static str),
}

struct Span {
    part: Part,
    text: SharedString,
}

/// Inline values share their line height, clock, clipping and accessibility label.
/// Keys must be stable and unique within a line, even when two fields have equal text.
#[derive(IntoElement)]
pub struct InlineText {
    id: ElementId,
    spans: Vec<Span>,
    group: Option<TextChange>,
}

impl InlineText {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            spans: Vec::new(),
            group: None,
        }
    }

    pub fn together(mut self, group: TextChange) -> Self {
        self.group = Some(group);
        self
    }

    fn push(mut self, part: Part, text: SharedString) -> Self {
        let text = if text.contains(['\n', '\r']) {
            text.replace(['\n', '\r'], " ").into()
        } else {
            text
        };
        if !text.is_empty() || part != Part::Literal {
            self.spans.push(Span { part, text });
        }
        self
    }

    pub fn fixed(self, text: impl Into<SharedString>) -> Self {
        self.push(Part::Literal, text.into())
    }

    pub fn field(self, key: &'static str, text: impl Into<SharedString>) -> Self {
        self.push(Part::Field(key), text.into())
    }

    pub fn number(self, key: &'static str, text: impl Into<SharedString>, order: u64) -> Self {
        self.push(Part::Number(key, order), text.into())
    }

    /// Localized single-counter sentence. Preserve translator-controlled word order and spacing.
    pub fn number_in(self, key: &'static str, full: impl Into<SharedString>, order: u64) -> Self {
        let full = full.into();
        let Some((before, number, after)) = split_quantity(&full) else {
            return self.field(key, full);
        };
        self.fixed(before.to_owned())
            .number(key, number.to_owned(), order)
            .fixed(after.to_owned())
    }

    /// A formatted quantity whose unit or qualifier may itself change (e.g. KiB/s → MiB/s).
    pub fn quantity(self, key: &'static str, full: impl Into<SharedString>, order: u64) -> Self {
        let full = full.into();
        let Some((before, number, after)) = split_quantity(&full) else {
            return self.field(key, full);
        };
        self.push(Part::Prefix(key), before.to_owned().into())
            .number(key, number.to_owned(), order)
            .push(Part::Suffix(key), after.to_owned().into())
    }

    /// Menu and task details carry either a standalone count, a percentage or plain text.
    /// Leave version names, account labels and other identifiers intact.
    pub fn counter_label(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        let digits = text.strip_suffix('%').unwrap_or(&text);
        if digits.bytes().all(|ch| ch.is_ascii_digit())
            && let Ok(value) = digits.parse::<u64>()
        {
            if digits.len() != text.len() && value <= 100 {
                return self
                    .push(Part::Progress(value), digits.to_owned().into())
                    .fixed("%");
            }
            return self.number("count", text, value);
        }
        self.fixed(text)
    }

    pub fn plain_text(&self) -> SharedString {
        self.spans
            .iter()
            .map(|span| span.text.as_ref())
            .collect::<String>()
            .into()
    }
}

// Only parse formatted quantities. Version names, addresses, times and compound units
// are separate semantic fields supplied by the caller.
fn split_quantity(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find(|ch: char| ch.is_ascii_digit())?;
    let mut end = start;
    let mut chars = text[start..].char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if !ch.is_ascii_digit()
            && !(matches!(ch, '.' | ',' | '\u{202f}')
                && chars.peek().is_some_and(|(_, next)| next.is_ascii_digit()))
        {
            break;
        }
        end = start + i + ch.len_utf8();
    }
    Some((&text[..start], &text[start..end], &text[end..]))
}

#[derive(Default)]
struct FieldState {
    layers: Layers,
    width: Option<MotionSpring>,
}

impl FieldState {
    // Advance the previous target before retargeting. Rapid samples cannot starve width motion.
    fn width(&mut self, goal: f32, now: Instant, snap: bool) -> f32 {
        let track = self.width.get_or_insert_with(|| MotionSpring::rest(goal));
        track.sample(now, snap);
        // Give incoming wider numbers space before their ink becomes opaque.
        track.aim(goal, now, MotionPreset::Settle, snap);
        track.value().max(0.)
    }

    fn span_width(&mut self, goal: f32, now: Instant, snap: bool, window: &Window) -> Pixels {
        let width = self.width(goal, now, snap);
        let Some(other) = self.layers.slots.iter().find(|slot| slot.leaving) else {
            return px(width.max(goal));
        };
        // Make room for the wider layer before it becomes legible. Hold that
        // room on reversal until the retiring glyphs are mostly transparent.
        let old = f32::from(measure(&other.text, window));
        let past = other.layer.frame.position.clamp(0., 1.);
        let wider = if old > goal { past } else { 1. - past };
        let reserve = goal.min(old) + (old - goal).abs() * smooth(wider / 0.55);
        px(width.max(reserve))
    }

    fn running(&self) -> bool {
        self.layers.running() || self.width.as_ref().is_some_and(MotionSpring::running)
    }
}

struct Ink {
    line: ShapedLine,
    color: Hsla,
    surface: Option<TextLayer>,
    pose: Pose,
    start: Pixels,
    width: Pixels,
}

fn shape(text: SharedString, alpha: f32, window: &Window) -> (ShapedLine, Hsla) {
    let mut style = window.text_style();
    style.color = style.color.opacity(alpha);
    let size = style.font_size.to_pixels(window.rem_size());
    let runs = [style.to_run(text.len())];
    (
        window.text_system().shape_line(text, size, &runs, None),
        style.color,
    )
}

impl Ink {
    fn paint(self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if self.width <= Pixels::ZERO {
            return;
        }
        let mut slot = Bounds::new(
            point(bounds.left() + self.start, bounds.top()),
            size(self.width, bounds.size.height),
        );
        let unit = f32::from(window.rem_size()) / 16.;
        // The neighboring unit stays sharp. Clip horizontally only, so vertically
        // moving captions and amounts can still share the same blur boundary.
        let mut mask = window.content_mask();
        // Allow a small blur fringe in the whitespace between runs, without
        // changing the clear layer's opacity or applying blur to a neighbor.
        let fringe = px(self.pose.blur) * 0.5;
        mask.bounds.origin.x = slot.origin.x - fringe;
        mask.bounds.size.width = self.width + fringe * 2.;
        slot.origin.y += self.pose.y;
        slot.size.width = self.line.width;
        window.with_content_mask(Some(mask), |window| {
            if let Some(surface) = self.surface {
                let frame = BlurFrame {
                    color: self.color,
                    zoom: 1.,
                    sigma: px(self.pose.blur),
                    max_sigma: px(super::blur::max_sigma(
                        REPLACE_BLUR,
                        unit,
                        window.scale_factor(),
                    )),
                };
                if surface.paint(&self.line, slot, frame, window, cx).is_some() {
                    return;
                }
            }
            let _ = self.line.paint(
                slot.origin,
                slot.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }
}

impl RenderOnce for InlineText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = self.plain_text();
        let snap = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        let now = self.group.map_or_else(Instant::now, |group| group.now);
        let mut metrics = None;
        let mut counters = Vec::new();
        let height = window.line_height();
        let unit = f32::from(window.rem_size()) / 16.;
        let mut ink = Vec::with_capacity(self.spans.len());
        let mut width = Pixels::ZERO;
        let mut moving = false;
        window.with_element_namespace(self.id.clone(), |window| {
            for span in self.spans {
                let key = match span.part {
                    Part::Literal => {
                        let (line, color) = shape(span.text, 1., window);
                        let span_width = line.width;
                        ink.push(Ink {
                            line,
                            color,
                            start: width,
                            width: span_width,
                            surface: None,
                            pose: Pose::default(),
                        });
                        width += span_width;
                        continue;
                    }
                    Part::Field(key) => (key, 0usize),
                    Part::Number(_, order) | Part::Progress(order) => {
                        let key = match span.part {
                            Part::Number(key, _) => (key, 1usize),
                            _ => ("progress", 4),
                        };
                        let counter = window
                            .use_keyed_state(key, cx, |_, _| RefCell::<wheel::Counter>::default());
                        let mut counter = counter.read(cx).borrow_mut();
                        if matches!(span.part, Part::Progress(_)) {
                            counter.follow_progress(order, &span.text, now, snap);
                        }
                        let direction = counter.direction(order, self.group.map(|g| g.index));
                        let metrics = *metrics.get_or_insert_with(|| wheel::Metrics::new(window));
                        let frame =
                            counter.frame(&span.text, direction, now, snap, metrics, window);
                        moving |= frame.moving;
                        let start = width;
                        width += frame.width;
                        counters.push((start, frame));
                        continue;
                    }
                    Part::Prefix(key) => (key, 2),
                    Part::Suffix(key) => (key, 3),
                };
                let state =
                    window.use_keyed_state(key, cx, |_, _| RefCell::<FieldState>::default());
                let mut state = state.read(cx).borrow_mut();
                state.layers.update(&span.text, Mode::InPlace, now, snap);
                let goal = f32::from(measure(&span.text, window));
                let span_width = state.span_width(goal, now, snap, window);
                moving |= state.running();
                for slot in &state.layers.slots {
                    let pose = slot.pose(Mode::InPlace, now, height, unit, window.scale_factor());
                    if pose.alpha <= 0.001 || slot.text.is_empty() {
                        continue;
                    }
                    let (line, color) = shape(slot.text.clone(), pose.alpha, window);
                    let surface = (pose.blur > 0.).then(|| slot.surface.clone());
                    ink.push(Ink {
                        line,
                        color,
                        start: width,
                        width: span_width,
                        surface,
                        pose,
                    });
                }
                width += span_width;
            }
        });
        let line = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let overflow = width > bounds.size.width + px(1.);
                let ellipsis = overflow.then(|| shape("…".into(), 1., window).0);
                // End the visible run at a shaped glyph boundary. In particular,
                // a long instance name must not leave half a character before “…” .
                let end = ellipsis.as_ref().map_or(bounds.right(), |line| {
                    let limit = bounds.size.width - line.width;
                    let cut = ink
                        .iter()
                        .find(|item| item.start <= limit && limit < item.start + item.width);
                    let x = cut.and_then(|item| {
                        let index = item.line.index_for_x(limit - item.start)?;
                        Some(item.start + item.line.x_for_index(index))
                    });
                    let x = x.or_else(|| {
                        counters.iter().find_map(|(left, frame)| {
                            frame.cut(limit - *left).map(|edge| *left + edge)
                        })
                    });
                    bounds.left() + x.unwrap_or(limit)
                });
                let mut mask = window.content_mask();
                mask.bounds.origin.x = bounds.left();
                mask.bounds.size.width = (end - bounds.left()).max(Pixels::ZERO);
                window.with_content_mask(Some(mask), |window| {
                    for (start, frame) in counters {
                        let left = bounds.left() + start;
                        if left < end {
                            let slot =
                                Bounds::new(point(left, bounds.top()), size(frame.width, height));
                            frame.paint(slot, window, cx);
                        }
                    }
                    for item in ink {
                        if bounds.left() + item.start < end {
                            item.paint(bounds, window, cx);
                        }
                    }
                });
                if let Some(line) = ellipsis
                    && end >= bounds.left()
                {
                    let _ = line.paint(
                        point(end, bounds.top()),
                        height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            },
        )
        .absolute()
        .inset_0();
        div()
            .id(self.id)
            .aria_label(label)
            .relative()
            .min_w_0()
            .max_w_full()
            .h(height)
            .w(width.ceil())
            .child(line)
            .children(moving.then(animation_frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn quantities_round_trip_with_localized_prefixes_and_units() {
        for (text, prefix, number, suffix) in [
            ("5.5 GiB", "", "5.5", " GiB"),
            ("<1%", "<", "1", "%"),
            ("10,25 MiB/s", "", "10,25", " MiB/s"),
            ("共 1\u{202f}024 项", "共 ", "1\u{202f}024", " 项"),
            ("共有 15 项，随全局", "共有 ", "15", " 项，随全局"),
            (
                "15 overrides, others use global settings",
                "",
                "15",
                " overrides, others use global settings",
            ),
        ] {
            assert_eq!(split_quantity(text), Some((prefix, number, suffix)));
            let label = InlineText::new("value").quantity("field", text, 1);
            assert_eq!(label.plain_text().as_ref(), text);
            assert_eq!(label.spans[1].part, Part::Number("field", 1));
            assert_eq!(label.spans[2].part, Part::Suffix("field"));
            assert_eq!(
                InlineText::new("count")
                    .number_in("field", text, 1)
                    .plain_text()
                    .as_ref(),
                text
            );
        }
        for label in ["—", "1.20.1", "Server 2", "12:34"] {
            let text = InlineText::new("item").counter_label(label);
            assert_eq!(text.spans[0].part, Part::Literal);
        }
    }

    #[test]
    fn only_standalone_percentages_use_streaming_progress() {
        let percent = InlineText::new("progress").counter_label("19%");
        assert_eq!(percent.plain_text().as_ref(), "19%");
        assert_eq!(percent.spans[0].part, Part::Progress(19));
        assert_eq!(percent.spans[1].part, Part::Literal);
        let count = InlineText::new("menu").counter_label("19");
        assert_eq!(count.spans[0].part, Part::Number("count", 19));
        let share = InlineText::new("usage").quantity("share", "19%", 1900);
        assert_eq!(share.spans[1].part, Part::Number("share", 1900));
    }

    #[test]
    fn identical_suffix_stays_at_rest_and_unit_changes_only_once() {
        let now = Instant::now();
        let mut field = FieldState::default();
        for (ms, value, moving) in [
            (0, "512 KiB/s", false),
            (20, "980 KiB/s", false),
            (45, "1.2 MiB/s", true),
            (90, "1.3 MiB/s", true),
            (1000, "1.3 MiB/s", false),
        ] {
            let line = InlineText::new("rate").quantity("speed", value, ms);
            let time = now + Duration::from_millis(ms);
            field
                .layers
                .update(&line.spans[2].text, Mode::InPlace, time, false);
            assert_eq!(field.running(), moving);
            if !moving {
                assert_eq!(field.layers.slots.len(), 1);
                assert_eq!(field.layers.slots[0].layer.frame.position, 1.);
            }
        }
    }

    #[test]
    fn width_retains_position_on_reversal_and_stops_when_settled() {
        let mut field = FieldState::default();
        let now = Instant::now();
        let mid = now + Duration::from_millis(56);
        assert_eq!(field.width(12., now, false), 12.);
        assert_eq!(field.width(32., now, false), 12.);
        let width = field.width(32., mid, false);
        assert!(width > 12. && width < 32.);
        assert_eq!(field.width(12., mid, false), width);
        assert_eq!(field.width(12., mid + Duration::from_secs(1), false), 12.);
        assert!(!field.running());
        assert_eq!(field.width(32., mid, true), 32.);
    }
}
