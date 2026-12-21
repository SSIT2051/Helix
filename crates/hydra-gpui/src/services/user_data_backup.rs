//! Backs up the local achievements, playtime, profile and customization to the
//! configured cloud-save provider. The provider is the same one the save
//! engine uses; no Helix account or server is involved.

use std::sync::Arc;

use base64::Engine as _;
use gpui::App;
use hydra_cloud_save::provider;
use hydra_cloud_save::user_data::{
    self, ACHIEVEMENTS, CUSTOMIZATION, CUSTOMIZATION_ASSETS, PLAYTIME, PROFILE,
};
use hydra_core::profile_customization::ProfileCustomization;
use hydra_db::keys;
use serde_json::{Map, Value, json};

use crate::app;
use crate::services::{local_profile, prefs};
use crate::ui_thread;

const DEVICE_KEY: &str = "helixUserDataDeviceId";
const CUSTOMIZATION_KEY: &str = "helixProfileCustomization";

pub fn backup(cx: &mut App, done: impl FnOnce(Result<usize, String>, &mut App) + Send + 'static) {
    let store = match provider::store_from_db(&app::db()) {
        Ok(store) => store,
        Err(error) => {
            done(Err(error.to_string()), cx);
            return;
        }
    };
    let device_id = device_id(cx);
    let namespaces = match collect() {
        Ok(namespaces) => namespaces,
        Err(error) => {
            done(Err(error), cx);
            return;
        }
    };
    ui_thread::spawn(
        "user-data-backup",
        move || upload(store, namespaces, &device_id),
        done,
    );
}

fn collect() -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let encode =
        |value: &Value| serde_json::to_vec_pretty(value).map_err(|error| error.to_string());
    let profile = local_profile::load().unwrap_or_default();
    let profile = json!({
        "displayName": profile.display_name,
        "avatar": profile.avatar,
        "banner": profile.banner,
    });
    let prefs = app::preferences();
    let customization = prefs.get(CUSTOMIZATION_KEY).cloned().unwrap_or(Value::Null);

    let mut playtime = Map::new();
    let mut achievements = Map::new();
    for (id, game) in app::db().entries::<Value>(keys::GAMES).unwrap_or_default() {
        playtime.insert(
            id.clone(),
            json!({
                "title": game.get("title").cloned().unwrap_or(Value::Null),
                "playTimeInMilliseconds": game
                    .get("playTimeInMilliseconds")
                    .cloned()
                    .unwrap_or(json!(0)),
                "lastTimePlayed": game.get("lastTimePlayed").cloned().unwrap_or(Value::Null),
            }),
        );
        if let Some(list) = game.get("achievements").filter(|value| value.is_array()) {
            achievements.insert(id, list.clone());
        }
    }

    let assets = customization_assets(&customization);

    Ok(vec![
        (ACHIEVEMENTS, encode(&Value::Object(achievements))?),
        (PLAYTIME, encode(&Value::Object(playtime))?),
        (PROFILE, encode(&profile)?),
        (CUSTOMIZATION, encode(&customization)?),
        (CUSTOMIZATION_ASSETS, encode(&Value::Object(assets))?),
    ])
}

/// The imported profile assets, base64 encoded under their file names, so a
/// backup carries the pictures and not only their manifest entries.
fn customization_assets(value: &Value) -> Map<String, Value> {
    let mut files = Map::new();
    let Ok(customization) = serde_json::from_value::<ProfileCustomization>(value.clone()) else {
        return files;
    };
    for asset in customization.assets() {
        let Some(path) = crate::services::profile_customization::asset_path(asset) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        files.insert(
            asset.file_name.clone(),
            json!({
                "kind": format!("{:?}", asset.kind).to_lowercase(),
                "format": asset.format.extension(),
                "width": asset.width,
                "height": asset.height,
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
            }),
        );
    }
    files
}

fn upload(
    store: Arc<dyn provider::Store>,
    namespaces: Vec<(&'static str, Vec<u8>)>,
    device_id: &str,
) -> Result<usize, String> {
    user_data::upload_namespaces(store.as_ref(), &namespaces, device_id, now())
        .map_err(|error| error.to_string())
}

fn device_id(cx: &mut App) -> String {
    if let Some(id) = prefs::get()
        .get(DEVICE_KEY)
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
    {
        return id;
    }
    let id = format!("{:x}-{:x}", now(), std::process::id());
    let mut patch = Map::new();
    patch.insert(DEVICE_KEY.to_string(), Value::String(id.clone()));
    prefs::update(patch, cx);
    id
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_namespaces_match_the_cloud_contract() {
        assert_eq!(ACHIEVEMENTS, "achievements");
        assert_eq!(PLAYTIME, "playtime");
        assert_eq!(PROFILE, "profile");
        assert_eq!(CUSTOMIZATION, "customization");
        assert_eq!(CUSTOMIZATION_ASSETS, "customization-assets");
        assert!(hydra_cloud_save::user_data::validate_namespace(CUSTOMIZATION_ASSETS).is_ok());
    }
}
