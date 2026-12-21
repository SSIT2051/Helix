//! Exercises the real Dropbox OAuth flow, then calls the API to prove the
//! token and scopes work. Run with:
//!
//! ```sh
//! cargo run -p hydra-cloud-save --example dropbox_auth
//! ```
//!
//! Override the public app key with `HELIX_DROPBOX_APP_KEY` if needed. The
//! example prints no access or refresh token.

use hydra_cloud_save::oauth::{authorize, Credentials, OAuthProvider};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client_id = hydra_cloud_save::provider::builtin_client_id("dropbox")
        .ok_or("no Dropbox client ID is configured")?;
    let credentials = Credentials {
        client_id,
        client_secret: None,
    };

    println!("Opening Dropbox consent page. Approve access in the browser.");
    let tokens = authorize(OAuthProvider::Dropbox, &credentials)?;
    println!(
        "OAuth succeeded: refresh_token={}, scope={}",
        tokens.refresh_token.is_some(),
        tokens.scope.as_deref().unwrap_or("not reported")
    );

    let client = reqwest::blocking::Client::new();
    let account: serde_json::Value = client
        .post("https://api.dropboxapi.com/2/users/get_current_account")
        .bearer_auth(&tokens.access_token)
        .header("Content-Type", "application/json")
        .body("null")
        .send()?
        .error_for_status()?
        .json()?;
    println!(
        "Authenticated account: {}",
        account["account_id"].as_str().unwrap_or("unknown")
    );

    let listing: serde_json::Value = client
        .post("https://api.dropboxapi.com/2/files/list_folder")
        .bearer_auth(&tokens.access_token)
        .json(&serde_json::json!({
            "path": "",
            "recursive": false,
            "limit": 10,
        }))
        .send()?
        .error_for_status()?
        .json()?;
    println!(
        "App folder entries: {}",
        listing["entries"]
            .as_array()
            .map(|entries| entries.len())
            .unwrap_or(0)
    );

    Ok(())
}
