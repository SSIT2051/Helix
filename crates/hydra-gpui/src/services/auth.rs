//! Signing in through the Helix/Hydra chooser and out (a confirmation modal,
//! then [`sign_out`]).

use gpui::App;
use hydra_db::keys;
use serde_json::Value;

use crate::app::{self, tr};
use crate::components::modal::{self, Confirm};
use crate::components::toast;
use crate::shell;

/// The Helix website, which owns sign-in, sign-up and the profile editor.
pub const HELIX_SITE_URL: &str = "https://helix-community.pages.dev/";
/// The sign-in page, told to return to the launcher after success.
pub const HELIX_SIGN_IN_URL: &str = "https://helix-community.pages.dev/login?desktop=1";

/// The Helix/local chooser. Hydra accounts are no longer offered.
pub fn sign_in(cx: &mut App) {
    super::auth_choice::open(cx);
}

/// Open the Helix site in the user's browser. The site returns a session to
/// `hydralauncher://helix-auth`, which [`super::deeplink::handle`] adopts.
pub fn open_helix_site(cx: &mut App) {
    super::checkout::open_external(HELIX_SITE_URL);
    let _ = cx;
}

/// Open the Helix sign-in page directly.
pub fn open_helix_sign_in(cx: &mut App) {
    super::checkout::open_external(HELIX_SIGN_IN_URL);
    let _ = cx;
}

/// Kept for the development flag and old call sites; Hydra sign-in is no
/// longer reachable from the chooser.
pub fn sign_in_hydra(cx: &mut App) {
    super::auth_window::open(super::auth_window::Page::SignIn, cx);
}

/// The sign-out confirmation, then the sign-out, the toast and the home page.
pub fn confirm_sign_out(cx: &mut App) {
    modal::confirm(
        Confirm::new(
            tr("user_profile.sign_out_modal_title"),
            tr("user_profile.sign_out_modal_text"),
            tr("user_profile.sign_out"),
            tr("user_profile.cancel"),
            true,
            |_, cx| {
                sign_out(cx);
                toast::success(tr("user_profile.successfully_signed_out"), cx);
                shell::navigate("/", cx);
            },
        ),
        cx,
    );
}

/// The session, the library and the downloads go.
pub fn sign_out(cx: &mut App) {
    hydra_analytics::track(hydra_analytics::Event::SignOut);
    // the cached user details
    app::storage_remove("userDetails");
    hydra_helix_account::sign_out(&app::db());
    crate::services::steam_sync::reset_startup();
    // social.on_sign_out: the chat window and its state, the friends
    crate::services::realtime::close();
    crate::chat_window::close(cx);
    crate::services::chat::on_sign_out(cx);
    // the friends snapshot and window belong to the old account
    crate::friends_window::on_sign_out(cx);
    crate::services::downloads::stop_active();
    crate::services::achievements::on_signed_out();
    hydra_core::souvenir_worker::stop();
    let core = app::core();
    core.api.clear_session();
    if let Err(error) = core.db.remove_backups() {
        log::warn!("could not remove the damaged database's backup: {error}");
    }
    for sublevel in [keys::GAMES, keys::DOWNLOADS, keys::DOWNLOAD_LAYOUT_STATE] {
        for (key, _) in core.db.entries::<Value>(sublevel).unwrap_or_default() {
            let _ = core.db.delete_in(sublevel, &key);
        }
    }
    // the emulator and RetroArch scan data
    hydra_emulators::config::reset_scan_data(&core.db);
    app::reload_user(cx);
    shell::reload_library(cx);
    crate::services::downloads::touch(cx);
}
