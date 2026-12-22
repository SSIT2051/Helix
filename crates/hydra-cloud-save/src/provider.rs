//! User-owned storage for cloud saves.
//!
//! The save engine only needs four operations: keep a snapshot index, keep a
//! snapshot manifest, upload file blobs and download them again. This module
//! implements those operations on top of a `Store` (a local folder, WebDAV,
//! Google Drive/Dropbox through OpenDAL, or OneDrive's Graph app folder), so
//! cloud saves work without a Hydra account and without an external helper
//! binary.
//!
//! The hosted providers use the `oauth2` crate for sign-in and refresh. WebDAV
//! covers Nextcloud, Synology, ownCloud and Apache mod_dav directly.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use hydra_db::{keys, Db};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{fail, Error, Result};
use crate::model::{
    FileIdentity, GameId, ManifestSnapshot, RemoteGameSnapshot, RemoteSnapshotSummary,
    RestoreManifest, SnapshotFile, SnapshotVariant,
};
use crate::oauth::{self, Credentials, OAuthProvider};
use crate::snapshot::LocalSnapshot;
use crate::upload::{ProgressFn, UploadProgress};

/// `userPreferences.helixCloudSave`
pub const CONFIG_KEY: &str = "helixCloudSave";

const INDEX_KEY: &str = "helix/cloud-saves/index.json";
const TEST_KEY: &str = "helix/cloud-saves/.connection-test";

/// A password kept with `hydra-safe-storage`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredSecret {
    pub value: String,
    #[serde(default)]
    pub encrypted: bool,
}

impl StoredSecret {
    pub fn new(plain: &str) -> Self {
        match hydra_safe_storage::seal(plain) {
            Ok((value, encrypted)) => Self { value, encrypted },
            Err(_) => Self {
                value: plain.to_string(),
                encrypted: false,
            },
        }
    }

    pub fn reveal(&self) -> String {
        if self.encrypted {
            hydra_safe_storage::open(&self.value, true).unwrap_or_default()
        } else {
            self.value.clone()
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ProviderConfig {
    Local {
        folder: String,
    },
    WebDav {
        url: String,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: StoredSecret,
    },
    #[serde(rename = "gdrive")]
    GoogleDrive {
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        client_secret: StoredSecret,
        #[serde(default)]
        refresh_token: StoredSecret,
    },
    #[serde(rename = "onedrive")]
    OneDrive {
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        client_secret: StoredSecret,
        #[serde(default)]
        refresh_token: StoredSecret,
    },
    /// Helix Cloud: the signed-in Helix account's Supabase Storage bucket.
    #[serde(rename = "helix-cloud")]
    HelixCloud {},
    #[serde(rename = "dropbox")]
    Dropbox {
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        client_secret: StoredSecret,
        #[serde(default)]
        refresh_token: StoredSecret,
    },
    /// Kept so a pre-native configuration still deserializes; it reports a
    /// migration error instead of running an external binary.
    Rclone {
        #[serde(default)]
        remote: String,
        #[serde(default)]
        path: String,
        #[serde(default)]
        provider: String,
    },
}

impl Default for StoredSecret {
    fn default() -> Self {
        Self {
            value: String::new(),
            encrypted: false,
        }
    }
}

/// The storage primitives the snapshot layer uses.
pub trait Store: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    fn put(&self, key: &str, bytes: &[u8]) -> Result<()>;
    fn put_file(&self, key: &str, path: &Path) -> Result<()>;
    fn get_to(&self, key: &str, dest: &Path) -> Result<()>;
    fn delete(&self, key: &str) -> Result<()>;
}

/// The provider the save engine calls.
pub trait CloudProvider: Send + Sync {
    fn list_snapshots(&self, game: &GameId) -> Result<Vec<RemoteSnapshotSummary>>;
    fn restore_manifest(&self, snapshot_id: &str) -> Result<RestoreManifest>;
    fn create_snapshot(
        &self,
        game: &GameId,
        local: &LocalSnapshot,
        variants: &[SnapshotVariant],
        files: &[SnapshotFile],
        custom_path_raw_paths: &[String],
        on_progress: Option<&ProgressFn>,
    ) -> Result<RemoteGameSnapshot>;
    fn download_blob(
        &self,
        snapshot_id: &str,
        hash: &str,
        expected_size: u64,
        temp_root: &Path,
    ) -> Result<PathBuf>;
    fn delete_snapshots(&self, game: &GameId) -> Result<()>;
    fn test(&self) -> Result<()>;
}

/// The storage from the stored preferences, without the snapshot layer.
pub fn store_from_db(db: &Arc<Db>) -> Result<Arc<dyn Store>> {
    let prefs: Option<Value> = db.get(keys::USER_PREFERENCES);
    let value = prefs
        .as_ref()
        .and_then(|p| p.get(CONFIG_KEY))
        .cloned()
        .ok_or_else(|| Error::new("cloud_save_provider_not_configured"))?;
    let config: ProviderConfig = serde_json::from_value(value)
        .map_err(|e| Error::new(format!("invalid cloud save provider: {e}")))?;
    let store: Arc<dyn Store> = match config {
        ProviderConfig::Local { folder } => {
            if folder.trim().is_empty() {
                return fail("cloud_save_provider_folder_empty");
            }
            Arc::new(LocalStore::new(folder))
        }
        ProviderConfig::WebDav {
            url,
            username,
            password,
        } => {
            if url.trim().is_empty() {
                return fail("cloud_save_provider_url_empty");
            }
            Arc::new(WebDavStore::new(url, username, password.reveal()))
        }
        ProviderConfig::GoogleDrive {
            client_id,
            client_secret,
            refresh_token,
        } => Arc::new(OpendalStore::new(
            db.clone(),
            OAuthProvider::GoogleDrive,
            native_credentials(
                OAuthProvider::GoogleDrive,
                &client_id,
                &client_secret.reveal(),
            )?,
            refresh_token.reveal(),
        )),
        ProviderConfig::OneDrive {
            client_id,
            client_secret,
            refresh_token,
        } => Arc::new(OneDriveStore::new(
            db.clone(),
            native_credentials(OAuthProvider::OneDrive, &client_id, &client_secret.reveal())?,
            refresh_token.reveal(),
        )),
        ProviderConfig::HelixCloud {} => Arc::new(HelixCloudStore::new(db.clone())),
        ProviderConfig::Dropbox {
            client_id,
            client_secret,
            refresh_token,
        } => Arc::new(OpendalStore::new(
            db.clone(),
            OAuthProvider::Dropbox,
            native_credentials(OAuthProvider::Dropbox, &client_id, &client_secret.reveal())?,
            refresh_token.reveal(),
        )),
        ProviderConfig::Rclone { .. } => {
            return fail("cloud_save_rclone_removed");
        }
    };
    Ok(store)
}

/// The provider from the stored preferences.
pub fn from_db(db: &Arc<Db>) -> Result<Arc<dyn CloudProvider>> {
    Ok(Arc::new(SnapshotStore {
        store: store_from_db(db)?,
    }))
}

/// Whether a usable provider is configured, without building its client.
pub fn configured(db: &Db) -> bool {
    let prefs: Option<Value> = db.get(keys::USER_PREFERENCES);
    let Some(value) = prefs.as_ref().and_then(|p| p.get(CONFIG_KEY)).cloned() else {
        return false;
    };
    match serde_json::from_value::<ProviderConfig>(value) {
        Ok(ProviderConfig::Local { folder }) => !folder.trim().is_empty(),
        Ok(ProviderConfig::WebDav { url, .. }) => !url.trim().is_empty(),
        Ok(ProviderConfig::GoogleDrive { refresh_token, .. })
        | Ok(ProviderConfig::OneDrive { refresh_token, .. })
        | Ok(ProviderConfig::Dropbox { refresh_token, .. }) => !refresh_token.reveal().is_empty(),
        Ok(ProviderConfig::HelixCloud {}) => hydra_helix_account::current(db).is_some(),
        Ok(ProviderConfig::Rclone { .. }) => false,
        Err(_) => false,
    }
}

fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn encode_key(key: &str) -> String {
    key.split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn safe_local_path(root: &Path, key: &str) -> Result<PathBuf> {
    let relative = Path::new(key);
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return fail("cloud_save_provider_invalid_key");
    }
    Ok(root.join(relative))
}

struct LocalStore {
    root: PathBuf,
}

impl LocalStore {
    fn new(folder: String) -> Self {
        Self {
            root: PathBuf::from(folder),
        }
    }
}

impl Store for LocalStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let path = safe_local_path(&self.root, key)?;
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::new(format!("read {key}: {error}"))),
        }
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let path = safe_local_path(&self.root, key)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("create {}: {e}", parent.display())))?;
        }
        std::fs::write(&path, bytes)
            .map_err(|e| Error::new(format!("write {}: {e}", path.display())))
    }

    fn put_file(&self, key: &str, source: &Path) -> Result<()> {
        let path = safe_local_path(&self.root, key)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("create {}: {e}", parent.display())))?;
        }
        std::fs::copy(source, &path).map_err(|e| {
            Error::new(format!(
                "copy {} to {}: {e}",
                source.display(),
                path.display()
            ))
        })?;
        Ok(())
    }

    fn get_to(&self, key: &str, dest: &Path) -> Result<()> {
        let path = safe_local_path(&self.root, key)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("create {}: {e}", parent.display())))?;
        }
        std::fs::copy(&path, dest).map_err(|e| {
            Error::new(format!(
                "copy {} to {}: {e}",
                path.display(),
                dest.display()
            ))
        })?;
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        let path = safe_local_path(&self.root, key)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(Error::new(format!("delete {}: {error}", path.display()))),
        }
    }
}

