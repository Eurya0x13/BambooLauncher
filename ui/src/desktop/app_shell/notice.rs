use std::time::{Duration, Instant};

use crate::desktop::{
    page_scaffold::PageActivity,
    widgets::{column, row},
};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render, Role,
    Size, StatefulInteractiveElement as _, Styled as _, Task, Window, div,
    prelude::FluentBuilder as _,
};

use super::AppShell;
use crate::design_system::{
    Continuous, Curve, IconName, StatusTone, loading_spinner, motion_progress, palette,
    popup_entry, progress, scaled_icon, tokens::*,
};

#[derive(Default)]
pub(super) struct NoticeBar {
    notice: Option<Notice>,
    pub(super) placement: Option<Placement>,
    pub(super) activities: Vec<PageActivity>,
    timer: Option<Task<()>>,
}

pub(super) struct Notice {
    pub(super) message: String,
    pub(super) tone: StatusTone,
    pub(super) shown_at: Instant,
    pub(super) closing_at: Option<Instant>,
}

#[derive(PartialEq)]
pub(super) struct Placement {
    pub(super) origin: Point<Pixels>,
    pub(super) size: Size<Pixels>,
    pub(super) right: Pixels,
    pub(super) bottom: Pixels,
    pub(super) alert: Point<Pixels>,
    pub(super) dialog: bool,
}

impl Notice {
    pub(super) fn exit_opacity(&self, now: Instant, reduced: bool) -> Option<f32> {
        self.closing_at.map(|started| {
            if reduced {
                0.
            } else {
                1. - motion_progress(started, now, MOTION_FAST)
            }
        })
    }
}

impl AppShell {
    pub(in crate::desktop) fn notify_message(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(message.into(), StatusTone::Neutral, cx);
    }

    pub(in crate::desktop) fn notify_success(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(message.into(), StatusTone::Success, cx);
    }

    pub(in crate::desktop) fn notify_warning(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(message.into(), StatusTone::Warning, cx);
    }

    pub(in crate::desktop) fn notify_error(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(message.into(), StatusTone::Danger, cx);
    }

    pub(in crate::desktop) fn show_notice(
        &mut self,
        message: String,
        tone: StatusTone,
        cx: &mut Context<Self>,
    ) {
        self.notice
            .update(cx, |bar, cx| bar.show(message, tone, cx));
    }
}

impl NoticeBar {
    fn show(&mut self, message: String, tone: StatusTone, cx: &mut Context<Self>) {
        self.notice = Some(Notice {
            message,
            tone,
            shown_at: Instant::now(),
            closing_at: None,
        });
        self.timer = Some(cx.spawn(async |view, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let animate = view
                .update(cx, |view, cx| {
                    if cx.reduce_motion() {
                        view.notice = None;
                        cx.notify();
                        return false;
                    }
                    if let Some(notice) = &mut view.notice {
                        notice.closing_at = Some(Instant::now());
                        cx.notify();
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
            if !animate {
                return;
            }
            cx.background_executor().timer(MOTION_FAST).await;
            let _ = view.update(cx, |view, cx| {
                if view
                    .notice
                    .as_ref()
                    .is_some_and(|notice| notice.closing_at.is_some())
                {
                    view.notice = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
}

impl Render for NoticeBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(placement) = &self.placement else {
            return div();
        };
        let colors = palette(cx);
        let notice_width = (placement.size.width - placement.right * 2.).max(Pixels::from(1.));
        let panel = || {
            TEXT_BODY.apply(
                div()
                    .max_w(REGULAR_INSPECTOR_WIDTH.min(notice_width))
                    .text_color(colors.text)
                    .bg(colors.surface_raised)
                    .g2(Curve::Panel)
                    .rounded(RADIUS_PANEL)
                    .shadow(vec![popover_shadow(colors.shadow)]),
            )
        };

        let mut notice = self.notice.as_ref().map(|notice| {
            let now = Instant::now();
            let tone = notice.tone.color(colors);
            let exit = notice.exit_opacity(now, cx.reduce_motion());

            panel()
                .px(SPACE_S3)
                .py(SPACE_S2)
                .when_some(exit, |panel, alpha| {
                    if alpha > 0. {
                        window.request_animation_frame();
                    }
                    panel.opacity(alpha)
                })
                .when(
                    exit.is_none()
                        && !cx.reduce_motion()
                        && now.duration_since(notice.shown_at) < MOTION_FAST,
                    |panel| {
                        window.request_animation_frame();
                        let t = motion_progress(notice.shown_at, now, MOTION_FAST);
                        popup_entry(panel, t)
                    },
                )
                .id("operation-status")
                .role(if matches!(notice.tone, StatusTone::Danger) {
                    Role::Alert
                } else {
                    Role::Status
                })
                .child(
                    row()
                        .gap(SPACE_S3)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .size(ui_length(SPACE_S6 + SPACE_S1))
                                .bg(tone.opacity(0.12))
                                .g2(Curve::Chip)
                                .text_color(tone)
                                .child(scaled_icon(
                                    notice.tone.marker().unwrap_or(IconName::Info),
                                    1.,
                                )),
                        )
                        .child(div().min_w_0().child(notice.message.clone())),
                )
        });

        // Errors from an open editor belong above its backdrop. Ordinary activity
        // cards remain behind it and cannot cover the dialog's action row.
        let alert = if placement.dialog
            && self
                .notice
                .as_ref()
                .is_some_and(|n| matches!(n.tone, StatusTone::Warning | StatusTone::Danger))
        {
            notice.take()
        } else {
            None
        };

        let viewport = div()
            .absolute()
            .left(placement.origin.x)
            .top(placement.origin.y)
            .w(placement.size.width)
            .h(placement.size.height)
            .overflow_hidden()
            .when(!self.activities.is_empty() || notice.is_some(), |sheet| {
                sheet.child(
                    column()
                        .absolute()
                        .bottom(placement.bottom)
                        .right(placement.right)
                        .items_end()
                        .gap(SPACE_S2)
                        .children(notice)
                        .children(self.activities.iter().map(|activity| {
                            panel()
                                .block_mouse_except_scroll()
                                .px(SPACE_S4)
                                .py(SPACE_S3)
                                .id(activity.id.clone())
                                .role(Role::Status)
                                .flex()
                                .flex_col()
                                .gap(SPACE_S2)
                                .child(
                                    row()
                                        .gap(SPACE_S2)
                                        .child(loading_spinner(ICON_SMALL, cx))
                                        .child(TEXT_LABEL.apply(
                                            div().min_w_0().child(activity.message.clone()),
                                        )),
                                )
                                .when_some(activity.meter, |panel, (label, fraction)| {
                                    panel.w(REGULAR_INSPECTOR_WIDTH).child(progress(
                                        "activity-progress",
                                        label,
                                        fraction,
                                        cx,
                                    ))
                                })
                        })),
                )
            });
        div()
            .size_full()
            .child(viewport)
            .children(alert.map(|alert| {
                use gpui_kit::{anchored, deferred};

                // GPUI dialogs are deferred at layer 10, popovers at 100.
                let origin = placement.alert;
                deferred(anchored().position(origin).child(alert)).with_priority(20)
            }))
    }
}
