//! Instance library controls share the home toolbar's compact landscape layout.
use super::*;
use crate::design_system::{Continuous, Curve};
use crate::desktop::home::{effects::glyph, palette};
use gpui_kit::component::input::Input;
use gpui_kit::{KeyDownEvent, base::GlobalState};

impl AppShell {
    pub(in crate::desktop) fn instance_keys(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = e.keystroke.modifiers;
        if self.route != Route::Instances
            || self.home.composer.is_some()
            || self.overlay.is_some()
            || GlobalState::is_in_deferred_context(cx)
            || mods.control
            || mods.alt
            || mods.platform
            || e.keystroke.key != "/"
        {
            return;
        }

        let query = self.instance_list.query.focus_handle(cx);
        if !query.is_focused(window) {
            query.focus(window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn instance_search(&self, window: &Window, cx: &App) -> Div {
        let c = palette(cx);
        let query = &self.instance_list.query;
        let focus = query.focus_handle(cx).is_focused(window);
        let hint = !cfg!(target_os = "android") && !focus && query.read(cx).value().is_empty();
        let bg = if focus {
            c.surface
        } else {
            c.surface_hover.opacity(0.66)
        };

        div()
            .relative()
            .w_full()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(bg.opacity(self.appearance.workspace_surface_opacity()))
                    .border_1()
                    .border_color(if focus { c.accent } else { c.border })
                    .g2(Curve::Control),
            )
            .child(
                Input::new(query)
                    .id("instance-query")
                    .accessibility_id("instance-query")
                    .aria_label(tr!("搜索实例"))
                    .appearance(false)
                    .prefix(div().text_color(c.text_muted).child(glyph(
                        IconName::Search,
                        16.,
                        0.,
                        1.,
                    )))
                    .cleanable(true)
                    .rounded(px(10.))
                    .h(ui_length(px(38.)))
                    .w_full()
                    .text_color(c.text)
                    .text_size(ui_length(px(14.)))
                    .border_1()
                    .border_color(gpui_kit::transparent_black()),
            )
            .when(hint, |el| {
                el.child(
                    div()
                        .absolute()
                        .right(px(10.))
                        .top(ui_length(px(8.)))
                        .w(ui_length(px(20.)))
                        .h(ui_length(px(22.)))
                        .rounded(px(6.))
                        .text_center()
                        .text_color(c.text_muted)
                        .text_size(ui_length(px(13.)))
                        .line_height(ui_length(px(20.)))
                        .border_1()
                        .border_color(c.border)
                        .bg(c.surface)
                        .g2(Curve::Chip)
                        .child("/"),
                )
            })
    }

    pub(super) fn instance_group(list: &InstanceList, cx: &App) -> Div {
        use crate::desktop::{home::effects, staging::filter_menu};

        let colors = palette(cx);
        let organizer = &list.organizer;
        let filter = &organizer.filter;
        let current = filter
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_default();
        let options = organizer.groups.clone();
        let label = options
            .iter()
            .find(|item| item.value == current)
            .map_or_else(|| tr!("全部分组").into(), Choice::text);
        let width = if matches!(current, organize::Filter::Group(_)) {
            158.
        } else {
            136.
        };
        let face = Button::animated(
            "instance-group-trigger",
            label.clone(),
            effects::LINK_MS,
            move |f| {
                div().flex().px(ui_length(px(10.))).child(
                    effects::link_face(f, colors, Some(label), true, px(4.))
                        .max_w(ui_length(px(width - 20.)))
                        .h(ui_length(BUTTON_MEDIUM))
                        .text_size(ui_length(px(15.))),
                )
            },
        )
        .track_focus(&filter.focus_handle(cx));

        filter_menu(
            "instance-group-filter",
            tr!("实例分组"),
            face,
            options,
            current,
            filter,
        )
        .w(ui_length(px(width)))
    }

    pub(super) fn create_instance_action(&self, short: bool, cx: &Context<Self>) -> Button {
        #[cfg(target_os = "android")]
        {
            let c = palette(cx);
            let label = tr!("新建实例");
            return Button::animated("new-instance", label, 250, move |f| {
                row()
                    .gap(SPACE_S2)
                    .px(ui_length(px(if short { 12. } else { 16. })))
                    .h(ui_length(px(if short { 38. } else { 41. })))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c.text)
                    .bg(c.text.opacity(f.tint))
                    .g2(Curve::Control)
                    .text_color(if f.tint > 0.48 { c.canvas } else { c.text })
                    .text_size(ui_length(px(if short { 14. } else { 15. })))
                    .child(glyph(IconName::Plus, 17., f.hover * 90., 1.))
                    .child(label)
            })
            .track_focus(&self.instance_list.create_focus)
            .on_click(cx.listener(|view, _, window, cx| view.compose_home(None, window, cx)));
        }

        #[cfg(not(target_os = "android"))]
        self.new_instance_button("new-instance", ButtonVariant::Outline, cx)
            .padding(
                px(if short { 12. } else { 16. }),
                px(if short { 8. } else { 10. }),
            )
            .track_focus(&self.instance_list.create_focus)
    }
}
