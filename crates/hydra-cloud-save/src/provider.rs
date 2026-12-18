//! User-owned storage for cloud saves.
//!
//! The save engine only needs four operations: keep a snapshot index, keep a
//! snapshot manifest, upload file blobs and download them again. This module
//! implements those operations on top of a `Store` (a local folder, WebDAV or
//! an rclone remote), so cloud saves work without a Helix/Hydra account.
//!
//! Google Drive, Dropbox, OneDrive, S3 and most VPS/NAS setups are reachable
//! through rclone. WebDAV covers Nextcloud, Synology, ownCloud and Apache
//! mod_dav directly.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use hydra_db::{keys, Db};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{fail, Error, Result};
use crate::model::{
    FileIdentity, GameId, ManifestSnapshot, RemoteGameSnapshot, RemoteSnapshotSummary,
    RestoreManifest, SnapshotFile, SnapshotVariant,
};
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
    Rclone {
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

/// The provider from the stored preferences.
pub fn from_db(db: &Db) -> Result<Arc<dyn CloudProvider>> {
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
        ProviderConfig::Rclone { remote, path, .. } => {
            if remote.trim().is_empty() {
                return fail("cloud_save_provider_remote_empty");
            }
            Arc::new(RcloneStore::new(remote, path))
        }
    };
    Ok(Arc::new(SnapshotStore { store }))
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
        Ok(ProviderConfig::Rclone { remote, .. }) => !remote.trim().is_empty(),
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

/// The rclone config Helix owns, separate from a user's `~/.config/rclone`.
/// An existing rclone config is copied once so remotes configured before this
/// split keep working.
pub fn rclone_config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
    let path = base.join("helix-native").join("rclone.conf");
    if !path.exists() {
        let legacy = base.join("rclone").join("rclone.conf");
        if legacy.exists() {
            if let Some(parent) = path.parent() {
                if std::fs::create_dir_all(parent).is_ok() {
                    let _ = std::fs::copy(legacy, &path);
                }
            }
        }
    }
    path
}

const RCLONE_VERSION: &str = "1.76.1";

struct RcloneDownload {
    url: String,
    sha256: &'static str,
}

fn rclone_target(os: &str, arch: &str) -> Option<(&'static str, &'static str)> {
    match (os, arch) {
        ("linux", "x86_64") => Some((
            "linux-amd64",
            "76e009a1d5d9325eeec3f9e0f6140c48f7b06a8cc66cec4d8ce8f1024ffa6c31",
        )),
        ("linux", "aarch64") => Some((
            "linux-arm64",
            "3eef4b7ed3f71f9d8c37ab63939caafb35f61441819bb91c53b4ce5c1181c698",
        )),
        ("macos", "x86_64") => Some((
            "osx-amd64",
            "e87e6578a46f1f4fc6c47f06cc998b738c6ef4499ead8409f1a85fef63386213",
        )),
        ("macos", "aarch64") => Some((
            "osx-arm64",
            "f8a11796fca19cf93e8f2ea9975c63ce976b48975af3f3ccf734441479eac292",
        )),
        ("windows", "x86_64") => Some((
            "windows-amd64",
            "dd427474e0cdb8bf1461c742340c893f153ec7bede92e5c1c80659248ec1dfa8",
        )),
        _ => None,
    }
}

fn rclone_download() -> Option<RcloneDownload> {
    let (target, sha256) = rclone_target(std::env::consts::OS, std::env::consts::ARCH)?;
    Some(RcloneDownload {
        url: format!(
            "https://downloads.rclone.org/v{RCLONE_VERSION}/rclone-v{RCLONE_VERSION}-{target}.zip"
        ),
        sha256,
    })
}

fn rclone_file_name() -> &'static str {
    if cfg!(windows) {
        "rclone.exe"
    } else {
        "rclone"
    }
}

fn rclone_bin_dir() -> PathBuf {
    rclone_config_path()
        .parent()
        .map(|parent| parent.join("bin"))
        .unwrap_or_else(|| std::env::temp_dir().join("helix-rclone"))
}

fn bundled_rclone_path() -> PathBuf {
    rclone_bin_dir().join(rclone_file_name())
}

fn rclone_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("HELIX_RCLONE") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(rclone_file_name());
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    let bundled = bundled_rclone_path();
    if bundled.is_file() {
        return bundled;
    }
    PathBuf::from("rclone")
}

