use std::{
    collections::HashSet,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, IntoElement, ObjectFit, ParentElement as _, RenderImage, Styled as _,
    StyledImage as _, Window, div, img,
};
use serde::Deserialize;
use url::Url;

use crate::design_system::{
    Button, ButtonVariant, IconName, icon, palette, state_feedback, tokens::*,
};

use super::{
    app_shell::{AppShell, Route},
    assets::decode_render_thumbnail,
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    widgets::{column, empty, instance_mark, instance_meta, loader_tag, muted, row},
};

const NEWS_FEED: &str = "https://launchercontent.mojang.com/v2/news.json";
const MINECRAFT_SITE: &str = "https://www.minecraft.net";

#[derive(Default)]
pub(super) enum News {
    #[default]
    Loading,
    Failed,
    Loaded(Vec<Article>),
}

pub(super) struct Article {
    title: String,
    date: String,
    url: Url,
    image_url: Option<Url>,
    thumbnail: Option<Arc<RenderImage>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewsEntry {
    title: Option<String>,
    date: Option<String>,
    read_more_link: Option<String>,
    news_page_image: Option<NewsImage>,
    #[serde(default)]
    news_type: Vec<String>,
}

#[derive(Deserialize)]
struct NewsImage {
    url: Option<String>,
}

#[derive(Deserialize)]
struct NewsFeed {
    entries: Vec<NewsEntry>,
}

static NEWS_AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .max_idle_connections_per_host(4)
        .build()
        .into()
});

fn news_agent() -> ureq::Agent {
    NEWS_AGENT.clone()
}

fn fetch_news() -> Option<Vec<Article>> {
    let body = news_agent()
        .get(NEWS_FEED)
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    let feed: NewsFeed = serde_json::from_str(&body).ok()?;
    let base = Url::parse(MINECRAFT_SITE).ok()?;
    let image_base = Url::parse(NEWS_FEED).ok()?;
    let mut seen = HashSet::new();
    let mut articles: Vec<_> = feed
        .entries
        .into_iter()
        .filter_map(|entry| {
            if !entry
                .news_type
                .iter()
                .any(|edition| edition == "Java" || edition == "Bedrock")
            {
                return None;
            }
            let title = entry.title?.trim().to_owned();
            let date = entry.date?;
            let mut url = base.join(&entry.read_more_link?).ok()?;
            if title.is_empty()
                || date.len() != 10
                || url.scheme() != "https"
                || !matches!(url.host_str(), Some("www.minecraft.net" | "minecraft.net"))
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return None;
            }
            let pairs: Vec<_> = url
                .query_pairs()
                .into_owned()
                .filter(|(name, _)| name != "OCID")
                .collect();
            url.set_query(None);
            if !pairs.is_empty() {
                url.query_pairs_mut().extend_pairs(pairs);
            }
            let image_url = entry
                .news_page_image
                .and_then(|image| image.url)
                .and_then(|path| image_base.join(&path).ok())
                .filter(|url| {
                    url.scheme() == "https"
                        && url.host_str() == image_base.host_str()
                        && url.username().is_empty()
                        && url.password().is_none()
                });
            seen.insert(url.clone()).then_some(Article {
                title,
                date,
                url,
                image_url,
                thumbnail: None,
            })
        })
        .collect();
    articles.sort_by(|first, second| second.date.cmp(&first.date));
    articles.truncate(HOME_NEWS_LIMIT);
    Some(articles)
}

