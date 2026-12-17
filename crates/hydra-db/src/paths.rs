//! Where the Electron app keeps its data, and where Hydra keeps its own.

use std::path::PathBuf;

/// The Electron app's `userData` folder (`hydralauncher` in the platform's
/// config folder), read once to import an existing library. `HELIX_ELECTRON_USER_DATA`
/// overrides it; `HYDRA_ELECTRON_USER_DATA` is the old name.
pub fn electron_user_data() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("HELIX_ELECTRON_USER_DATA") {
        return Some(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("HYDRA_ELECTRON_USER_DATA") {
        return Some(PathBuf::from(path));
    }
    platform_config_dir().map(|dir| dir.join("hydralauncher"))
}

/// Helix's data folder, separate from Hydra's so both can be installed.
/// `HELIX_USER_DATA` overrides it; `HYDRA_USER_DATA` is the old name.
pub fn native_user_data() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("HELIX_USER_DATA") {
        return Some(PathBuf::from(path));
    }
    if let Some(path) = std::env::var_os("HYDRA_USER_DATA") {
        return Some(PathBuf::from(path));
    }
    platform_config_dir().map(|dir| dir.join("helix-native"))
}

/// `helix-db`, or `helix-db-staging` when the API URL says staging.
pub fn database_name(api_url: &str) -> &'static str {
    if api_url.contains("staging") {
        "helix-db-staging"
    } else {
        "helix-db"
    }
}

fn platform_config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}
