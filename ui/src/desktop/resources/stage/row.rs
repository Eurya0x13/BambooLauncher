use super::*;

pub(in crate::desktop::resources) fn latest_game<'a>(
    versions: impl Iterator<Item = &'a str>,
    filter: Option<&str>,
) -> Option<String> {
    versions
        .filter(|version| is_game(version))
        .max_by_key(|version| (Some(*version) == filter, version_order(version)))
        .map(str::to_owned)
}

#[derive(Clone, Copy)]
struct RowSlots {
    compact: bool,
    show_icon: bool,
    height: f32,
    gap: f32,
    edge: f32,
    install_width: f32,
}

impl RowSlots {
    fn new(layout: ListLayout, locale: Locale) -> Self {
        let compact = layout.inner < 430.;
        let height = layout.row();
        let gap = if compact {
            logical::SPACE_S2
        } else {
            logical::SPACE_S3
        };
        let edge = if compact { 40. } else { 46. };
        let install_width = if locale == Locale::English { 84. } else { 60. };
        // Keep at least one action's width for the name before adding artwork.
        let show_icon = layout.inner >= edge + 2. * (gap + install_width);
        Self {
            compact,
            show_icon,
            height,
            gap,
            edge,
            install_width,
        }
    }

    fn icon_size(self, scale: f32) -> gpui_kit::Pixels {
        px(self.edge * scale)
    }

    fn text() -> Div {
        column().flex_1().min_w_0().gap(ui_length(SPACE_MICRO))
    }

    fn content(self) -> Div {
        row()
            .w_full()
            .h(units(self.height))
            .gap(units(self.gap))
            .pl(units(ROW_INSET))
            .pr(units(ROW_INSET + self.gap + self.install_width))
    }

    fn action(self) -> Div {
        div()
            .absolute()
            .right(units(ROW_INSET))
            .top(units((self.height - f32::from(BUTTON_MEDIUM)) * 0.5))
    }

    fn placeholder(self, index: usize, cx: &App) -> Div {
        let widths = [0.43, 0.66, 0.54, 0.71];
        let title = widths[index % widths.len()];
        let text = Self::text()
            .child(skeleton::line(title, TEXT_ACTION.line_height, cx))
            .child(skeleton::line(0.94, TEXT_LABEL.line_height, cx));
        let content = self
            .content()
            .children(
                self.show_icon
                    .then(|| skeleton::block(cx).size(units(self.edge))),
            )
            .child(text)
            .children((!self.compact).then(|| {
                skeleton::block(cx)
                    .w(ui_length(METRIC_PLACEHOLDER_VALUE))
                    .h(ui_length(METRIC_PLACEHOLDER_LINE))
            }));
        let button = skeleton::block(cx)
            .w(units(self.install_width))
            .h(ui_length(BUTTON_MEDIUM));

        div()
            .relative()
            .flex_none()
            .w_full()
            .h(units(self.height))
            .child(content)
            .child(self.action().child(button))
    }
}

impl ListLayout {
    pub(in crate::desktop::resources) fn loading(
        self,
        message: &'static str,
        page_size: usize,
        cx: &App,
    ) -> Div {
        let slots = RowSlots::new(self, Locale::current());
        let count = self.visible_rows().min(page_size);
        skeleton::results(message, (0..count).map(|i| slots.placeholder(i, cx)), cx)
    }
}

pub(in crate::desktop::resources) fn result_row(
    item: ResourceRow<'_>,
    state: RowState,
    cx: &App,
    owner: WeakEntity<ResourcesView>,
    project: Project,
) -> gpui_kit::Stateful<Div> {
    let c = palette(cx);
    let slots = RowSlots::new(state.layout, Locale::current());
    let RowSlots {
        compact,
        height,
        edge,
        install_width,
        ..
    } = slots;
    let summary = if item.summary.trim().is_empty() {
        state
            .game
            .into_iter()
            .chain(state.loader.map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        item.summary.replace(['\n', '\r'], " ")
    };
    let title = TEXT_ACTION
        .label(div().truncate(), item.title.to_owned())
        .text_color(c.text)
        .font_weight(FontWeight::SEMIBOLD);
    let text = RowSlots::text().child(title).child(
        TEXT_LABEL
            .label(div().truncate(), summary)
            .text_color(c.text_muted),
    );
    let mark = slots.show_icon.then(|| {
        if item.remote_icon.is_none() && item.icon.is_none() {
            row()
                .size(units(edge))
                .justify_center()
                .bg(c.control_surface())
                .g2(Curve::Control)
                .text_color(c.text_muted)
                .font_weight(FontWeight::SEMIBOLD)
                .child(item.title.trim().chars().take(1).collect::<String>())
        } else {
            resource_mark(
                item.remote_icon,
                item.icon,
                slots.icon_size(state.scale),
                cx,
            )
        }
    });
    let downloads = state.downloads.filter(|_| !compact).map(|count| {
        TEXT_LABEL
            .label(div().flex_shrink_0(), count_label(count))
            .text_color(c.text_muted)
    });
    let content = slots
        .content()
        .children(mark.map(|icon| icon.flex_none()))
        .child(text)
        .children(downloads);
    let button = {
        let owner = owner.clone();
        let project = project.clone();
        let label = tr_format!("安装 {}", item.title);
        let install = state
            .action
            .button(
                format!("quick-install-{}", item.id),
                label,
                install_width,
                c,
            )
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| project.select(view, window, cx));
            });

        slots.action().block_mouse_except_scroll().child(install)
    };
    ListRow::item(item.id.to_owned(), div().relative())
        .h(units(height))
        .overflow_hidden()
        .child(project.wrap(owner, &item, content))
        .child(button)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterboxed_results_reserve_the_name_and_action_before_the_icon() {
        for locale in [Locale::Chinese, Locale::English] {
            let layout = ListLayout {
                inner: 184. - 2. * ROW_INSET,
                short: true,
                viewport: 84.,
            };
            let slots = RowSlots::new(layout, locale);
            assert!(!slots.show_icon);
            let inner = slots.edge + 2. * (slots.gap + slots.install_width);
            assert!(RowSlots::new(ListLayout { inner, ..layout }, locale).show_icon);
        }
    }

    #[test]
    fn resource_skeleton_matches_live_row_slots() {
        for (short, viewport, rows) in [(true, 246., 4), (false, 632., 9)] {
            for (inner, compact, edge) in [(429., true, 40.), (430., false, 46.)] {
                let layout = ListLayout {
                    short,
                    inner,
                    viewport,
                };
                assert_eq!(layout.visible_rows(), rows);
                for (locale, width) in [(Locale::Chinese, 60.), (Locale::English, 84.)] {
                    let slots = RowSlots::new(layout, locale);
                    assert_eq!(slots.compact, compact);
                    assert_eq!(slots.edge, edge);
                    for scale in [0.88, 1., 1.32, 1.5] {
                        let placeholder = units(slots.edge).to_pixels(px(16.) * scale);
                        assert_eq!(slots.icon_size(scale), placeholder);
                    }

                    assert_eq!(slots.install_width, width);
                    assert!((slots.height * rows as f32 - viewport).abs() < 0.001);
                }
            }
        }
    }
}
