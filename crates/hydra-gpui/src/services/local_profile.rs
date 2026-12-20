//! The on-device profile: a display name, avatar and banner that need no
//! Hydra or Helix account. It is stored in `userPreferences.helixLocalProfile`
//! and shown in the sidebar while signed out.

use std::path::Path;

use gpui::{App, SharedString};
use hydra_db::keys;
use serde_json::{Value, json};

use crate::app;

pub const KEY: &str = "helixLocalProfile";
const MAX_NAME: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalProfile {
    pub display_name: String,
    pub avatar: Option<String>,
    pub banner: Option<String>,
}

pub fn load() -> Option<LocalProfile> {
    let prefs = app::preferences();
    let profile = prefs.get(KEY)?;
    let display_name = profile
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let path = |key: &str| {
        profile
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(str::to_string)
    };
    let avatar = path("avatar");
    let banner = path("banner");
    if display_name.is_empty() && avatar.is_none() && banner.is_none() {
        return None;
    }
    Some(LocalProfile {
        display_name,
        avatar,
        banner,
    })
}

pub fn save(profile: &LocalProfile) -> Result<(), String> {
    let db = app::db();
    let mut prefs = app::preferences();
    if !prefs.is_object() {
        prefs = json!({});
    }
    prefs[KEY] = json!({
        "displayName": profile.display_name.trim(),
        "avatar": profile.avatar,
        "banner": profile.banner,
    });
    db.put(keys::USER_PREFERENCES, &prefs)
        .map_err(|error| error.to_string())
}

pub fn clear() -> Result<(), String> {
    let db = app::db();
    let mut prefs = app::preferences();
    if let Some(object) = prefs.as_object_mut() {
        object.remove(KEY);
    }
    db.put(keys::USER_PREFERENCES, &prefs)
        .map_err(|error| error.to_string())
}

pub fn display_name_error(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        Some("user_profile.display_name_required")
    } else if name.chars().count() > MAX_NAME {
        Some("user_profile.display_name_too_long")
    } else {
        None
    }
}

/// Copy a picked picture into the app's data directory, so the profile keeps
/// working after the original file moves or is deleted.
pub fn import_image(dir: &Path, source: &Path, kind: &str) -> Result<String, String> {
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .filter(|extension| {
            matches!(
                extension.as_str(),
                "png" | "apng" | "gif" | "webp" | "jpg" | "jpeg" | "avif" | "bmp"
            )
        })
        .unwrap_or_else(|| "png".into());
    let folder = dir.join("local-profile");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let target = folder.join(format!("{kind}.{extension}"));
    std::fs::copy(source, &target).map_err(|error| error.to_string())?;
    Ok(target.to_string_lossy().to_string())
}

/// Apply the local profile to the session while signed out. A signed-in
/// account always wins.
pub fn apply(cx: &mut App) {
    let entity = app::session(cx);
    if entity.read(cx).signed_in {
        return;
    }
    let Some(profile) = load() else {
        entity.update(cx, |session, cx| {
            session.has_local_profile = false;
            session.display_name = "".into();
            session.avatar_url = "".into();
            session.avatar = None;
            cx.notify();
        });
        return;
    };
    let avatar_url: SharedString = profile.avatar.clone().unwrap_or_default().into();
    entity.update(cx, |session, cx| {
        session.has_local_profile = true;
        session.display_name = profile.display_name.clone().into();
        if session.avatar_url != avatar_url {
            session.avatar = None;
            session.avatar_url = avatar_url.clone();
        }
        cx.notify();
    });
    if !avatar_url.is_empty() {
        let weak = entity.downgrade();
        let url = avatar_url.clone();
        crate::images::load_square(avatar_url.to_string(), 35, cx, move |image, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |session, cx| {
                    if session.avatar_url == url {
                        session.avatar = Some(image);
                        cx.notify();
                    }
                });
            }
        });
    }
}
