use super::*;
use bamboo_ui_instances::selection::{Island, Stroke};
use gpui_kit::{AnyElement, ClickEvent, Pixels, Point, TouchPhase, WeakEntity, canvas};
use std::{cell::RefCell, rc::Rc};

/// The parts of the detail page that a card links to.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Section {
    Mods,
    Saves,
}

impl AppShell {
    /// The card face alone owns the hold. Controls layered above it block its hitbox.
    pub(super) fn card_trigger(
        &self,
        item: &Instance,
        face: Button,
        owner: WeakEntity<Self>,
    ) -> AnyElement {
        let id = item.id;
        let list = &self.instance_list;
        let multi = list.multi_select;
        let ready = item.directory.is_some();
        let body = face
            .full_width()
            .track_focus(&list.row_focus[&id])
            .when(multi, |button| {
                button
                    .selected_in_content(list.selected.contains(&id))
                    .state(ButtonState::disabled_if(!ready))
            })
            .on_click({
                let owner = owner.clone();

                move |event, window, cx| {
                    if let ClickEvent::Mouse(click) = event
                        && bamboo_ui_widgets::dragged(
                            click.down.position,
                            click.up.position,
                            bamboo_design::design_system::gesture_tuning(window).touch_slop,
                        )
                    {
                        return;
                    }

                    let _ = owner.update(cx, |view, cx| {
                        // A hold may have committed before GPUI repainted the card.
                        if view.instance_list.multi_select == multi
                            && view.instance_list.stroke.is_none()
                        {
                            view.activate_instance(id, window, cx);
                        }
                    });
                }
            });
        if multi {
            return bamboo_ui_widgets::menu::passive_trigger(body);
        }

        self.instance_actions(item, super::menu::Trigger::Card(body), owner)
    }

    /// The listener belongs to the grid slot, which survives the change from a
    /// normal button to a checkable one. Secondary controls paint above it.
    pub(super) fn selection_sensor(
        id: ItemId,
        grid: Grid,
        cells: Rc<RefCell<Vec<Island>>>,
        owner: WeakEntity<Self>,
    ) -> Div {
        let measured = cells.clone();
        let geometry = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                measured.borrow_mut().push((id, visible));
            },
        )
        .absolute()
        .inset_0();
        div()
            .absolute()
            .inset_0()
            .child(geometry)
            .child(bamboo_ui_widgets::on_hold_drag(
                ("select-instance", id),
                move |phase, at, window, cx| {
                    if phase == TouchPhase::Started {
                        let _ = owner.update(cx, |view, cx| {
                            view.start_selection(id, at, grid, &cells.borrow(), window, cx);
                        });
                        return;
                    }
                    let finish = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
                    if phase != TouchPhase::Cancelled {
                        let _ = owner.update(cx, |view, cx| {
                            let list = &mut view.instance_list;
                            if let Some(stroke) = &mut list.stroke
                                && stroke.origin == id
                                && stroke.sweep(at, &mut list.selected)
                            {
                                cx.notify();
                            }
                        });
                    }
                    if finish {
                        // A native mouse click bubbles after the capture pass.
                        // Retain the stroke until that same release is finished.
                        let owner = owner.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                let list = &mut view.instance_list;
                                if list.stroke.as_ref().is_some_and(|s| s.origin == id) {
                                    list.stroke = None;
                                    cx.notify();
                                }
                            });
                        });
                    }
                },
            ))
    }

    fn start_selection(
        &mut self,
        id: ItemId,
        at: Point<Pixels>,
        grid: Grid,
        cells: &[Island],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Instances
            || self.instance_list.stroke.is_some()
            || self.overlay.is_some()
            || !self
                .library
                .instance(id)
                .is_some_and(|item| item.directory.is_some() && self.instance_list.filter(cx)(item))
        {
            return;
        }

        self.page_focus.focus(window, cx);
        let list = &mut self.instance_list;
        if !list.multi_select {
            list.multi_select = true;
            list.selected.clear();
        }
        list.stroke = Some(Stroke::begin(
            grid,
            list.page_anchor,
            window.viewport_size(),
            cells,
            id,
            at,
            &mut list.selected,
        ));
        cx.notify();
    }

    pub(super) fn open_library_section(
        &mut self,
        id: ItemId,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = if section == Section::Saves {
            DetailTab::Content
        } else {
            DetailTab::Mods
        };
        self.show_detail(id, Route::Instances, tab, window, cx);
        if section == Section::Saves {
            self.set_content_kind(ResourceKind::World, None, window, cx);
        }
    }

    /// Recent sessions read as relative time; anything older than last month shows its date.
    pub(in crate::desktop) fn library_played(played: Option<i64>) -> String {
        use chrono::Datelike as _;

        let Some(date) = played.and_then(chrono::DateTime::from_timestamp_millis) else {
            return tr!("尚未游玩").to_owned();
        };
        let date = date.with_timezone(&chrono::Local);
        let now = chrono::Local::now();
        let days = (now.date_naive() - date.date_naive()).num_days();
        let month = |year: i32, month: u32| year * 12 + month as i32;
        let months = month(now.year(), now.month()) - month(date.year(), date.month());

        match days {
            ..=0 => match (now - date).num_hours() {
                ..=0 => tr!("不到 1 小时前").to_owned(),
                1 => tr!("1 小时前").to_owned(),
                hours => tr_format!("{} 小时前", hours),
            },
            1 => tr!("昨天").to_owned(),
            2..=6 => tr_format!("{} 天前", days),
            7..=13 => tr!("上周").to_owned(),
            _ if months == 1 => tr!("上个月").to_owned(),
            _ => date.format("%Y-%m-%d").to_string(),
        }
    }
}
