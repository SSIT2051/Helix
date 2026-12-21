//! Provider-agnostic user data: achievements, playtime and profile data.
//!
//! Saves use their own snapshot engine. Everything else lives in a versioned
//! manifest under `helix/user-data/`, so a folder, WebDAV, Google Drive,
//! OneDrive and Dropbox all store the same layout.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{fail, Error, Result};
use crate::provider::Store;

pub const MANIFEST_VERSION: u32 = 1;
pub const USER_DATA_ROOT: &str = "helix/user-data";
pub const MANIFEST_KEY: &str = "helix/user-data/manifest.json";
pub const ACHIEVEMENTS: &str = "achievements";
pub const PLAYTIME: &str = "playtime";
pub const PROFILE: &str = "profile";
pub const CUSTOMIZATION: &str = "customization";
pub const CUSTOMIZATION_ASSETS: &str = "customization-assets";

/// One namespace's last known state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamespaceState {
    pub hash: String,
    pub size: u64,
    pub updated_at: i64,
    pub device_id: String,
}

impl NamespaceState {
    pub fn new(bytes: &[u8], updated_at: i64, device_id: impl Into<String>) -> Self {
        Self {
            hash: hash_bytes(bytes),
            size: bytes.len() as u64,
            updated_at,
            device_id: device_id.into(),
        }
    }
}

/// The manifest shared by every provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDataManifest {
    pub version: u32,
    pub device_id: String,
    pub updated_at: i64,
    pub namespaces: BTreeMap<String, NamespaceState>,
}