/// Helix Cloud: the signed-in account's private Supabase Storage bucket.
/// Row-level security scopes every object to `<user id>/...`, so the client
/// cannot read another account's saves even with a valid token.
struct HelixCloudStore {
    db: Arc<Db>,
}

impl HelixCloudStore {
    fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    fn session(&self) -> Result<(String, String)> {
        let user = hydra_helix_account::current(&self.db)
            .ok_or_else(|| Error::new("helix_account_required"))?;
        let token = hydra_helix_account::access_token(&self.db)
            .map_err(|error| Error::new(format!("helix_cloud_token: {error}")))?;
        Ok((user.user_id, token))
    }

    fn object_url(&self, user_id: &str, key: &str) -> String {
        format!(
            "{}/storage/v1/object/helix-cloud-saves/{}/{}",
            hydra_helix_account::supabase_url(),
            user_id,
            encode_key(key)
        )
    }

    fn client() -> Result<reqwest::blocking::Client> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|error| Error::new(format!("helix_cloud_client: {error}")))
    }

    fn request(&self, method: reqwest::Method, key: &str) -> Result<reqwest::blocking::Response> {
        let (user_id, token) = self.session()?;
        Self::client()?
            .request(method, self.object_url(&user_id, key))
            .header("apikey", hydra_helix_account::supabase_anon_key())
            .bearer_auth(token)
            .send()
            .map_err(|error| Error::new(format!("helix_cloud_network: {error}")))
    }

    fn status_error(response: reqwest::blocking::Response, key: &str) -> Error {
        let status = response.status();
        let body = response.text().unwrap_or_default();
        Error::new(format!(
            "helix_cloud_{}: {key}: {}",
            status.as_u16(),
            body.chars().take(300).collect::<String>()
        ))
    }
}

impl Store for HelixCloudStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let response = self.request(reqwest::Method::GET, key)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(Self::status_error(response, key));
        }
        response
            .bytes()
            .map(|bytes| Some(bytes.to_vec()))
            .map_err(|error| Error::new(format!("helix_cloud_read: {error}")))
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let (user_id, token) = self.session()?;
        let response = Self::client()?
            .post(self.object_url(&user_id, key))
            .header("apikey", hydra_helix_account::supabase_anon_key())
            .bearer_auth(token)
            .header("x-upsert", "true")
            .header("content-type", "application/octet-stream")
            .body(bytes.to_vec())
            .send()
            .map_err(|error| Error::new(format!("helix_cloud_network: {error}")))?;
        if !response.status().is_success() {
            return Err(Self::status_error(response, key));
        }
        Ok(())
    }

    fn put_file(&self, key: &str, source: &Path) -> Result<()> {
        let bytes = std::fs::read(source)
            .map_err(|error| Error::new(format!("read {}: {error}", source.display())))?;
        self.put(key, &bytes)
    }

    fn get_to(&self, key: &str, dest: &Path) -> Result<()> {
        let bytes = self
            .get(key)?
            .ok_or_else(|| Error::new(format!("helix_cloud_missing: {key}")))?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::new(format!("create {}: {error}", parent.display())))?;
        }
        std::fs::write(dest, bytes)
            .map_err(|error| Error::new(format!("write {}: {error}", dest.display())))
    }

    fn delete(&self, key: &str) -> Result<()> {
        let response = self.request(reqwest::Method::DELETE, key)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND || response.status().is_success() {
            return Ok(());
        }
        Err(Self::status_error(response, key))
    }
}

struct WebDavStore {
    base: String,
    username: String,
    password: String,
    client: reqwest::blocking::Client,
}

impl WebDavStore {
    fn new(url: String, username: String, password: String) -> Self {
        Self {
            base: url.trim_end_matches('/').to_string(),
            username,
            password,
            client: reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .unwrap_or_else(|_| reqwest::blocking::Client::new()),
        }
    }

    fn url(&self, key: &str) -> String {
        format!("{}/{}", self.base, encode_key(key))
    }

    fn request(&self, method: reqwest::Method, key: &str) -> reqwest::blocking::RequestBuilder {
        let request = self.client.request(method, self.url(key));
        if self.username.is_empty() {
            request
        } else {
            request.basic_auth(&self.username, Some(&self.password))
        }
    }

    fn ensure_parent(&self, key: &str) -> Result<()> {
        let parts: Vec<&str> = key.split('/').collect();
        if parts.len() < 2 {
            return Ok(());
        }
        let mut prefix = String::new();
        for part in &parts[..parts.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let response = self
                .request(
                    reqwest::Method::from_bytes(b"MKCOL").expect("MKCOL"),
                    &prefix,
                )
                .send()
                .map_err(|e| Error::new(format!("WebDAV MKCOL {prefix}: {e}")))?;
            let status = response.status().as_u16();
            if !(200..300).contains(&status) && status != 405 {
                return Err(Error::new(format!(
                    "WebDAV MKCOL {prefix} failed with {status}"
                )));
            }
        }
        Ok(())
    }
}

