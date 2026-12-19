use gpui_kit::{
    BoxShadow, Div, FontWeight, Hsla, ParentElement as _, Pixels, Rems, SharedString, Size, Styled,
    point, px, rems, rgb, rgba, size,
};

pub(crate) fn ui_length(length: Pixels) -> Rems {
    rems(f32::from(length) / 16.)
}

pub(crate) struct TextStyle {
    pub(super) size: Pixels,
    pub(crate) line_height: Pixels,
    weight: FontWeight,
}

impl TextStyle {
    pub(crate) fn apply<T: Styled>(&self, element: T) -> T {
        self.apply_scaled(element, 1.0)
    }

    pub(crate) fn apply_scaled<T: Styled>(&self, element: T, scale: f32) -> T {
        element
            .text_size(ui_length(self.size * scale))
            .line_height(ui_length(self.line_height * scale))
            .font_weight(self.weight)
    }

    pub(crate) fn centered_label(
        &self,
        element: Div,
        label: impl Into<SharedString>,
        scale: f32,
    ) -> Div {
        let label = label.into();

        // A single line's font metrics include space outside the visible glyphs.
        // CJK fallback fonts need a larger correction than Google Sans.
        let cjk = label.chars().any(|character| {
            matches!(
                character,
                '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}'
                    | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}'
            )
        });

        let lift = if cjk {
            INLINE_CENTER_CJK_EM
        } else {
            INLINE_CENTER_LATIN_EM
        };

        self.apply_scaled(element.relative().top(-(self.size * scale * lift)), scale)
            .child(label)
    }
}

include!(concat!(env!("OUT_DIR"), "/design_tokens.rs"));