fn rclone_works(path: &Path) -> bool {
    Command::new(path)
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Returns once an rclone binary is available. A package may carry one beside
/// the executable; otherwise the pinned official build is downloaded into the
/// Helix config directory, so users never install rclone themselves.
fn ensure_rclone() -> Result<()> {
    if rclone_works(&rclone_binary()) {
        return Ok(());
    }
    if std::env::var_os("HELIX_RCLONE").is_some() {
        return Err(Error::new(
            "HELIX_RCLONE does not point to a working rclone",
        ));
    }
    log::info!("rclone not found; downloading rclone {RCLONE_VERSION}");
    install_rclone()?;
    if rclone_works(&rclone_binary()) {
        Ok(())
    } else {
        Err(Error::new("rclone could not be started after installation"))
    }
}

fn install_rclone() -> Result<()> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let download = rclone_download().ok_or_else(|| {
        Error::new(format!(
            "no rclone build for {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ))
    })?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| Error::new(format!("rclone download setup failed: {e}")))?;
    let bytes = client
        .get(&download.url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|e| Error::new(format!("rclone download failed: {e}")))?
        .bytes()
        .map_err(|e| Error::new(format!("rclone download failed: {e}")))?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !digest.eq_ignore_ascii_case(download.sha256) {
        return Err(Error::new("rclone download checksum mismatch"));
    }

    let dir = rclone_bin_dir();
    install_rclone_archive(&bytes, &dir)?;
    save_rclone_license(&client, &dir);
    Ok(())
}

fn install_rclone_archive(bytes: &[u8], dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)
        .map_err(|e| Error::new(format!("create {}: {e}", dir.display())))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| Error::new(format!("open rclone archive: {e}")))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| Error::new(format!("read rclone archive: {e}")))?;
        let entry_name = entry
            .name()
            .map_err(|e| Error::new(format!("read rclone archive: {e}")))?;
        if entry_name.rsplit('/').next() != Some(rclone_file_name()) {
            continue;
        }
        let mut binary = Vec::new();
        entry
            .read_to_end(&mut binary)
            .map_err(|e| Error::new(format!("read rclone binary: {e}")))?;
        let target = dir.join(rclone_file_name());
        let temp = dir.join(format!(".{}.tmp", rclone_file_name()));
        std::fs::write(&temp, &binary)
            .map_err(|e| Error::new(format!("write {}: {e}", temp.display())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| Error::new(format!("chmod {}: {e}", temp.display())))?;
        }
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        std::fs::rename(&temp, &target)
            .map_err(|e| Error::new(format!("install {}: {e}", target.display())))?;
        return Ok(());
    }
    Err(Error::new(
        "rclone archive did not contain the rclone binary",
    ))
}

fn save_rclone_license(client: &reqwest::blocking::Client, dir: &Path) {
    let url = format!("https://raw.githubusercontent.com/rclone/rclone/v{RCLONE_VERSION}/COPYING");
    if let Ok(response) = client.get(url).send() {
        if let Ok(text) = response.text() {
            let _ = std::fs::write(dir.join("rclone-COPYING.txt"), text);
        }
    }
}

fn rclone_command() -> Command {
    let mut command = Command::new(rclone_binary());
    command.arg("--config").arg(rclone_config_path());
    command
}

fn rclone_remote(provider: &str) -> Option<(&'static str, &'static str)> {
    match provider {
        "gdrive" => Some(("helix-gdrive", "drive")),
        "onedrive" => Some(("helix-onedrive", "onedrive")),
        "dropbox" => Some(("helix-dropbox", "dropbox")),
        _ => None,
    }
}

/// The fixed rclone remote name for a one-click provider.
pub fn remote_for(provider: &str) -> Option<&'static str> {
    rclone_remote(provider).map(|(remote, _)| remote)
}

/// `rclone config show` exits successfully for a missing remote and prints a
/// comment instead of a `type` line, so the output decides whether it exists.
fn rclone_config_has_remote(stdout: &[u8]) -> bool {
    String::from_utf8_lossy(stdout)
        .lines()
        .any(|line| line.trim_start().starts_with("type ="))
}