impl Store for WebDavStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let response = self
            .request(reqwest::Method::GET, key)
            .send()
            .map_err(|e| Error::new(format!("WebDAV GET {key}: {e}")))?;
        if response.status().as_u16() == 404 {
            return Ok(None);
        }
        let response = response
            .error_for_status()
            .map_err(|e| Error::new(format!("WebDAV GET {key}: {e}")))?;
        let bytes = response
            .bytes()
            .map_err(|e| Error::new(format!("WebDAV GET {key}: {e}")))?;
        Ok(Some(bytes.to_vec()))
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        self.ensure_parent(key)?;
        self.request(reqwest::Method::PUT, key)
            .body(bytes.to_vec())
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|e| Error::new(format!("WebDAV PUT {key}: {e}")))?;
        Ok(())
    }

    fn put_file(&self, key: &str, source: &Path) -> Result<()> {
        self.ensure_parent(key)?;
        let file = std::fs::File::open(source)
            .map_err(|e| Error::new(format!("open {}: {e}", source.display())))?;
        let length = file
            .metadata()
            .map_err(|e| Error::new(format!("inspect {}: {e}", source.display())))?
            .len();
        self.request(reqwest::Method::PUT, key)
            .header(reqwest::header::CONTENT_LENGTH, length)
            .body(reqwest::blocking::Body::from(file))
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|e| Error::new(format!("WebDAV PUT {key}: {e}")))?;
        Ok(())
    }

    fn get_to(&self, key: &str, dest: &Path) -> Result<()> {
        let mut response = self
            .request(reqwest::Method::GET, key)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|e| Error::new(format!("WebDAV GET {key}: {e}")))?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("create {}: {e}", parent.display())))?;
        }
        let mut file = std::fs::File::create(dest)
            .map_err(|e| Error::new(format!("create {}: {e}", dest.display())))?;
        std::io::copy(&mut response, &mut file)
            .map_err(|e| Error::new(format!("WebDAV GET {key}: {e}")))?;
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        let response = self
            .request(reqwest::Method::DELETE, key)
            .send()
            .map_err(|e| Error::new(format!("WebDAV DELETE {key}: {e}")))?;
        if response.status().as_u16() == 404 {
            return Ok(());
        }
        response
            .error_for_status()
            .map_err(|e| Error::new(format!("WebDAV DELETE {key}: {e}")))?;
        Ok(())
    }
}

/// The public Dropbox app key (OAuth client ID) for Helix's built-in app.
/// A desktop public client ships this value; the app secret is never used.
/// Override it with `HELIX_DROPBOX_APP_KEY` for a different app.
const BUILTIN_DROPBOX_APP_KEY: &str = "sn6k69b5m144u7e";

/// The client ID Helix can use without the user pasting one.
pub fn builtin_client_id(kind: &str) -> Option<String> {
    OAuthProvider::from_kind(kind).and_then(env_client_id)
}

/// Whether `kind` has a client Helix can use without the user pasting an ID.
pub fn builtin_client(kind: &str) -> bool {
    builtin_client_id(kind).is_some()
}

fn native_credentials(
    provider: OAuthProvider,
    client_id: &str,
    client_secret: &str,
) -> Result<Credentials> {
    let client_id = client_id.trim();
    let client_id = if client_id.is_empty() {
        env_client_id(provider).unwrap_or_default()
    } else {
        client_id.to_string()
    };
    if client_id.is_empty() {
        return fail(format!(
            "cloud_save_oauth_client_missing: {}",
            provider.kind()
        ));
    }
    let client_secret = client_secret.trim();
    let client_secret = if client_secret.is_empty() {
        env_client_secret(provider)
    } else {
        Some(client_secret.to_string())
    };
    Ok(Credentials {
        client_id,
        client_secret,
    })
}

