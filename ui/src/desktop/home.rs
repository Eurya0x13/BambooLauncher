use std::{
    collections::HashSet,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, IntoElement, ObjectFit, ParentElement as _, RenderImage, Styled as _,
    StyledImage as _, Window, div, img, relative,
};
use serde::Deserialize;
use url::Url;

use crate::design_system::{
    Button, ButtonVariant, IconName, icon, palette, state_feedback, tokens::*,
};

use super::{
    app_shell::{AppShell, Route},
    assets::decode_render_thumbnail,
    catalog::loader_icon,
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    widgets::{column, empty, instance_mark, loader_tag, muted, picture, row},
};

const NEWS_FEED: &str = "https://launchercontent.mojang.com/v2/news.json";
const MINECRAFT_SITE: &str = "https://www.minecraft.net";

fn active_tile_press(
    press: Option<(ItemId, Instant)>,
    id: ItemId,
    now: Instant,
) -> Option<Duration> {
    press
        .filter(|(pressed, _)| *pressed == id)
        .map(|(_, started)| now.saturating_duration_since(started))
        .filter(|elapsed| *elapsed < MOTION_PAGE)
}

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
            decode_render_thumbnail(&bytes, 480, 270)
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

    pub(super) fn home_page(
        &self,
        window: &Window,
        width: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let width = width - DESKTOP_MAIN_PADDING * 2.;
        let mut page = PageScaffold::new("home-page", tr!("继续游玩"), DESKTOP_MAIN_PADDING)
            .section_number("01")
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

        let mut recent: Vec<_> = installed.clone().take(3).collect();
        let current = installed
            .find(|instance| Some(instance.id) == self.library.home)
            .or_else(|| recent.first().copied());

        if let Some(instance) = current {
            let instance_id = instance.id;
            let press = active_tile_press(self.home_tile_pressed, instance_id, Instant::now())
                .filter(|_| !cx.reduce_motion())
                .map(|elapsed| {
                    window.request_animation_frame();
                    elapsed.as_secs_f32() / MOTION_PAGE.as_secs_f32()
                })
                .unwrap_or(1.);

            if !recent.iter().any(|row| row.id == instance.id) {
                recent.pop();
                recent.push(instance);
            }

            let stacked = width < gpui_kit::px(640.);
            let summary = column()
                .flex_1()
                .min_w_0()
                .items_start()
                .child(state_feedback(
                    self.home_selection_changed,
                    column()
                        .w_full()
                        .items_start()
                        .child(
                            TEXT_H1
                                .apply(div().w_full().truncate().child(instance.name.clone()))
                                .text_size(ui_length(if stacked {
                                    SPACE_S8
                                } else {
                                    SPACE_S8 + SPACE_S4
                                }))
                                .line_height(ui_length(if stacked {
                                    SPACE_S8 + SPACE_S2
                                } else {
                                    SPACE_S8 + SPACE_S6
                                })),
                        )
                        .child(
                            row()
                                .flex_wrap()
                                .gap(SPACE_S2)
                                .child(muted(format!("Minecraft {}", instance.version), cx))
                                .child(
                                    row()
                                        .flex_shrink_0()
                                        .gap(SPACE_S1)
                                        .child(muted("-", cx))
                                        .children(
                                            loader_icon(instance.loader)
                                                .map(|path| picture(path, SPACE_S3)),
                                        )
                                        .child(muted(instance.loader.label(), cx)),
                                )
                                .child(self.instance_status(instance, cx)),
                        ),
                ))
                .child(
                    row()
                        .flex_wrap()
                        .child(
                            self.launch_button("home-launch", instance_id, cx)
                                .min_width(gpui_kit::px(134.))
                                .padding(SPACE_S4, SPACE_S3),
                        )
                        .child(
                            Button::new("home-instance-detail", tr!("查看详情"))
                                .footer_action()
                                .min_width(gpui_kit::px(110.))
                                .padding(SPACE_S4, SPACE_S3)
                                .track_focus(&self.home_details_focus)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_detail(instance_id, window, cx)
                                })),
                        ),
                );
            let divider = self.appearance.workspace_divider(cx);
            let list = column()
                .w(if stacked {
                    relative(1.)
                } else {
                    relative(0.52)
                })
                .gap_0()
                .border_t(STROKE_DIVIDER)
                .border_color(divider)
                .children(recent.into_iter().map(|item| {
                    div().border_b(STROKE_DIVIDER).border_color(divider).child(
                        self.recent_instance_tile(
                            item,
                            instance_id == item.id,
                            if item.id == instance_id { press } else { 1. },
                            cx,
                        ),
                    )
                }));

            let top = if stacked {
                column().child(summary.flex_none()).child(list)
            } else {
                row().items_start().gap(SPACE_S6).child(summary).child(list)
            };

            page = page.body(
                column()
                    .gap(SPACE_S6)
                    .child(top.flex_shrink_0())
                    .child(self.news_panel(width, cx)),
            );
        } else {
            page = page.body(
                column()
                    .gap(SPACE_S8)
                    .child(empty(tr!("还没有可继续游玩的实例。"), cx))
                    .child(self.news_panel(width, cx)),
            );
        }

        page
    }

    fn recent_instance_tile(
        &self,
        instance: &Instance,
        selected: bool,
        press: f32,

        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let id = instance.id;

        // The icon moves inside its slot. Text and the button hit area stay fixed.
        let lift = 16. * press * press * (1. - press) * (1. - press);
        let reveal = 1. - (1. - press).powi(3);

        let marker = if selected {
            IconName::Check
        } else {
            IconName::ChevronRight
        };

        let content = row()
            .w_full()
            .gap(SPACE_S2)
            .child(
                div()
                    .flex_shrink_0()
                    .relative()
                    .top(-SPACE_S2 * lift)
                    .child(instance_mark(instance, true, SPACE_S8, cx)),
            )
            .child(
                TEXT_H3.apply(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(instance.name.clone()),
                ),
            )
            .child(TEXT_CAPTION.apply(muted(instance.version.clone(), cx)))
            .child(loader_tag(instance.loader, false, cx))
            .child(
                div()
                    .text_color(if selected {
                        colors.accent
                    } else {
                        colors.text_muted
                    })
                    .opacity(0.4 + 0.6 * reveal)
                    .child(icon(marker)),
            );

        div().flex().flex_col().min_w_0().child(
            self.instance_menu(
                instance,
                Button::with_content(("home-instance", id), instance.name.clone(), content)
                    .tile()
                    .full_width()
                    .fill_height(HOME_RECENT_TILE_MIN_HEIGHT)
                    .variant(ButtonVariant::Ghost)
                    .selected_in_content(selected)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let now = Instant::now();
                        if active_tile_press(view.home_tile_pressed, id, now).is_some() {
                            return;
                        }

                        view.home_tile_pressed = Some((id, now));

                        if selected {
                            cx.notify();
                        } else {
                            view.select_home_instance(id, cx);
                        }
                    })),
                cx.weak_entity(),
            ),
        )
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

    fn news_panel(&self, width: gpui_kit::Pixels, cx: &Context<Self>) -> impl IntoElement {
        let divider = self.appearance.workspace_divider(cx);
        let count = if width < gpui_kit::px(640.) { 2 } else { 4 };

        let card = (width - SPACE_S4 * ((count - 1) as f32)) / (count as f32);
        let heading = row()
            .justify_between()
            .border_t(STROKE_DIVIDER)
            .border_color(divider)
            .pt(SPACE_S6)
            .child(
                row()
                    .child(TEXT_H1.apply(div().text_color(palette(cx).accent).child("02")))
                    .child(TEXT_H1.apply(div().child(tr!("Minecraft 新闻")))),
            )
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
            News::Loaded(articles) => row()
                .items_start()
                .flex_wrap()
                .gap(SPACE_S4)
                .children(articles.iter().map(|article| {
                    let url = article.url.to_string();
                    let content = column()
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .h(card * 0.5625)
                                .bg(palette(cx).surface_hover)
                                .children(article.thumbnail.as_ref().map(|image| {
                                    img(image.clone()).size_full().object_fit(ObjectFit::Cover)
                                })),
                        )
                        .child(
                            TEXT_CAPTION.apply(
                                div()
                                    .text_color(palette(cx).accent)
                                    .child(article.date.clone()),
                            ),
                        )
                        .child(
                            TEXT_H3.apply(
                                div()
                                    .w_full()
                                    .whitespace_normal()
                                    .child(article.title.clone()),
                            ),
                        );

                    div().w(card).child(
                        Button::with_content(url.clone(), article.title.clone(), content)
                            .tile()
                            .padding(gpui_kit::px(0.), gpui_kit::px(0.))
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

#[cfg(test)]
#[path = "../../../test/ui/desktop/home.rs"]
mod tests;
