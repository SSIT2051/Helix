//! The download sources: the list, the add modal and the sync, add and
//! remove actions.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, MotionDurationExt,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div,
    prelude::*, px, radians, svg,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};
use hydra_core::api::Options;
use hydra_db::keys;
use serde_json::Value;

use super::SettingsPage;
use crate::app::{self, tr};
use crate::assets::icon;
use crate::components::modal::{self, Confirm, ModalAnim, ModalSpec, modal_frame};
use crate::components::text_field::{FieldTheme, password_field, text_field, text_state};
use crate::components::{ButtonTheme, button, toast};
use crate::nav::NavEvent;
use crate::theme::{self, hex, white};
use crate::ui_thread;

pub struct AddSource {
    pub anim: ModalAnim,
    field: Entity<EditableTextState>,
    api_key: Entity<EditableTextState>,
    model: Entity<EditableTextState>,
    endpoint: Entity<EditableTextState>,
    provider: SharedString,
    ai: bool,
    api_key_visible: bool,
    error: Option<SharedString>,
    status: Option<SharedString>,
    busy: bool,
    _subs: Vec<gpui::Subscription>,
}

fn pending(source: &Value) -> bool {
    matches!(
        source.get("status").and_then(Value::as_str),
        Some("PENDING_MATCHING") | Some("MATCHING")
    )
}

fn id_of(v: &Value) -> String {
    v.get("id")
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        })
        .unwrap_or_default()
}

/// The stored sources, newest first (by createdAt).
fn stored_sources() -> Vec<Value> {
    let mut list: Vec<Value> = app::db().values(keys::DOWNLOAD_SOURCES).unwrap_or_default();
    let at = |v: &Value| {
        v.get("createdAt")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    list.sort_by_key(|v| std::cmp::Reverse(at(v)));
    list
}

/// An absolute http(s) URL: a host with a dot (or localhost), no spaces.
fn valid_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
        && (host.contains('.')
            || host == "localhost"
            || host.starts_with("127.")
            || host == "[::1]")
        && !url.contains(' ')
}

impl SettingsPage {
    /// Signed in (profile source sync is free).
    fn subscribed(cx: &gpui::App) -> bool {
        app::session(cx).read(cx).signed_in
    }