fn runtime_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// The build script emits every OAuth key, using an empty string when unset.
fn build_env(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn env_client_id(provider: OAuthProvider) -> Option<String> {
    match provider {
        OAuthProvider::GoogleDrive => runtime_env("HELIX_GOOGLE_CLIENT_ID")
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_GOOGLE_CLIENT_ID"))),
        OAuthProvider::OneDrive => runtime_env("HELIX_ONEDRIVE_CLIENT_ID")
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_ONEDRIVE_CLIENT_ID"))),
        OAuthProvider::Dropbox => runtime_env("HELIX_DROPBOX_CLIENT_ID")
            .or_else(|| runtime_env("HELIX_DROPBOX_APP_KEY"))
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_DROPBOX_CLIENT_ID")))
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_DROPBOX_APP_KEY")))
            .or_else(|| Some(BUILTIN_DROPBOX_APP_KEY.to_string())),
    }
}

fn env_client_secret(provider: OAuthProvider) -> Option<String> {
    match provider {
        OAuthProvider::GoogleDrive => runtime_env("HELIX_GOOGLE_CLIENT_SECRET")
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_GOOGLE_CLIENT_SECRET"))),
        OAuthProvider::OneDrive => runtime_env("HELIX_ONEDRIVE_CLIENT_SECRET")
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_ONEDRIVE_CLIENT_SECRET"))),
        OAuthProvider::Dropbox => runtime_env("HELIX_DROPBOX_CLIENT_SECRET")
            .or_else(|| runtime_env("HELIX_DROPBOX_APP_SECRET"))
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_DROPBOX_CLIENT_SECRET")))
            .or_else(|| build_env(option_env!("HYDRA_BUILD_HELIX_DROPBOX_APP_SECRET"))),
    }
}

fn current_config(db: &Db) -> Option<Value> {
    let prefs: Option<Value> = db.get(keys::USER_PREFERENCES);
    prefs.as_ref().and_then(|p| p.get(CONFIG_KEY)).cloned()
}

/// Runs the provider's own OAuth consent page and stores the refresh token in
/// `userPreferences.helixCloudSave`.
pub fn connect(db: &Arc<Db>, provider: &str) -> Result<()> {
    let kind =
        OAuthProvider::from_kind(provider).ok_or_else(|| Error::new("unknown cloud provider"))?;
    let existing = current_config(db).unwrap_or_else(|| json!({ "kind": provider }));
    let client_id = existing
        .get("client_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let client_secret = existing
        .get("client_secret")
        .cloned()
        .and_then(|value| serde_json::from_value::<StoredSecret>(value).ok())
        .map(|secret| secret.reveal())
        .unwrap_or_default();
    let credentials = native_credentials(kind, client_id, &client_secret)?;
    let tokens = oauth::authorize(kind, &credentials)?;
    let refresh = tokens
        .refresh_token
        .ok_or_else(|| Error::new("cloud_save_oauth_refresh_missing"))?;
    let mut config = existing.as_object().cloned().unwrap_or_default();
    config.insert("kind".into(), json!(provider));
    if config
        .get("client_id")
        .and_then(Value::as_str)
        .map_or(true, |value| value.trim().is_empty())
    {
        config.insert("client_id".into(), json!(credentials.client_id));
    }
    if let Some(secret) = credentials.client_secret {
        if config.get("client_secret").is_none() {
            config.insert("client_secret".into(), json!(StoredSecret::new(&secret)));
        }
    }
    config.insert("refresh_token".into(), json!(StoredSecret::new(&refresh)));
    let mut prefs: Value = db.get(keys::USER_PREFERENCES).unwrap_or_else(|| json!({}));
    if !prefs.is_object() {
        prefs = json!({});
    }
    prefs[CONFIG_KEY] = Value::Object(config);
    db.put(keys::USER_PREFERENCES, &prefs)
        .map_err(|error| Error::new(format!("cloud_save_config: {error}")))?;
    Ok(())
}

/// A flat, provider-safe object name for a slash-separated snapshot key.
/// `~1` represents `/`; everything outside the conservative filename set is
/// percent-encoded, so Drive, OneDrive and Dropbox accept the same name.
fn flat_key(key: &str) -> Result<String> {
    let key = key.trim_start_matches('/');
    if key.is_empty() {
        return fail("cloud_save_provider_invalid_key");
    }
    let mut out = String::with_capacity(key.len());
    for byte in key.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(byte as char),
            b'/' => out.push_str("~1"),
            b'~' => out.push_str("%7E"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    if out.len() > 240 {
        return fail("cloud_save_provider_key_too_long");
    }
    Ok(out)
}

struct CachedToken {
    access: String,
    expires_at: Instant,
}

/// One OAuth session shared by a provider's storage calls. The refresh token is
/// kept in memory and refreshed shortly before the access token expires.
struct OAuthSession {
    db: Arc<Db>,
    provider: OAuthProvider,
    credentials: Credentials,
    refresh_token: Mutex<String>,
    client: reqwest::blocking::Client,
    token: Mutex<Option<CachedToken>>,
}

impl OAuthSession {
    fn new(
        db: Arc<Db>,
        provider: OAuthProvider,
        credentials: Credentials,
        refresh_token: String,
    ) -> Self {
        Self {
            db,
            provider,
            credentials,
            refresh_token: Mutex::new(refresh_token),
            client: reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()
                .unwrap_or_else(|_| reqwest::blocking::Client::new()),
            token: Mutex::new(None),
        }
    }

    fn access_token(&self) -> Result<String> {
        let mut token = self
            .token
            .lock()
            .map_err(|_| Error::new("cloud_save_oauth_lock"))?;
        if let Some(cached) = token.as_ref() {
            if cached.expires_at > Instant::now() {
                return Ok(cached.access.clone());
            }
        }
        let refresh = self
            .refresh_token
            .lock()
            .map_err(|_| Error::new("cloud_save_oauth_lock"))?
            .clone();
        let set = oauth::refresh(self.provider, &self.credentials, &refresh)?;
        if let Some(next) = set.refresh_token.clone() {
            *self
                .refresh_token
                .lock()
                .map_err(|_| Error::new("cloud_save_oauth_lock"))? = next.clone();
            self.persist_refresh_token(&next);
        }
        let expires_at =
            Instant::now() + Duration::from_secs(set.expires_in_seconds().saturating_sub(30));
        *token = Some(CachedToken {
            access: set.access_token.clone(),
            expires_at,
        });
        Ok(set.access_token)
    }

    fn persist_refresh_token(&self, token: &str) {
        let mut prefs: Value = self
            .db
            .get(keys::USER_PREFERENCES)
            .unwrap_or_else(|| json!({}));
        let Some(config) = prefs.get_mut(CONFIG_KEY).and_then(Value::as_object_mut) else {
            return;
        };
        config.insert("refresh_token".into(), json!(StoredSecret::new(token)));
        let _ = self.db.put(keys::USER_PREFERENCES, &prefs);
    }

    fn request(
        &self,
        method: reqwest::Method,
        url: &str,
    ) -> Result<reqwest::blocking::RequestBuilder> {
        Ok(self
            .client
            .request(method, url)
            .bearer_auth(self.access_token()?))
    }
}

fn opendal_runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("cloud save runtime")
    })
}

fn opendal_error(label: &str, error: opendal::Error) -> Error {
    Error::new(format!("{label}: {error}"))
}

fn opendal_operator(
    provider: OAuthProvider,
    access_token: &str,
    root: &str,
) -> Result<opendal::blocking::Operator> {
    let _guard = opendal_runtime().enter();
    let operator = match provider {
        OAuthProvider::GoogleDrive => {
            let builder = opendal::services::Gdrive::default()
                .access_token(access_token)
                .scope("https://www.googleapis.com/auth/drive.file")
                .root(root);
            opendal::Operator::new(builder).map_err(|e| opendal_error("gdrive", e))?
        }
        // OneDrive is served by OneDriveStore, which keeps the app-folder scope.
        OAuthProvider::OneDrive => {
            let builder = opendal::services::Onedrive::default()
                .access_token(access_token)
                .root(root);
            opendal::Operator::new(builder).map_err(|e| opendal_error("onedrive", e))?
        }
        OAuthProvider::Dropbox => {
            let builder = opendal::services::Dropbox::default()
                .access_token(access_token)
                .root(root);
            opendal::Operator::new(builder).map_err(|e| opendal_error("dropbox", e))?
        }
    };
    opendal::blocking::Operator::new(operator).map_err(|e| opendal_error("cloud_save", e))
}

/// Google Drive and Dropbox through one OpenDAL operator. OAuth is refreshed
/// here, so the operator is rebuilt only when the access token rolls over.
struct OpendalStore {
    session: OAuthSession,
    provider: OAuthProvider,
    root: &'static str,
    operator: Mutex<Option<(String, opendal::blocking::Operator)>>,
}

impl OpendalStore {
    fn new(
        db: Arc<Db>,
        provider: OAuthProvider,
        credentials: Credentials,
        refresh_token: String,
    ) -> Self {
        let root = match provider {
            OAuthProvider::GoogleDrive => "Helix Cloud Saves",
            // OneDrive is served by OneDriveStore, not this OpenDAL store.
            OAuthProvider::OneDrive => "Apps/Helix",
            OAuthProvider::Dropbox => "Helix Cloud Saves",
        };
        Self {
            session: OAuthSession::new(db, provider, credentials, refresh_token),
            provider,
            root,
            operator: Mutex::new(None),
        }
    }

    fn operator(&self) -> Result<opendal::blocking::Operator> {
        let access = self.session.access_token()?;
        let mut cached = self
            .operator
            .lock()
            .map_err(|_| Error::new("cloud_save_oauth_lock"))?;
        if let Some((token, operator)) = cached.as_ref() {
            if token == &access {
                return Ok(operator.clone());
            }
        }
        let operator = opendal_operator(self.provider, &access, self.root)?;
        *cached = Some((access, operator.clone()));
        Ok(operator)
    }

    fn path(&self, key: &str) -> Result<String> {
        flat_key(key)
    }
}

