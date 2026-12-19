//! Help: the guide articles.
//!
//! A guide link carries an article key. Helix resolves it to the public docs
//! site and opens that page in the browser. The docs are part of this
//! project, so there is no Hydra help-center dependency.

const DOCS_URL: &str = "https://helix-launcher.pages.dev/wiki";

/// The docs page (and heading) for an article key.
fn article_path(key: &str) -> Option<&'static str> {
    let path = match key {
        "cannot-write-directory" => "troubleshooting#cannot-write-the-game-directory",
        "seeding" => "sources#seeding",
        "peers-and-seeds" => "sources#peers-and-seeds",
        "steam-achievements" => "troubleshooting#steam-achievements",
        "install-duckstation"
        | "install-pcsx2"
        | "install-rpcs3"
        | "install-retroarch"
        | "install-ppsspp"
        | "install-dolphin"
        | "install-shadps4" => "getting-started#emulators",
        "wii-saves" => "cloud-saves#wii-saves",
        "retroachievements-emulators" => "getting-started#emulators",
        "downloading-metadata" => "troubleshooting#metadata-does-not-load",
        _ => return None,
    };
    Some(path)
}

/// The docs page for `key`. `language` is kept for the call sites; the docs
/// currently ship in English.
pub fn article_url(_language: &str, key: &str) -> Option<String> {
    article_path(key).map(|path| format!("{DOCS_URL}/{path}"))
}

/// A guide link's click: the article in the browser. Unknown keys do
/// nothing.
pub fn open_article(key: &str) {
    let language = crate::app::i18n().language().to_string();
    match article_url(&language, key) {
        Some(url) => crate::services::checkout::open_external(&url),
        None => log::warn!("No help article for {key}"),
    }
}
