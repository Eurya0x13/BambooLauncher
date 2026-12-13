use super::*;
use crate::{
    design_system::inline_icon,
    desktop::{settings::game::graphics_api_label, widgets::configuration_row},
    minecraft::settings::{MemoryMode, Priority},
};

impl AppShell {
    pub(super) fn instance_overview(
        &self,
        instance: &Instance,
        compact: bool,
        spacious: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = palette(cx);
        let configuration = self
            .workspace_panel(cx)
            .py(if spacious { SPACE_S4 } else { SPACE_S2 })
            .gap(if spacious { SPACE_S3 } else { SPACE_S2 })
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .child(div().text_color(colors.accent).child(icon(IconName::Cpu)))
                            .child(TEXT_H3.apply(div().child(tr!("运行配置")))),
                    )
                    .child(
                        self.instance_configuration_actions(instance, cx)
                            .flex_wrap(),
                    ),
            )
            .child(runtime_summary(instance, Some(&self.game_settings), cx));
        let configuration = if spacious {
            column()
                .gap(SPACE_S4)
                .child(configuration)
                .child(self.overview_settings(instance, cx))
        } else {
            configuration
        };
        let enabled = instance.mods.iter().filter(|item| item.enabled).count();
        let count = instance.available_mod_updates();
        let updates = if count == 0 {
            String::new()
        } else {
            tr_format!(" - {count} 个可更新", count = count)
        };
        let summary = tr_format!(
            "已启用 {enabled} 个，共 {} 个{updates}",
            instance.mods.len(),
            enabled = enabled,
            updates = updates
        );
        let mods = Button::with_content(
            "overview-mods",
            format!("{} · {summary}", tr!("管理模组")),
            row()
                .w_full()
                .child(
                    div()
                        .text_color(colors.accent)
                        .child(icon(IconName::Puzzle)),
                )
                .child(
                    column()
                        .flex_1()
                        .gap(SPACE_S1)
                        .child(TEXT_H3.apply(div().child(tr!("模组"))))
                        .child(TEXT_DETAIL.apply(muted(summary, cx))),
                )
                .child(inline_icon(IconName::ChevronRight)),
        )
        .tile()
        .full_width()
        .padding(SPACE_S4, SPACE_S4)
        .variant(ButtonVariant::Ghost)
        .on_click(
            cx.listener(|view, _, window, cx| view.set_detail_tab(DetailTab::Mods, window, cx)),
        );

        let columns = if spacious { 1 } else { 2 };
        let content = column()
            .gap_0()
            .children(ResourceKind::CONTENT.chunks(columns).map(|pair| {
                row()
                    .gap_0()
                    .border_t(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .children(pair.iter().enumerate().map(|(index, &kind)| {
                        let glyph = match kind {
                            ResourceKind::Texture => IconName::Image,
                            ResourceKind::Shader => IconName::Sun,
                            ResourceKind::Data => IconName::Database,
                            ResourceKind::World => IconName::Globe,
                            _ => unreachable!("only installed content is shown"),
                        };
                        let (count, names) = instance.content_summary(kind);
                        let label = if spacious {
                            let description = content_preview(kind, count, names);
                            column()
                                .gap(SPACE_S1)
                                .child(TEXT_H3.apply(div().child(kind.label())))
                                .child(TEXT_DETAIL.apply(muted(description, cx).truncate()))
                        } else {
                            TEXT_DETAIL.apply(div().child(kind.label()))
                        };
                        let item = row()
                            .w_full()
                            .gap(if spacious { SPACE_S3 } else { SPACE_S2 })
                            .child(div().text_color(colors.accent).child(if spacious {
                                icon(glyph).into_any_element()
                            } else {
                                inline_icon(glyph).into_any_element()
                            }))
                            .child(label.flex_1().min_w_0())
                            .child(TEXT_H3.apply(div().child(count.to_string())))
                            .child(
                                div()
                                    .text_color(colors.text_muted)
                                    .child(inline_icon(IconName::ChevronRight)),
                            );
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(index > 0, |cell| {
                                cell.border_l(STROKE_DIVIDER).border_color(colors.border)
                            })
                            .child(
                                Button::with_content(
                                    ("overview-content", kind as usize),
                                    format!("{} · {count}", kind.label()),
                                    item,
                                )
                                .tile()
                                .variant(ButtonVariant::Ghost)
                                .full_width()
                                .padding(
                                    if spacious { SPACE_S4 } else { SPACE_S3 },
                                    if spacious {
                                        SPACE_S4 + STROKE_DIVIDER
                                    } else {
                                        SPACE_S4
                                    },
                                )
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.open_content_category(kind, window, cx);
                                    },
                                )),
                            )
                    }))
            }));
        let installed = self
            .workspace_panel(cx)
            .p_0()
            .gap_0()
            .child(mods)
            .child(content);

        if compact {
            column().child(configuration).child(installed)
        } else {
            row()
                .items_start()
                .gap(SPACE_S4)
                .child(configuration.flex_1())
                .child(installed.w(relative(0.45)).flex_shrink_0())
        }
    }

    fn overview_settings(&self, instance: &Instance, cx: &Context<Self>) -> Div {
        let options = &instance.options;
        let global = &self.game_settings.saved.game;
        let memory = options.memory.unwrap_or(global.memory);
        let memory = match memory.mode {
            MemoryMode::Auto => tr!("自动分配").to_owned(),
            MemoryMode::Manual => format!("{} MiB", memory.limit_mib),
        };
        let priority = options.priority.unwrap_or(global.priority);
        let priority = Priority::OPTIONS
            .into_iter()
            .find(|(value, _)| *value == priority)
            .map(|(_, label)| crate::i18n::text(label));
        self.workspace_panel(cx)
            .child(
                row()
                    .justify_between()
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .child(
                                div()
                                    .text_color(palette(cx).accent)
                                    .child(icon(IconName::Settings)),
                            )
                            .child(TEXT_H3.apply(div().child(tr!("启动设置")))),
                    )
                    .child(
                        Button::new("overview-settings", tr!("编辑设置"))
                            .tile()
                            .size(ControlSize::Small)
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.set_detail_tab(DetailTab::Settings, window, cx)
                            })),
                    ),
            )
            .child(
                column()
                    .gap_0()
                    .child(configuration_row(tr!("内存分配"), memory, cx))
                    .child(configuration_row(
                        tr!("图形 API 优先级"),
                        graphics_api_label(options.api.unwrap_or(global.api)),
                        cx,
                    ))
                    .children(
                        priority
                            .filter(|_| {
                                cfg!(any(windows, target_os = "linux", target_os = "macos"))
                            })
                            .map(|name| configuration_row(tr!("进程优先级"), name, cx)),
                    ),
            )
    }
}

fn content_preview(kind: ResourceKind, count: usize, names: [&str; 2]) -> String {
    match count {
        0 => match kind {
            ResourceKind::Texture => tr!("浏览材质包或导入本地文件"),
            ResourceKind::Shader => tr!("浏览光影或导入本地文件"),
            ResourceKind::Data => tr!("为世界存档添加数据包"),
            ResourceKind::World => tr!("导入存档或管理备份"),
            _ => unreachable!("only installed content is shown"),
        }
        .to_owned(),
        1 => names[0].to_owned(),
        2 => names.join(" - "),
        _ => format!("{} - {} …", names[0], names[1]),
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/instance_overview.rs"]
mod tests;