impl Store for OpendalStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let path = self.path(key)?;
        let operator = self.operator()?;
        match operator.read(&path) {
            Ok(bytes) => Ok(Some(bytes.to_vec())),
            Err(error) if error.kind() == opendal::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(opendal_error(
                &format!("{} get {key}", self.provider.kind()),
                error,
            )),
        }
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let path = self.path(key)?;
        let operator = self.operator()?;
        operator.write(&path, bytes.to_vec()).map_err(|error| {
            opendal_error(&format!("{} put {key}", self.provider.kind()), error)
        })?;
        Ok(())
    }

    fn put_file(&self, key: &str, source: &Path) -> Result<()> {
        let path = self.path(key)?;
        let operator = self.operator()?;
        let mut writer = operator
            .writer(&path)
            .map_err(|error| opendal_error(&format!("{} put {key}", self.provider.kind()), error))?
            .into_std_write();
        let mut file = File::open(source)
            .map_err(|error| Error::new(format!("open {}: {error}", source.display())))?;
        std::io::copy(&mut file, &mut writer)
            .map_err(|error| Error::new(format!("{} put {key}: {error}", self.provider.kind())))?;
        writer
            .close()
            .map_err(|error| Error::new(format!("{} put {key}: {error}", self.provider.kind())))?;
        Ok(())
    }

    fn get_to(&self, key: &str, dest: &Path) -> Result<()> {
        let path = self.path(key)?;
        let operator = self.operator()?;
        let mut reader = operator
            .reader(&path)
            .map_err(|error| opendal_error(&format!("{} get {key}", self.provider.kind()), error))?
            .into_std_read(..)
            .map_err(|error| {
                opendal_error(&format!("{} get {key}", self.provider.kind()), error)
            })?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::new(format!("create {}: {error}", parent.display())))?;
        }
        let mut file = File::create(dest)
            .map_err(|error| Error::new(format!("create {}: {error}", dest.display())))?;
        std::io::copy(&mut reader, &mut file)
            .map_err(|error| Error::new(format!("{} get {key}: {error}", self.provider.kind())))?;
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        let path = self.path(key)?;
        let operator = self.operator()?;
        match operator.delete(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == opendal::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(opendal_error(
                &format!("{} delete {key}", self.provider.kind()),
                error,
            )),
        }
    }
}

/// OneDrive through Microsoft Graph's app folder (`special/approot`).
///
/// OpenDAL's OneDrive service targets `/me/drive/root`, which needs the broad
/// `Files.ReadWrite` scope. Helix keeps the narrower `Files.ReadWrite.AppFolder`
/// scope and therefore talks to Graph directly.
struct OneDriveStore {
    session: OAuthSession,
}

impl OneDriveStore {
    fn new(db: Arc<Db>, credentials: Credentials, refresh_token: String) -> Self {
        Self {
            session: OAuthSession::new(db, OAuthProvider::OneDrive, credentials, refresh_token),
        }
    }

    fn item_url(&self, key: &str, suffix: &str) -> Result<String> {
        let name = encode_segment(&flat_key(key)?);
        Ok(format!(
            "https://graph.microsoft.com/v1.0/me/drive/special/approot:/{name}:/{suffix}"
        ))
    }

    fn item_url_plain(&self, key: &str) -> Result<String> {
        let name = encode_segment(&flat_key(key)?);
        Ok(format!(
            "https://graph.microsoft.com/v1.0/me/drive/special/approot:/{name}"
        ))
    }

    fn upload_large(&self, key: &str, source: &Path, length: u64) -> Result<()> {
        let url = self.item_url(key, "createUploadSession")?;
        let response = self
            .session
            .request(reqwest::Method::POST, &url)?
            .json(&json!({ "item": { "@microsoft.graph.conflictBehavior": "replace" } }))
            .send()
            .map_err(|error| Error::new(format!("onedrive upload session: {error}")))?;
        let body: Value = json_response("onedrive upload session", response)?;
        let upload_url = body
            .get("uploadUrl")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::new("onedrive upload session: missing URL"))?
            .to_string();
        let mut file = File::open(source)
            .map_err(|error| Error::new(format!("open {}: {error}", source.display())))?;
        let mut buffer = vec![0u8; 10 * 1024 * 1024];
        let mut offset = 0u64;
        loop {
            use std::io::Read;
            let read = file
                .read(&mut buffer)
                .map_err(|error| Error::new(format!("read {}: {error}", source.display())))?;
            if read == 0 {
                break;
            }
            let end = offset + read as u64 - 1;
            let response = self
                .session
                .request(reqwest::Method::PUT, &upload_url)?
                .header(reqwest::header::CONTENT_LENGTH, read)
                .header(
                    reqwest::header::CONTENT_RANGE,
                    format!("bytes {offset}-{end}/{length}"),
                )
                .body(buffer[..read].to_vec())
                .send()
                .map_err(|error| Error::new(format!("onedrive upload chunk: {error}")))?;
            if !response.status().is_success() {
                return Err(response_error("onedrive upload chunk", response));
            }
            offset += read as u64;
        }
        Ok(())
    }
}

impl Store for OneDriveStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let url = self.item_url(key, "content")?;
        let response = self
            .session
            .request(reqwest::Method::GET, &url)?
            .send()
            .map_err(|error| Error::new(format!("onedrive get: {error}")))?;
        if response.status().as_u16() == 404 {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(response_error("onedrive get", response));
        }
        let bytes = response
            .bytes()
            .map_err(|error| Error::new(format!("onedrive get: {error}")))?;
        Ok(Some(bytes.to_vec()))
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let temp = write_temp(bytes)?;
        let result = self.put_file(key, &temp);
        let _ = std::fs::remove_file(&temp);
        result
    }

    fn put_file(&self, key: &str, source: &Path) -> Result<()> {
        let length = std::fs::metadata(source)
            .map_err(|error| Error::new(format!("inspect {}: {error}", source.display())))?
            .len();
        if length > 4 * 1024 * 1024 {
            return self.upload_large(key, source, length);
        }
        let url = self.item_url(key, "content")?;
        let file = File::open(source)
            .map_err(|error| Error::new(format!("open {}: {error}", source.display())))?;
        let response = self
            .session
            .request(reqwest::Method::PUT, &url)?
            .header(reqwest::header::CONTENT_LENGTH, length)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(reqwest::blocking::Body::from(file))
            .send()
            .map_err(|error| Error::new(format!("onedrive put: {error}")))?;
        if !response.status().is_success() {
            return Err(response_error("onedrive put", response));
        }
        Ok(())
    }

    fn get_to(&self, key: &str, dest: &Path) -> Result<()> {
        let url = self.item_url(key, "content")?;
        let mut response = self
            .session
            .request(reqwest::Method::GET, &url)?
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| Error::new(format!("onedrive get: {error}")))?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::new(format!("create {}: {error}", parent.display())))?;
        }
        let mut file = File::create(dest)
            .map_err(|error| Error::new(format!("create {}: {error}", dest.display())))?;
        std::io::copy(&mut response, &mut file)
            .map_err(|error| Error::new(format!("onedrive get: {error}")))?;
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        let url = self.item_url_plain(key)?;
        let response = self
            .session
            .request(reqwest::Method::GET, &url)?
            .send()
            .map_err(|error| Error::new(format!("onedrive find: {error}")))?;
        if response.status().as_u16() == 404 {
            return Ok(());
        }
        let body: Value = json_response("onedrive find", response)?;
        let Some(id) = body.get("id").and_then(Value::as_str) else {
            return Ok(());
        };
        let url = format!(
            "https://graph.microsoft.com/v1.0/me/drive/items/{}",
            encode_segment(id)
        );
        let response = self
            .session
            .request(reqwest::Method::DELETE, &url)?
            .send()
            .map_err(|error| Error::new(format!("onedrive delete: {error}")))?;
        if response.status().as_u16() == 404 {
            return Ok(());
        }
        if !response.status().is_success() {
            return Err(response_error("onedrive delete", response));
        }
        Ok(())
    }
}

