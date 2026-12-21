//! The Helix community forum: the same posts and comments as the website,
//! read and written from the launcher. Reads are public; posting needs the
//! optional Helix account.

use std::time::Instant;

use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollWheelEvent, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::*, px,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged, text_area};

use crate::app::{self, tr, tr_count, tr_or};
use crate::components::input_viewport::area_viewport;
use crate::components::text_field::{FieldTheme, password_field, text_field, text_state};
use crate::components::{ButtonTheme, ScrollArea, button};
use crate::services::community::{self, Comment, Post, Thread};
use crate::theme::{self, hex, white};
use crate::ui_thread;

#[derive(Clone, Debug, PartialEq)]
enum View {
    List,
    Chart,
    Thread(String),
    Compose,
    Account,
}

pub struct CommunityPage {
    view: View,
    sort: &'static str,
    posts: Vec<Post>,
    thread: Option<Thread>,
    loading: bool,
    chart: Vec<hydra_helix_account::ChartEntry>,
    chart_loading: bool,
    busy: bool,
    error: Option<String>,
    compose_title: Entity<EditableTextState>,
    compose_body: Entity<EditableTextState>,
    comment: Entity<EditableTextState>,
    account_username: Entity<EditableTextState>,
    account_password: Entity<EditableTextState>,
    account_email: Entity<EditableTextState>,
    account_show_password: bool,
    account_busy: bool,
    scroll: ScrollArea,
    _subs: Vec<Subscription>,
}

impl gpui::EventEmitter<crate::nav::NavEvent> for CommunityPage {}

fn signed_in() -> bool {
    hydra_helix_account::current(&app::db()).is_some()
}

fn token() -> Result<String, String> {
    hydra_helix_account::access_token(&app::db()).map_err(|error| error.to_string())
}

fn account_username() -> Option<String> {
    hydra_helix_account::current(&app::db()).map(|session| session.username)
}

fn account_error(raw: &str) -> String {
    let key = match raw {
        "helix_username_taken" => "community.account_taken",
        "helix_invalid_credentials" => "community.account_invalid",
        "helix_username_invalid" => "community.account_username_invalid",
        "helix_password_short" => "community.account_password_short",
        "helix_account_required" => "community.account_required",
        _ => "community.account_failed",
    };
    tr(key).to_string()
}

