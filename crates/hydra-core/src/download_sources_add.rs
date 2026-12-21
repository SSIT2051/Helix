//! Registering a download source the way Hydra does: the service fetches and
//! matches the feed, and the launcher stores the returned source record.

use hydra_db::{Db, keys};
use serde_json::{Value, json};

use crate::api::{HydraApi, Options};

pub fn add(db: &Db, api: &HydraApi, url: &str, subscribed: bool) -> Result<Value, String> {
    let source = api
        .post(
            "/download-sources",
            &json!({ "url": url }),
            Options::public(),
        )
        .map_err(|error| error.to_string())?;
    if subscribed {
        let _ = api.post(
            "/profile/download-sources",
            &json!({ "urls": [url] }),
            Options::default(),
        );
    }
    let mut stored = source.clone();
    if let Some(map) = stored.as_object_mut() {
        map.insert("isRemote".into(), json!(true));
        map.insert("createdAt".into(), json!(crate::library_actions::now_iso()));
    }
    let id = source
        .get("id")
        .map(|value| {
            value
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| value.to_string())
        })
        .unwrap_or_default();
    if id.is_empty() {
        return Err("the download source has no id".into());
    }
    db.put_in(keys::DOWNLOAD_SOURCES, &id, &stored)
        .map_err(|error| error.to_string())?;
    Ok(source)
}
