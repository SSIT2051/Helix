//! Profile customization: the preferences-backed store and the customize
//! modal. The data contract lives in `hydra-core`; this module only edits it
//! and keeps it on this device until the user connects user-data storage.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, img, prelude::*, px,
};
use gpui_elements::editable_text::{EditableTextState, TextChanged};
use hydra_core::profile_customization::{
    self as model, AssetFormat, AssetSource, CustomizationAsset, CustomizationKind,
    ProfileCustomization,
};
use serde_json::Map;

use crate::app::{self, tr};
use crate::components::modal::{ModalAnim, ModalSpec, modal_frame_sized};
use crate::components::text_field::{FieldTheme, text_field, text_state};
use crate::components::{ButtonTheme, button};
use crate::services::prefs;
use crate::theme::{self, hex};

const KEY: &str = "helixProfileCustomization";
const WIDTH: f32 = 480.;
static REVISION: AtomicU64 = AtomicU64::new(0);

pub fn revision() -> u64 {
    REVISION.load(Ordering::Relaxed)
}

pub fn load() -> ProfileCustomization {
    app::preferences()
        .get(KEY)
        .and_then(|value| serde_json::from_value::<ProfileCustomization>(value.clone()).ok())
        .filter(|customization| customization.validate().is_ok())
        .unwrap_or_default()
}

pub fn save(customization: &ProfileCustomization, cx: &mut App) -> Result<(), String> {
    customization
        .validate()
        .map_err(|error| error.code.to_string())?;
    let mut patch = Map::new();
    patch.insert(
        KEY.to_string(),
        serde_json::to_value(customization).map_err(|error| error.to_string())?,
    );
    prefs::update(patch, cx);
    REVISION.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

pub fn clear(cx: &mut App) {
    prefs::remove(&[KEY], cx);
    REVISION.fetch_add(1, Ordering::Relaxed);
}

/// `#rrggbb` to the hero's color array.
pub fn rgba(value: &str) -> [u8; 4] {
    let text = value.trim().trim_start_matches('#');
    if text.len() != 6 {
        return [29, 34, 8, 255];
    }
    let channel = |index: usize| u8::from_str_radix(&text[index..index + 2], 16).unwrap_or(0);
    [channel(0), channel(2), channel(4), 255]
}

/// Where imported assets live on this device.
pub fn assets_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("Helix").join("profile-assets"))
}

/// The local file behind an asset, when it is still there.
pub fn asset_path(asset: &CustomizationAsset) -> Option<PathBuf> {
    model::safe_file_name(&asset.file_name).ok()?;
    let path = assets_dir()?.join(&asset.file_name);
    path.is_file().then_some(path)
}

