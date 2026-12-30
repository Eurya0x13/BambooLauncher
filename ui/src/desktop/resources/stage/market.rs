//! Only contacts fixed to the scene use its camera. Keep the target in the heading.
use super::*;
use bamboo_ui_home::{motion::Slot, terrain::market};

fn placed(slot: Slot) -> Div {
    div()
        .absolute()
        .left(px(slot.x))
        .top(px(slot.y))
        .w(px(slot.width))
        .h(px(slot.height))
}

fn mark(name: &str, url: Option<&str>, bundled: Option<&'static str>, edge: f32, cx: &App) -> Div {
    let c = palette(cx);
    let face = row()
        .size(px(edge))
        .justify_center()
        .bg(c.surface_raised)
        .rounded(px(edge * 0.2))
        .overflow_hidden();

    if url.is_some_and(|url| !url.is_empty()) || bundled.is_some() {
        face.child(resource_mark(url, bundled, px(edge), cx))
    } else {
        face.text_color(c.text)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(edge * 0.5))
            .line_height(px(edge))
            .child(name.trim().chars().next().unwrap_or('?').to_string())
    }
}

impl ResourcesView {
    pub(super) fn market_target(&self, available: f32, cx: &Context<Self>) -> Div {
        if self.resources.kind == ResourceKind::Pack {
            return row()
                .min_w_0()
                .px(ui_length(BUTTON_PADDING))
                .gap(ui_length(SPACE_S2))
                .text_color(palette(cx).text)
                .child(crate::design_system::sized_icon(
                    IconName::Package,
                    ICON_INLINE,
                ))
                .child(TEXT_ACTION.label(div().min_w_0().truncate(), tr!("去一座新岛")));
        }

        let label = self.resources.target_label(&self.library, cx);
        // Keep a single, right-aligned slot throughout selection and dismissal.
        // Changing the label must not move the anchor while the menu folds into it.
        let width = px(available.max(0.)).min(METRIC_PICKER_MENU_WIDTH);
        self.resource_target_menu(
            move |_, index| {
                let caption = TEXT_ACTION
                    .apply(TEXT_ACTION.label_group(div().min_w_0().truncate(), &label))
                    .child(crate::design_system::content::text::selection_text(
                        "market-target-label",
                        label.clone(),
                        index,
                    ));
                let content = row()
                    .min_w_0()
                    .gap(ui_length(SPACE_S2))
                    .child(crate::design_system::sized_icon(
                        IconName::Package,
                        ICON_INLINE,
                    ))
                    .child(caption);
                Button::with_content("market-target", label, content)
                    .padding(SPACE_S2, SPACE_S1)
                    .min_width(width)
                    .variant(ButtonVariant::Ghost)
            },
            cx,
        )
        .w(ui_length(width))
    }

    pub(super) fn resource_market(&self, area: Slot, cx: &Context<Self>) -> Div {
        let mut scene = placed(area);
        if area.width <= 0. || area.height <= 0. {
            return scene;
        }

        let layout = market::project(Slot {
            x: 0.,
            y: 0.,
            ..area
        });
        let state = &self.resources;
        let pack = state.kind == ResourceKind::Pack;
        if !pack && let Some(target) = state.target(&self.library, cx) {
            let mods = target.mods.iter().map(|item| {
                (
                    item.id,
                    item.record.project_id.as_str(),
                    item.record.name.as_str(),
                )
            });
            let assets = target.assets.iter().filter_map(|item| {
                let release = item.record.release.as_ref()?;
                Some((
                    item.id,
                    release.project_id.as_str(),
                    item.record.name.as_str(),
                ))
            });
            let mut recent = mods
                .rev()
                .take(layout.slots.len())
                .chain(assets.rev().take(layout.slots.len()))
                .collect::<Vec<_>>();
            recent.sort_unstable_by_key(|item| item.0);
            let skip = recent.len().saturating_sub(layout.slots.len());
            for ((_, id, name), slot) in recent.into_iter().skip(skip).zip(layout.slots) {
                let hit = match &state.remote.results {
                    Remote::Ready(page) if state.source() == ResourceSource::Modrinth => {
                        page.hits.iter().find(|hit| hit.project_id == id)
                    }
                    _ => None,
                };
                let url = hit.and_then(|hit| hit.icon_url.as_deref());
                let bundled = hit
                    .and_then(|hit| project_icon(&hit.slug))
                    .or_else(|| project_icon(id));
                let edge = slot.width.min(slot.height);
                scene = scene.child(
                    placed(slot)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(mark(name, url, bundled, edge, cx)),
                );
            }
        }

        let owner = cx.weak_entity();
        let pet = Button::with_content(
            "market-keeper",
            tr!("摸摸小动物"),
            div().w(px(layout.keeper.width)).h(px(layout.keeper.height)),
        )
        .tile()
        .surface_opacity(0.)
        .variant(ButtonVariant::Ghost)
        .padding(SPACE_S0, SPACE_S0)
        .min_width(SPACE_S0)
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |_, cx| cx.emit(ResourcesEvent::PetKeeper));
        });
        scene.child(placed(layout.keeper).occlude().child(pet))
    }
}
