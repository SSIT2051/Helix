//! Settings -> Local profile: the name, avatar and banner used while signed
//! out. Everything is stored on this device.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};

use crate::app::{self, tr};
use crate::components::text_field::{FieldTheme, text_field, text_state};
use crate::components::{ButtonTheme, button, toast};
use crate::services::local_profile::{self, LocalProfile};
use crate::theme::{self, hex};
use crate::ui_thread;

pub struct State {
    name: Entity<EditableTextState>,
    avatar: Option<String>,
    banner: Option<String>,
    status: Option<SharedString>,
    _sub: gpui::Subscription,
}

fn file_name(path: &Option<String>) -> SharedString {
    path.as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string()
        .into()
}

impl State {
    pub fn new(cx: &mut Context<super::SettingsPage>) -> Self {
        let name = text_state(cx);
        let profile = local_profile::load().unwrap_or_default();
        name.update(cx, |field, cx| field.emplace(&profile.display_name, cx));
        let sub = cx.subscribe(
            &name,
            |page: &mut super::SettingsPage, _, _: &TextChanged, cx| {
                page.profile.status = None;
                cx.notify();
            },
        );
        Self {
            name,
            avatar: profile.avatar,
            banner: profile.banner,
            status: None,
            _sub: sub,
        }
    }

    fn pick_image(&mut self, kind: &'static str, cx: &mut Context<super::SettingsPage>) {
        let dir = app::core().native_dir.clone();
        let weak = cx.entity().downgrade();
        ui_thread::spawn(
            "local-profile-image",
            move || {
                let path = match std::env::var_os("HYDRA_DEV_PICK_FILE") {
                    Some(path) => PathBuf::from(path),
                    None => crate::services::file_dialog::FileDialog::new()
                        .add_filter(
                            "Image",
                            &["jpg", "jpeg", "png", "apng", "gif", "webp", "avif", "bmp"],
                        )
                        .pick_file()?,
                };
                Some(local_profile::import_image(&dir, &path, kind))
            },
            move |picked, cx| {
                let Some(result) = picked else { return };
                let _ = weak.update(cx, |page, cx| {
                    match result {
                        Ok(path) => {
                            if kind == "avatar" {
                                page.profile.avatar = Some(path);
                            } else {
                                page.profile.banner = Some(path);
                            }
                            page.profile.status = Some(tr("settings.local_profile_image_saved"));
                        }
                        Err(error) => {
                            log::error!("Failed to copy local profile image: {error}");
                            toast::show(
                                toast::Kind::Error,
                                tr("user_profile.image_process_failure"),
                                Some(SharedString::from(error)),
                                toast::DEFAULT_MS,
                                cx,
                            );
                        }
                    }
                    cx.notify();
                });
            },
        );
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<super::SettingsPage>) {
        let display_name = self.name.read(cx).as_str().trim().to_string();
        if let Some(error) = local_profile::display_name_error(&display_name) {
            self.status = Some(tr(error));
            cx.notify();
            return;
        }
        let profile = LocalProfile {
            display_name,
            avatar: self.avatar.clone(),
            banner: self.banner.clone(),
        };
        match local_profile::save(&profile) {
            Ok(()) => {
                local_profile::apply(cx);
                self.status = Some(tr("settings.local_profile_saved"));
            }
            Err(error) => {
                toast::show(
                    toast::Kind::Error,
                    tr("settings.local_profile_save_failed"),
                    Some(SharedString::from(error)),
                    toast::DEFAULT_MS,
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<super::SettingsPage>) {
        match local_profile::clear() {
            Ok(()) => {
                self.name.update(cx, |field, cx| field.emplace("", cx));
                self.avatar = None;
                self.banner = None;
                self.status = Some(tr("settings.local_profile_cleared"));
                local_profile::apply(cx);
            }
            Err(error) => {
                toast::show(
                    toast::Kind::Error,
                    tr("settings.local_profile_save_failed"),
                    Some(SharedString::from(error)),
                    toast::DEFAULT_MS,
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn image_row(
        &self,
        id: &'static str,
        label: SharedString,
        path: &Option<String>,
        kind: &'static str,
        cx: &mut Context<super::SettingsPage>,
    ) -> AnyElement {
        let name = file_name(path);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_color(hex(theme::BODY)).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button(id, ButtonTheme::Outline)
                            .glyph("upload", 16.)
                            .label(tr("settings.local_profile_choose_image"))
                            .on_click(cx.listener(
                                move |page: &mut super::SettingsPage, _, _, cx| {
                                    page.profile.pick_image(kind, cx)
                                },
                            )),
                    )
                    .when(path.is_some(), |d| {
                        d.child(
                            button((id, 1usize), ButtonTheme::Outline)
                                .glyph("trash-16", 16.)
                                .label(tr("settings.local_profile_remove_image"))
                                .on_click(cx.listener(
                                    move |page: &mut super::SettingsPage, _, _, cx| {
                                        if kind == "avatar" {
                                            page.profile.avatar = None;
                                        } else {
                                            page.profile.banner = None;
                                        }
                                        cx.notify();
                                    },
                                )),
                        )
                    })
                    .when(!name.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.67))
                                .text_color(hex(theme::MUTED))
                                .child(name),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<super::SettingsPage>,
    ) -> AnyElement {
        let name_error = local_profile::display_name_error(&self.name.read(cx).as_str());
        let mut rows: Vec<AnyElement> = vec![
            super::group_title(tr("settings.local_profile")).into_any_element(),
            div()
                .text_color(hex(theme::BODY))
                .child(tr("settings.local_profile_description"))
                .into_any_element(),
            super::field_labeled(
                tr("settings.local_profile_name"),
                text_field(
                    "local-profile-name",
                    &self.name,
                    tr("settings.local_profile_name_placeholder"),
                    FieldTheme::Primary,
                ),
            )
            .into_any_element(),
        ];
        if let Some(error) = name_error {
            rows.push(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(hex(theme::ERROR))
                    .child(tr(error))
                    .into_any_element(),
            );
        }
        rows.push(self.image_row(
            "local-profile-avatar",
            tr("settings.local_profile_avatar"),
            &self.avatar,
            "avatar",
            cx,
        ));
        rows.push(self.image_row(
            "local-profile-banner",
            tr("settings.local_profile_banner"),
            &self.banner,
            "banner",
            cx,
        ));
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("local-profile-save", ButtonTheme::Primary)
                        .label(tr("settings.local_profile_save"))
                        .on_click(cx.listener(|page: &mut super::SettingsPage, _, _, cx| {
                            page.profile.save(cx)
                        })),
                )
                .child(
                    button("local-profile-clear", ButtonTheme::Danger)
                        .label(tr("settings.local_profile_clear"))
                        .on_click(cx.listener(|page: &mut super::SettingsPage, _, _, cx| {
                            page.profile.clear(cx)
                        })),
                )
                .children(self.status.clone().map(|status| {
                    div()
                        .text_size(px(11.67))
                        .text_color(hex(theme::MUTED))
                        .child(status)
                }))
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(rows)
            .into_any_element()
    }
}
