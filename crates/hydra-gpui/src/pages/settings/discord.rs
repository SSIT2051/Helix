//! Settings -> Discord: the optional Rich Presence connection. The user
//! supplies their own public Discord application id; Helix reads no token.

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};
use hydra_core::discord_presence::{self, PresenceConfig};

use super::SettingsPage;
use crate::app::tr;
use crate::components::checkbox::checkbox;
use crate::components::text_field::{FieldTheme, text_field, text_state};
use crate::components::{ButtonTheme, button};
use crate::services::discord_presence as service;
use crate::theme::{self, hex};

pub struct State {
    enabled: bool,
    application_id: Entity<EditableTextState>,
    status: Option<SharedString>,
    _sub: gpui::Subscription,
}

impl State {
    pub fn new(cx: &mut Context<SettingsPage>) -> Self {
        let application_id = text_state(cx);
        let config = service::load();
        let enabled = config.enabled;
        application_id.update(cx, |field, cx| field.emplace(&config.application_id, cx));
        let sub = cx.subscribe(
            &application_id,
            |page: &mut SettingsPage, _, _: &TextChanged, cx| {
                page.discord.status = None;
                cx.notify();
            },
        );
        Self {
            enabled,
            application_id,
            status: None,
            _sub: sub,
        }
    }

    fn save(&mut self, cx: &mut Context<SettingsPage>) {
        let application_id = self.application_id.read(cx).as_str().trim().to_string();
        if self.enabled && !discord_presence::valid_application_id(&application_id) {
            self.status = Some(tr("settings.discord_invalid_id"));
            cx.notify();
            return;
        }
        let config = PresenceConfig {
            enabled: self.enabled,
            application_id,
            ..PresenceConfig::default()
        };
        service::save(&config, cx);
        self.status = Some(tr("settings.discord_saved"));
        cx.notify();
    }

    pub(super) fn panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<SettingsPage>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(super::group_title(tr("settings.discord_presence")))
            .child(
                div()
                    .text_color(hex(theme::BODY))
                    .child(tr("settings.discord_description")),
            )
            .child(
                checkbox(
                    "discord-presence-enabled",
                    self.enabled,
                    tr("settings.discord_enabled"),
                    false,
                )
                .on_click(cx.listener(|page: &mut SettingsPage, _, _, cx| {
                    page.discord.enabled = !page.discord.enabled;
                    page.discord.status = None;
                    cx.notify();
                })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(hex(theme::MUTED))
                            .child(tr("settings.discord_application_id")),
                    )
                    .child(text_field(
                        "discord-application-id",
                        &self.application_id,
                        "123456789012345678",
                        FieldTheme::Primary,
                    ))
                    .child(
                        div()
                            .text_size(px(11.67))
                            .text_color(hex(theme::MUTED))
                            .child(tr("settings.discord_application_id_hint")),
                    ),
            )
            .child(
                button("discord-save", ButtonTheme::Primary)
                    .label(tr("settings.discord_save"))
                    .on_click(
                        cx.listener(|page: &mut SettingsPage, _, _, cx| page.discord.save(cx)),
                    ),
            )
            .when(self.status.is_some(), |d| {
                d.child(
                    div()
                        .text_color(hex(theme::MUTED))
                        .child(self.status.clone().unwrap_or_default()),
                )
            })
            .into_any_element()
    }
}
