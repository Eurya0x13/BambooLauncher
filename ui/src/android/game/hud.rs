//! Metrics are decoded on publication, never in the high-frequency input callback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    pub mask: i32,
    pub rates: i64,
    pub cpu: i32,
    pub rss: i64,
    pub temperature: i32,
}

impl Sample {
    fn value(self, index: usize) -> String {
        match index {
            0..=2 => {
                // host/window.c packs three 16-bit fields, low word first for the frame time.
                let word = (self.rates >> (16 * (2 - index))) as u16;
                if word == u16::MAX {
                    return "—".into();
                }
                let prefix = if word & 0x8000 != 0 { "≈" } else { "" };
                let n = word & 0x7fff;
                if index == 2 {
                    format!("{prefix}{}.{:01} ms", n / 10, n % 10)
                } else {
                    format!("{prefix}{n}")
                }
            }
            3 if self.cpu >= 0 => format!("{}%", self.cpu.min(100)),
            4 if self.rss > 0 => format!("{:.2} GiB", self.rss as f64 / 1073741824.),
            5 if self.temperature != i32::MIN => format!("{:.1}°C", self.temperature as f64 / 10.),
            _ => "—".into(),
        }
    }
}

// One separator between adjacent enabled metrics. Strokes do not shrink with text.
fn content_room(width: f32, count: usize, border: f32, divider: f32) -> f32 {
    (width - 2. * border - count.saturating_sub(1) as f32 * divider).max(0.)
}

#[cfg(target_os = "android")]
pub(super) use view::Bar;

#[cfg(target_os = "android")]
mod view {
    use super::Sample;
    use crate::design_system::{Appearance, tokens::*};
    use bamboo_ui_widgets::{row, staging::line_width};
    use gpui_kit::{Div, ParentElement as _, Pixels, SharedString, Styled as _, Window, div, px};

    #[derive(Default)]
    pub(crate) struct Bar {
        cells: Vec<Cell>,
        width: f32,
    }

    struct Cell {
        index: usize,
        label: &'static str,
        value: SharedString,
        slot: f32,
        fit: f32,
    }

    impl Bar {
        pub(crate) fn update(&mut self, sample: Sample, window: &Window) {
            let labels = [
                tr!("提交 FPS"),
                tr!("上屏 FPS"),
                tr!("帧时间"),
                "CPU",
                tr!("内存"),
                tr!("电池"),
            ];
            let samples = ["≈120", "≈120", "≈88.8 ms", "100%", "8.88 GiB", "88.8°C"];
            let style = window.text_style();
            let width = |s: &str, font| line_width(s, font, &style, window).ceil();
            self.width = 0.;
            self.cells.clear();
            for (index, label) in labels.into_iter().enumerate() {
                if sample.mask & (1 << index) == 0 {
                    continue;
                }
                let value = sample.value(index);
                let slot = width(samples[index], TEXT_CAPTION.size) + f32::from(SPACE_MICRO);
                let fit = slot / width(&value, TEXT_CAPTION.size).max(slot);
                self.width += width(label, TEXT_MICRO.size) + slot + logical::SPACE_S1;
                self.cells.push(Cell {
                    index,
                    label,
                    value: value.into(),
                    slot,
                    fit,
                });
            }
        }

        pub(crate) fn draw(&self, frame: &[f32], window: &Window) -> Option<Div> {
            if self.cells.is_empty() {
                return None;
            }
            let (safe, _) = crate::android_insets::logical(window);
            let width = f32::from(window.viewport_size().width);
            let usable = width - 2. * f32::from(safe.left.max(safe.right));
            let height = TEXT_CAPTION.line_height + SPACE_S2;
            let room = crate::controls_editor::hud_room(
                frame,
                window.scale_factor(),
                width,
                f32::from(safe.top + height),
                usable,
            );
            let available = |w| {
                super::content_room(
                    w,
                    self.cells.len(),
                    f32::from(STROKE_CONTROL),
                    f32::from(STROKE_DIVIDER),
                )
            };
            let room = available(room);
            let usable = available(usable);
            let n = self.cells.len() as f32;
            let padding = |gap| self.width + n * 2. * gap;
            let gap = if padding(logical::SPACE_S2) <= room {
                logical::SPACE_S2
            } else {
                logical::SPACE_S1
            };
            let scale = (room.max(padding(gap) * 0.8).min(usable) / padding(gap)).clamp(0., 1.);
            let font = scale * 16. / f32::from(window.rem_size());
            let colors = Appearance::Dark.default_palette();
            let mut bar = row()
                .flex_none()
                .gap_0()
                .whitespace_nowrap()
                .h(height)
                .bg(colors.canvas.opacity(0.85))
                .border(STROKE_CONTROL)
                .border_color(colors.border);
            for (position, cell) in self.cells.iter().enumerate() {
                if position != 0 {
                    bar = bar.child(
                        div()
                            .flex_none()
                            .w(STROKE_DIVIDER)
                            .h(TEXT_CAPTION.size * scale)
                            .bg(colors.border_control.opacity(0.65)),
                    );
                }
                let ink = match cell.index {
                    1 | 2 => colors.accent_ink,
                    5 => colors.warning,
                    _ => colors.text,
                };
                let label = TEXT_MICRO.label_scaled(div(), cell.label, font);
                let value = TEXT_CAPTION.label_scaled(
                    div().text_color(ink).text_right().w(px(cell.slot * scale)),
                    cell.value.clone(),
                    font * cell.fit,
                );
                bar = bar.child(
                    row()
                        .flex_none()
                        .px(px(gap * scale))
                        .gap(SPACE_S1 * scale)
                        .text_color(colors.text_muted)
                        .child(label)
                        .child(value),
                );
            }
            Some(centered(bar, safe.top))
        }
    }

    fn centered(bar: Div, top: Pixels) -> Div {
        row()
            .absolute()
            .top(top)
            .w_full()
            .justify_center()
            .child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_only_reserve_space_between_visible_metrics() {
        assert_eq!(content_room(100., 6, 1., 1.), 93.);
        assert_eq!(content_room(100., 2, 1., 1.), 97.);
        assert_eq!(content_room(100., 1, 1., 1.), 98.);
        assert_eq!(content_room(0., 0, 1., 1.), 0.);
    }

    #[test]
    fn packed_fields_and_unavailable_values_are_independent() {
        let sample = Sample {
            mask: 63,
            rates: (120 << 32) | (0x803c << 16) | 0x80a7,
            cpu: 6,
            rss: 1 << 31,
            temperature: 258,
        };
        assert_eq!(sample.value(0), "120");
        assert_eq!(sample.value(1), "≈60");
        assert_eq!(sample.value(2), "≈16.7 ms");
        assert_eq!(sample.value(3), "6%");
        assert_eq!(sample.value(4), "2.00 GiB");
        assert_eq!(sample.value(5), "25.8°C");
        let missing = Sample {
            rates: -1,
            cpu: -1,
            rss: -1,
            temperature: i32::MIN,
            ..sample
        };
        for index in 0..6 {
            assert_eq!(missing.value(index), "—");
        }
    }
}
