//! Interactive controls using only local sample data.
use super::*;
use bamboo_ui_widgets::{
    index_bar::{IndexBar, indexed_row},
    lightbox::Lightbox,
    privacy::Privacy,
    suggestion::{Suggestion, SuggestionField},
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
use std::rc::Rc;

const PLACES: [&str; 26] = [
    "Alder",
    "Birch",
    "Cedar",
    "Dune",
    "Elm",
    "Forest",
    "Grove",
    "Hill",
    "Island",
    "Jungle",
    "Kelp",
    "Lake",
    "Meadow",
    "North",
    "Ocean",
    "Pine",
    "Quartz",
    "River",
    "Spruce",
    "Tundra",
    "Underwood",
    "Valley",
    "Willow",
    "Xanadu",
    "Yew",
    "Zenith",
];

pub(super) struct Interactions {
    pub visible: bool,
    pub index: IndexBar,
    current: usize,
    list: ScrollHandle,
    address: Entity<InputState>,
    focus: FocusHandle,
    servers: Rc<[Suggestion]>,
    holds: usize,
    preview: Arc<RenderImage>,
}

impl Interactions {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Gallery>) -> Self {
        let pixels =
            image::load_from_memory(include_bytes!("../../assets/desktop/bamboo-light.png"))
                .expect("bundled launcher image")
                .into_rgba8();
        let servers = [
            ("竹林生存", "survival.example.org"),
            ("竹林创造", "creative.example.org:25566"),
            ("山顶小屋", "hill.example.org"),
            ("海岛探险", "island.example.org"),
            ("河畔村庄", "river.example.org"),
            ("北方森林", "forest.example.org"),
        ];
        Self {
            visible: false,
            index: IndexBar::new(('A'..='Z').map(|ch| ch.to_string().into())),
            current: 0,
            list: ScrollHandle::new(),
            address: cx.new(|cx| InputState::new(window, cx).placeholder("输入名称或地址")),
            focus: cx.focus_handle(),
            servers: servers
                .map(|(name, value)| Suggestion::new(name, value))
                .into(),
            holds: 0,
            preview: bamboo_ui_wallpaper::render(&pixels, 0),
        }
    }

    fn select(&mut self, index: usize) {
        self.current = index;
        self.list.scroll_to_top_of_item(index);
    }
}

impl Gallery {
    pub(super) fn suggestions(&self, cx: &Context<Self>) -> Div {
        let demo = &self.interactions;
        self.section(IconName::Server, "地址补全", cx)
            .track_focus(&demo.focus)
            .child(
                SuggestionField::new(
                    "sample-address",
                    "直连服务器",
                    &demo.address,
                    demo.servers.clone(),
                    &demo.focus,
                )
                .track_scroll(&self.scroll),
            )
    }

    pub(super) fn hold_demo(&self, cx: &Context<Self>) -> Div {
        let owner = cx.weak_entity();
        let button = HoldButton::new("sample-hold", "长按确认").on_confirm(move |_, cx| {
            let _ = owner.update(cx, |view, cx| {
                view.interactions.holds += 1;
                cx.notify();
            });
        });
        self.section(IconName::Clock, "长按操作", cx)
            .child(
                row()
                    .flex_wrap()
                    .child(button)
                    .child(HoldButton::new("sample-disabled", "已禁用").disabled(true)),
            )
            .child(muted(format!("已确认 {} 次", self.interactions.holds), cx))
    }

    pub(super) fn preview_demo(&self, cx: &Context<Self>) -> Div {
        self.section(IconName::Eye, "隐私与图片预览", cx)
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child("示例代码")
                    .child(Privacy::new("sample-privacy", "BAMBOO-1234")),
            )
            .child(
                row()
                    .justify_between()
                    .child("启动器图标")
                    .child(Lightbox::new(
                        "sample-lightbox",
                        self.interactions.preview.clone(),
                        "预览示例",
                    )),
            )
    }

    pub(super) fn index_demo(&self, window: &Window, cx: &Context<Self>) -> Div {
        let demo = &self.interactions;
        let current = demo.index.preview().unwrap_or(demo.current);
        let list = column()
            .id("sample-places")
            .gap_0()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&demo.list)
            .children(PLACES.iter().enumerate().map(|(i, &place)| {
                div().flex_none().child(
                    Button::new(("sample-place", i), place)
                        .variant(ButtonVariant::Ghost)
                        .selected_row(current == i)
                        .full_width()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.interactions.current = i;
                            cx.notify();
                        })),
                )
            }));
        let bar = demo.index.view(
            "sample-index",
            "地点索引",
            demo.current,
            cx.listener(|view, index: &usize, _, cx| {
                view.interactions.select(*index);
                cx.notify();
            }),
            window,
        );
        self.section(IconName::List, "字母索引", cx)
            .min_w_0()
            .child(TEXT_SETTINGS_BODY.label(div(), PLACES[current]))
            .child(
                div()
                    .h(ui_length(METRIC_SETTINGS_ROW * 6.))
                    .flex_none()
                    .child(indexed_row(elastic_scroll(&demo.list, list), Some(bar), cx)),
            )
    }
}
