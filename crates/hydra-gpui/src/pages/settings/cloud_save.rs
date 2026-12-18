//! Settings → Cloud Save: choose where Helix keeps game saves.
//!
//! The save engine talks to the provider directly, so no Helix account or
//! subscription is involved. Local folders, WebDAV (Nextcloud, Synology,
//! VPS/NAS) and rclone remotes (Google Drive, Dropbox, OneDrive, S3, ...)
//! are supported.

use std::sync::OnceLock;

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};
use serde_json::{Map, Value, json};

use super::{SettingsPage, group_title};
use crate::app::{self, tr};
use crate::components::select::{Select, SelectOption};
use crate::components::text_field::{FieldTheme, password_field, text_field, text_state};
use crate::components::{ButtonTheme, button};
use crate::services::prefs;
use crate::theme::{self, hex};
use crate::ui_thread;

const CONFIG_KEY: &str = hydra_cloud_save::provider::CONFIG_KEY;

pub struct State {
    pub(super) kind: String,
    provider: Select,
    folder: Entity<EditableTextState>,
    url: Entity<EditableTextState>,
    username: Entity<EditableTextState>,
    password: Entity<EditableTextState>,
    password_visible: bool,
    has_password: bool,
    remote: Entity<EditableTextState>,
    path: Entity<EditableTextState>,
    busy: bool,
    status: Option<SharedString>,
    status_ok: bool,
    _subs: Vec<gpui::Subscription>,
}

fn provider_options() -> &'static [SelectOption] {
    static OPTIONS: OnceLock<Vec<SelectOption>> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        vec![
            SelectOption::new("local", tr("settings.cloud_save_local")),
            SelectOption::new("gdrive", tr("settings.cloud_save_gdrive")),
            SelectOption::new("onedrive", tr("settings.cloud_save_onedrive")),
            SelectOption::new("dropbox", tr("settings.cloud_save_dropbox")),
            SelectOption::new("web-dav", tr("settings.cloud_save_webdav")),
            SelectOption::new("rclone", tr("settings.cloud_save_rclone")),
        ]
    })
}

fn stored_password() -> Option<hydra_cloud_save::provider::StoredSecret> {
    prefs::get()
        .get(CONFIG_KEY)
        .cloned()
        .and_then(|config| config.get("password").cloned())
        .and_then(|value| serde_json::from_value(value).ok())
}

fn get_provider(page: &mut SettingsPage) -> &mut Select {
    &mut page.cloud.provider
}

fn on_provider(
    page: &mut SettingsPage,
    value: SharedString,
    _: &mut Window,
    cx: &mut Context<SettingsPage>,
) {
    page.cloud.kind = value.to_string();
    page.cloud.status = None;
    cx.notify();
}

fn set_text(state: &Entity<EditableTextState>, text: &str, cx: &mut Context<SettingsPage>) {
    state.update(cx, |state, cx| state.emplace(text, cx));
}

fn text_of(state: &Entity<EditableTextState>, cx: &Context<SettingsPage>) -> String {
    state.read(cx).as_str().to_string()
}

impl State {
    pub fn new(cx: &mut Context<SettingsPage>) -> Self {
        let folder = text_state(cx);
        let url = text_state(cx);
        let username = text_state(cx);
        let password = text_state(cx);
        let remote = text_state(cx);
        let path = text_state(cx);
        let password_sub = cx
            .subscribe(&password, |_: &mut SettingsPage, _, _: &TextChanged, cx| {
                cx.notify()
            });
        let mut state = Self {
            kind: "local".to_string(),
            provider: Select::default(),
            folder,
            url,
            username,
            password,
            password_visible: false,
            has_password: false,
            remote,
            path,
            busy: false,
            status: None,
            status_ok: true,
            _subs: vec![password_sub],
        };
        state.load(cx);
        state
    }