fn time_label(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|date| date.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn trim(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

impl CommunityPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let compose_title = text_state(cx);
        let compose_body = text_state(cx);
        let comment = text_state(cx);
        let account_username = text_state(cx);
        let account_password = text_state(cx);
        let account_email = text_state(cx);
        let mut subs = Vec::new();
        for field in [
            &compose_title,
            &compose_body,
            &comment,
            &account_username,
            &account_password,
            &account_email,
        ] {
            subs.push(
                cx.subscribe(field, |page: &mut Self, _, _: &TextChanged, cx| {
                    page.error = None;
                    cx.notify();
                }),
            );
        }
        let mut page = CommunityPage {
            view: View::List,
            sort: "new",
            posts: Vec::new(),
            thread: None,
            loading: false,
            chart: Vec::new(),
            chart_loading: false,
            busy: false,
            error: None,
            compose_title,
            compose_body,
            comment,
            account_username,
            account_password,
            account_email,
            account_show_password: false,
            account_busy: false,
            scroll: ScrollArea::new(),
            _subs: subs,
        };
        page.load(cx);
        page
    }

    pub fn close(&mut self) {}

    pub fn on_enter(&mut self, cx: &mut Context<Self>) {
        self.scroll.reset();
        self.view = View::List;
        self.thread = None;
        self.load(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        let sort = self.sort.to_string();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-posts",
            move || {
                let token = hydra_helix_account::current(&app::db())
                    .and_then(|_| hydra_helix_account::access_token(&app::db()).ok());
                community::list(&sort, token.as_deref())
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.loading = false;
                    match result {
                        Ok(posts) => page.posts = posts,
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn load_chart(&mut self, cx: &mut Context<Self>) {
        if self.chart_loading {
            return;
        }
        self.chart_loading = true;
        self.error = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "helix-chart",
            || hydra_helix_account::global_chart(50),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.chart_loading = false;
                    match result {
                        Ok(rows) => page.chart = rows,
                        Err(error) => page.error = Some(error.to_string()),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    pub fn open_account(&mut self, cx: &mut Context<Self>) {
        self.view = View::Account;
        self.error = None;
        cx.notify();
    }

    fn submit_account(&mut self, create: bool, cx: &mut Context<Self>) {
        if self.account_busy {
            return;
        }
        let username = trim(self.account_username.read(cx).as_str(), 24);
        let password = self.account_password.read(cx).as_str().to_string();
        let email = trim(self.account_email.read(cx).as_str(), 160);
        if username.is_empty() {
            self.error = Some(tr("community.account_username_invalid").to_string());
            cx.notify();
            return;
        }
        if password.chars().count() < 8 {
            self.error = Some(tr("community.account_password_short").to_string());
            cx.notify();
            return;
        }
        self.account_busy = true;
        self.error = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-account",
            move || {
                let db = app::db();
                if create {
                    hydra_helix_account::sign_up(
                        &db,
                        &username,
                        &password,
                        Some(email.as_str()).filter(|value| !value.is_empty()),
                    )
                } else {
                    hydra_helix_account::sign_in(&db, &username, &password)
                }
                .map(|session| session.username)
                .map_err(|error| error.to_string())
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.account_busy = false;
                    match result {
                        Ok(_) => {
                            page.account_password
                                .update(cx, |state, cx| state.emplace("", cx));
                            page.view = View::List;
                            if create {
                                crate::shell::navigate("/", cx);
                                crate::services::cloud_onboarding::open_after_sign_up(cx);
                            } else {
                                page.load(cx);
                            }
                        }
                        Err(error) => page.error = Some(account_error(&error)),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-sign-out",
            || hydra_helix_account::sign_out(&app::db()),
            move |_, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.account_password
                        .update(cx, |state, cx| state.emplace("", cx));
                    page.view = View::List;
                    page.load(cx);
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn open_thread(&mut self, id: String, cx: &mut Context<Self>) {
        self.view = View::Thread(id.clone());
        self.loading = true;
        self.error = None;
        self.thread = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-thread",
            move || {
                let token = hydra_helix_account::current(&app::db())
                    .and_then(|_| hydra_helix_account::access_token(&app::db()).ok());
                community::thread(&id, token.as_deref())
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.loading = false;
                    match result {
                        Ok(thread) => page.thread = Some(thread),
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn submit_post(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let title = trim(self.compose_title.read(cx).as_str(), 120);
        let body = trim(self.compose_body.read(cx).as_str(), 10_000);
        if title.chars().count() < 3 {
            self.error = Some(tr("community.title_too_short").to_string());
            cx.notify();
            return;
        }
        if body.is_empty() {
            self.error = Some(tr("community.body_required").to_string());
            cx.notify();
            return;
        }
        if !signed_in() {
            self.view = View::Account;
            self.error = Some(tr("community.sign_in_required").to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-create",
            move || token().and_then(|token| community::create(&title, &body, &token)),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.busy = false;
                    match result {
                        Ok(_) => {
                            page.compose_title
                                .update(cx, |state, cx| state.emplace("", cx));
                            page.compose_body
                                .update(cx, |state, cx| state.emplace("", cx));
                            page.view = View::List;
                            page.load(cx);
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn submit_comment(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let View::Thread(id) = self.view.clone() else {
            return;
        };
        let body = trim(self.comment.read(cx).as_str(), 5_000);
        if body.is_empty() {
            self.error = Some(tr("community.comment_required").to_string());
            cx.notify();
            return;
        }
        if !signed_in() {
            self.view = View::Account;
            self.error = Some(tr("community.sign_in_required").to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-comment",
            move || token().and_then(|token| community::comment(&id, &body, &token)),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.busy = false;
                    match result {
                        Ok(_) => {
                            page.comment.update(cx, |state, cx| state.emplace("", cx));
                            if let View::Thread(id) = page.view.clone() {
                                page.open_thread(id, cx);
                            }
                        }
                        Err(error) => page.error = Some(error),
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn vote(&mut self, kind: &'static str, id: String, value: i64, cx: &mut Context<Self>) {
        if !signed_in() {
            self.view = View::Account;
            self.error = Some(tr("community.sign_in_required").to_string());
            cx.notify();
            return;
        }
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "community-vote",
            move || token().and_then(|token| community::vote(kind, &id, value, &token)),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    if let Err(error) = result {
                        page.error = Some(error);
                    } else if let View::Thread(id) = page.view.clone() {
                        page.open_thread(id, cx);
                    } else {
                        page.load(cx);
                    }
                    cx.notify();
                });
            },
        );
    }

    fn tab(&self, label: SharedString, active: bool) -> AnyElement {
        div()
            .px(px(14.))
            .py(px(7.))
            .rounded(px(8.))
            .text_size(px(13.))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active {
                hex(theme::BODY)
            } else {
                hex(theme::MUTED)
            })
            .bg(if active { white(0.08) } else { white(0.0) })
            .child(label)
            .into_any_element()
    }

    fn vote_column(
        &self,
        id: String,
        score: i64,
        user_vote: i64,
        kind: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let up = user_vote == 1;
        let down = user_vote == -1;
        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .child(
                div()
                    .id(SharedString::from(format!("community-up-{id}")))
                    .px(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(if up {
                        hex(theme::BRAND_RED)
                    } else {
                        hex(theme::MUTED)
                    })
                    .hover(|style| style.bg(white(0.08)))
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |page: &mut Self, _, _, cx| {
                            cx.stop_propagation();
                            page.vote(kind, id.clone(), if up { 0 } else { 1 }, cx)
                        }
                    }))
                    .child("▲"),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hex(theme::BODY))
                    .child(score.to_string()),
            )
            .child(
                div()
                    .id(SharedString::from(format!("community-down-{id}")))
                    .px(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(if down {
                        hex(theme::DANGER)
                    } else {
                        hex(theme::MUTED)
                    })
                    .hover(|style| style.bg(white(0.08)))
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |page: &mut Self, _, _, cx| {
                            cx.stop_propagation();
                            page.vote(kind, id.clone(), if down { 0 } else { -1 }, cx)
                        }
                    }))
                    .child("▼"),
            )
            .into_any_element()
    }

    fn post_card(&self, index: usize, post: &Post, cx: &mut Context<Self>) -> AnyElement {
        let open = post.id.clone();
        let body: String = post.body.replace('\n', " ").chars().take(220).collect();
        div()
            .id(SharedString::from(format!("community-post-{}", post.id)))
            .w_full()
            .p(px(16.))
            .rounded(px(10.))
            .border_1()
            .border_color(white(0.08))
            .bg(white(0.03))
            .hover(|style| style.bg(white(0.05)))
            .cursor_pointer()
            .on_click(
                cx.listener(move |page: &mut Self, _, _, cx| page.open_thread(open.clone(), cx)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(self.vote_column(
                        post.id.clone(),
                        post.score,
                        post.user_vote,
                        "post",
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(hex(theme::MUTED))
                                            .child(format!("#{}", index + 1)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(hex(theme::BODY))
                                            .child(post.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(hex(theme::MUTED))
                                    .child(format!(
                                        "{} · {} · {}",
                                        post.author_username,
                                        time_label(post.created_at),
                                        tr_count(
                                            "community.comments",
                                            post.comment_count as f64,
                                            &[],
                                        )
                                    )),
                            )
                            .when_some(post.game_title.clone(), |d, game| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(hex(theme::BRAND_RED))
                                        .child(game),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(hex(theme::BODY))
                                    .child(body),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn feed_header(&self, chart: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("community-new-tab")
                            .cursor_pointer()
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.sort = "new";
                                page.view = View::List;
                                page.load(cx);
                            }))
                            .child(self.tab(tr("community.new"), !chart && self.sort == "new")),
                    )
                    .child(
                        div()
                            .id("community-top-tab")
                            .cursor_pointer()
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.sort = "top";
                                page.view = View::List;
                                page.load(cx);
                            }))
                            .child(self.tab(tr("community.top"), !chart && self.sort == "top")),
                    )
                    .child(
                        div()
                            .id("community-chart-tab")
                            .cursor_pointer()
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.view = View::Chart;
                                page.load_chart(cx);
                            }))
                            .child(self.tab(tr("community.global_chart"), chart)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .when(!signed_in(), |d| {
                        d.child(
                            button("community-sign-in", ButtonTheme::Primary)
                                .label(tr_or("community.sign_in", "Sign in"))
                                .on_click(
                                    cx.listener(|page: &mut Self, _, _, cx| page.open_account(cx)),
                                ),
                        )
                    })
                    .when_some(account_username(), |d, username| {
                        d.child(
                            button("community-account-chip", ButtonTheme::Outline)
                                .label(format!("@{username}"))
                                .on_click(
                                    cx.listener(|page: &mut Self, _, _, cx| page.open_account(cx)),
                                ),
                        )
                    })
                    .child(
                        button("community-refresh", ButtonTheme::Outline)
                            .label(tr("community.refresh"))
                            .on_click(cx.listener(move |page: &mut Self, _, _, cx| {
                                if page.view == View::Chart {
                                    page.load_chart(cx);
                                } else {
                                    page.load(cx);
                                }
                            })),
                    )
                    .child(
                        button("community-website", ButtonTheme::Outline)
                            .label(tr("community.open_website"))
                            .on_click(|_, _, _| {
                                crate::services::checkout::open_external(community::WEBSITE)
                            }),
                    )
                    .child(
                        button("community-compose", ButtonTheme::Primary)
                            .label(tr("community.new_post"))
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.view = View::Compose;
                                page.error = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn chart(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body: AnyElement = if self.chart_loading && self.chart.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("community.loading"))
                .into_any_element()
        } else if self.chart.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("community.chart_empty"))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(self.chart.iter().enumerate().map(|(index, entry)| {
                    let name = entry
                        .display_name
                        .clone()
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| entry.username.clone());
                    let initial = name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string();
                    let hours = entry.playtime_seconds / 3600;
                    let minutes = (entry.playtime_seconds % 3600) / 60;
                    let playtime = if hours > 0 {
                        app::tr_with(
                            "community.playtime_hours",
                            &[("hours", format!("{hours}").into())],
                        )
                    } else {
                        app::tr_with(
                            "community.playtime_minutes",
                            &[("minutes", format!("{minutes}").into())],
                        )
                    };
                    div()
                        .id(SharedString::from(format!("helix-chart-{index}")))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .bg(white(0.04))
                        .child(
                            div()
                                .w(px(28.))
                                .flex_none()
                                .text_size(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if index < 3 {
                                    hex(theme::MUTED)
                                } else {
                                    hex(theme::BODY)
                                })
                                .child(format!("#{}", index + 1)),
                        )
                        .child(
                            div()
                                .size(px(36.))
                                .flex_none()
                                .rounded_full()
                                .bg(hex(theme::BRAND_RED))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(15.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(white(1.0))
                                .child(initial),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(hex(theme::BODY))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(hex(theme::MUTED))
                                        .child(format!("@{}", entry.username)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_end()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(hex(theme::BODY))
                                        .child(playtime),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(hex(theme::MUTED))
                                        .child(tr_count(
                                            "community.games_played",
                                            entry.games_played as f64,
                                            &[],
                                        )),
                                ),
                        )
                }))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.feed_header(true, cx))
            .child(body)
            .into_any_element()
    }

    fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let header = self.feed_header(false, cx);
        let body: AnyElement = if self.loading && self.posts.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("community.loading"))
                .into_any_element()
        } else if self.posts.is_empty() {
            div()
                .py(px(60.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .text_color(hex(theme::MUTED))
                .child(tr("community.empty"))
                .child(
                    button("community-first-post", ButtonTheme::Primary)
                        .label(tr("community.new_post"))
                        .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                            page.view = View::Compose;
                            page.error = None;
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(
                    self.posts
                        .iter()
                        .enumerate()
                        .map(|(index, post)| self.post_card(index, post, cx))
                        .collect::<Vec<_>>(),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn compose(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = div()
            .h(px(180.))
            .p(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(white(0.12))
            .bg(hex(theme::BACKGROUND))
            .child(
                area_viewport(
                    text_area("community-compose-input")
                        .state(self.compose_body.downgrade())
                        .placeholder(tr("community.body_placeholder"))
                        .placeholder_color(hex(theme::MUTED))
                        .caret_color(theme::hsla(hex(theme::BODY)))
                        .caret_w(px(1.))
                        .size_full()
                        .text_size(px(13.))
                        .text_color(hex(theme::BODY)),
                    &self.compose_body,
                )
                .scrollbar_margin(px(10.), px(10.)),
            );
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
                        button("community-compose-back", ButtonTheme::Outline)
                            .label(tr("community.back"))
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.view = View::List;
                                page.error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(hex(theme::BODY))
                            .child(tr("community.new_post")),
                    ),
            )
            .when(!signed_in(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .bg(white(0.06))
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(tr("community.sign_in_required"))
                        .child(
                            button("community-compose-sign-in", ButtonTheme::Primary)
                                .small(true)
                                .label(tr_or("community.sign_in", "Sign in"))
                                .on_click(
                                    cx.listener(|page: &mut Self, _, _, cx| page.open_account(cx)),
                                ),
                        ),
                )
            })
            .child(text_field(
                "community-compose-title",
                &self.compose_title,
                tr("community.title_placeholder"),
                FieldTheme::Dark,
            ))
            .child(body)
            .child(
                div().flex().justify_end().child(
                    button("community-compose-submit", ButtonTheme::Primary)
                        .disabled(self.busy || !signed_in())
                        .label(if self.busy {
                            tr("community.posting")
                        } else {
                            tr("community.post")
                        })
                        .on_click(cx.listener(|page: &mut Self, _, _, cx| page.submit_post(cx))),
                ),
            )
            .into_any_element()
    }

    fn account(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let signed = account_username();
        let password_len = self.account_password.read(cx).as_str().chars().count();
        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .rounded(px(12.))
            .border_1()
            .border_color(white(0.09))
            .bg(white(0.03));
        if let Some(username) = signed {
            card = card
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hex(theme::BODY))
                        .child(format!("@{username}")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(tr("community.account_signed_in")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            button("community-account-back", ButtonTheme::Outline)
                                .label(tr("community.back"))
                                .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                    page.view = View::List;
                                    page.error = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("community-account-sign-out", ButtonTheme::Outline)
                                .label(tr("community.account_sign_out"))
                                .on_click(
                                    cx.listener(|page: &mut Self, _, _, cx| page.sign_out(cx)),
                                ),
                        ),
                );
        } else {
            card = card
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hex(theme::BODY))
                        .child(tr("community.account_title")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(tr("community.account_intro")),
                )
                .child(
                    div()
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(white(0.05))
                        .text_size(px(11.5))
                        .text_color(hex(theme::MUTED))
                        .child(tr("community.account_free_note")),
                )
                .child(text_field(
                    "community-account-username",
                    &self.account_username,
                    tr("community.account_username"),
                    FieldTheme::Dark,
                ))
                .child(password_field(
                    "community-account-password",
                    &self.account_password,
                    password_len,
                    self.account_show_password,
                    tr("community.account_password"),
                    FieldTheme::Dark,
                    move |_, cx| {
                        let _ = weak.update(cx, |page, cx| {
                            page.account_show_password = !page.account_show_password;
                            cx.notify();
                        });
                    },
                ))
                .child(text_field(
                    "community-account-email",
                    &self.account_email,
                    tr("community.account_email"),
                    FieldTheme::Dark,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            button("community-account-back", ButtonTheme::Outline)
                                .label(tr("community.back"))
                                .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                    page.view = View::List;
                                    page.error = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("community-account-sign-in", ButtonTheme::Primary)
                                .disabled(self.account_busy)
                                .label(if self.account_busy {
                                    tr("community.account_working")
                                } else {
                                    tr("community.account_sign_in")
                                })
                                .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                    page.submit_account(false, cx)
                                })),
                        )
                        .child(
                            button("community-account-create", ButtonTheme::Outline)
                                .disabled(self.account_busy)
                                .label(tr("community.account_create"))
                                .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                    page.submit_account(true, cx)
                                })),
                        ),
                );
        }
        card.into_any_element()
    }

    fn thread_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(thread) = self.thread.clone() else {
            return div()
                .py(px(60.))
                .flex()
                .justify_center()
                .text_color(hex(theme::MUTED))
                .child(tr("community.loading"))
                .into_any_element();
        };
        let post = thread.post.clone();
        let comments = thread
            .comments
            .iter()
            .map(|comment: &Comment| {
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .bg(white(0.03))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(theme::MUTED))
                            .child(format!(
                                "{} · {}",
                                comment.author_username,
                                time_label(comment.created_at)
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(hex(theme::BODY))
                            .child(comment.body.clone()),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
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
                        button("community-thread-back", ButtonTheme::Outline)
                            .label(tr("community.back"))
                            .on_click(cx.listener(|page: &mut Self, _, _, cx| {
                                page.view = View::List;
                                page.thread = None;
                                page.error = None;
                                page.load(cx);
                            })),
                    )
                    .child(
                        button("community-thread-website", ButtonTheme::Outline)
                            .label(tr("community.open_website"))
                            .on_click(|_, _, _| {
                                crate::services::checkout::open_external(community::WEBSITE)
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(self.vote_column(
                        post.id.clone(),
                        post.score,
                        post.user_vote,
                        "post",
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(hex(theme::BODY))
                                    .child(post.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(hex(theme::MUTED))
                                    .child(format!(
                                        "{} · {}",
                                        post.author_username,
                                        time_label(post.created_at)
                                    )),
                            )
                            .when_some(post.game_title.clone(), |d, game| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(hex(theme::BRAND_RED))
                                        .child(game),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .text_color(hex(theme::BODY))
                                    .child(post.body.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(hex(theme::BODY))
                    .child(tr_count(
                        "community.comments_title",
                        thread.comments.len() as f64,
                        &[],
                    )),
            )
            .child(div().flex().flex_col().gap(px(8.)).children(comments))
            .when(!signed_in(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .bg(white(0.06))
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(tr("community.sign_in_required"))
                        .child(
                            button("community-thread-sign-in", ButtonTheme::Primary)
                                .small(true)
                                .label(tr_or("community.sign_in", "Sign in"))
                                .on_click(
                                    cx.listener(|page: &mut Self, _, _, cx| page.open_account(cx)),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().child(text_field(
                        "community-comment-field",
                        &self.comment,
                        tr("community.comment_placeholder"),
                        FieldTheme::Dark,
                    )))
                    .child(
                        button("community-comment-submit", ButtonTheme::Primary)
                            .disabled(self.busy || !signed_in())
                            .label(if self.busy {
                                tr("community.posting")
                            } else {
                                tr("community.comment")
                            })
                            .on_click(
                                cx.listener(|page: &mut Self, _, _, cx| page.submit_comment(cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for CommunityPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let body = match self.view.clone() {
            View::List => self.list(cx),
            View::Chart => self.chart(cx),
            View::Compose => self.compose(cx),
            View::Thread(_) => self.thread_view(cx),
            View::Account => self.account(cx),
        };
        let column = div()
            .w_full()
            .max_w(px(900.))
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
                    .child(tr("community.title")),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(hex(theme::MUTED))
                    .child(tr("community.subtitle")),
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
            .id("community-page")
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
