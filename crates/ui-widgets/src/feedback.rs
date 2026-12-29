//! Status text, optional recovery actions and empty list layouts.
pub(crate) mod chip;

use crate::design_system::{
    Button, ButtonState, Continuous as _, Curve, IconName, loading_spinner, palette,
    progress_width, sized_icon, tokens::*,
};
use crate::staging::units;
use crate::{column, muted, row};
use gpui_kit::{
    App, Div, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, Stateful, StatefulInteractiveElement as _, Styled as _,
    component::tooltip::Tooltip, div, prelude::FluentBuilder as _, px,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EmptyLayout {
    Centered,
    Staged { dense: bool },
    Dense,
    Wrap,
}

pub struct EmptyState {
    glyph: IconName,
    message: &'static str,
}

impl EmptyState {
    pub fn new(glyph: IconName, message: &'static str) -> Self {
        Self { glyph, message }
    }

    pub fn render(
        self,
        layout: EmptyLayout,
        note: Option<&'static str>,
        clear: Option<Button>,
        cx: &App,
    ) -> Div {
        let Self { glyph, message } = self;
        let stage = matches!(layout, EmptyLayout::Staged { .. });
        let dense = matches!(
            layout,
            EmptyLayout::Dense | EmptyLayout::Staged { dense: true }
        );
        let c = palette(cx);
        let body = if layout == EmptyLayout::Wrap {
            row().flex_wrap()
        } else {
            column().items_center()
        };
        body.w_full()
            .gap(ui_length(if dense { SPACE_S1 } else { SPACE_S2 }))
            .justify_center()
            .when(!stage, |el| {
                el.flex_1()
                    .min_h_0()
                    .when(dense && note.is_none(), |el| el.flex_row())
            })
            .children((layout == EmptyLayout::Centered || stage).then(|| {
                row()
                    .size(ui_length(if stage {
                        METRIC_CONTROL_ART
                    } else {
                        METRIC_MOD_ART
                    }))
                    .justify_center()
                    .bg(c.control_surface())
                    .g2(Curve::Panel)
                    .text_color(c.accent_ink)
                    .child(sized_icon(
                        glyph,
                        if stage {
                            ICON_MEDIUM
                        } else {
                            METRIC_MOD_ART * 0.5
                        },
                    ))
            }))
            .child(
                div()
                    .id("detail-empty")
                    .role(Role::Status)
                    .text_center()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(if stage {
                        ui_length(TEXT_LABEL.size)
                    } else {
                        ui_length(TEXT_H3.size)
                    })
                    .child(message),
            )
            .children(note.map(|note| {
                let text = muted(note, cx);
                if stage {
                    TEXT_CAPTION.apply(text.text_center())
                } else {
                    TEXT_DETAIL.apply(text)
                }
            }))
            .children(clear)
    }
}

/// The innermost cause of a chained error. Requests put their whole URL before it.
fn root_cause(error: &str) -> &str {
    error
        .rsplit(": ")
        .map(str::trim)
        .find(|part| !part.is_empty())
        .unwrap_or(error)
}

/// Reveal the full value of a clipped label using the shared tooltip width.
pub fn full_text_hint(
    text: String,
) -> impl Fn(&mut gpui_kit::Window, &mut App) -> gpui_kit::AnyView {
    move |window, cx| {
        Tooltip::new(text.clone())
            .max_w(ui_length(METRIC_TOOLTIP_MAX))
            .build(window, cx)
    }
}

/// A failed request in place of its results. Append the recovery actions as children. The
/// complete error stays available on hover and to assistive technology.
pub fn failure(id: &'static str, title: &'static str, error: &str, compact: bool, cx: &App) -> Div {
    let c = palette(cx);
    let full = error.to_owned();
    let hint = full.clone();
    let cause = TEXT_DETAIL
        .apply(muted(root_cause(error).to_owned(), cx))
        .max_w_full()
        .text_center()
        .line_clamp(2)
        .id(id)
        .role(Role::Status)
        .aria_description(full)
        .tooltip(full_text_hint(hint));

    column()
        .w_full()
        .items_center()
        .gap(ui_length(SPACE_S2))
        .pt(ui_length(if compact {
            SPACE_S4
        } else {
            METRIC_PLACEHOLDER_EMPTY
        }))
        .child(
            row()
                .size(ui_length(METRIC_MOD_ART))
                .justify_center()
                .bg(c.control_surface())
                .g2(Curve::Panel)
                .text_color(c.danger)
                .child(sized_icon(IconName::CircleX, METRIC_MOD_ART * 0.5)),
        )
        .child(TEXT_H3.apply(div().text_center().child(title)))
        .child(cause)
}

#[test]
fn failures_show_the_cause_instead_of_the_request() {
    let error = "请求 Modrinth: error sending request for url (https://a.b/c?d=e): dns error";
    assert_eq!(root_cause(error), "dns error");
    assert_eq!(root_cause("timed out: "), "timed out");
    assert_eq!(root_cause("https://a.b/c"), "https://a.b/c");
    assert_eq!(root_cause(""), "");
}

pub fn summary(id: &'static str, message: String, busy: bool, cx: &App) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Status)
        .gap(ui_length(SPACE_S2))
        .flex_1()
        .min_w_0()
        .children(busy.then(|| loading_spinner(ICON_INLINE, cx)))
        .child(
            TEXT_BODY
                .label(div().truncate(), message)
                .text_color(palette(cx).text_muted),
        )
}

/// A multi-select tag. Its caller owns the selection and click action.
pub fn tag(id: impl Into<ElementId>, label: &'static str, selected: bool) -> Button {
    chip::choice(id, label, label.into(), selected, chip::Kind::Multiple)
}

/// Give the group one accessible loading message, independent of the number of bars.
pub fn skeleton(
    id: &'static str,
    animation: &'static str,
    message: &'static str,
    content: Div,
    cx: &App,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(message)
        .child(crate::design_system::skeleton_pulse(animation, content, cx))
}

pub struct Notice {
    pub text: String,
    pub link: &'static str,
    pub ink: Hsla,
    pub width: f32,
    pub inner: Curve,
}

impl Notice {
    pub fn button(self, id: &'static str, icon: impl IntoElement + 'static, c: Palette) -> Button {
        let Self {
            text,
            link,
            ink,
            width,
            inner,
        } = self;
        Button::animated(id, format!("{text} · {link}"), 180, move |f| {
            row()
                .w(units(width))
                .h(ui_length(METRIC_SECTION_HEADER))
                .px(ui_length(SPACE_S3))
                .gap(ui_length(SPACE_S2))
                .bg(ink.opacity(0.09 + 0.08 * f.hover))
                .g2(inner)
                .text_color(ink)
                .child(icon)
                .child(
                    TEXT_LABEL
                        .label(div().flex_1().min_w_0().truncate(), text)
                        .text_color(c.text),
                )
                .child(TEXT_LABEL.label(div(), link))
                .child(sized_icon(IconName::ChevronRight, ICON_SMALL))
        })
    }
}

pub enum ActionKind {
    Primary,
    Danger,
    Progress,
}

pub struct ProgressAction {
    pub kind: ActionKind,
    pub caption: String,
    pub glyph: IconName,
    pub progress: Option<f32>,
    pub blocked: bool,
}

impl ProgressAction {
    pub fn button(
        self,
        id: impl Into<ElementId>,
        width: f32,
        height: f32,
        inner: Curve,
        c: Palette,
    ) -> Button {
        let Self {
            kind,
            caption,
            glyph,
            progress,
            blocked,
        } = self;
        let id = id.into();
        Button::animated(id.clone(), caption.clone(), 220, move |f| {
            let (fill, ink) = match kind {
                ActionKind::Progress => (c.control_surface(), c.text),
                ActionKind::Danger => (c.danger.opacity(0.09 + 0.09 * f.hover), c.danger),
                _ if blocked => (c.surface_disabled, c.text_disabled),
                _ => (c.accent.blend(c.accent_hover.opacity(f.hover)), c.on_accent),
            };
            row()
                .relative()
                .top(px(f.depth))
                .justify_center()
                .gap(ui_length(SPACE_S2))
                .w(units(width))
                .h(units(height))
                .bg(fill)
                .g2(inner)
                .overflow_hidden()
                .text_color(ink)
                .children(progress.map(|fraction| {
                    let clip = div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_none()
                                .w(units(width))
                                .h_full()
                                .bg(c.accent.opacity(0.25))
                                .g2(inner),
                        );
                    progress_width(id, fraction, clip)
                }))
                .child(sized_icon(glyph, ICON_MEDIUM))
                .child(
                    TEXT_CARD_TITLE
                        .label(div(), caption)
                        .font_weight(FontWeight::SEMIBOLD),
                )
        })
        .state(ButtonState::disabled_if(blocked))
    }
}