    /// Fill the list (and poll every 5s while a source is being matched).
    pub(super) fn refresh_sources(&mut self, cx: &mut Context<Self>) {
        self.sources = stored_sources();
        self.sources_loaded = true;
        if !self.sources_due_checked {
            self.sources_due_checked = true;
            let db = app::db();
            let weak = cx.entity().downgrade();
            ui_thread::spawn(
                "sources-daily",
                move || {
                    hydra_core::local_sources::refresh_due(
                        &db,
                        hydra_core::local_sources::REFRESH_DAYS,
                    )
                },
                move |result, cx| {
                    if let Ok(count) = result
                        && count > 0
                    {
                        let _ = weak.update(cx, |page, cx| page.refresh_sources(cx));
                    }
                },
            );
        }
        let any_pending = self.sources.iter().any(pending);
        if any_pending && self.sources_poll.is_none() && self.category == "download_sources" {
            self.sources_poll = Some(cx.spawn(async move |page, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    let Ok(keep) = page.update(cx, |page, cx| {
                        if page.category != "download_sources" {
                            page.sources_poll = None;
                            return false;
                        }
                        page.sync_sources(false, cx);
                        true
                    }) else {
                        return;
                    };
                    if !keep {
                        return;
                    }
                }
            }));
        } else if !any_pending {
            self.sources_poll = None;
        }
        cx.notify();
    }

    /// POST /download-sources/sync { ids }, merged into
    /// the stored ones.
    fn sync_sources(&mut self, manual: bool, cx: &mut Context<Self>) {
        if manual {
            self.sources_syncing = true;
        }
        let (db, api) = (app::db(), app::api());
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "sources-sync",
            move || {
                if manual && let Err(error) = hydra_core::local_sources::refresh_all(&db) {
                    log::warn!("Local source refresh: {error}");
                }
                hydra_core::download_sources_changes::sync(&db, &api)
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    if manual {
                        page.sources_syncing = false;
                        if result.is_ok() {
                            toast::success(tr("settings.download_sources_synced_successfully"), cx);
                        }
                    }
                    if let Err(error) = result {
                        log::error!("Failed to sync download sources: {error}");
                    }
                    page.refresh_sources(cx);
                });
            },
        );
        cx.notify();
    }

    /// Removes the source `id`, or all of them (None).
    fn remove_source(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let all = id.is_none();
        self.sources_removing = true;
        let subscribed = Self::subscribed(cx);
        let (db, api) = (app::db(), app::api());
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "sources-remove",
            move || {
                let remote = if let Some(id) = &id {
                    db.get_in::<Value>(keys::DOWNLOAD_SOURCES, id)
                        .is_some_and(|s| !hydra_core::local_sources::is_local(&s))
                } else {
                    db.values::<Value>(keys::DOWNLOAD_SOURCES)
                        .unwrap_or_default()
                        .iter()
                        .any(|s| !hydra_core::local_sources::is_local(s))
                };
                if subscribed && remote {
                    let mut query = format!("all={all}");
                    if let Some(id) = &id {
                        query.push_str(&format!("&downloadSourceId={id}"));
                    }
                    let _ = api.delete(
                        &format!("/profile/download-sources?{query}"),
                        Options::default(),
                    );
                }
                match &id {
                    Some(id) => {
                        let _ = db.delete_in(keys::DOWNLOAD_SOURCES, id);
                    }
                    None => {
                        for (key, _) in db
                            .entries::<Value>(keys::DOWNLOAD_SOURCES)
                            .unwrap_or_default()
                        {
                            let _ = db.delete_in(keys::DOWNLOAD_SOURCES, &key);
                        }
                    }
                }
            },
            move |_, cx| {
                toast::success(
                    tr(if all {
                        "settings.removed_all_download_sources"
                    } else {
                        "settings.removed_download_source"
                    }),
                    cx,
                );
                let _ = weak.update(cx, |page, cx| {
                    page.sources_removing = false;
                    page.refresh_sources(cx);
                });
            },
        );
        cx.notify();
    }

    /// Save a local source as the public feed JSON.
    fn export_source(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(source) = app::db().get_in::<Value>(keys::DOWNLOAD_SOURCES, &id) else {
            toast::error(tr("settings.export_download_source_failed"), cx);
            return;
        };
        let Some(path) = crate::services::file_dialog::FileDialog::new()
            .set_file_name(format!("{id}.json"))
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, hydra_core::local_sources::to_json(&source)) {
            Ok(()) => toast::success(tr("settings.exported_download_source"), cx),
            Err(error) => toast::show(
                toast::Kind::Error,
                tr("settings.export_download_source_failed"),
                Some(SharedString::from(error.to_string())),
                toast::DEFAULT_MS,
                cx,
            ),
        }
    }

    /// Import a Hydra, Yamata or custom source JSON file from disk.
    fn import_source_json(&mut self, cx: &mut Context<Self>) {
        let Some(path) = crate::services::file_dialog::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let body = match std::fs::read_to_string(&path) {
            Ok(body) => body,
            Err(error) => {
                toast::show(
                    toast::Kind::Error,
                    tr("settings.import_download_source_failed"),
                    Some(SharedString::from(error.to_string())),
                    toast::DEFAULT_MS,
                    cx,
                );
                return;
            }
        };
        let db = app::db();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "sources-import",
            move || hydra_core::local_sources::import_json(&db, "", &body),
            move |result, cx| {
                match result {
                    Ok(_) => toast::success(tr("settings.imported_download_source"), cx),
                    Err(error) => {
                        log::error!("Failed to import download source: {error}");
                        toast::show(
                            toast::Kind::Error,
                            tr("settings.import_download_source_failed"),
                            Some(SharedString::from(error)),
                            toast::DEFAULT_MS,
                            cx,
                        );
                    }
                }
                let _ = weak.update(cx, |page, cx| page.refresh_sources(cx));
            },
        );
        cx.notify();
    }

    /// The add modal (`url` prefilled from a hydralauncher:// link).
    pub(super) fn open_add_source(&mut self, url: &str, cx: &mut Context<Self>) {
        self.open_add_source_mode(url, false, cx);
    }

    /// The AI builder mode: a site URL plus a provider, model and key.
    pub(super) fn open_ai_source(&mut self, url: &str, cx: &mut Context<Self>) {
        self.open_add_source_mode(url, true, cx);
    }

    fn open_add_source_mode(&mut self, url: &str, ai: bool, cx: &mut Context<Self>) {
        let field = text_state(cx);
        let api_key = text_state(cx);
        let model = text_state(cx);
        let endpoint = text_state(cx);
        field.update(cx, |t, cx| t.emplace(url, cx));
        let config = hydra_core::source_builder::load_ai_config(&app::db());
        let provider = config
            .as_ref()
            .map(|config| config.provider.clone())
            .unwrap_or_else(|| "openai".to_string());
        if let Some(config) = &config {
            api_key.update(cx, |t, cx| t.emplace(&config.api_key, cx));
            model.update(cx, |t, cx| t.emplace(&config.model, cx));
            endpoint.update(cx, |t, cx| t.emplace(&config.endpoint, cx));
        } else if let Some(preset) = hydra_core::source_builder::preset("openai") {
            model.update(cx, |t, cx| t.emplace(preset.model, cx));
            endpoint.update(cx, |t, cx| t.emplace(preset.endpoint, cx));
        }
        let clear = |page: &mut SettingsPage, cx: &mut Context<SettingsPage>| {
            if let Some(a) = page.add_source.as_mut() {
                a.error = None;
                a.status = None;
            }
            cx.notify();
        };
        let subs = vec![
            cx.subscribe(&field, move |page, _, _: &TextChanged, cx| clear(page, cx)),
            cx.subscribe(&api_key, move |page, _, _: &TextChanged, cx| {
                clear(page, cx)
            }),
            cx.subscribe(&model, move |page, _, _: &TextChanged, cx| clear(page, cx)),
            cx.subscribe(&endpoint, move |page, _, _: &TextChanged, cx| {
                clear(page, cx)
            }),
        ];
        self.add_source = Some(AddSource {
            anim: ModalAnim::opening(),
            field,
            api_key,
            model,
            endpoint,
            provider: SharedString::from(provider),
            ai,
            api_key_visible: false,
            error: None,
            status: None,
            busy: false,
            _subs: subs,
        });
        cx.notify();
    }

    fn close_add_source(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = self.add_source.as_mut() {
            a.anim.close();
        }
        cx.notify();
    }

    /// Fetch the feed here, index it in the local database and store it.
    fn submit_add_source(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.add_source.as_mut().filter(|a| !a.busy) else {
            return;
        };
        let mut url = a.field.read(cx).as_str().trim().to_string();
        if !url.is_empty() && !url.contains("://") {
            url = format!("https://{url}");
        }
        if url.is_empty() {
            a.error = Some(tr("settings.required_field"));
            cx.notify();
            return;
        }
        if !valid_url(&url) {
            a.error = Some(tr("settings.must_be_valid_url"));
            cx.notify();
            return;
        }
        let ai = a.ai;
        let config = if ai {
            let config = hydra_core::source_builder::AiConfig {
                provider: a.provider.to_string(),
                endpoint: a.endpoint.read(cx).as_str().trim().to_string(),
                model: a.model.read(cx).as_str().trim().to_string(),
                api_key: a.api_key.read(cx).as_str().trim().to_string(),
            };
            if config.api_key.is_empty() {
                a.error = Some(tr("settings.source_builder_key_required"));
                cx.notify();
                return;
            }
            Some(config)
        } else {
            None
        };
        a.busy = true;
        a.status = Some(if ai {
            tr("settings.source_builder_running")
        } else {
            tr("settings.adding")
        });
        let db = app::db();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "sources-add",
            move || {
                if let Some(config) = config {
                    if let Err(error) = hydra_core::source_builder::save_ai_config(&db, &config) {
                        log::warn!("Source builder settings: {error}");
                    }
                    hydra_core::source_builder::build(&db, &url, Some(&config))
                        .map(|outcome| {
                            format!("{} — {} downloads", outcome.name, outcome.downloads)
                        })
                        .map_err(|error| error.to_string())
                } else {
                    hydra_core::local_sources::add_source(&db, &url)
                        .map(|_| String::new())
                        .map_err(|error| error)
                }
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    if let Some(a) = page.add_source.as_mut() {
                        a.busy = false;
                        a.status = None;
                        match result {
                            Ok(message) => {
                                a.anim.close();
                                if !message.is_empty() {
                                    toast::success(SharedString::from(message), cx);
                                }
                            }
                            Err(error) => {
                                log::error!("Failed to add download source: {error}");
                                a.error = Some(SharedString::from(error))
                            }
                        }
                    }
                    page.refresh_sources(cx);
                });
            },
        );
        cx.notify();
    }

    pub(super) fn render_add_source(
        &mut self,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.add_source.as_ref().is_some_and(|a| a.anim.done(now)) {
            self.add_source = None;
        }
        let a = self.add_source.as_ref()?;
        if a.anim.running(now) {
            window.request_animation_frame();
        }
        let ai = a.ai;
        let mut body = div()
            .w(px(568.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_color(hex(theme::BODY)).child(if ai {
                tr("settings.source_builder_site")
            } else {
                tr("settings.download_source_url")
            }))
            .child(text_field(
                "add-source-url",
                &a.field,
                if ai {
                    tr("settings.source_builder_site_hint")
                } else {
                    tr("settings.insert_valid_json_url")
                },
                FieldTheme::Primary,
            ))
            .child(
                div()
                    .text_size(px(11.67))
                    .text_color(hex(theme::MUTED))
                    .child(if ai {
                        tr("settings.source_builder_hint")
                    } else {
                        tr("settings.download_source_url_hint")
                    }),
            );
        if ai {
            let weak_toggle = cx.entity().downgrade();
            let presets = hydra_core::source_builder::presets();
            let mut row = div().flex().flex_wrap().gap(px(6.));
            for preset in presets {
                let provider = preset.id.to_string();
                let endpoint = preset.endpoint.to_string();
                let model = preset.model.to_string();
                let selected = a.provider.as_ref() == preset.id;
                row = row.child(
                    button(
                        SharedString::from(format!("source-ai-preset-{}", preset.id)),
                        if selected {
                            ButtonTheme::Primary
                        } else {
                            ButtonTheme::Outline
                        },
                    )
                    .label(preset.label)
                    .on_click(cx.listener(
                        move |page: &mut SettingsPage, _, _, cx| {
                            if let Some(a) = page.add_source.as_mut() {
                                a.provider = SharedString::from(provider.clone());
                                a.endpoint.update(cx, |field, cx| {
                                    field.emplace(&endpoint, cx);
                                });
                                a.model.update(cx, |field, cx| {
                                    field.emplace(&model, cx);
                                });
                                a.error = None;
                            }
                            cx.notify();
                        },
                    )),
                );
            }
            body = body.child(row);
            let key_len = a.api_key.read(cx).as_str().chars().count();
            body = body
                .child(
                    div()
                        .text_size(px(11.67))
                        .text_color(hex(theme::MUTED))
                        .child(tr("settings.source_builder_key_hint")),
                )
                .child(password_field(
                    "add-source-api-key",
                    &a.api_key,
                    key_len,
                    a.api_key_visible,
                    tr("settings.source_builder_api_key"),
                    FieldTheme::Primary,
                    move |_, cx| {
                        let _ = weak_toggle.update(cx, |page, cx| {
                            if let Some(a) = page.add_source.as_mut() {
                                a.api_key_visible = !a.api_key_visible;
                            }
                            cx.notify();
                        });
                    },
                ))
                .child(text_field(
                    "add-source-model",
                    &a.model,
                    tr("settings.source_builder_model"),
                    FieldTheme::Primary,
                ))
                .child(text_field(
                    "add-source-endpoint",
                    &a.endpoint,
                    tr("settings.source_builder_endpoint"),
                    FieldTheme::Primary,
                ));
        }
        body = body
            .children(a.status.clone().map(|status| {
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(hex(theme::MUTED))
                    .child(status)
            }))
            .children(a.error.clone().map(|e| {
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(hex(theme::ERROR))
                    .child(e)
            }))
            .child(
                div()
                    .pt(px(16.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        button("add-source-mode", ButtonTheme::Outline)
                            .label(if ai {
                                tr("settings.source_builder_use_feed")
                            } else {
                                tr("settings.source_builder_open")
                            })
                            .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                if let Some(a) = page.add_source.as_mut() {
                                    a.ai = !a.ai;
                                    a.error = None;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                button("add-source-cancel", ButtonTheme::Outline)
                                    .label(tr("settings.cancel"))
                                    .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                        page.close_add_source(cx)
                                    })),
                            )
                            .child(
                                button("add-source-submit", ButtonTheme::Primary)
                                    .disabled(a.busy)
                                    .label(if a.busy {
                                        tr("settings.source_builder_running")
                                    } else if ai {
                                        tr("settings.source_builder_build")
                                    } else {
                                        tr("settings.add_download_source")
                                    })
                                    .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                        page.submit_add_source(cx)
                                    })),
                            ),
                    ),
            );
        let body = body.into_any_element();
        let weak = cx.entity().downgrade();
        Some(crate::overlay::window_layer(
            window,
            crate::overlay::priority::MODAL,
            modal_frame(
                "add-source",
                ModalSpec {
                    title: tr("settings.add_download_source"),
                    description: Some(tr("settings.add_download_source_description")),
                    large: false,
                    no_padding: false,
                    count: None,
                },
                &a.anim,
                now,
                body,
                move |_, cx| {
                    let _ = weak.update(cx, |page, cx| page.close_add_source(cx));
                },
            ),
        ))
    }

    pub(super) fn sources_panel(
        &mut self,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.sources_syncing || self.sources_removing;
        let empty = self.sources_loaded && self.sources.is_empty();
        let i18n = app::i18n();
        let spin = (app::now_ms() % 1000) as f32 / 1000.0 * std::f32::consts::TAU;
        let any_pending = self.sources.iter().any(pending);
        if any_pending || busy {
            window.request_animation_frame();
        }
        let _ = now;
        let cards = self.sources.iter().enumerate().map(|(i, s)| {
            let text = |k: &str| {
                s.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let status = match text("status").as_str() {
                "PENDING_MATCHING" => tr("settings.download_source_pending_matching"),
                "MATCHED" => tr("settings.download_source_matched"),
                "MATCHING" => tr("settings.download_source_matching"),
                "FAILED" => tr("settings.download_source_failed"),
                "DEAD" => tr("settings.download_source_dead"),
                "LOCAL" => tr("settings.download_source_local"),
                _ => SharedString::default(),
            };
            let is_pending = pending(s);
            let count = s
                .get("downloadCount")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let count_label: SharedString = if is_pending {
                tr("settings.download_source_no_information")
            } else {
                let formatted = i18n.format_number(count);
                i18n.t_count(
                    "settings.download_count",
                    count,
                    &[("countFormatted", formatted.into())],
                )
                .into()
            };
            let fingerprint = text("fingerprint");
            let id = id_of(s);
            let opacity = if self.sources_syncing {
                theme::DISABLED_OPACITY
            } else if is_pending {
                0.6
            } else {
                1.0
            };
            div()
                .id(SharedString::from(format!("source-row-{id}")))
                .relative()
                .p(px(16.))
                .rounded(px(8.))
                .border_1()
                .border_color(theme::border())
                .bg(hex(theme::DARK_BACKGROUND))
                // li.settings-download-sources__item
                .map(|d| {
                    crate::custom_theme::apply::surface(
                        d,
                        crate::custom_theme::slot::DOWNLOAD_SOURCE,
                        8.,
                    )
                })
                .map(|d| {
                    crate::custom_theme::apply::boxed(
                        d,
                        crate::custom_theme::slot::DOWNLOAD_SOURCE,
                        crate::custom_theme::apply::BoxProps::INNER,
                    )
                })
                // syncing .5, pending .6 (0.2s)
                .opacity(opacity)
                .transitions(|t| {
                    crate::custom_theme::apply::eased(
                        t.opacity(gpui::millis(200).with_easing(theme::ease)),
                        crate::custom_theme::slot::DOWNLOAD_SOURCE,
                    )
                })
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .pb(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(21.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(hex(theme::BODY))
                                .map(|d| {
                                    crate::custom_theme::apply::text(
                                        d,
                                        crate::custom_theme::slot::DOWNLOAD_SOURCE_TITLE,
                                    )
                                })
                                .child(text("name")),
                        )
                        .child(
                            div().flex().child(
                                div()
                                    .px(px(9.))
                                    .py(px(5.))
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(white(0.2))
                                    .bg(white(0.1))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .when(is_pending, |d| {
                                        d.child(
                                            svg()
                                                .path(icon("sync-12"))
                                                .size(px(12.))
                                                .text_color(hex(theme::MUTED))
                                                .with_transformation(Transformation::rotate(
                                                    radians(spin),
                                                )),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(theme::TINY_SIZE))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(hex(theme::MUTED))
                                            .child(status),
                                    ),
                            ),
                        )
                        .child(
                            div().flex().child(
                                div()
                                    .id(("source-count", i))
                                    .text_size(px(11.67))
                                    .text_color(hex(theme::MUTED))
                                    // button.settings-download-sources__navigate-button > small
                                    .map(|d| {
                                        use crate::custom_theme::{apply, slot};
                                        apply::text(
                                            apply::with_hover(
                                                apply::surface(
                                                    d,
                                                    slot::DOWNLOAD_SOURCE_NAVIGATE,
                                                    0.,
                                                ),
                                                slot::DOWNLOAD_SOURCE_NAVIGATE,
                                            ),
                                            slot::DOWNLOAD_SOURCE_NAVIGATE_LABEL,
                                        )
                                    })
                                    .when(!fingerprint.is_empty(), |d| {
                                        let fp = fingerprint.clone();
                                        d.underline().cursor_pointer().on_click(cx.listener(
                                            move |_, _, _, cx| {
                                                cx.emit(NavEvent::Navigate(format!(
                                                    "/catalogue?downloadSourceFingerprint={}",
                                                    crate::nav::encode(&fp)
                                                )))
                                            },
                                        ))
                                    })
                                    .child(count_label),
                            ),
                        ),
                )
                .child(super::field_labeled(
                    tr("settings.download_source_url"),
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(super::path_box(text("url")))
                        .when(!text("url").is_empty(), |d| {
                            let url = text("url");
                            d.child(
                                button(("source-copy", i), ButtonTheme::Outline)
                                    .glyph("copy-16", 16.)
                                    .label(tr("hydra_library.copy_url"))
                                    .on_click(cx.listener(
                                        move |_page: &mut SettingsPage, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                url.clone(),
                                            ));
                                            toast::success(tr("hydra_library.copied"), cx);
                                        },
                                    )),
                            )
                        })
                        .when(hydra_core::local_sources::is_local(s), |d| {
                            let export_id = id.clone();
                            d.child(
                                button(("source-export", i), ButtonTheme::Outline)
                                    .glyph("download-16", 16.)
                                    .label(tr("settings.export_download_source"))
                                    .on_click(cx.listener(
                                        move |page: &mut SettingsPage, _, _, cx| {
                                            page.export_source(export_id.clone(), cx)
                                        },
                                    )),
                            )
                        })
                        .child(
                            button(("source-remove", i), ButtonTheme::Outline)
                                .disabled(self.sources_removing)
                                .glyph("no-entry", 16.)
                                .label(tr("settings.remove_download_source"))
                                .on_click(cx.listener(move |page: &mut SettingsPage, _, _, cx| {
                                    page.remove_source(Some(id.clone()), cx)
                                })),
                        ),
                ))
                .into_any_element()
        });
        let cards: Vec<AnyElement> = cards.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_color(hex(theme::BODY)).child(tr("settings.download_sources_description")))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("sources-sync", ButtonTheme::Outline)
                            .disabled(empty || busy)
                            .glyph("sync", 16.)
                            .label(tr("settings.sync_download_sources"))
                            .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                page.sync_sources(true, cx)
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        button("sources-remove-all", ButtonTheme::Danger)
                            .disabled(empty || busy)
                            .glyph("trash-16", 16.)
                            .label(tr("settings.button_delete_all_sources"))
                            .on_click(cx.listener(|_page: &mut SettingsPage, _, _, cx| {
                                let weak = cx.entity().downgrade();
                                modal::confirm(
                                    Confirm::new(
                                        tr("settings.title_confirmation_delete_all_sources"),
                                        tr("settings.description_confirmation_delete_all_sources"),
                                        tr("settings.confirm_button_confirmation_delete_all_sources"),
                                        tr("settings.cancel_button_confirmation_delete_all_sources"),
                                        false,
                                        move |_, cx| {
                                            let _ = weak.update(cx, |page, cx| page.remove_source(None, cx));
                                        },
                                    ),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        button("sources-import", ButtonTheme::Outline)
                            .disabled(busy)
                            .glyph("upload", 16.)
                            .label(tr("settings.import_download_source_json"))
                            .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                page.import_source_json(cx)
                            })),
                    )
                    .child(
                        button("sources-browse", ButtonTheme::Outline)
                            .disabled(busy)
                            .glyph("cloud", 16.)
                            .label(tr("settings.browse_download_sources"))
                            .on_click(|_, _, cx| {
                                crate::shell::navigate("/hydra-library", cx)
                            }),
                    )
                    .child(
                        button("sources-ai", ButtonTheme::Outline)
                            .disabled(busy)
                            .glyph("bp-sparkle", 16.)
                            .label(tr("settings.source_builder_open"))
                            .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                page.open_ai_source("", cx)
                            })),
                    )
                    .child(
                        button("sources-add", ButtonTheme::Outline)
                            .disabled(busy)
                            .glyph("plus-circle", 16.)
                            .label(tr("settings.add_download_source"))
                            .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                page.open_add_source("", cx)
                            })),
                    ),
            )
            .children(cards)
            .into_any_element()
    }
}