impl AppShell {
    pub(super) fn load_news(&mut self, cx: &mut Context<Self>) {
        self.news = News::Loading;
        let query = cx.background_executor().spawn(async { fetch_news() });
        cx.spawn(async move |view, cx| {
            let news = query.await.map_or(News::Failed, News::Loaded);
            let _ = view.update(cx, |view, cx| {
                if let News::Loaded(articles) = &news {
                    for article in articles {
                        if let Some(image_url) = article.image_url.clone() {
                            Self::load_news_thumbnail(article.url.clone(), image_url, cx);
                        }
                    }
                }
                view.news = news;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_news_thumbnail(article_url: Url, image_url: Url, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move {
            let bytes = news_agent()
                .get(image_url.as_str())
                .call()
                .ok()?
                .body_mut()
                .with_config()
                .limit(3 * 1024 * 1024)
                .read_to_vec()
                .ok()?;
            decode_render_thumbnail(&bytes, 160, 90)
        });
        cx.spawn(async move |view, cx| {
            let Some(thumbnail) = task.await else { return };
            let _ = view.update(cx, |view, cx| {
                if let News::Loaded(articles) = &mut view.news {
                    if let Some(article) = articles
                        .iter_mut()
                        .find(|article| article.url == article_url)
                    {
                        article.thumbnail = Some(thumbnail);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn home_page(&self, cx: &Context<Self>) -> PageScaffold {
        let mut page = PageScaffold::new("home-page", tr!("继续游玩"), DESKTOP_MAIN_PADDING)
            .actions(
                row()
                    .child(
                        Button::forward_link("home-all-instances", tr!("全部实例")).on_click(
                            cx.listener(|view, _, window, cx| {
                                view.navigate(Route::Instances, window, cx)
                            }),
                        ),
                    )
                    .child(
                        self.new_instance_button("home-new-instance", ButtonVariant::Outline, cx)
                            .track_focus(&self.home_create_focus),
                    ),
            );

        let mut installed = self.library.instances.iter().filter(|instance| {
            instance.directory.is_some()
                && self.library.local_game_versions.contains(&instance.version)
        });
        let surface_opacity = self.appearance.workspace_surface_opacity();
        let mut recent: Vec<_> = installed.clone().take(3).collect();
        let current = installed
            .find(|instance| Some(instance.id) == self.library.home)
            .or_else(|| recent.first().copied());
        if let Some(instance) = current {
            let instance_id = instance.id;
            if !recent.iter().any(|row| row.id == instance.id) {
                recent.pop();
                recent.push(instance);
            }
            page = page
                .body(
                    column()
                        .gap(SPACE_S8)
                        .child(
                            row()
                                .flex_shrink_0()
                                .items_stretch()
                                .gap(SPACE_S4)
                                .children(recent.into_iter().map(|item| {
                                    Self::recent_instance_tile(
                                        item,
                                        instance_id == item.id,
                                        surface_opacity,
                                        cx,
                                    )
                                })),
                        )
                        .child(self.news_panel(cx)),
                )
                .instance_footer(
                    row()
                        .justify_between()
                        .gap(SPACE_S6)
                        .child(state_feedback(
                            self.home_selection_changed,
                            column()
                                .flex_1()
                                .min_w_0()
                                .gap(SPACE_S1)
                                .child(TEXT_H1.apply(div().truncate().child(instance.name.clone())))
                                .child(
                                    row()
                                        .gap(SPACE_S2)
                                        .child(instance_meta(instance, cx))
                                        .child(
                                            TEXT_CAPTION.apply(
                                                self.instance_status(instance, cx).truncate(),
                                            ),
                                        ),
                                ),
                        ))
                        .child(
                            row()
                                .flex_shrink_0()
                                .gap(SPACE_S2)
                                .child(
                                    Button::new("home-instance-detail", tr!("查看详情"))
                                        .footer_action()
                                        .track_focus(&self.home_details_focus)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.open_detail(instance_id, window, cx)
                                        })),
                                )
                                .child(self.launch_button("home-launch", instance_id, cx)),
                        ),
                );
        } else {
            page = page.body(
                column()
                    .gap(SPACE_S8)
                    .child(empty(tr!("还没有可继续游玩的实例。"), cx))
                    .child(self.news_panel(cx)),
            );
        }
        page
    }

    fn recent_instance_tile(
        instance: &Instance,
        selected: bool,
        surface_opacity: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let id = instance.id;
        let marker = if selected {
            IconName::Check
        } else {
            IconName::ChevronRight
        };
        let content = column()
            .w_full()
            .gap(SPACE_S4)
            .py(SPACE_S2)
            .child(
                row()
                    .items_start()
                    .justify_between()
                    .child(instance_mark(instance, true, SPACE_S6 + SPACE_S4, cx))
                    .child(
                        div()
                            .text_color(if selected {
                                colors.on_selected
                            } else {
                                colors.text_muted
                            })
                            .child(icon(marker)),
                    ),
            )
            .child(
                column()
                    .gap(SPACE_S1)
                    .child(
                        TEXT_H3.apply(div().text_color(colors.text).child(instance.name.clone())),
                    )
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .child(
                                TEXT_CAPTION.apply(
                                    div()
                                        .text_color(if selected {
                                            colors.on_selected
                                        } else {
                                            colors.text_muted
                                        })
                                        .child(instance.version.clone()),
                                ),
                            )
                            .child(loader_tag(instance.loader, cx)),
                    ),
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                Button::with_content(("home-instance", id), instance.name.clone(), content)
                    .tile()
                    .full_width()
                    .fill_height(HOME_RECENT_TILE_MIN_HEIGHT)
                    .variant(ButtonVariant::Secondary)
                    .surface_opacity(surface_opacity)
                    .selected(selected)
                    .on_click(cx.listener(move |view, _, _, cx| view.select_home_instance(id, cx))),
            )
            .children(selected.then(|| {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(STROKE_SELECTION)
                    .bg(colors.accent)
            }))
    }

    pub(super) fn select_home_instance(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.library.home == Some(id) {
            return;
        }
        let Some(instance) = self.library.instance(id) else {
            return;
        };
        match super::store::save_home_instance(instance) {
            Ok(()) => {
                self.library.home = Some(id);
                self.home_selection_changed = (self.route == Route::Home).then(Instant::now);
                self.notify_success(tr!("已设为首页实例"), cx);
            }
            Err(error) => {
                self.notify_error(tr_format!("保存首页实例失败：{error:#}", error = error), cx)
            }
        }
    }

    fn news_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let heading = row()
            .justify_between()
            .border_b(STROKE_DIVIDER)
            .border_color(colors.border)
            .pb(SPACE_S1)
            .child(TEXT_H2.apply(div().child(tr!("Minecraft 新闻"))))
            .child(
                Button::forward_link("more-news", tr!("更多新闻")).on_click(|_, _, cx| {
                    cx.open_url(match crate::i18n::Locale::current() {
                        crate::i18n::Locale::Chinese => {
                            "https://www.minecraft.net/zh-hans/articles"
                        }
                        crate::i18n::Locale::English => "https://www.minecraft.net/en-us/articles",
                    })
                }),
            );
        let body = match &self.news {
            News::Loading => empty(tr!("正在获取官方新闻…"), cx).into_any_element(),
            News::Failed => row()
                .child(muted(tr!("暂时无法获取 Minecraft 新闻。"), cx))
                .child(
                    Button::new("retry-news", tr!("重试"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|view, _, _, cx| view.load_news(cx))),
                )
                .into_any_element(),
            News::Loaded(articles) if articles.is_empty() => {
                empty(tr!("暂无 Minecraft 新闻。"), cx).into_any_element()
            }
            News::Loaded(articles) => div()
                .children(articles.iter().map(|article| {
                    let url = article.url.to_string();
                    let content = row()
                        .w_full()
                        .py(SPACE_S1)
                        .children(article.thumbnail.as_ref().map(|image| {
                            img(image.clone())
                                .w(SPACE_S8 + SPACE_S8)
                                .h(BUTTON_MEDIUM)
                                .flex_shrink_0()
                                .object_fit(ObjectFit::Cover)
                        }))
                        .child(div().flex_1().min_w_0().child(article.title.clone()))
                        .child(TEXT_CAPTION.apply(muted(article.date.clone(), cx)))
                        .child(icon(IconName::ChevronRight));
                    div()
                        .border_b(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .child(
                            Button::with_content(url.clone(), article.title.clone(), content)
                                .tile()
                                .full_width()
                                .variant(ButtonVariant::Ghost)
                                .on_click(move |_, _, cx: &mut App| cx.open_url(&url)),
                        )
                }))
                .into_any_element(),
        };
        column().child(heading).child(body)
    }

    pub(super) fn new_instance_button(
        &self,
        id: &'static str,
        variant: ButtonVariant,
        cx: &Context<Self>,
    ) -> Button {
        Button::labeled_icon(id, tr!("新建实例"), IconName::Plus)
            .tile()
            .variant(variant)
            .on_click(cx.listener(|view, _, window: &mut Window, cx| view.open_create(window, cx)))
    }
}