/// Opens the provider's sign-in page through rclone and stores the token in
/// Helix's own rclone config. Returns after the browser flow finishes.
pub fn connect(provider: &str) -> Result<()> {
    let (remote, kind) =
        rclone_remote(provider).ok_or_else(|| Error::new("unknown cloud provider"))?;
    ensure_rclone()?;
    let config = rclone_config_path();
    if let Some(parent) = config.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::new(format!("create {}: {e}", parent.display())))?;
    }
    let existing = rclone_command()
        .args(["config", "show", remote])
        .output()
        .map(|output| output.status.success() && rclone_config_has_remote(&output.stdout))
        .unwrap_or(false);
    let mut command = rclone_command();
    if existing {
        command.args(["config", "reconnect", &format!("{remote}:")]);
    } else {
        command.args(["config", "create", remote, kind, "config_is_local=true"]);
    }
    let output = command
        .output()
        .map_err(|e| Error::new(format!("rclone is not available: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        log::error!("rclone connect failed: {}", stderr.trim());
        return fail("cloud_save_connect_failed");
    }
    Ok(())
}

struct RcloneStore {
    remote: String,
    path: String,
}

impl RcloneStore {
    fn new(remote: String, path: String) -> Self {
        Self {
            remote: remote.trim().to_string(),
            path: path.trim_matches('/').to_string(),
        }
    }

    fn remote_root(&self) -> String {
        let remote = if self.remote.ends_with(':') {
            self.remote.clone()
        } else {
            format!("{}:", self.remote)
        };
        if self.path.is_empty() {
            remote
        } else {
            format!("{remote}{}", self.path)
        }
    }

    fn key_path(&self, key: &str) -> String {
        format!("{}/{}", self.remote_root(), key)
    }

    fn run(&self, args: &[&str]) -> Result<std::process::Output> {
        let output = rclone_command()
            .args(args)
            .output()
            .map_err(|e| Error::new(format!("rclone is not available: {e}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Error::new(format!("rclone failed: {}", stderr.trim())));
        }
        Ok(output)
    }
}

impl Store for RcloneStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let output = rclone_command()
            .arg("cat")
            .arg(self.key_path(key))
            .output()
            .map_err(|e| Error::new(format!("rclone is not available: {e}")))?;
        if output.status.success() {
            return Ok(Some(output.stdout));
        }
        let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
        if stderr.contains("not found") || stderr.contains("directory not found") {
            return Ok(None);
        }
        Err(Error::new(format!("rclone cat failed: {}", stderr.trim())))
    }

    fn put(&self, key: &str, bytes: &[u8]) -> Result<()> {
        let temp = std::env::temp_dir().join(format!("helix-cloud-{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&temp, bytes)
            .map_err(|e| Error::new(format!("write {}: {e}", temp.display())))?;
        let result = self.put_file(key, &temp);
        let _ = std::fs::remove_file(&temp);
        result
    }

    fn put_file(&self, key: &str, source: &Path) -> Result<()> {
        let source = source.to_string_lossy();
        let dest = self.key_path(key);
        self.run(&["copyto", source.as_ref(), dest.as_str()])?;
        Ok(())
    }

    fn get_to(&self, key: &str, dest: &Path) -> Result<()> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("create {}: {e}", parent.display())))?;
        }
        let source = self.key_path(key);
        let dest = dest.to_string_lossy();
        self.run(&["copyto", source.as_str(), dest.as_ref()])?;
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        let _ = rclone_command()
            .arg("deletefile")
            .arg(self.key_path(key))
            .output();
        Ok(())
    }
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
    use std::io::Write;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("helix-provider-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn one_click_providers_use_fixed_remotes() {
        assert_eq!(remote_for("gdrive"), Some("helix-gdrive"));
        assert_eq!(remote_for("onedrive"), Some("helix-onedrive"));
        assert_eq!(remote_for("dropbox"), Some("helix-dropbox"));
        assert_eq!(remote_for("rclone"), None);
    }

    #[test]
    fn rclone_config_show_tells_a_missing_remote_from_a_real_one() {
        assert!(!rclone_config_has_remote(
            b"[helix-gdrive]\n# couldn't find type of fs for \"helix-gdrive\"\n"
        ));
        assert!(rclone_config_has_remote(b"[helix-gdrive]\ntype = drive\n"));
    }

    #[test]
    fn rclone_downloads_are_pinned_per_platform() {
        let (target, sha) = rclone_target("linux", "x86_64").unwrap();
        assert_eq!(target, "linux-amd64");
        assert_eq!(sha.len(), 64);
        assert_eq!(
            rclone_target("windows", "x86_64").unwrap().0,
            "windows-amd64"
        );
        assert_eq!(rclone_target("macos", "aarch64").unwrap().0, "osx-arm64");
        assert!(rclone_target("plan9", "x86_64").is_none());
    }

    #[test]
    fn rclone_archive_installs_the_binary() {
        let dir = temp_dir("rclone-archive");
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer
            .start_file(
                format!("rclone-v1.76.1-linux-amd64/{}", rclone_file_name()),
                options,
            )
            .unwrap();
        writer.write_all(b"fake rclone").unwrap();
        let bytes = writer.finish().unwrap().into_inner();

        install_rclone_archive(&bytes, &dir).unwrap();
        let installed = dir.join(rclone_file_name());
        assert_eq!(std::fs::read(&installed).unwrap(), b"fake rclone");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(
                std::fs::metadata(&installed).unwrap().permissions().mode() & 0o111,
                0
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "downloads the pinned rclone build"]
    fn rclone_download_installs_a_working_binary() {
        let dir = temp_dir("rclone-download");
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        install_rclone().unwrap();
        assert!(rclone_works(&rclone_binary()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rclone_config_keeps_the_one_click_provider() {
        let config: ProviderConfig = serde_json::from_value(serde_json::json!({
            "kind": "rclone",
            "remote": "helix-gdrive:",
            "path": "Helix",
            "provider": "gdrive",
        }))
        .unwrap();
        match config {
            ProviderConfig::Rclone {
                remote, provider, ..
            } => {
                assert_eq!(remote, "helix-gdrive:");
                assert_eq!(provider, "gdrive");
            }
            _ => panic!("expected rclone"),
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
