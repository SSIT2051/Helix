//! Settings -> Local profile: the name, avatar and banner used while signed
//! out. Everything is stored on this device.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div,
    img, prelude::*, px, svg,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};

use crate::anim_image::Picture;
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
    avatar_picture: Option<Picture>,
    banner_picture: Option<Picture>,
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
        let mut state = Self {
            name,
            avatar: profile.avatar,
            banner: profile.banner,
            avatar_picture: None,
            banner_picture: None,
            status: None,
            _sub: sub,
        };
        state.load_pictures(cx);
        state
    }

    /// Load the current files as pictures, so the preview plays an animated
    /// GIF, WebP or APNG exactly as the sidebar will.
    fn load_pictures(&mut self, cx: &mut Context<super::SettingsPage>) {
        self.avatar_picture = None;
        self.banner_picture = None;
        if let Some(path) = self.avatar.clone() {
            self.load_picture(path, true, cx);
        }
        if let Some(path) = self.banner.clone() {
            self.load_picture(path, false, cx);
        }
    }

    fn load_picture(&mut self, path: String, avatar: bool, cx: &mut Context<super::SettingsPage>) {
        let weak = cx.entity().downgrade();
        let expected = path.clone();
        let device = ((if avatar { 72.0 } else { 1200.0 }) * app::scale()).ceil() as u32;
        crate::images::load_processed_animated(
            format!("local:{path}"),
            move |img| {
                if avatar {
                    crate::anim_image::fill(img.into_rgba8(), device, device)
                } else {
                    crate::anim_image::fit_width(img.into_rgba8(), device)
                }
            },
            move |picture, cx| {
                let _ = weak.update(cx, |page, cx| {
                    let current = if avatar {
                        page.profile.avatar.as_deref()
                    } else {
                        page.profile.banner.as_deref()
                    };
                    if current == Some(expected.as_str()) {
                        if avatar {
                            page.profile.avatar_picture = Some(picture);
                        } else {
                            page.profile.banner_picture = Some(picture);
                        }
                        cx.notify();
                    }
                });
            },
        );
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
                            let avatar = kind == "avatar";
                            if avatar {
                                page.profile.avatar = Some(path.clone());
                            } else {
                                page.profile.banner = Some(path.clone());
                            }
                            page.profile.load_picture(path, avatar, cx);
                            page.profile.status = Some(tr("settings.local_profile_image_saved"));
                        }
                        Err(error) => {
                            log::error!("Failed to copy local profile image: {error}");
                            let message = if error == "user_profile.image_too_large_avatar" {
                                crate::app::tr_with(
                                    &error,
                                    &[(
                                        "size",
                                        hydra_i18n::Arg::Number(local_profile::MAX_IMAGE_MB as f64),
                                    )],
                                )
                            } else if error.starts_with("user_profile.") {
                                tr(&error)
                            } else {
                                SharedString::from(error)
                            };
                            toast::show(
                                toast::Kind::Error,
                                tr("user_profile.image_process_failure"),
                                Some(message),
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
                self.avatar_picture = None;
                self.banner_picture = None;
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

    /// The local profile as the sidebar will show it: the banner behind the
    /// avatar, both playing when the files are animated.
    fn preview(&self, name: SharedString) -> AnyElement {
        let banner = self.banner_picture.clone();
        let has_banner = banner.is_some();
        let avatar = self.avatar_picture.clone();
        div()
            .relative()
            .h(px(132.))
            .w_full()
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(theme::border())
            .bg(hex(theme::DARK_BACKGROUND))
            .when_some(banner, |d, picture| {
                d.child(
                    img(picture)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(gpui::ObjectFit::Cover),
                )
            })
            .when(!has_banner, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(hex(theme::BRAND_RED_DEEP))
                        .opacity(0.35),
                )
            })
            .child(
                div()
                    .absolute()
                    .left(px(16.))
                    .right(px(16.))
                    .bottom(px(12.))
                    .flex()
                    .items_end()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(72.))
                            .flex_none()
                            .rounded(px(8.))
                            .border_2()
                            .border_color(theme::border())
                            .bg(hex(theme::BACKGROUND))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| match avatar {
                                Some(picture) => d.child(
                                    img(picture).size_full().object_fit(gpui::ObjectFit::Cover),
                                ),
                                None => d.child(
                                    svg()
                                        .path(crate::assets::icon("person"))
                                        .size(px(32.))
                                        .text_color(hex(theme::MUTED)),
                                ),
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .pb(px(6.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(hex(theme::BODY))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.67))
                                    .text_color(hex(theme::MUTED))
                                    .child(tr("settings.local_profile")),
                            ),
                    ),
            )
            .into_any_element()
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
                                            page.profile.avatar_picture = None;
                                        } else {
                                            page.profile.banner = None;
                                            page.profile.banner_picture = None;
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
        let name = {
            let name = self.name.read(cx).as_str().trim().to_string();
            if name.is_empty() {
                tr("settings.local_profile")
            } else {
                name.into()
            }
        };
        let mut rows: Vec<AnyElement> = vec![
            super::group_title(tr("settings.local_profile")).into_any_element(),
            div()
                .text_color(hex(theme::BODY))
                .child(tr("settings.local_profile_description"))
                .into_any_element(),
            self.preview(name),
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
