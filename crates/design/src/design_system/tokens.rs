use gpui_kit::{
    BoxShadow, Div, FontWeight, Hsla, ParentElement as _, Pixels, Rems, SharedString, Size, Styled,
    point, px, rems, rgb, rgba, size,
};

pub fn ui_length(length: Pixels) -> Rems {
    rems(f32::from(length) / 16.)
}

/// Desktop content edges in unscaled layout units, measured inside the safe area.
pub fn desktop_gutter(width: f32) -> f32 {
    let minimum = (width * 0.04).clamp(12., 40.);
    minimum.max((width - 1760.) * 0.5)
}

pub struct TextStyle {
    pub(super) size: Pixels,
    pub line_height: Pixels,
    weight: FontWeight,
}

impl TextStyle {
    pub fn apply<T: Styled>(&self, element: T) -> T {
        self.apply_scaled(element, 1.0)
    }

    pub fn apply_scaled<T: Styled>(&self, element: T, scale: f32) -> T {
        element
            .text_size(ui_length(self.size * scale))
            .line_height(ui_length(self.line_height * scale))
            .font_weight(self.weight)
    }

    pub fn centered_label(&self, element: Div, label: impl Into<SharedString>, scale: f32) -> Div {
        let label = label.into();

        let lift = inline_label_lift(&label);
        self.apply_scaled(element.relative().top(-(self.size * scale * lift)), scale)
            .child(label)
    }
}

/// Optical correction in em for labels beside centered icons.
pub fn inline_label_lift(label: &str) -> f32 {
    // A single line's font metrics include space outside the visible glyphs.
    // CJK fallback fonts need a larger correction than Google Sans.
    let cjk = label.chars().any(|character| {
        matches!(
            character,
            '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}'
                | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}'
        )
    });

    if cjk {
        INLINE_CENTER_CJK_EM
    } else {
        INLINE_CENTER_LATIN_EM
    }
}

include!(concat!(env!("OUT_DIR"), "/design_tokens.rs"));
