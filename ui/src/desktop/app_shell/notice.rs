use crate::desktop::{
    page_scaffold::PageActivity,
    widgets::{column, row},
};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Point, Render, Role, Size, StatefulInteractiveElement as _, Styled as _, Window,
    deferred, div, prelude::FluentBuilder as _,
};

use super::AppShell;
use crate::design_system::{
    ALERT_PRIORITY, Continuous, Curve, StatusTone, ToastHost, loading_spinner, palette, progress,
    tokens::*,
};

pub(super) struct NoticeBar {
    toast: Entity<ToastHost>,
    pub(super) placement: Option<Placement>,
    pub(super) activities: Vec<PageActivity>,
}

impl NoticeBar {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            toast: cx.new(|_| ToastHost::default()),
            placement: None,
            activities: Vec::new(),
        }
    }
}

#[derive(PartialEq)]
pub(super) struct Placement {
    pub(super) origin: Point<Pixels>,
    pub(super) size: Size<Pixels>,
    pub(super) right: Pixels,
    pub(super) bottom: Pixels,
    pub(super) toast_origin: Point<Pixels>,
    pub(super) toast_right: Pixels,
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
        let toast = self.notice.read(cx).toast.clone();
        toast.update(cx, |host, cx| host.enqueue(message, tone, cx));
    }
}

impl Render for NoticeBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        let viewport = div()
            .absolute()
            .left(placement.origin.x)
            .top(placement.origin.y)
            .w(placement.size.width)
            .h(placement.size.height)
            .overflow_hidden()
            .when(!self.activities.is_empty(), |sheet| {
                sheet.child(
                    column()
                        .absolute()
                        .bottom(placement.bottom)
                        .right(placement.right)
                        .items_end()
                        .gap(SPACE_S2)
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
        // Task cards belong to the workspace. The toast has its own safe, window-wide layer.
        let banner = div()
            .absolute()
            .top(placement.toast_origin.y)
            .left(placement.toast_origin.x)
            .right(placement.toast_right)
            .child(self.toast.clone());
        div()
            .size_full()
            .child(viewport)
            .child(deferred(banner).with_priority(ALERT_PRIORITY))
    }
}
