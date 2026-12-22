//! Helix Sources in the launcher: the community's download sources A-Z,
//! their collections and reviews, with copy and one-click install. A local
//! snapshot is refreshed once a day.

use std::time::Instant;

use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollWheelEvent, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::*, px,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};
use hydra_core::hydra_library::{self as library, Cache, Review, Reviews, Source};
use hydra_core::yamata_sources::{self, Source as YamataSource};

use crate::app::{self, tr, tr_count, tr_with};
use crate::components::text_field::{FieldTheme, text_field, text_state};
use crate::components::{ButtonTheme, ScrollArea, button, toast};
use crate::shell;
use crate::theme::{self, hex, white};
use crate::ui_thread;

const COLLECTIONS: [(&str, &str); 7] = [
    ("all", "hydra_library.all"),
    ("trusted", "hydra_library.trusted"),
    ("safe", "hydra_library.safe"),
    ("risky", "hydra_library.risky"),
    ("classics", "hydra_library.classics"),
    ("software", "hydra_library.software"),
    ("nsfw", "hydra_library.nsfw"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Provider {
    Hydra,
    Yamata,
}

pub struct HydraLibraryPage {
    cache: Cache,
    collection: &'static str,
    provider: Provider,
    search: Entity<EditableTextState>,
    selected: Option<Source>,
    reviews: Option<Reviews>,
    loading: bool,
    syncing: bool,
    yamata: Vec<YamataSource>,
    yamata_loading: bool,
    yamata_error: Option<String>,
    yamata_busy: Option<String>,
    busy_add: Option<i64>,
    adding_all: bool,
    copied: Option<i64>,
    error: Option<String>,
    scroll: ScrollArea,
    _sub: Subscription,
}

impl gpui::EventEmitter<crate::nav::NavEvent> for HydraLibraryPage {}

fn status_text(status: &str) -> String {
    let key = format!("hydra_library.{}", library::status_label(status));
    let value = tr(&key);
    let bare = key.split_once('.').map(|(_, k)| k).unwrap_or(&key);
    if value == bare {
        status.to_string()
    } else {
        value.to_string()
    }
}

impl HydraLibraryPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let search = text_state(cx);
        let sub = cx.subscribe(&search, |page: &mut Self, _, _: &TextChanged, cx| {
            page.error = None;
            cx.notify();
        });
        let mut page = HydraLibraryPage {
            cache: Cache::default(),
            collection: "all",
            provider: Provider::Hydra,
            search,
            selected: None,
            reviews: None,
            loading: true,
            syncing: false,
            yamata: Vec::new(),
            yamata_loading: false,
            yamata_error: None,
            yamata_busy: None,
            busy_add: None,
            adding_all: false,
            copied: None,
            error: None,
            scroll: ScrollArea::new(),
            _sub: sub,
        };
        page.load(cx);
        page.load_yamata(cx);
        page
    }

    pub fn on_enter(&mut self, cx: &mut Context<Self>) {
        self.scroll.reset();
        self.load(cx);
        if self.yamata.is_empty() && !self.yamata_loading {
            self.load_yamata(cx);
        }
    }

    fn load_yamata(&mut self, cx: &mut Context<Self>) {
        self.yamata_loading = true;
        self.yamata_error = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "yamata-sources",
            yamata_sources::fetch_index,
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.yamata_loading = false;
                    match result {
                        Ok(sources) => page.yamata = sources,
                        Err(error) => page.yamata_error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn add_all_yamata(&mut self, cx: &mut Context<Self>) {
        if self.yamata_busy.is_some() || self.yamata.is_empty() {
            return;
        }
        let urls: Vec<String> = self
            .yamata
            .iter()
            .map(|source| source.url.clone())
            .collect();
        self.yamata_busy = Some("all".into());
        let db = app::db();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "yamata-source-add-all",
            move || {
                let mut added = 0usize;
                let mut failed = 0usize;
                for url in urls {
                    match hydra_core::local_sources::add_feed(&db, &url) {
                        Ok(_) => added += 1,
                        Err(error) => {
                            failed += 1;
                            log::warn!("Yamata source {url}: {error}");
                        }
                    }
                }
                (added, failed)
            },
            move |(added, failed), cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.yamata_busy = None;
                    if added > 0 {
                        toast::success(
                            tr_count("hydra_library.yamata_added_many", added as f64, &[]),
                            cx,
                        );
                    }
                    if failed > 0 {
                        toast::error(
                            tr_count("hydra_library.yamata_add_failed", failed as f64, &[]),
                            cx,
                        );
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn add_yamata(&mut self, source: &YamataSource, cx: &mut Context<Self>) {
        if self.yamata_busy.is_some() {
            return;
        }
        let url = source.url.clone();
        self.yamata_busy = Some(url.clone());
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "yamata-source-add",
            move || hydra_core::local_sources::add_feed(&app::db(), &url),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.yamata_busy = None;
                    match result {
                        Ok(_) => toast::success(tr("hydra_library.yamata_added"), cx),
                        Err(error) => {
                            page.error = Some(
                                tr_with(
                                    "hydra_library.install_failed",
                                    &[("error", hydra_i18n::Arg::from(error))],
                                )
                                .to_string(),
                            )
                        }
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    pub fn close(&mut self) {}

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        if let Some(cache) = library::cached(&app::db()) {
            self.cache = cache;
        }
        self.syncing = true;
        let db = app::db();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "hydra-library-sync",
            move || library::ensure_daily(&db),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.loading = false;
                    page.syncing = false;
                    match result {
                        Ok(cache) => page.cache = cache,
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn query(&self, cx: &Context<Self>) -> String {
        self.search.read(cx).as_str().trim().to_lowercase()
    }

    fn matches(&self, source: &Source, cx: &Context<Self>) -> bool {
        let query = self.query(cx);
        if !query.is_empty()
            && !source.title.to_lowercase().contains(&query)
            && !source.description.to_lowercase().contains(&query)
        {
            return false;
        }
        self.collection == "all"
            || source
                .status
                .iter()
                .any(|status| library::status_label(status) == self.collection)
    }

    fn filtered(&self, cx: &Context<Self>) -> Vec<Source> {
        self.cache
            .sources
            .iter()
            .filter(|source| self.matches(source, cx))
            .cloned()
            .collect()
    }

    fn select(&mut self, source: Source, cx: &mut Context<Self>) {
        self.selected = Some(source.clone());
        self.reviews = None;
        let title = source.title.clone();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "hydra-library-reviews",
            move || library::fetch_reviews(&title, 1),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    match result {
                        Ok(reviews) => page.reviews = Some(reviews),
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn copy(&mut self, source: &Source, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(source.url.clone()));
        self.copied = Some(source.id);
        toast::success(tr("hydra_library.copied"), cx);
        cx.notify();
    }

    fn add_all_hydra(&mut self, cx: &mut Context<Self>) {
        if self.adding_all || self.busy_add.is_some() {
            return;
        }
        let urls: Vec<String> = self
            .filtered(cx)
            .into_iter()
            .map(|source| source.url)
            .filter(|url| !url.trim().is_empty())
            .collect();
        if urls.is_empty() {
            return;
        }
        self.adding_all = true;
        let db = app::db();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "hydra-library-add-all",
            move || {
                let mut added = 0usize;
                let mut failed = 0usize;
                for url in urls {
                    match hydra_core::local_sources::add_source(&db, &url) {
                        Ok(_) => added += 1,
                        Err(error) => {
                            failed += 1;
                            log::warn!("Hydra source {url}: {error}");
                        }
                    }
                }
                (added, failed)
            },
            move |(added, failed), cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.adding_all = false;
                    if added > 0 {
                        toast::success(tr_count("hydra_library.added_many", added as f64, &[]), cx);
                    }
                    if failed > 0 {
                        toast::error(tr_count("hydra_library.add_failed", failed as f64, &[]), cx);
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn add(&mut self, source: &Source, cx: &mut Context<Self>) {
        if self.busy_add.is_some() {
            return;
        }
        self.busy_add = Some(source.id);
        let url = source.url.clone();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "hydra-library-add",
            move || hydra_core::local_sources::add_source(&app::db(), &url).map(|_| ()),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.busy_add = None;
                    match result {
                        Ok(_) => toast::success(tr("hydra_library.added"), cx),
                        Err(error) => {
                            page.error = Some(
                                tr_with(
                                    "hydra_library.install_failed",
                                    &[("error", hydra_i18n::Arg::from(error))],
                                )
                                .to_string(),
                            )
                        }
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn badge(&self, source: &Source) -> Option<AnyElement> {
        self.cache.new_ids.contains(&source.id).then(|| {
            div()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(4.))
                .bg(white(0.12))
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(hex(theme::BODY))
                .child("NEW")
                .into_any_element()
        })
    }

    fn row(&self, index: usize, source: &Source, cx: &mut Context<Self>) -> AnyElement {
        let id = source.id;
        let open = source.clone();
        let statuses = source
            .status
            .iter()
            .map(|status| status_text(status))
            .collect::<Vec<_>>()
            .join(" · ");
        let games = tr_count("hydra_library.games", source.games_count as f64, &[]);
        let rating = if source.rating.total > 0 {
            format!("{:.2} / 5", source.rating.avg)
        } else {
            String::new()
        };
        div()
            .id(SharedString::from(format!("hydra-library-source-{id}")))
            .w_full()
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(white(0.08))
            .bg(white(0.03))
            .hover(|style| style.bg(white(0.05)))
            .cursor_pointer()
            .on_click(cx.listener(move |page: &mut Self, _, _, cx| page.select(open.clone(), cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(42.))
                            .text_size(px(11.))
                            .text_color(hex(theme::MUTED))
                            .child(format!("#{}", index + 1)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(hex(theme::BODY))
                                            .child(source.title.clone()),
                                    )
                                    .children(self.badge(source)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(hex(theme::MUTED))
                                    .child(format!(
                                        "{games} · {statuses}{}",
                                        if rating.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" · {rating}")
                                        }
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(hex(theme::BODY))
                                    .child(source.description.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .gap(px(6.))
                            .child(
                                button(
                                    SharedString::from(format!("hydra-copy-{id}")),
                                    ButtonTheme::Outline,
                                )
                                .small(true)
                                .label(if self.copied == Some(id) {
                                    tr("hydra_library.copied")
                                } else {
                                    tr("hydra_library.copy_url")
                                })
                                .on_click(cx.listener({
                                    let source = source.clone();
                                    move |page: &mut Self, _, _, cx| {
                                        cx.stop_propagation();
                                        page.copy(&source, cx)
                                    }
                                })),
                            )
                            .child(
                                button(
                                    SharedString::from(format!("hydra-add-{id}")),
                                    ButtonTheme::Primary,
                                )
                                .small(true)
                                .disabled(self.busy_add.is_some())
                                .label(if self.busy_add == Some(id) {
                                    tr("hydra_library.adding")
                                } else {
                                    tr("hydra_library.add")
                                })
                                .on_click(cx.listener({
                                    let source = source.clone();
                                    move |page: &mut Self, _, _, cx| {
                                        cx.stop_propagation();
                                        page.add(&source, cx)
                                    }
                                })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn row_yamata(
        &self,
        index: usize,
        source: &YamataSource,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let url = source.url.clone();
        let busy = self.yamata_busy.as_deref() == Some(url.as_str());
        let title = if source.title.trim().is_empty() {
            url.clone()
        } else {
            source.title.clone()
        };
        let tags = source.tags.join(" · ");
        let description = source.description.clone();
        let add_source = source.clone();
        div()
            .id(SharedString::from(format!("yamata-source-{index}")))
            .w_full()
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(white(0.08))
            .bg(white(0.03))
            .hover(|style| style.bg(white(0.05)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(42.))
                            .text_size(px(11.))
                            .text_color(hex(theme::MUTED))
                            .child(format!("#{}", index + 1)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hex(theme::BODY))
                                    .child(title),
                            )
                            .when(!tags.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(hex(theme::MUTED))
                                        .child(tags),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(hex(theme::BODY))
                                    .child(description),
                            ),
                    )
                    .child(
                        div().flex_none().child(
                            button(
                                SharedString::from(format!("yamata-add-{index}")),
                                ButtonTheme::Primary,
                            )
                            .small(true)
                            .disabled(self.yamata_busy.is_some())
                            .label(if busy {
                                tr("hydra_library.adding")
                            } else {
                                tr("hydra_library.add")
                            })
                            .on_click(cx.listener(
                                move |page: &mut Self, _, _, cx| {
                                    cx.stop_propagation();
                                    page.add_yamata(&add_source, cx)
                                },
                            )),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn yamata_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.query(cx);
        let filtered: Vec<&YamataSource> = self
            .yamata
            .iter()
            .filter(|source| {
                query.is_empty()
                    || source.title.to_lowercase().contains(&query)
                    || source.description.to_lowercase().contains(&query)
            })
            .collect();
        let body: AnyElement = if self.yamata_loading && self.yamata.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("hydra_library.loading"))
                .into_any_element()
        } else if let Some(error) = &self.yamata_error {
            div()
                .py(px(40.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr_with(
                    "hydra_library.yamata_failed",
                    &[("error", hydra_i18n::Arg::from(error.clone()))],
                ))
                .into_any_element()
        } else if filtered.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("hydra_library.yamata_empty"))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(
                    filtered
                        .iter()
                        .enumerate()
                        .map(|(index, source)| self.row_yamata(index, source, cx))
                        .collect::<Vec<_>>(),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hex(theme::BODY))
                            .child(tr("hydra_library.provider_yamata")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(theme::MUTED))
                            .child(format!(
                                "{} · {}",
                                filtered.len(),
                                tr("hydra_library.title")
                            )),
                    )
                    .child(div().flex_1())
                    .child(
                        button("yamata-add-all", ButtonTheme::Outline)
                            .small(true)
                            .disabled(self.yamata_busy.is_some() || self.yamata.is_empty())
                            .label(tr("hydra_library.yamata_add_all"))
                            .on_click(
                                cx.listener(|page: &mut Self, _, _, cx| page.add_all_yamata(cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(hex(theme::MUTED))
                    .child(tr("hydra_library.yamata_description")),
            )
            .child(body)
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let filtered = self.filtered(cx);
        let provider_tabs = [
            (Provider::Hydra, "hydra_library.provider_hydra"),
            (Provider::Yamata, "hydra_library.provider_yamata"),
        ]
        .into_iter()
        .map(|(id, key)| {
            let active = self.provider == id;
            div()
                .id(SharedString::from(format!(
                    "hydra-provider-{}",
                    match id {
                        Provider::Hydra => "hydra",
                        Provider::Yamata => "yamata",
                    }
                )))
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if active {
                    hex(theme::BODY)
                } else {
                    hex(theme::MUTED)
                })
                .bg(if active { white(0.08) } else { white(0.0) })
                .hover(|style| style.bg(white(0.06)))
                .on_click(cx.listener(move |page: &mut Self, _, _, cx| {
                    page.provider = id;
                    page.selected = None;
                    page.error = None;
                    cx.notify();
                }))
                .child(tr(key))
                .into_any_element()
        });
        let tabs = COLLECTIONS.iter().map(|(id, key)| {
            let id = *id;
            let active = self.collection == id;
            div()
                .id(SharedString::from(format!("hydra-collection-{id}")))
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if active {
                    hex(theme::BODY)
                } else {
                    hex(theme::MUTED)
                })
                .bg(if active { white(0.08) } else { white(0.0) })
                .hover(|style| style.bg(white(0.06)))
                .on_click(cx.listener(move |page: &mut Self, _, _, cx| {
                    page.collection = id;
                    cx.notify();
                }))
                .child(tr(key))
                .into_any_element()
        });
        let site = if self.provider == Provider::Yamata {
            "https://yamata-launcher.gregoryc.dev/"
        } else {
            library::WEBSITE
        };
        let header = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(text_field(
                        "hydra-library-search",
                        &self.search,
                        tr("hydra_library.search"),
                        FieldTheme::Dark,
                    )))
                    .child(
                        button("hydra-library-refresh", ButtonTheme::Outline)
                            .disabled(self.syncing || self.yamata_loading)
                            .label(if self.syncing || self.yamata_loading {
                                tr("hydra_library.loading")
                            } else {
                                tr("hydra_library.refresh")
                            })
                            .on_click(cx.listener(
                                |page: &mut Self, _, _, cx| match page.provider {
                                    Provider::Hydra => page.load(cx),
                                    Provider::Yamata => page.load_yamata(cx),
                                },
                            )),
                    )
                    .when(self.provider == Provider::Hydra, |d| {
                        d.child(
                            button("hydra-library-add-all", ButtonTheme::Primary)
                                .disabled(self.adding_all || self.busy_add.is_some())
                                .label(if self.adding_all {
                                    tr("hydra_library.adding")
                                } else {
                                    tr("hydra_library.add_all")
                                })
                                .on_click(
                                    cx.listener(|page: &mut Self, _, _, cx| page.add_all_hydra(cx)),
                                ),
                        )
                    })
                    .child(
                        button("hydra-library-site", ButtonTheme::Outline)
                            .label(tr("hydra_library.open_website"))
                            .on_click(move |_, _, _| {
                                crate::services::checkout::open_external(site)
                            }),
                    ),
            )
            .child(div().flex().flex_wrap().gap(px(6.)).children(provider_tabs))
            .when(self.provider == Provider::Hydra, |d| {
                d.child(div().flex().flex_wrap().gap(px(6.)).children(tabs))
            });
        if self.provider == Provider::Yamata {
            return div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(header)
                .child(self.yamata_list(cx))
                .into_any_element();
        }
        let body: AnyElement = if self.loading && self.cache.sources.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("hydra_library.loading"))
                .into_any_element()
        } else if filtered.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("hydra_library.empty"))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(
                    filtered
                        .iter()
                        .enumerate()
                        .map(|(index, source)| self.row(index, source, cx))
                        .collect::<Vec<_>>(),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(header)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(white(0.08))
                    .bg(white(0.03))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hex(theme::BODY))
                                    .child(tr("hydra_library.own_site_title")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(hex(theme::MUTED))
                                    .child(tr("hydra_library.own_site_body")),
                            ),
                    )
                    .child(
                        button("hydra-library-own-site", ButtonTheme::Outline)
                            .small(true)
                            .label(tr("hydra_library.own_site_action"))
                            .on_click(|_, _, cx| {
                                shell::navigate("/settings?tab=download_sources", cx);
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hex(theme::BODY))
                            .child(tr("hydra_library.sort_az")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(theme::MUTED))
                            .child(format!(
                                "{} · {}",
                                filtered.len(),
                                tr("hydra_library.title")
                            )),
                    ),
            )
            .child(body)
            .into_any_element()
    }

    fn review_row(&self, review: &Review) -> AnyElement {
        div()
            .p(px(10.))
            .rounded(px(8.))
            .bg(white(0.03))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hex(theme::BODY))
                            .child(review.nickname.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(theme::BRAND_RED))
                            .child(format!("{}/5", review.rating)),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(hex(theme::MUTED))
                            .child(review.time_ago.clone()),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(hex(theme::BODY))
                    .child(library::strip_html(&review.comment)),
            )
            .into_any_element()
    }

    fn detail(&self, source: &Source, cx: &mut Context<Self>) -> AnyElement {
        let reviews = self
            .reviews
            .as_ref()
            .map(|reviews| {
                reviews
                    .comments
                    .iter()
                    .map(|review| self.review_row(review))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let status = source
            .status
            .iter()
            .map(|status| status_text(status))
            .collect::<Vec<_>>()
            .join(" · ");
        let rating = self
            .reviews
            .as_ref()
            .map(|reviews| reviews.rating.clone())
            .unwrap_or_else(|| source.rating.clone());
        let rating_text = if rating.total > 0 {
            tr_with(
                "hydra_library.rating",
                &[
                    ("avg", hydra_i18n::Arg::from(format!("{:.2}", rating.avg))),
                    ("count", hydra_i18n::Arg::from(rating.total as f64)),
                ],
            )
        } else {
            tr("hydra_library.no_reviews")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("hydra-library-back", ButtonTheme::Outline)
                            .label(tr("hydra_library.back"))
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.selected = None;
                                page.reviews = None;
                                page.error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("hydra-library-open", ButtonTheme::Outline)
                            .label(tr("hydra_library.open_source"))
                            .on_click({
                                let url = if source.url.trim().is_empty() {
                                    format!("{}/sources/", library::WEBSITE)
                                } else {
                                    source.url.clone()
                                };
                                move |_, _, _| crate::services::checkout::open_external(&url)
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(hex(theme::BODY))
                            .child(source.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(theme::MUTED))
                            .child(format!(
                                "{} · {} · {}",
                                status,
                                tr_count("hydra_library.games", source.games_count as f64, &[]),
                                rating_text
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(hex(theme::BODY))
                    .child(source.description.clone()),
            )
            .child(
                div()
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(white(0.03))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(hex(theme::MUTED))
                            .child(tr("hydra_library.source_url")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(theme::BODY))
                            .child(source.url.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                button("hydra-detail-copy", ButtonTheme::Outline)
                                    .small(true)
                                    .label(tr("hydra_library.copy_url"))
                                    .on_click(cx.listener({
                                        let source = source.clone();
                                        move |page: &mut Self, _, _, cx| page.copy(&source, cx)
                                    })),
                            )
                            .child(
                                button("hydra-detail-add", ButtonTheme::Primary)
                                    .small(true)
                                    .disabled(self.busy_add.is_some())
                                    .label(if self.busy_add == Some(source.id) {
                                        tr("hydra_library.adding")
                                    } else {
                                        tr("hydra_library.add")
                                    })
                                    .on_click(cx.listener({
                                        let source = source.clone();
                                        move |page: &mut Self, _, _, cx| page.add(&source, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hex(theme::BODY))
                    .child(tr("hydra_library.reviews")),
            )
            .child(if self.reviews.is_none() {
                div()
                    .py(px(20.))
                    .text_color(hex(theme::MUTED))
                    .child(tr("hydra_library.loading"))
                    .into_any_element()
            } else if reviews.is_empty() {
                div()
                    .py(px(20.))
                    .text_color(hex(theme::MUTED))
                    .child(tr("hydra_library.no_reviews"))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(reviews)
                    .into_any_element()
            })
            .into_any_element()
    }
}

impl Render for HydraLibraryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let body = match self.selected.clone() {
            Some(source) => self.detail(&source, cx),
            None => self.list(cx),
        };
        let column = div()
            .w_full()
            .max_w(px(1000.))
            .mx(px(24.))
            .py(px(24.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hex(theme::BODY))
                    .child(tr("hydra_library.title")),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(hex(theme::MUTED))
                    .child(tr("hydra_library.subtitle")),
            )
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    div()
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(white(0.06))
                        .text_size(px(12.))
                        .text_color(hex(theme::DANGER))
                        .child(error),
                )
            })
            .child(body);
        let content = self.scroll.render(now, window, column);
        div()
            .id("hydra-library-page")
            .size_full()
            .on_scroll_wheel(
                cx.listener(|page: &mut Self, event: &ScrollWheelEvent, _, cx| {
                    if page.scroll.wheel(event) {
                        cx.notify();
                    }
                }),
            )
            .child(content)
    }
}