    fn load(&mut self, cx: &mut Context<SettingsPage>) {
        let Some(config) = prefs::get().get(CONFIG_KEY).cloned() else {
            return;
        };
        self.kind = config
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("local")
            .to_string();
        if self.kind == "rclone"
            && let Some(provider) = config.get("provider").and_then(Value::as_str)
            && hydra_cloud_save::provider::remote_for(provider).is_some()
        {
            self.kind = provider.to_string();
        }
        let field = |key: &str| {
            config
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        set_text(&self.folder, &field("folder"), cx);
        set_text(&self.url, &field("url"), cx);
        set_text(&self.username, &field("username"), cx);
        set_text(&self.remote, &field("remote"), cx);
        set_text(&self.path, &field("path"), cx);
        self.has_password = stored_password()
            .map(|secret| !secret.reveal().is_empty())
            .unwrap_or(false);
        // Never show the stored secret; an empty field keeps it on save.
        set_text(&self.password, "", cx);
    }

    fn save(&mut self, cx: &mut Context<SettingsPage>) {
        let entered = text_of(&self.password, cx);
        let password = if entered.trim().is_empty() {
            stored_password().unwrap_or_default()
        } else {
            hydra_cloud_save::provider::StoredSecret::new(&entered)
        };
        let config = match self.kind.as_str() {
            "web-dav" => json!({
                "kind": "web-dav",
                "url": text_of(&self.url, cx),
                "username": text_of(&self.username, cx),
                "password": password,
            }),
            "gdrive" | "onedrive" | "dropbox" => {
                let remote =
                    hydra_cloud_save::provider::remote_for(&self.kind).unwrap_or("helix-gdrive");
                json!({
                    "kind": "rclone",
                    "remote": format!("{remote}:"),
                    "path": "Helix",
                    "provider": self.kind,
                })
            }
            "rclone" => json!({
                "kind": "rclone",
                "remote": text_of(&self.remote, cx),
                "path": text_of(&self.path, cx),
                "provider": "rclone",
            }),
            _ => json!({
                "kind": "local",
                "folder": text_of(&self.folder, cx),
            }),
        };
        prefs::update(Map::from_iter([(CONFIG_KEY.to_string(), config)]), cx);
        self.status = Some(tr("settings.cloud_save_saved"));
        self.status_ok = true;
        cx.notify();
    }

    fn test(&mut self, cx: &mut Context<SettingsPage>) {
        if self.busy {
            return;
        }
        self.save(cx);
        self.busy = true;
        self.status = None;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "cloud-save-test",
            || {
                let db = app::db();
                hydra_cloud_save::provider::from_db(&db).and_then(|provider| provider.test())
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.cloud.busy = false;
                    page.cloud.status_ok = result.is_ok();
                    page.cloud.status = Some(if result.is_ok() {
                        tr("settings.cloud_save_test_ok")
                    } else {
                        tr("settings.cloud_save_test_failed")
                    });
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn connect(&mut self, cx: &mut Context<SettingsPage>) {
        if self.busy {
            return;
        }
        let provider = self.kind.clone();
        self.busy = true;
        self.status = Some(tr("settings.cloud_save_connecting"));
        self.status_ok = true;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "cloud-connect",
            move || hydra_cloud_save::provider::connect(&provider),
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.cloud.busy = false;
                    match result {
                        Ok(()) => {
                            page.cloud.save(cx);
                            page.cloud.status = Some(tr("settings.cloud_save_connected"));
                            page.cloud.status_ok = true;
                        }
                        Err(error) => {
                            log::error!("Cloud provider login failed: {error}");
                            page.cloud.status = Some(tr("settings.cloud_save_connect_failed"));
                            page.cloud.status_ok = false;
                        }
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    pub(super) fn panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<SettingsPage>,
    ) -> AnyElement {
        let kind = self.kind.clone();
        let options = provider_options();
        let provider = self.provider.render(
            "cloud-save-provider",
            options,
            &kind,
            false,
            window,
            cx,
            get_provider,
            on_provider,
        );
        let mut rows: Vec<AnyElement> = vec![
            group_title(tr("settings.cloud_save")).into_any_element(),
            div()
                .text_color(hex(theme::BODY))
                .child(tr("settings.cloud_save_description"))
                .into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_color(hex(theme::MUTED))
                        .child(tr("settings.cloud_save_provider")),
                )
                .child(provider)
                .into_any_element(),
        ];

        let connectable = matches!(kind.as_str(), "gdrive" | "onedrive" | "dropbox");
        if connectable {
            rows.push(
                div()
                    .text_size(px(11.67))
                    .text_color(hex(theme::MUTED))
                    .child(tr("settings.cloud_save_connect_hint"))
                    .into_any_element(),
            );
            rows.push(
                button("cloud-save-connect", ButtonTheme::Primary)
                    .disabled(self.busy)
                    .label(if self.busy {
                        tr("settings.cloud_save_connecting")
                    } else {
                        tr("settings.cloud_save_connect")
                    })
                    .on_click(
                        cx.listener(|page: &mut SettingsPage, _, _, cx| page.cloud.connect(cx)),
                    )
                    .into_any_element(),
            );
        }

        match kind.as_str() {
            "gdrive" | "onedrive" | "dropbox" => {}
            "web-dav" => {
                let password_len = text_of(&self.password, cx).chars().count();
                let weak = cx.entity().downgrade();
                rows.push(
                    div()
                        .text_size(px(11.67))
                        .text_color(hex(theme::MUTED))
                        .child(tr("settings.cloud_save_password_note"))
                        .into_any_element(),
                );
                rows.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(hex(theme::MUTED))
                                .child(tr("settings.cloud_save_url")),
                        )
                        .child(text_field(
                            "cloud-save-webdav-url",
                            &self.url,
                            "https://cloud.example.com/remote.php/dav/files/user/Helix",
                            FieldTheme::Primary,
                        ))
                        .child(
                            div()
                                .text_color(hex(theme::MUTED))
                                .child(tr("settings.cloud_save_username")),
                        )
                        .child(text_field(
                            "cloud-save-webdav-user",
                            &self.username,
                            tr("settings.cloud_save_username"),
                            FieldTheme::Primary,
                        ))
                        .child(
                            div()
                                .text_color(hex(theme::MUTED))
                                .child(tr("settings.cloud_save_password")),
                        )
                        .child(password_field(
                            "cloud-save-webdav-password",
                            &self.password,
                            password_len,
                            self.password_visible,
                            if self.has_password {
                                tr("settings.cloud_save_password_saved")
                            } else {
                                tr("settings.cloud_save_password")
                            },
                            FieldTheme::Primary,
                            move |_, cx| {
                                let _ = weak.update(cx, |page, cx| {
                                    page.cloud.password_visible = !page.cloud.password_visible;
                                    cx.notify();
                                });
                            },
                        ))
                        .into_any_element(),
                );
            }
            "rclone" => {
                rows.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(hex(theme::MUTED))
                                .child(tr("settings.cloud_save_remote")),
                        )
                        .child(text_field(
                            "cloud-save-rclone-remote",
                            &self.remote,
                            "gdrive:",
                            FieldTheme::Primary,
                        ))
                        .child(
                            div()
                                .text_color(hex(theme::MUTED))
                                .child(tr("settings.cloud_save_path")),
                        )
                        .child(text_field(
                            "cloud-save-rclone-path",
                            &self.path,
                            "Helix",
                            FieldTheme::Primary,
                        ))
                        .child(
                            div()
                                .text_size(px(11.67))
                                .text_color(hex(theme::BODY))
                                .child(tr("settings.cloud_save_rclone_hint")),
                        )
                        .into_any_element(),
                );
            }
            _ => {
                rows.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(hex(theme::MUTED))
                                .child(tr("settings.cloud_save_folder")),
                        )
                        .child(text_field(
                            "cloud-save-folder",
                            &self.folder,
                            "/home/you/HelixSaves",
                            FieldTheme::Primary,
                        ))
                        .into_any_element(),
                );
            }
        }

        rows.push(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    button("cloud-save-save", ButtonTheme::Primary)
                        .label(tr("settings.cloud_save_save"))
                        .on_click(
                            cx.listener(|page: &mut SettingsPage, _, _, cx| page.cloud.save(cx)),
                        ),
                )
                .child(
                    button("cloud-save-test", ButtonTheme::Outline)
                        .disabled(self.busy)
                        .label(tr("settings.cloud_save_test"))
                        .on_click(
                            cx.listener(|page: &mut SettingsPage, _, _, cx| page.cloud.test(cx)),
                        ),
                )
                .into_any_element(),
        );
        if let Some(status) = &self.status {
            rows.push(
                div()
                    .text_color(if self.status_ok {
                        hex(theme::SUCCESS)
                    } else {
                        hex(theme::ERROR)
                    })
                    .child(status.clone())
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .text_size(px(11.67))
                .text_color(hex(theme::BODY))
                .child(tr("settings.cloud_save_note"))
                .into_any_element(),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(rows)
            .into_any_element()
    }
}
