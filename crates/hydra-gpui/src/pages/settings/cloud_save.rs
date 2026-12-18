//! Settings → Cloud Save: choose where Helix keeps game saves.
//!
//! The save engine talks to the provider directly, so no Hydra account or
//! subscription is involved. Local folders, WebDAV (Nextcloud, Synology,
//! VPS/NAS), native Google Drive/OneDrive/Dropbox OAuth and Helix Cloud
//! (Supabase, private per-user folder) are supported.

use std::sync::OnceLock;

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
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
    oauth_client_id: Entity<EditableTextState>,
    oauth_client_secret: Entity<EditableTextState>,
    oauth_secret_visible: bool,
    has_oauth_secret: bool,
    helix_username: Entity<EditableTextState>,
    helix_password: Entity<EditableTextState>,
    helix_password_visible: bool,
    helix_email: Entity<EditableTextState>,
    account: Option<hydra_helix_account::Session>,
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
            SelectOption::new("helix-cloud", tr("settings.cloud_save_helix_cloud")),
        ]
    })
}

fn stored_oauth_secret() -> Option<hydra_cloud_save::provider::StoredSecret> {
    prefs::get()
        .get(CONFIG_KEY)
        .cloned()
        .and_then(|config| config.get("client_secret").cloned())
        .and_then(|value| serde_json::from_value(value).ok())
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

fn account_error(error: &hydra_helix_account::Error) -> SharedString {
    match error.0.as_str() {
        "helix_username_taken" => tr("settings.cloud_save_account_taken"),
        "helix_invalid_credentials" => tr("settings.cloud_save_account_invalid"),
        "helix_username_invalid" => tr("settings.cloud_save_account_username_invalid"),
        "helix_password_short" => tr("settings.cloud_save_account_password_short"),
        "helix_account_required" => tr("settings.cloud_save_account_required"),
        _ => tr("settings.cloud_save_account_failed"),
    }
}

impl State {
    pub fn new(cx: &mut Context<SettingsPage>) -> Self {
        let folder = text_state(cx);
        let url = text_state(cx);
        let username = text_state(cx);
        let password = text_state(cx);
        let oauth_client_id = text_state(cx);
        let oauth_client_secret = text_state(cx);
        let helix_username = text_state(cx);
        let helix_password = text_state(cx);
        let helix_email = text_state(cx);
        let password_sub = cx
            .subscribe(&password, |_: &mut SettingsPage, _, _: &TextChanged, cx| {
                cx.notify()
            });
        let helix_password_sub = cx.subscribe(
            &helix_password,
            |_: &mut SettingsPage, _, _: &TextChanged, cx| cx.notify(),
        );
        let mut state = Self {
            kind: "local".to_string(),
            provider: Select::default(),
            folder,
            url,
            username,
            password,
            password_visible: false,
            has_password: false,
            oauth_client_id,
            oauth_client_secret,
            oauth_secret_visible: false,
            has_oauth_secret: false,
            helix_username,
            helix_password,
            helix_password_visible: false,
            helix_email,
            account: None,
            busy: false,
            status: None,
            status_ok: true,
            _subs: vec![password_sub, helix_password_sub],
        };
        state.load(cx);
        state
    }

    fn load(&mut self, cx: &mut Context<SettingsPage>) {
        self.account = hydra_helix_account::current(&app::db());
        let Some(config) = prefs::get().get(CONFIG_KEY).cloned() else {
            return;
        };
        self.kind = config
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("local")
            .to_string();
        if self.kind == "rclone" {
            self.kind = config
                .get("provider")
                .and_then(Value::as_str)
                .filter(|provider| matches!(*provider, "gdrive" | "onedrive" | "dropbox"))
                .unwrap_or("local")
                .to_string();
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
        set_text(&self.oauth_client_id, &field("client_id"), cx);
        self.has_oauth_secret = config
            .get("client_secret")
            .cloned()
            .and_then(|value| {
                serde_json::from_value::<hydra_cloud_save::provider::StoredSecret>(value).ok()
            })
            .map(|secret| !secret.reveal().is_empty())
            .unwrap_or(false);
        self.has_password = stored_password()
            .map(|secret| !secret.reveal().is_empty())
            .unwrap_or(false);
        // Never show the stored secret; an empty field keeps it on save.
        set_text(&self.password, "", cx);
        set_text(&self.oauth_client_secret, "", cx);
        set_text(&self.helix_password, "", cx);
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
                let mut config = Map::new();
                config.insert("kind".into(), json!(self.kind));
                let client_id = text_of(&self.oauth_client_id, cx);
                if !client_id.trim().is_empty() {
                    config.insert("client_id".into(), json!(client_id.trim()));
                }
                let existing = prefs::get();
                let same_provider = existing
                    .get(CONFIG_KEY)
                    .and_then(|config| config.get("kind"))
                    .and_then(Value::as_str)
                    == Some(self.kind.as_str());
                let entered = text_of(&self.oauth_client_secret, cx);
                let secret = if entered.trim().is_empty() {
                    if same_provider {
                        stored_oauth_secret()
                    } else {
                        None
                    }
                } else {
                    Some(hydra_cloud_save::provider::StoredSecret::new(&entered))
                };
                if let Some(secret) = secret {
                    config.insert("client_secret".into(), json!(secret));
                }
                if same_provider {
                    if let Some(token) = existing
                        .get(CONFIG_KEY)
                        .and_then(|config| config.get("refresh_token"))
                        .cloned()
                    {
                        config.insert("refresh_token".into(), token);
                    }
                }
                Value::Object(config)
            }
            "helix-cloud" => json!({ "kind": "helix-cloud" }),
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
        self.save(cx);
        let provider = self.kind.clone();
        self.busy = true;
        self.status = Some(tr("settings.cloud_save_connecting"));
        self.status_ok = true;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "cloud-connect",
            move || {
                let db = app::db();
                hydra_cloud_save::provider::connect(&db, &provider)
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.cloud.busy = false;
                    match result {
                        Ok(()) => {
                            page.cloud.load(cx);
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

    fn sign_in(&mut self, cx: &mut Context<SettingsPage>) {
        if self.busy {
            return;
        }
        let username = text_of(&self.helix_username, cx);
        let password = text_of(&self.helix_password, cx);
        self.busy = true;
        self.status = Some(tr("settings.cloud_save_account_signing_in"));
        self.status_ok = true;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "helix-account-sign-in",
            move || {
                let db = app::db();
                hydra_helix_account::sign_in(&db, &username, &password)
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.cloud.busy = false;
                    match result {
                        Ok(session) => {
                            page.cloud.account = Some(session);
                            page.cloud.kind = "helix-cloud".to_string();
                            set_text(&page.cloud.helix_password, "", cx);
                            page.cloud.save(cx);
                            page.cloud.status = Some(tr("settings.cloud_save_account_signed_in"));
                            page.cloud.status_ok = true;
                        }
                        Err(error) => {
                            log::error!("Helix account sign in failed: {error}");
                            page.cloud.status = Some(account_error(&error));
                            page.cloud.status_ok = false;
                        }
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn sign_up(&mut self, cx: &mut Context<SettingsPage>) {
        if self.busy {
            return;
        }
        let username = text_of(&self.helix_username, cx);
        let password = text_of(&self.helix_password, cx);
        let email = text_of(&self.helix_email, cx);
        self.busy = true;
        self.status = Some(tr("settings.cloud_save_account_creating"));
        self.status_ok = true;
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "helix-account-sign-up",
            move || {
                let db = app::db();
                let email = email.trim();
                hydra_helix_account::sign_up(
                    &db,
                    &username,
                    &password,
                    (!email.is_empty()).then_some(email),
                )
            },
            move |result, cx| {
                let _ = weak.update(cx, |page, cx| {
                    page.cloud.busy = false;
                    match result {
                        Ok(session) => {
                            page.cloud.account = Some(session);
                            page.cloud.kind = "helix-cloud".to_string();
                            set_text(&page.cloud.helix_password, "", cx);
                            page.cloud.save(cx);
                            page.cloud.status = Some(tr("settings.cloud_save_account_created"));
                            page.cloud.status_ok = true;
                        }
                        Err(error) => {
                            log::error!("Helix account sign up failed: {error}");
                            page.cloud.status = Some(account_error(&error));
                            page.cloud.status_ok = false;
                        }
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn sign_out(&mut self, cx: &mut Context<SettingsPage>) {
        hydra_helix_account::sign_out(&app::db());
        self.account = None;
        self.status = Some(tr("settings.cloud_save_account_signed_out"));
        self.status_ok = true;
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
            let secret_len = text_of(&self.oauth_client_secret, cx).chars().count();
            let weak = cx.entity().downgrade();
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(11.67))
                            .text_color(hex(theme::MUTED))
                            .child(tr("settings.cloud_save_connect_hint")),
                    )
                    .child(text_field(
                        "cloud-save-oauth-client-id",
                        &self.oauth_client_id,
                        tr("settings.cloud_save_oauth_client_id"),
                        FieldTheme::Primary,
                    ))
                    .child(password_field(
                        "cloud-save-oauth-client-secret",
                        &self.oauth_client_secret,
                        secret_len,
                        self.oauth_secret_visible,
                        if self.has_oauth_secret {
                            tr("settings.cloud_save_oauth_secret_saved")
                        } else {
                            tr("settings.cloud_save_oauth_client_secret")
                        },
                        FieldTheme::Primary,
                        move |_, cx| {
                            let _ = weak.update(cx, |page, cx| {
                                page.cloud.oauth_secret_visible = !page.cloud.oauth_secret_visible;
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(11.67))
                            .text_color(hex(theme::MUTED))
                            .child(tr("settings.cloud_save_oauth_hint")),
                    )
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
            "helix-cloud" => {
                if let Some(account) = &self.account {
                    rows.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_color(hex(theme::BODY))
                                    .child(format!("@{0}", account.username)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.67))
                                    .text_color(hex(theme::MUTED))
                                    .child(tr("settings.cloud_save_helix_cloud_hint")),
                            )
                            .child(
                                button("helix-account-sign-out", ButtonTheme::Outline)
                                    .label(tr("settings.cloud_save_account_sign_out"))
                                    .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                                        page.cloud.sign_out(cx)
                                    })),
                            )
                            .into_any_element(),
                    );
                } else {
                    let password_len = text_of(&self.helix_password, cx).chars().count();
                    let weak = cx.entity().downgrade();
                    rows.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(11.67))
                                    .text_color(hex(theme::MUTED))
                                    .child(tr("settings.cloud_save_account_hint")),
                            )
                            .child(text_field(
                                "helix-account-username",
                                &self.helix_username,
                                tr("settings.cloud_save_account_username"),
                                FieldTheme::Primary,
                            ))
                            .child(password_field(
                                "helix-account-password",
                                &self.helix_password,
                                password_len,
                                self.helix_password_visible,
                                tr("settings.cloud_save_account_password"),
                                FieldTheme::Primary,
                                move |_, cx| {
                                    let _ = weak.update(cx, |page, cx| {
                                        page.cloud.helix_password_visible =
                                            !page.cloud.helix_password_visible;
                                        cx.notify();
                                    });
                                },
                            ))
                            .child(text_field(
                                "helix-account-email",
                                &self.helix_email,
                                tr("settings.cloud_save_account_email"),
                                FieldTheme::Primary,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .child(
                                        button("helix-account-sign-in", ButtonTheme::Primary)
                                            .disabled(self.busy)
                                            .label(tr("settings.cloud_save_account_sign_in"))
                                            .on_click(cx.listener(
                                                |page: &mut SettingsPage, _, _, cx| {
                                                    page.cloud.sign_in(cx)
                                                },
                                            )),
                                    )
                                    .child(
                                        button("helix-account-sign-up", ButtonTheme::Outline)
                                            .disabled(self.busy)
                                            .label(tr("settings.cloud_save_account_create"))
                                            .on_click(cx.listener(
                                                |page: &mut SettingsPage, _, _, cx| {
                                                    page.cloud.sign_up(cx)
                                                },
                                            )),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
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
                        hex(theme::DANGER)
                    })
                    .child(status.clone())
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(rows)
            .into_any_element()
    }
}
