//! A game's shop assets (without the artwork selection, which callers apply
//! when they need it) and the Epic default artwork step every shop assets
//! read goes through (`hydra_core::epic_artwork`). Everything here blocks:
//! call it from a worker.

use hydra_core::api::HydraApi;
use hydra_db::{Db, keys};
use serde_json::{Map, Value};

/// The shop assets cache is fresh for 8 hours.
pub const CACHE_EXPIRATION_MS: i64 = 1000 * 60 * 60 * 8;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `assets` with the Epic defaults (`cached`'s while they are under 8 hours
/// old). Other shops get them back unchanged.
pub fn resolve_epic(
    api: &HydraApi,
    assets: Map<String, Value>,
    cached: Option<&Map<String, Value>>,
    now: i64,
) -> Map<String, Value> {
    let icon_dir = hydra_db::paths::native_user_data().map(|d| {
        d.join("Assets")
            .join(hydra_core::epic_artwork::ICON_DIRECTORY_NAME)
    });
    match icon_dir {
        Some(icon_dir) => hydra_core::epic_artwork::resolve(
            &hydra_core::epic_artwork::Live { api },
            &icon_dir,
            assets,
            cached,
            now,
        ),
        None => assets,
    }
}

fn put(db: &Db, key: &str, assets: &Map<String, Value>) {
    let _ = db.put_in(keys::GAME_SHOP_ASSETS, key, assets);
}

/// The SteamGridDB defaults over `assets`; false when there is no key or no
/// match, so the store's own art stays.
fn apply_sgdb_defaults(
    db: &Db,
    shop: &str,
    object_id: &str,
    assets: &mut Map<String, Value>,
    title: &str,
) -> bool {
    let http = hydra_core::steamgriddb::http_client();
    let Some(sgdb) = hydra_core::steamgriddb::default_assets(db, &http, shop, object_id, title)
    else {
        return false;
    };
    for (key, url) in [
        ("iconUrl", sgdb.icon),
        ("logoImageUrl", sgdb.logo),
        ("libraryHeroImageUrl", sgdb.hero),
        ("coverImageUrl", sgdb.cover),
        ("libraryImageUrl", sgdb.library),
    ] {
        if let Some(url) = url {
            assets.insert(key.into(), Value::String(url));
        }
    }
    assets.insert("steamgriddbArtworkAt".into(), Value::from(now_ms()));
    true
}

/// The 8-hour cache unless `force_fresh` (an Epic game's
/// resolved and stored again with the cache's time), else the API's answer
/// (an Epic game's resolved, with the cache's defaults unless `force_fresh`)
/// stored with the cached title kept. None for custom games, or when the API
/// fails or has nothing.
pub fn get_game_assets(
    db: &Db,
    api: &HydraApi,
    shop: &str,
    object_id: &str,
    force_fresh: bool,
) -> Option<Map<String, Value>> {
    if shop == "custom" {
        return None;
    }
    let key = keys::game(shop, object_id);
    let cached: Option<Map<String, Value>> = db.get_in(keys::GAME_SHOP_ASSETS, &key);
    let now = now_ms();
    let mut title = cached
        .as_ref()
        .and_then(|c| c.get("title"))
        .and_then(Value::as_str)
        .filter(|title| !title.is_empty())
        .map(str::to_string)
        .or_else(|| hydra_core::steamgriddb::title(db, shop, object_id))
        .unwrap_or_default();
    let fresh = cached.as_ref().filter(|c| {
        c.get("updatedAt")
            .and_then(Value::as_i64)
            .is_some_and(|t| t + CACHE_EXPIRATION_MS > now)
    });
    if let Some(fresh) = fresh.filter(|_| !force_fresh) {
        let mut assets = if shop == "epic" {
            resolve_epic(api, fresh.clone(), Some(fresh), now)
        } else {
            fresh.clone()
        };
        if assets.get("steamgriddbArtworkAt").is_none() {
            apply_sgdb_defaults(db, shop, object_id, &mut assets, &title);
            let mut stored = assets.clone();
            if let Some(updated_at) = fresh.get("updatedAt") {
                stored.insert("updatedAt".into(), updated_at.clone());
            }
            put(db, &key, &stored);
        }
        return Some(assets);
    }
    // The store's own answer; SteamGridDB still supplies what it lacks.
    let store_answered = api
        .get(
            &format!("/games/{shop}/{object_id}/assets"),
            &[],
            hydra_core::api::Options::public(),
        )
        .ok()
        .and_then(|value| value.as_object().cloned());
    let mut assets = store_answered.clone().unwrap_or_default();
    if assets.is_empty() {
        assets.insert("shop".into(), Value::String(shop.to_string()));
        assets.insert("objectId".into(), Value::String(object_id.to_string()));
        if !title.is_empty() {
            assets.insert("title".into(), Value::String(title.clone()));
        }
    }
    let cached = cached.filter(|_| !force_fresh);
    if shop == "epic" {
        assets = resolve_epic(api, assets, cached.as_ref(), now);
    }
    if title.is_empty() {
        title = assets
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
    }
    let sgdb_answered = apply_sgdb_defaults(db, shop, object_id, &mut assets, &title);
    if store_answered.is_none() && !sgdb_answered {
        return None;
    }
    // a cached title the API's answer doesn't match is kept
    let mut stored = assets.clone();
    if let Some(title) = cached
        .as_ref()
        .and_then(|c| c.get("title"))
        .filter(|t| t.as_str().is_some_and(|t| !t.is_empty()))
        .filter(|t| assets.get("title") != Some(*t))
    {
        stored.insert("title".into(), title.clone());
    }
    stored.insert("updatedAt".into(), Value::from(now));
    put(db, &key, &stored);
    Some(assets)
}

/// The Epic step of applying artwork to shop details: the assets resolved
/// against the cache, stored with the current time.
pub fn apply_epic_to_shop_assets(
    db: &Db,
    api: &HydraApi,
    object_id: &str,
    assets: Map<String, Value>,
) -> Map<String, Value> {
    let key = keys::game("epic", object_id);
    let cached: Option<Map<String, Value>> = db.get_in(keys::GAME_SHOP_ASSETS, &key);
    let now = now_ms();
    let resolved = resolve_epic(api, assets, cached.as_ref(), now);
    let mut stored = resolved.clone();
    stored.insert("updatedAt".into(), Value::from(now));
    put(db, &key, &stored);
    resolved
}