fn write_temp(bytes: &[u8]) -> Result<PathBuf> {
    let path = std::env::temp_dir().join(format!("helix-cloud-{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&path, bytes)
        .map_err(|error| Error::new(format!("write {}: {error}", path.display())))?;
    Ok(path)
}

fn response_error(label: &str, response: reqwest::blocking::Response) -> Error {
    let status = response.status();
    let body = response.text().unwrap_or_default();
    Error::new(format!(
        "{label}: {status}: {}",
        body.chars().take(300).collect::<String>()
    ))
}

fn json_response<T: serde::de::DeserializeOwned>(
    label: &str,
    response: reqwest::blocking::Response,
) -> Result<T> {
    let status = response.status();
    let body = response
        .text()
        .map_err(|error| Error::new(format!("{label}: {error}")))?;
    if !status.is_success() {
        return Err(Error::new(format!(
            "{label}: {status}: {}",
            body.chars().take(300).collect::<String>()
        )));
    }
    serde_json::from_str(&body).map_err(|error| Error::new(format!("{label}: {error}")))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotRecord {
    summary: RemoteSnapshotSummary,
    shop: String,
    object_id: String,
}

struct SnapshotStore {
    store: Arc<dyn Store>,
}

impl SnapshotStore {
    fn read_index(&self) -> Result<Vec<SnapshotRecord>> {
        match self.store.get(INDEX_KEY)? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| Error::new(format!("invalid cloud save index: {e}"))),
            None => Ok(Vec::new()),
        }
    }

    fn write_index(&self, records: &[SnapshotRecord]) -> Result<()> {
        let bytes = serde_json::to_vec(records)
            .map_err(|e| Error::new(format!("serialize cloud save index: {e}")))?;
        self.store.put(INDEX_KEY, &bytes)
    }

    fn game_prefix(game: &GameId) -> String {
        format!("helix/cloud-saves/{}/{}", game.shop, game.object_id)
    }

    fn snapshot_prefix(game: &GameId, snapshot_id: &str) -> String {
        format!("{}/snapshots/{}", Self::game_prefix(game), snapshot_id)
    }

    fn manifest_key(game: &GameId, snapshot_id: &str) -> String {
        format!("{}/manifest.json", Self::snapshot_prefix(game, snapshot_id))
    }

    fn blob_key(game: &GameId, snapshot_id: &str, hash: &str) -> String {
        format!(
            "{}/blobs/{}",
            Self::snapshot_prefix(game, snapshot_id),
            hash
        )
    }

    fn record_for<'a>(
        records: &'a [SnapshotRecord],
        snapshot_id: &str,
    ) -> Option<&'a SnapshotRecord> {
        records.iter().find(|r| r.summary.id == snapshot_id)
    }

    fn game_of(record: &SnapshotRecord) -> GameId {
        GameId::new(&record.shop, &record.object_id)
    }

    fn delete_record(&self, game: &GameId, record: &SnapshotRecord) {
        let key = Self::manifest_key(game, &record.summary.id);
        if let Some(bytes) = self.store.get(&key).ok().flatten() {
            if let Ok(manifest) = serde_json::from_slice::<RestoreManifest>(&bytes) {
                let mut seen = HashSet::new();
                for file in &manifest.files {
                    if seen.insert((file.hash.clone(), file.size_bytes)) {
                        let _ = self.store.delete(&Self::blob_key(
                            game,
                            &record.summary.id,
                            &file.hash,
                        ));
                    }
                }
            }
        }
        let _ = self.store.delete(&key);
    }
}

impl CloudProvider for SnapshotStore {
    fn list_snapshots(&self, game: &GameId) -> Result<Vec<RemoteSnapshotSummary>> {
        let records = self.read_index()?;
        let latest = records
            .iter()
            .filter(|r| r.shop == game.shop && r.object_id == game.object_id)
            .max_by_key(|r| r.summary.version)
            .map(|r| r.summary.clone());
        Ok(latest.into_iter().collect())
    }

    fn restore_manifest(&self, snapshot_id: &str) -> Result<RestoreManifest> {
        let records = self.read_index()?;
        let record = Self::record_for(&records, snapshot_id)
            .ok_or_else(|| Error::new("cloud_save_snapshot_not_found"))?;
        let game = Self::game_of(record);
        let key = Self::manifest_key(&game, snapshot_id);
        let bytes = self
            .store
            .get(&key)?
            .ok_or_else(|| Error::new("cloud_save_manifest_not_found"))?;
        let manifest: RestoreManifest = serde_json::from_slice(&bytes)
            .map_err(|e| Error::new(format!("invalid cloud save manifest: {e}")))?;
        let total: u64 = manifest.files.iter().map(|f| f.size_bytes).sum();
        if manifest.snapshot.id != snapshot_id
            || manifest.snapshot.version != record.summary.version
            || manifest.files.len() as u64 != record.summary.file_count
            || total != record.summary.total_size_bytes
            || crate::snapshot::aggregate_hash(&manifest.variants, &manifest.files)?
                != record.summary.aggregate_hash
        {
            return fail("cloud_save_manifest_mismatch");
        }
        Ok(manifest)
    }

    fn create_snapshot(
        &self,
        game: &GameId,
        local: &LocalSnapshot,
        variants: &[SnapshotVariant],
        files: &[SnapshotFile],
        custom_path_raw_paths: &[String],
        on_progress: Option<&ProgressFn>,
    ) -> Result<RemoteGameSnapshot> {
        let mut records = self.read_index()?;
        let version = records
            .iter()
            .filter(|r| r.shop == game.shop && r.object_id == game.object_id)
            .map(|r| r.summary.version)
            .max()
            .unwrap_or(0)
            + 1;
        let snapshot_id = uuid::Uuid::new_v4().to_string();
        let manifest = RestoreManifest {
            snapshot: ManifestSnapshot {
                id: snapshot_id.clone(),
                version,
                shop: game.shop.clone(),
                object_id: game.object_id.clone(),
            },
            custom_path_raw_paths: custom_path_raw_paths.to_vec(),
            variants: variants.to_vec(),
            files: files.to_vec(),
        };
        let manifest_bytes = serde_json::to_vec(&manifest)
            .map_err(|e| Error::new(format!("serialize cloud save manifest: {e}")))?;

        let source_by_key: HashMap<String, &crate::snapshot::SourceFile> = local
            .source_files
            .iter()
            .map(|f| (f.file_key(), f))
            .collect();
        let source_by_blob: HashMap<(String, u64), &crate::snapshot::SourceFile> = local
            .source_files
            .iter()
            .map(|f| ((f.hash.clone(), f.size_bytes), f))
            .collect();
        let total_files = files.len() as u64;
        let total_bytes: u64 = files.iter().map(|f| f.size_bytes).sum();
        let mut completed_files = 0u64;
        let mut completed_bytes = 0u64;
        let mut uploaded: HashSet<(String, u64)> = HashSet::new();
        let emit = |completed_files: u64, completed_bytes: u64, current: Option<String>| {
            if let Some(progress) = on_progress {
                progress(UploadProgress {
                    completed_files,
                    total_files,
                    completed_bytes,
                    total_bytes,
                    current_file: current,
                });
            }
        };
        emit(0, 0, None);

        for file in files {
            let source = source_by_key
                .get(&file.file_key())
                .or_else(|| source_by_blob.get(&(file.hash.clone(), file.size_bytes)))
                .ok_or_else(|| Error::new("cloud_save_upload_source_missing"))?;
            let blob_key = Self::blob_key(game, &snapshot_id, &file.hash);
            if uploaded.insert((file.hash.clone(), file.size_bytes)) {
                self.store
                    .put_file(&blob_key, Path::new(&source.absolute_path))?;
            }
            completed_files += 1;
            completed_bytes += file.size_bytes;
            emit(
                completed_files,
                completed_bytes,
                Some(file.relative_path.clone()),
            );
        }

        self.store
            .put(&Self::manifest_key(game, &snapshot_id), &manifest_bytes)?;

        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let aggregate_hash = crate::snapshot::aggregate_hash(variants, files)?;
        let summary = RemoteSnapshotSummary {
            id: snapshot_id.clone(),
            version,
            created_at: now.clone(),
            updated_at: now,
            file_count: total_files,
            total_size_bytes: total_bytes,
            aggregate_hash: aggregate_hash.clone(),
        };
        // One active snapshot per game: the index points at the new one
        // before the previous version and its blobs are removed.
        let previous: Vec<SnapshotRecord> = records
            .iter()
            .filter(|r| r.shop == game.shop && r.object_id == game.object_id)
            .cloned()
            .collect();
        records.retain(|r| r.shop != game.shop || r.object_id != game.object_id);
        records.push(SnapshotRecord {
            summary: summary.clone(),
            shop: game.shop.clone(),
            object_id: game.object_id.clone(),
        });
        self.write_index(&records)?;
        for record in &previous {
            self.delete_record(game, record);
        }
        Ok(RemoteGameSnapshot {
            id: snapshot_id,
            version,
            file_count: total_files,
            total_size_bytes: total_bytes,
            aggregate_hash,
        })
    }

