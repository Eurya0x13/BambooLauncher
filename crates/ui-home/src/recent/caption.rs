use super::{Card, artwork::Surface};
use bamboo_design::design_system::tokens::{
    TEXT_BODY, TEXT_CAPTION, TEXT_CARD_TITLE, TEXT_H1, TEXT_H2, TEXT_LABEL, logical::*,
};
use gpui_kit::{
    App, Bounds, FontWeight, Hsla, Pixels, Point, ShapedLine, SharedString, TextAlign, TextStyle,
    TruncateFrom, Window, point, px,
};

pub(super) struct Caption {
    left: Pixels,
    lines: Vec<(ShapedLine, Pixels, Pixels)>,
}

struct Label<'a> {
    style: TextStyle,
    size: Pixels,
    width: Pixels,
    window: &'a Window,
}

impl Label<'_> {
    fn shape(&self, text: SharedString) -> ShapedLine {
        let runs = [self.style.to_run(text.len())];
        self.window
            .text_system()
            .shape_line(text, self.size, &runs, None)
    }

    fn fit(&self, text: SharedString) -> ShapedLine {
        let runs = [self.style.to_run(text.len())];
        let mut wrapper = self
            .window
            .text_system()
            .line_wrapper(self.style.font(), self.size);
        let (text, runs) = wrapper.truncate_line(text, self.width, "…", &runs, TruncateFrom::End);
        self.window
            .text_system()
            .shape_line(text, self.size, &runs, None)
    }

    fn title(&self, text: SharedString) -> Vec<ShapedLine> {
        let line = self.shape(text.clone());
        if line.width <= self.width {
            return vec![line];
        }

        let first = line.index_for_x(self.width).unwrap_or(text.len());
        let half = (line.width * 0.5).min(self.width);
        let split = text[..first]
            .match_indices(char::is_whitespace)
            .map(|(i, _)| i)
            .filter(|&i| i > 0 && line.width - line.x_for_index(i) <= self.width)
            .min_by(|&i, &j| {
                let a = (line.x_for_index(i) - half).abs();
                let b = (line.x_for_index(j) - half).abs();
                a.cmp(&b)
            })
            .unwrap_or(first);
        if split == 0 || split >= text.len() {
            return vec![self.fit(text)];
        }

        vec![
            self.shape(text[..split].trim_end().to_owned().into()),
            self.fit(text[split..].trim_start().to_owned().into()),
        ]
    }
}

fn single_line(text: &SharedString) -> SharedString {
    if text.contains(['\n', '\r']) {
        text.replace(['\n', '\r'], " ").into()
    } else {
        text.clone()
    }
}

impl Caption {
    pub fn new(
        card: Card,
        title: &SharedString,
        detail: &SharedString,
        surface: &Surface,
        style: &TextStyle,
        window: &Window,
    ) -> Self {
        let s = card.scale;
        let right = if card.pocket || card.wide || card.trio {
            card.art_x - if card.pocket { 0. } else { SPACE_S2 * s }
        } else {
            card.width - card.inset
        };
        let width = px((right - card.inset).max(1.));
        let (name, meta, gap) = if card.pocket {
            let name = if card.wide { TEXT_BODY } else { TEXT_LABEL };
            (name, TEXT_CAPTION, METRIC_RECENT_COMPACT_TITLE_GAP)
        } else if card.wide {
            (
                if card.solo { TEXT_H1 } else { TEXT_H2 },
                TEXT_BODY,
                SPACE_TIGHT,
            )
        } else {
            (TEXT_CARD_TITLE, TEXT_LABEL, SPACE_S1)
        };
        let label = |weight, color: Hsla, size| Label {
            style: TextStyle {
                font_weight: weight,
                color,
                ..style.clone()
            },
            size,
            width,
            window,
        };
        let heading = label(FontWeight::SEMIBOLD, surface.title, name.size * s);
        let sub = label(FontWeight::NORMAL, surface.detail, meta.size * s);
        let title = heading.title(single_line(title));
        let detail = sub.fit(single_line(detail));
        let lh = if card.pocket {
            if card.wide {
                name.line_height
            } else {
                TEXT_CAPTION.line_height
            }
        } else {
            name.size * 1.35
        } * s;
        let dh = meta.size * (1.35 * s);
        let block = lh * title.len() as f32 + dh + px(gap * s);
        let mut top = if card.pocket {
            (px(card.height) - block) * 0.5
        } else if card.wide {
            let offset = if card.solo {
                METRIC_RECENT_SINGLE_OFFSET * s
            } else {
                card.reveal
            };
            (px(card.height + offset) - block) * 0.5
        } else {
            let desired = px(card.height - card.inset) - block;
            let bottom = px(card.height - SPACE_S2 * s) - block;
            desired.max(px(card.art_y + card.art_height)).min(bottom)
        };

        let mut lines = Vec::with_capacity(title.len() + 1);
        for line in title {
            lines.push((line, top, lh));
            top += lh;
        }
        lines.push((detail, top + px(gap * s), dh));
        Self {
            left: px(card.inset),
            lines,
        }
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        clip: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (line, y, h) in &self.lines {
            let at = origin + point(self.left, *y);
            if at.y + *h < clip.top() || at.y > clip.bottom() || at.x > clip.right() {
                continue;
            }
            let _ = line.paint(at, *h, TextAlign::Left, None, window, cx);
        }
    }
}