impl UserDataManifest {
    pub fn new(device_id: impl Into<String>, updated_at: i64) -> Self {
        Self {
            version: MANIFEST_VERSION,
            device_id: device_id.into(),
            updated_at,
            namespaces: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncAction {
    Upload,
    Download,
    Unchanged,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncPlan {
    pub namespace: String,
    pub action: SyncAction,
    pub local_updated_at: Option<i64>,
    pub remote_updated_at: Option<i64>,
}

pub fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn validate_namespace(namespace: &str) -> Result<()> {
    if namespace.is_empty()
        || namespace.len() > 64
        || namespace == "."
        || namespace == ".."
        || !namespace
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    {
        return Err(Error::new("user_data_namespace_invalid"));
    }
    Ok(())
}

pub fn namespace_key(namespace: &str) -> Result<String> {
    validate_namespace(namespace)?;
    Ok(format!("{USER_DATA_ROOT}/{namespace}/data.json"))
}

/// Reads and validates the manifest. A missing manifest is `None`.
pub fn read_manifest(store: &dyn Store) -> Result<Option<UserDataManifest>> {
    let Some(bytes) = store.get(MANIFEST_KEY)? else {
        return Ok(None);
    };
    let manifest: UserDataManifest = serde_json::from_slice(&bytes)
        .map_err(|error| Error::new(format!("user_data_manifest_invalid: {error}")))?;
    if manifest.version != MANIFEST_VERSION {
        return Err(Error::new(format!(
            "user_data_manifest_version: {}",
            manifest.version
        )));
    }
    for namespace in manifest.namespaces.keys() {
        validate_namespace(namespace)?;
    }
    Ok(Some(manifest))
}

pub fn write_manifest(store: &dyn Store, manifest: &UserDataManifest) -> Result<()> {
    if manifest.version != MANIFEST_VERSION {
        return fail("user_data_manifest_version");
    }
    for namespace in manifest.namespaces.keys() {
        validate_namespace(namespace)?;
    }
    let bytes = serde_json::to_vec_pretty(manifest)
        .map_err(|error| Error::new(format!("user_data_manifest_encode: {error}")))?;
    store.put(MANIFEST_KEY, &bytes)
}

pub fn read_namespace(store: &dyn Store, namespace: &str) -> Result<Option<Vec<u8>>> {
    store.get(&namespace_key(namespace)?)
}

/// Writes one namespace and updates the manifest.
pub fn put_namespace(
    store: &dyn Store,
    manifest: &mut UserDataManifest,
    namespace: &str,
    bytes: &[u8],
    updated_at: i64,
    device_id: &str,
) -> Result<NamespaceState> {
    store.put(&namespace_key(namespace)?, bytes)?;
    let state = NamespaceState::new(bytes, updated_at, device_id);
    manifest
        .namespaces
        .insert(namespace.to_string(), state.clone());
    manifest.updated_at = manifest.updated_at.max(updated_at);
    manifest.device_id = device_id.to_string();
    write_manifest(store, manifest)?;
    Ok(state)
}

/// Uploads the namespaces whose hash is not already in the manifest. Returns
/// how many were written. A missing manifest starts a new one.
pub fn upload_namespaces(
    store: &dyn Store,
    namespaces: &[(&str, Vec<u8>)],
    device_id: &str,
    updated_at: i64,
) -> Result<usize> {
    let mut manifest = read_manifest(store)?.unwrap_or_else(|| UserDataManifest::new(device_id, 0));
    let mut uploaded = 0;
    for (namespace, bytes) in namespaces {
        let state = NamespaceState::new(bytes, updated_at, device_id);
        if manifest
            .namespaces
            .get(*namespace)
            .is_some_and(|remote| remote.hash == state.hash)
        {
            continue;
        }
        put_namespace(
            store,
            &mut manifest,
            namespace,
            bytes,
            updated_at,
            device_id,
        )?;
        uploaded += 1;
    }
    Ok(uploaded)
}

/// Decides what each namespace needs. Timestamps win; an equal timestamp with
/// different content is a conflict the caller must resolve.
pub fn plan_sync(local: &UserDataManifest, remote: &UserDataManifest) -> Vec<SyncPlan> {
    let mut namespaces: Vec<&String> = local
        .namespaces
        .keys()
        .chain(remote.namespaces.keys())
        .collect();
    namespaces.sort();
    namespaces.dedup();

    namespaces
        .into_iter()
        .map(|namespace| {
            let local_state = local.namespaces.get(namespace);
            let remote_state = remote.namespaces.get(namespace);
            let action = match (local_state, remote_state) {
                (Some(local), Some(remote)) if local.updated_at > remote.updated_at => {
                    SyncAction::Upload
                }
                (Some(local), Some(remote)) if remote.updated_at > local.updated_at => {
                    SyncAction::Download
                }
                (Some(local), Some(remote)) if local.hash == remote.hash => SyncAction::Unchanged,
                (Some(_), Some(_)) => SyncAction::Conflict,
                (Some(_), None) => SyncAction::Upload,
                (None, Some(_)) => SyncAction::Download,
                (None, None) => SyncAction::Unchanged,
            };
            SyncPlan {
                namespace: namespace.clone(),
                action,
                local_updated_at: local_state.map(|state| state.updated_at),
                remote_updated_at: remote_state.map(|state| state.updated_at),
            }
        })
        .collect()
}

/// A manifest for the namespaces that are newest on either side. A conflict
/// keeps the local state; the caller reports it before overwriting.
pub fn merge_manifests(local: &UserDataManifest, remote: &UserDataManifest) -> UserDataManifest {
    let mut merged = local.clone();
    merged.updated_at = merged.updated_at.max(remote.updated_at);
    for (namespace, remote_state) in &remote.namespaces {
        match merged.namespaces.get(namespace) {
            Some(local_state) if local_state.updated_at >= remote_state.updated_at => {}
            _ => {
                merged
                    .namespaces
                    .insert(namespace.clone(), remote_state.clone());
            }
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct MemoryStore {
        files: Mutex<HashMap<String, Vec<u8>>>,
    }

    impl Store for MemoryStore {
        fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
            Ok(self.files.lock().unwrap().get(key).cloned())
        }

        fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
            self.files
                .lock()
                .unwrap()
                .insert(key.to_string(), bytes.to_vec());
            Ok(())
        }

        fn put_file(&self, key: &str, path: &std::path::Path) -> Result<()> {
            self.put(
                key,
                &std::fs::read(path).map_err(|error| Error::new(error.to_string()))?,
            )
        }

        fn get_to(&self, _key: &str, _dest: &std::path::Path) -> Result<()> {
            fail("not used")
        }

        fn delete(&self, key: &str) -> Result<()> {
            self.files.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn state(bytes: &[u8], at: i64) -> NamespaceState {
        NamespaceState::new(bytes, at, "device-a")
    }

    #[test]
    fn manifest_roundtrips_through_a_store() {
        let store = MemoryStore::default();
        let mut manifest = UserDataManifest::new("device-a", 10);
        put_namespace(
            &store,
            &mut manifest,
            ACHIEVEMENTS,
            br#"{"unlocked":3}"#,
            20,
            "device-a",
        )
        .unwrap();
        let loaded = read_manifest(&store).unwrap().unwrap();
        assert_eq!(loaded, manifest);
        assert_eq!(
            read_namespace(&store, ACHIEVEMENTS).unwrap().unwrap(),
            br#"{"unlocked":3}"#
        );
    }

    #[test]
    fn rejects_path_traversal_namespaces() {
        for namespace in ["", "..", "../saves", "Profile", "a/b", "a b"] {
            assert!(validate_namespace(namespace).is_err(), "{namespace}");
        }
        assert!(validate_namespace("profile").is_ok());
        assert_eq!(
            namespace_key("playtime").unwrap(),
            "helix/user-data/playtime/data.json"
        );
    }

    #[test]
    fn upload_skips_unchanged_namespaces() {
        let store = MemoryStore::default();
        let namespaces = [
            ("profile", br#"{"name":"a"}"#.to_vec()),
            ("playtime", br#"{"seconds":10}"#.to_vec()),
        ];
        assert_eq!(
            upload_namespaces(&store, &namespaces, "device-a", 10).unwrap(),
            2
        );
        assert_eq!(
            upload_namespaces(&store, &namespaces, "device-a", 20).unwrap(),
            0
        );
        let manifest = read_manifest(&store).unwrap().unwrap();
        assert_eq!(manifest.namespaces.len(), 2);
    }

    #[test]
    fn plan_prefers_the_newer_timestamp() {
        let mut local = UserDataManifest::new("device-a", 10);
        local
            .namespaces
            .insert("profile".into(), state(b"local", 20));
        local
            .namespaces
            .insert("playtime".into(), state(b"local", 30));
        let mut remote = UserDataManifest::new("device-b", 15);
        remote
            .namespaces
            .insert("profile".into(), state(b"remote", 25));
        remote
            .namespaces
            .insert("playtime".into(), state(b"remote", 10));
        remote
            .namespaces
            .insert("achievements".into(), state(b"remote", 5));

        let plan = plan_sync(&local, &remote);
        let action = |namespace: &str| {
            plan.iter()
                .find(|row| row.namespace == namespace)
                .unwrap()
                .action
        };
        assert_eq!(action("profile"), SyncAction::Download);
        assert_eq!(action("playtime"), SyncAction::Upload);
        assert_eq!(action("achievements"), SyncAction::Download);
    }

    #[test]
    fn equal_timestamps_with_different_content_conflict() {
        let mut local = UserDataManifest::new("device-a", 10);
        local.namespaces.insert(PROFILE.into(), state(b"local", 20));
        let mut remote = UserDataManifest::new("device-b", 10);
        remote
            .namespaces
            .insert(PROFILE.into(), state(b"remote", 20));
        assert_eq!(plan_sync(&local, &remote)[0].action, SyncAction::Conflict);
    }

    #[test]
    fn merge_keeps_the_newest_namespace() {
        let mut local = UserDataManifest::new("device-a", 10);
        local.namespaces.insert(PROFILE.into(), state(b"local", 30));
        local
            .namespaces
            .insert(PLAYTIME.into(), state(b"local", 10));
        let mut remote = UserDataManifest::new("device-b", 40);
        remote
            .namespaces
            .insert(PROFILE.into(), state(b"remote", 20));
        remote
            .namespaces
            .insert(CUSTOMIZATION.into(), state(b"remote", 35));

        let merged = merge_manifests(&local, &remote);
        assert_eq!(merged.namespaces[PROFILE].hash, hash_bytes(b"local"));
        assert_eq!(merged.namespaces[PLAYTIME].hash, hash_bytes(b"local"));
        assert_eq!(merged.namespaces[CUSTOMIZATION].hash, hash_bytes(b"remote"));
        assert_eq!(merged.updated_at, 40);
    }
}