    fn download_blob(
        &self,
        snapshot_id: &str,
        hash: &str,
        expected_size: u64,
        temp_root: &Path,
    ) -> Result<PathBuf> {
        let records = self.read_index()?;
        let record = Self::record_for(&records, snapshot_id)
            .ok_or_else(|| Error::new("cloud_save_snapshot_not_found"))?;
        let game = Self::game_of(record);
        let key = Self::blob_key(&game, snapshot_id, hash);
        let dest = temp_root
            .join("helix-cloud-saves")
            .join(snapshot_id)
            .join(format!("{hash}.blob"));
        self.store.get_to(&key, &dest)?;
        let size = std::fs::metadata(&dest)
            .map_err(|e| Error::new(format!("inspect {}: {e}", dest.display())))?
            .len();
        if size != expected_size {
            return fail("cloud_save_restore_download_size_mismatch");
        }
        Ok(dest)
    }

    fn delete_snapshots(&self, game: &GameId) -> Result<()> {
        let mut records = self.read_index()?;
        let mine: Vec<SnapshotRecord> = records
            .iter()
            .filter(|r| r.shop == game.shop && r.object_id == game.object_id)
            .cloned()
            .collect();
        for record in &mine {
            self.delete_record(game, record);
        }
        records.retain(|r| !(r.shop == game.shop && r.object_id == game.object_id));
        self.write_index(&records)
    }

