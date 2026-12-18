// The `cloud_save_*` codes in this crate, for the analytics (`ERROR_CODES`),
// and the optional OAuth app credentials baked in from the environment or the
// repository's `.env` (never committed).
include!("../hydra-analytics/error_codes_build.rs");
include!("../../tools/build-support/dotenv.rs");

const OAUTH_KEYS: &[&str] = &[
    "HELIX_GOOGLE_CLIENT_ID",
    "HELIX_GOOGLE_CLIENT_SECRET",
    "HELIX_ONEDRIVE_CLIENT_ID",
    "HELIX_ONEDRIVE_CLIENT_SECRET",
    "HELIX_DROPBOX_CLIENT_ID",
    "HELIX_DROPBOX_CLIENT_SECRET",
    "HELIX_DROPBOX_APP_KEY",
    "HELIX_DROPBOX_APP_SECRET",
];

fn main() {
    write_error_codes();
    emit_build_env(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), OAUTH_KEYS);
}