fn import_filters(kind: CustomizationKind) -> (&'static str, &'static [&'static str]) {
    match kind {
        CustomizationKind::Avatar | CustomizationKind::Banner => {
            ("Images", &["png", "jpg", "jpeg", "webp", "gif"])
        }
        CustomizationKind::Decoration => ("Decoration", &["png", "webp", "apng"]),
        CustomizationKind::Border | CustomizationKind::Widget => {
            ("Border or widget", &["png", "webp", "css"])
        }
        CustomizationKind::Theme => ("Theme", &["css"]),
        CustomizationKind::Effect | CustomizationKind::Nameplate => {
            ("Animation", &["apng", "webm", "mp4"])
        }
    }
}

fn import_asset(
    customization: &mut ProfileCustomization,
    kind: CustomizationKind,
    path: &std::path::Path,
) -> Result<(), String> {
    let format = path
        .extension()
        .and_then(|ext| ext.to_str())
        .and_then(AssetFormat::from_extension)
        .ok_or_else(|| "profile_customization.asset_format".to_string())?;
    let size = std::fs::metadata(path)
        .map_err(|_| "profile_customization.asset_read".to_string())?
        .len();
    let (width, height) = if format == AssetFormat::Css {
        (1, 1)
    } else {
        image::image_dimensions(path)
            .map_err(|_| "profile_customization.asset_dimensions".to_string())?
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let id = format!("user-{nanos}");
    let file_name = format!("{id}.{}", format.extension());
    let asset = CustomizationAsset {
        id: id.clone(),
        kind,
        format,
        file_name: file_name.clone(),
        size,
        width,
        height,
        duration_ms: None,
        source: AssetSource::User,
    };
    model::validate_asset(&asset)
        .map_err(|error| format!("profile_customization.{}", error.code))?;
    let dir = assets_dir().ok_or_else(|| "profile_customization.asset_dir".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|_| "profile_customization.asset_dir".to_string())?;
    std::fs::copy(path, dir.join(&file_name))
        .map_err(|_| "profile_customization.asset_write".to_string())?;
    customization
        .set(asset)
        .map_err(|error| format!("profile_customization.{}", error.code))?;
    Ok(())
}

struct Open {
    anim: ModalAnim,
}

pub struct ProfileCustomizationModal {
    current: OpenState,
    open: Option<Open>,
    focus: FocusHandle,
}

struct OpenState {
    customization: ProfileCustomization,
    primary: Entity<EditableTextState>,
    accent: Entity<EditableTextState>,
    status: Option<SharedString>,
    _subs: Vec<gpui::Subscription>,
}

struct CustomizationGlobal(Entity<ProfileCustomizationModal>);

impl Global for CustomizationGlobal {}

pub fn install(cx: &mut App) {
    let entity = cx.new(|cx| {
        let primary = text_state(cx);
        let accent = text_state(cx);
        let modal = ProfileCustomizationModal {
            current: OpenState {
                customization: ProfileCustomization::default(),
                primary,
                accent,
                status: None,
                _subs: Vec::new(),
            },
            open: None,
            focus: cx.focus_handle(),
        };
        modal
    });
    cx.set_global(CustomizationGlobal(entity));
}

pub fn entity(cx: &App) -> Option<Entity<ProfileCustomizationModal>> {
    cx.try_global::<CustomizationGlobal>()
        .map(|global| global.0.clone())
}

pub fn open(cx: &mut App) {
    let Some(entity) = entity(cx) else { return };
    entity.update(cx, |modal, cx| {
        let customization = load();
        modal.current.customization = customization.clone();
        modal.current.primary.update(cx, |field, cx| {
            field.emplace(&customization.primary_color, cx)
        });
        modal.current.accent.update(cx, |field, cx| {
            field.emplace(&customization.accent_color, cx)
        });
        modal.current.status = None;
        if modal.current._subs.is_empty() {
            let primary = modal.current.primary.clone();
            let accent = modal.current.accent.clone();
            let primary_sub = cx.subscribe(&primary, |modal, _, _: &TextChanged, cx| {
                modal.current.status = None;
                cx.notify();
            });
            let accent_sub = cx.subscribe(&accent, |modal, _, _: &TextChanged, cx| {
                modal.current.status = None;
                cx.notify();
            });
            modal.current._subs = vec![primary_sub, accent_sub];
        }
        modal.open = Some(Open {
            anim: ModalAnim::opening(),
        });
        cx.notify();
    });
}

impl ProfileCustomizationModal {
    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.open.as_mut() {
            open.anim.close();
        }
        cx.notify();
    }

    fn save_colors(&mut self, cx: &mut Context<Self>) {
        let primary = self.current.primary.read(cx).as_str().trim().to_string();
        let accent = self.current.accent.read(cx).as_str().trim().to_string();
        if model::color(&primary).is_err() || model::color(&accent).is_err() {
            self.current.status = Some(tr("profile_customization.invalid_color"));
            cx.notify();
            return;
        }
        self.current.customization.primary_color = primary;
        self.current.customization.accent_color = accent;
        self.current.customization.updated_at = now();
        match save(&self.current.customization, cx) {
            Ok(()) => {
                self.current.status = Some(tr("profile_customization.saved"));
                crate::shell::animating();
            }
            Err(error) => {
                log::error!("profile customization save: {error}");
                self.current.status = Some(tr("profile_customization.save_failed"));
            }
        }
        cx.notify();
    }

    fn import_asset(&mut self, kind: CustomizationKind, cx: &mut Context<Self>) {
        let (label, extensions) = import_filters(kind);
        let Some(path) = crate::services::file_dialog::FileDialog::new()
            .add_filter(label, extensions)
            .pick_file()
        else {
            return;
        };
        match import_asset(&mut self.current.customization, kind, &path) {
            Ok(()) => {
                self.current.customization.updated_at = now();
                match save(&self.current.customization, cx) {
                    Ok(()) => {
                        self.current.status = Some(tr("profile_customization.asset_imported"))
                    }
                    Err(error) => {
                        log::error!("profile customization asset save: {error}");
                        self.current.status = Some(tr("profile_customization.save_failed"));
                    }
                }
                crate::shell::animating();
            }
            Err(key) => {
                log::warn!("profile customization asset rejected: {key}");
                self.current.status = Some(tr(&key));
            }
        }
        cx.notify();
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let Some(path) = crate::services::file_dialog::FileDialog::new()
            .add_filter("Helix customization", &["json"])
            .pick_file()
        else {
            return;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                log::error!("profile customization read: {error}");
                self.current.status = Some(tr("profile_customization.invalid_manifest"));
                cx.notify();
                return;
            }
        };
        match ProfileCustomization::import_json(&text) {
            Ok(mut customization) => {
                customization.updated_at = now();
                self.current.customization = customization.clone();
                self.current.primary.update(cx, |field, cx| {
                    field.emplace(&customization.primary_color, cx)
                });
                self.current.accent.update(cx, |field, cx| {
                    field.emplace(&customization.accent_color, cx)
                });
                if let Err(error) = save(&customization, cx) {
                    log::error!("profile customization save: {error}");
                    self.current.status = Some(tr("profile_customization.save_failed"));
                } else {
                    self.current.status = Some(tr("profile_customization.imported"));
                }
            }
            Err(error) => {
                log::error!("profile customization import: {error}");
                self.current.status = Some(tr("profile_customization.invalid_manifest"));
            }
        }
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let json = match self.current.customization.export_json() {
            Ok(json) => json,
            Err(error) => {
                log::error!("profile customization export: {error}");
                self.current.status = Some(tr("profile_customization.export_failed"));
                cx.notify();
                return;
            }
        };
        let Some(path) = crate::services::file_dialog::FileDialog::new()
            .set_file_name("helix-profile-customization.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, json) {
            Ok(()) => self.current.status = Some(tr("profile_customization.exported")),
            Err(error) => {
                log::error!("profile customization write: {error}");
                self.current.status = Some(tr("profile_customization.export_failed"));
            }
        }
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        clear(cx);
        self.current.customization = ProfileCustomization::default();
        self.current
            .primary
            .update(cx, |field, cx| field.emplace("#1d2208", cx));
        self.current
            .accent
            .update(cx, |field, cx| field.emplace("#729b1b", cx));
        self.current.status = Some(tr("profile_customization.cleared"));
        crate::shell::animating();
        cx.notify();
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

impl Render for ProfileCustomizationModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if self.open.as_ref().is_some_and(|open| open.anim.done(now)) {
            self.open = None;
        }
        let Some(open) = self.open.as_ref() else {
            return div().into_any_element();
        };
        if open.anim.running(now) {
            window.request_animation_frame();
        }
        if !self.focus.contains_focused(window, cx) && !open.anim.closing {
            window.focus(&self.focus, cx);
        }
        let anim = open.anim.clone();
        let asset_count = self.current.customization.assets().count();
        let asset_text = if asset_count == 0 {
            tr("profile_customization.no_assets")
        } else {
            app::tr_with(
                "profile_customization.assets",
                &[("count", asset_count.to_string().into())],
            )
        };
        let previews = self
            .current
            .customization
            .assets()
            .filter_map(|asset| {
                asset_path(asset)
                    .map(|path| (asset.kind, SharedString::from(path.to_string_lossy())))
            })
            .collect::<Vec<_>>();
        let body =
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(tr("profile_customization.description")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(tr("profile_customization.primary"))
                        .child(text_field(
                            "customization-primary",
                            &self.current.primary,
                            "#1d2208",
                            FieldTheme::Primary,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(tr("profile_customization.accent"))
                        .child(text_field(
                            "customization-accent",
                            &self.current.accent,
                            "#729b1b",
                            FieldTheme::Primary,
                        )),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(hex(theme::MUTED))
                        .child(asset_text),
                )
                .when(!previews.is_empty(), |d| {
                    d.child(div().flex().flex_wrap().gap(px(6.)).children(
                        previews.into_iter().map(|(kind, path)| {
                            img(path)
                                .size(px(44.))
                                .rounded(px(4.))
                                .object_fit(gpui::ObjectFit::Cover)
                                .id(SharedString::from(format!("custom-asset-{kind:?}")))
                        }),
                    ))
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            button("customization-avatar", ButtonTheme::Outline)
                                .label(tr("profile_customization.add_avatar"))
                                .on_click(cx.listener(|modal, _, _, cx| {
                                    modal.import_asset(CustomizationKind::Avatar, cx)
                                })),
                        )
                        .child(
                            button("customization-banner", ButtonTheme::Outline)
                                .label(tr("profile_customization.add_banner"))
                                .on_click(cx.listener(|modal, _, _, cx| {
                                    modal.import_asset(CustomizationKind::Banner, cx)
                                })),
                        )
                        .child(
                            button("customization-decoration", ButtonTheme::Outline)
                                .label(tr("profile_customization.add_decoration"))
                                .on_click(cx.listener(|modal, _, _, cx| {
                                    modal.import_asset(CustomizationKind::Decoration, cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            button("customization-save", ButtonTheme::Primary)
                                .label(tr("user_profile.save"))
                                .on_click(cx.listener(|modal, _, _, cx| modal.save_colors(cx))),
                        )
                        .child(
                            button("customization-import", ButtonTheme::Outline)
                                .glyph("upload", 16.)
                                .label(tr("profile_customization.import"))
                                .on_click(cx.listener(|modal, _, _, cx| modal.import(cx))),
                        )
                        .child(
                            button("customization-export", ButtonTheme::Outline)
                                .glyph("download", 16.)
                                .label(tr("profile_customization.export"))
                                .on_click(cx.listener(|modal, _, _, cx| modal.export(cx))),
                        )
                        .child(
                            button("customization-clear", ButtonTheme::Danger)
                                .label(tr("profile_customization.clear"))
                                .on_click(cx.listener(|modal, _, _, cx| modal.clear(cx))),
                        ),
                )
                .when(self.current.status.is_some(), |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(hex(theme::MUTED))
                            .child(self.current.status.clone().unwrap_or_default()),
                    )
                })
                .into_any_element();
        let weak = cx.entity().downgrade();
        let frame = modal_frame_sized(
            "profile-customization",
            ModalSpec {
                title: tr("profile_customization.title"),
                description: None,
                large: false,
                no_padding: false,
                count: None,
            },
            Some(WIDTH),
            &anim,
            now,
            body,
            move |_, cx| {
                let _ = weak.update(cx, |modal, cx| modal.close(cx));
            },
        );
        div()
            .size_full()
            .track_focus(&self.focus)
            .child(frame)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_become_rgba() {
        assert_eq!(rgba("#729b1b"), [114, 155, 27, 255]);
        assert_eq!(rgba("729b1b"), [114, 155, 27, 255]);
        assert_eq!(rgba("bad"), [29, 34, 8, 255]);
    }

    #[test]
    fn the_store_key_is_namespaced() {
        assert_eq!(KEY, "helixProfileCustomization");
    }
}