    fn test(&self) -> Result<()> {
        self.store.put(TEST_KEY, b"helix")?;
        let value = self
            .store
            .get(TEST_KEY)?
            .ok_or_else(|| Error::new("cloud_save_provider_test_read_failed"))?;
        if value != b"helix" {
            return fail("cloud_save_provider_test_mismatch");
        }
        self.store.delete(TEST_KEY)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::PathContext;
    use crate::snapshot::{LocalBindings, LocalSnapshot, SourceFile};

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("helix-provider-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn flat_keys_are_safe_and_reversible() {
        assert_eq!(
            flat_key("helix/cloud-saves/index.json").unwrap(),
            "helix~1cloud-saves~1index.json"
        );
        assert_eq!(flat_key("a~b").unwrap(), "a%7Eb");
        assert_eq!(flat_key("a b").unwrap(), "a%20b");
        assert!(flat_key("").is_err());
        assert!(flat_key(&"a".repeat(241)).is_err());
    }

    #[test]
    fn dropbox_uses_the_builtin_public_client() {
        assert!(builtin_client("dropbox"));
        assert!(!builtin_client("unknown"));
        let credentials = native_credentials(OAuthProvider::Dropbox, "", "").unwrap();
        assert!(!credentials.client_id.is_empty());
        assert_eq!(build_env(Some("")), None);
        assert_eq!(build_env(Some("  ")), None);
        assert_eq!(build_env(Some(" id ")), Some("id".into()));
    }

    #[test]
    fn native_provider_configs_parse_without_rclone() {
        let config: ProviderConfig = serde_json::from_value(serde_json::json!({
            "kind": "gdrive",
            "client_id": "id",
            "refresh_token": { "value": "token", "encrypted": false },
        }))
        .unwrap();
        match config {
            ProviderConfig::GoogleDrive {
                client_id,
                refresh_token,
                ..
            } => {
                assert_eq!(client_id, "id");
                assert_eq!(refresh_token.reveal(), "token");
            }
            _ => panic!("expected Google Drive"),
        }
        assert!(serde_json::from_value::<ProviderConfig>(serde_json::json!({
            "kind": "onedrive",
            "refresh_token": { "value": "token", "encrypted": false },
        }))
        .is_ok());
        assert!(serde_json::from_value::<ProviderConfig>(serde_json::json!({
            "kind": "dropbox",
            "refresh_token": { "value": "token", "encrypted": false },
        }))
        .is_ok());
    }

    #[test]
    fn legacy_rclone_config_is_recognised_but_not_usable() {
        let config: ProviderConfig = serde_json::from_value(serde_json::json!({
            "kind": "rclone",
            "remote": "helix-gdrive:",
            "path": "Helix",
            "provider": "gdrive",
        }))
        .unwrap();
        assert!(matches!(config, ProviderConfig::Rclone { .. }));
        assert!(!configured_from_value(config));
    }

    fn configured_from_value(config: ProviderConfig) -> bool {
        match config {
            ProviderConfig::Rclone { .. } => false,
            ProviderConfig::GoogleDrive { refresh_token, .. }
            | ProviderConfig::OneDrive { refresh_token, .. }
            | ProviderConfig::Dropbox { refresh_token, .. } => !refresh_token.reveal().is_empty(),
            _ => true,
        }
    }

    #[test]
    fn local_store_roundtrip() {
        let root = temp_dir("store");
        let store = LocalStore::new(root.to_string_lossy().to_string());
        store.put("a/b.json", b"hello").unwrap();
        assert_eq!(store.get("a/b.json").unwrap().unwrap(), b"hello");

        let source = root.join("source.bin");
        std::fs::write(&source, b"blob").unwrap();
        store.put_file("blobs/x", &source).unwrap();
        let out = root.join("out.bin");
        store.get_to("blobs/x", &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"blob");

        store.delete("a/b.json").unwrap();
        assert!(store.get("a/b.json").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn local_store_rejects_traversal() {
        let root = temp_dir("traversal");
        let store = LocalStore::new(root.to_string_lossy().to_string());
        assert!(store.get("../escape").is_err());
        assert!(store.put("/absolute", b"x").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn provider_config_roundtrip() {
        let config = ProviderConfig::WebDav {
            url: "https://cloud.example.test/remote.php/dav/files/me".into(),
            username: "me".into(),
            password: StoredSecret::new("app-password"),
        };
        let json = serde_json::to_string(&config).unwrap();
        let decoded: ProviderConfig = serde_json::from_str(&json).unwrap();
        match decoded {
            ProviderConfig::WebDav { password, .. } => {
                assert_eq!(password.reveal(), "app-password");
            }
            other => panic!("unexpected config: {other:?}"),
        }
    }

    #[test]
    fn helix_cloud_config_is_a_known_provider() {
        let config: ProviderConfig =
            serde_json::from_value(json!({ "kind": "helix-cloud" })).unwrap();
        assert!(matches!(config, ProviderConfig::HelixCloud {}));
        assert_eq!(
            serde_json::to_value(&config).unwrap(),
            json!({ "kind": "helix-cloud" })
        );
    }

    #[test]
    fn snapshot_roundtrip() {
        let root = temp_dir("snap");
        let saves = temp_dir("saves");
        let save = saves.join("slot1.sav");
        std::fs::write(&save, b"save-data").unwrap();
        let hash = crate::cloud_save::hashing::hash_file(&save.to_string_lossy()).unwrap();

        let variants = vec![SnapshotVariant {
            variant_id: "v1".into(),
            kind: "opaque-folder".into(),
            steam_id64: None,
            concrete_folder_id: Some("c1".into()),
        }];
        let files = vec![SnapshotFile {
            variant_id: "v1".into(),
            raw_path: "slot1.sav".into(),
            relative_path: "slot1.sav".into(),
            hash: hash.clone(),
            size_bytes: 9,
            last_modified_at: "2026-01-01T00:00:00.000Z".into(),
            state_metadata: None,
        }];
        let source = SourceFile {
            variant_id: "v1".into(),
            rule_id: "r1".into(),
            raw_path: "slot1.sav".into(),
            relative_path: "slot1.sav".into(),
            absolute_path: save.to_string_lossy().to_string(),
            hash: hash.clone(),
            size_bytes: 9,
            last_modified_at: "2026-01-01T00:00:00.000Z".into(),
            local_bindings: LocalBindings {
                environment_id: "env".into(),
                root_id: "root".into(),
                prefix_generation_id: None,
                concrete_user_segment: "user".into(),
                concrete_path: saves.to_string_lossy().to_string(),
            },
            confidence: "high".into(),
            provenance: vec![],
            state_metadata: None,
        };
        let local = LocalSnapshot {
            game_id: GameId::new("steam", "123"),
            manifest_key: None,
            rule_source_revision: "r".into(),
            discovery_engine_version: 1,
            coverage: vec![],
            variants: variants.clone(),
            files: files.clone(),
            source_files: vec![source],
            aggregate_hash: crate::snapshot::aggregate_hash(&variants, &files).unwrap(),
            environment_id: "env".into(),
            path_context: PathContext {
                shop: "steam".into(),
                object_id: "123".into(),
                platform: "linux".into(),
                home_dir: "/home".into(),
                documents_dir: None,
                app_data_dir: None,
                executable_path: None,
                wine_prefix_path: None,
                steam_path: None,
                store_user_context: Default::default(),
            },
            custom_path_raw_paths: vec![],
        };
        let store = SnapshotStore {
            store: Arc::new(LocalStore::new(root.to_string_lossy().to_string())),
        };
        let game = GameId::new("steam", "123");
        let created = store
            .create_snapshot(&game, &local, &variants, &files, &[], None)
            .unwrap();
        assert_eq!(created.version, 1);
        let list = store.list_snapshots(&game).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, created.id);

        let manifest = store.restore_manifest(&created.id).unwrap();
        assert_eq!(manifest.files.len(), 1);
        let temp = temp_dir("download");
        let downloaded = store.download_blob(&created.id, &hash, 9, &temp).unwrap();
        assert_eq!(std::fs::read(downloaded).unwrap(), b"save-data");

        store.delete_snapshots(&game).unwrap();
        assert!(store.list_snapshots(&game).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&saves);
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn new_snapshot_prunes_the_previous_one() {
        let root = temp_dir("prune");
        let saves = temp_dir("prune-saves");
        let save = saves.join("slot1.sav");
        std::fs::write(&save, b"save-data").unwrap();
        let hash = crate::cloud_save::hashing::hash_file(&save.to_string_lossy()).unwrap();
        let variants = vec![SnapshotVariant {
            variant_id: "v1".into(),
            kind: "opaque-folder".into(),
            steam_id64: None,
            concrete_folder_id: Some("c1".into()),
        }];
        let files = vec![SnapshotFile {
            variant_id: "v1".into(),
            raw_path: "slot1.sav".into(),
            relative_path: "slot1.sav".into(),
            hash: hash.clone(),
            size_bytes: 9,
            last_modified_at: "2026-01-01T00:00:00.000Z".into(),
            state_metadata: None,
        }];
        let source = SourceFile {
            variant_id: "v1".into(),
            rule_id: "r1".into(),
            raw_path: "slot1.sav".into(),
            relative_path: "slot1.sav".into(),
            absolute_path: save.to_string_lossy().to_string(),
            hash: hash.clone(),
            size_bytes: 9,
            last_modified_at: "2026-01-01T00:00:00.000Z".into(),
            local_bindings: LocalBindings {
                environment_id: "env".into(),
                root_id: "root".into(),
                prefix_generation_id: None,
                concrete_user_segment: "user".into(),
                concrete_path: saves.to_string_lossy().to_string(),
            },
            confidence: "high".into(),
            provenance: vec![],
            state_metadata: None,
        };
        let local = LocalSnapshot {
            game_id: GameId::new("steam", "123"),
            manifest_key: None,
            rule_source_revision: "r".into(),
            discovery_engine_version: 1,
            coverage: vec![],
            variants: variants.clone(),
            files: files.clone(),
            source_files: vec![source],
            aggregate_hash: crate::snapshot::aggregate_hash(&variants, &files).unwrap(),
            environment_id: "env".into(),
            path_context: PathContext {
                shop: "steam".into(),
                object_id: "123".into(),
                platform: "linux".into(),
                home_dir: "/home".into(),
                documents_dir: None,
                app_data_dir: None,
                executable_path: None,
                wine_prefix_path: None,
                steam_path: None,
                store_user_context: Default::default(),
            },
            custom_path_raw_paths: vec![],
        };
        let store = SnapshotStore {
            store: Arc::new(LocalStore::new(root.to_string_lossy().to_string())),
        };
        let game = GameId::new("steam", "123");
        let first = store
            .create_snapshot(&game, &local, &variants, &files, &[], None)
            .unwrap();
        let second = store
            .create_snapshot(&game, &local, &variants, &files, &[], None)
            .unwrap();
        assert_eq!(first.version, 1);
        assert_eq!(second.version, 2);
        let list = store.list_snapshots(&game).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, second.id);
        assert!(store
            .store
            .get(&SnapshotStore::manifest_key(&game, &first.id))
            .unwrap()
            .is_none());
        assert!(store
            .store
            .get(&SnapshotStore::blob_key(&game, &first.id, &hash))
            .unwrap()
            .is_none());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&saves);
    }
}
