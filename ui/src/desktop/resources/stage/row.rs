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

pub(in crate::desktop::resources) fn result_row(
    item: ResourceRow<'_>,
    state: RowState,
    cx: &App,
    owner: WeakEntity<ResourcesView>,
    project: Project,
) -> gpui_kit::Stateful<Div> {
    let c = palette(cx);
    let layout = state.layout;
    let compact = layout.inner < 430.;
    let height = layout.row();
    let gap = if compact {
        logical::SPACE_S2
    } else {
        logical::SPACE_S3
    };
    let edge = if compact { 40. } else { 46. };
    let install_width = if Locale::current() == Locale::English {
        84.
    } else {
        60.
    };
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
    let text = column()
        .flex_1()
        .min_w_0()
        .gap(ui_length(SPACE_MICRO))
        .child(title)
        .child(
            TEXT_LABEL
                .label(div().truncate(), summary)
                .text_color(c.text_muted),
        );
    let mark = if item.remote_icon.is_none() && item.icon.is_none() {
        row()
            .size(units(edge))
            .justify_center()
            .bg(c.control_surface())
            .g2(Curve::Control)
            .text_color(c.text_muted)
            .font_weight(FontWeight::SEMIBOLD)
            .child(item.title.trim().chars().take(1).collect::<String>())
    } else {
        resource_mark(item.remote_icon, item.icon, px(edge), cx)
    };
    let downloads = state.downloads.filter(|_| !compact).map(|count| {
        TEXT_LABEL
            .label(div().flex_shrink_0(), count_label(count))
            .text_color(c.text_muted)
    });
    let content = row()
        .w_full()
        .h(units(height))
        .gap(units(gap))
        .pl(units(ROW_INSET))
        .pr(units(ROW_INSET + gap + install_width))
        .child(mark.flex_none())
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

        div()
            .absolute()
            .right(units(ROW_INSET))
            .top(units((height - f32::from(BUTTON_MEDIUM)) * 0.5))
            .block_mouse_except_scroll()
            .child(install)
    };
    ListRow::item(item.id.to_owned(), div().relative())
        .h(units(height))
        .overflow_hidden()
        .child(project.wrap(owner, &item, content))
        .child(button)
}
