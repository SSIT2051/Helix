//! Native OAuth 2.0 authorization-code flow with PKCE for the cloud save
//! providers. No external helper binary is involved: Helix opens the
//! provider's own consent page, receives the code on a loopback redirect and
//! exchanges it for a refresh token.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::{fail, Error, Result};

/// The provider-specific OAuth endpoints and scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OAuthProvider {
    GoogleDrive,
    OneDrive,
    Dropbox,
}

impl OAuthProvider {
    pub fn from_kind(kind: &str) -> Option<Self> {
        match kind {
            "gdrive" => Some(Self::GoogleDrive),
            "onedrive" => Some(Self::OneDrive),
            "dropbox" => Some(Self::Dropbox),
            _ => None,
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::GoogleDrive => "gdrive",
            Self::OneDrive => "onedrive",
            Self::Dropbox => "dropbox",
        }
    }

    fn authorize_url(self) -> &'static str {
        match self {
            Self::GoogleDrive => "https://accounts.google.com/o/oauth2/v2/auth",
            Self::OneDrive => "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            Self::Dropbox => "https://www.dropbox.com/oauth2/authorize",
        }
    }

    fn token_url(self) -> &'static str {
        match self {
            Self::GoogleDrive => "https://oauth2.googleapis.com/token",
            Self::OneDrive => "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            Self::Dropbox => "https://api.dropboxapi.com/oauth2/token",
        }
    }

    fn scope(self) -> &'static str {
        match self {
            // drive.file: files Helix creates, not the user's whole drive.
            Self::GoogleDrive => "https://www.googleapis.com/auth/drive.file",
            Self::OneDrive => "offline_access Files.ReadWrite.AppFolder",
            Self::Dropbox => "files.content.read files.content.write account_info.read",
        }
    }

    fn redirect_uri(self) -> &'static str {
        match self {
            Self::GoogleDrive => "http://127.0.0.1:53682/oauth2callback",
            Self::OneDrive => "http://localhost:53683/oauth2callback",
            Self::Dropbox => "http://localhost:53684/oauth2callback",
        }
    }

    fn port(self) -> u16 {
        match self {
            Self::GoogleDrive => 53682,
            Self::OneDrive => 53683,
            Self::Dropbox => 53684,
        }
    }

    fn extra_auth_params(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::GoogleDrive => &[("access_type", "offline"), ("prompt", "consent")],
            Self::OneDrive => &[("response_mode", "query")],
            Self::Dropbox => &[("token_access_type", "offline")],
        }
    }

    fn token_scope(self) -> Option<&'static str> {
        match self {
            Self::OneDrive => Some(self.scope()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub client_id: String,
    pub client_secret: Option<String>,
}

/// The token endpoint's response.
#[derive(Clone, Debug, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

impl TokenSet {
    pub fn expires_in_seconds(&self) -> u64 {
        self.expires_in.unwrap_or(3600).max(60) as u64
    }
}

/// Opens the provider's consent page and waits for the loopback callback.
pub fn authorize(provider: OAuthProvider, credentials: &Credentials) -> Result<TokenSet> {
    let verifier = code_verifier();
    let challenge = code_challenge(&verifier);
    let state = uuid::Uuid::new_v4().simple().to_string();
    let listener = TcpListener::bind(("127.0.0.1", provider.port())).map_err(|error| {
        Error::new(format!(
            "cloud_save_oauth_port: cannot listen on {}: {error}",
            provider.redirect_uri()
        ))
    })?;
    let url = authorization_url(provider, credentials, &state, &challenge)?;
    log::info!("Opening {} sign-in page", provider.kind());
    open_browser(url.as_str());
    let code = wait_for_code(&listener, &state, Duration::from_secs(300))?;
    exchange_code(provider, credentials, &code, &verifier)
}

pub fn refresh(
    provider: OAuthProvider,
    credentials: &Credentials,
    refresh_token: &str,
) -> Result<TokenSet> {
    let mut form = vec![
        ("client_id", credentials.client_id.as_str()),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ];
    if let Some(secret) = credentials.client_secret.as_deref() {
        form.push(("client_secret", secret));
    }
    if let Some(scope) = provider.token_scope() {
        form.push(("scope", scope));
    }
    token_request(provider, &form)
}

fn exchange_code(
    provider: OAuthProvider,
    credentials: &Credentials,
    code: &str,
    verifier: &str,
) -> Result<TokenSet> {
    let mut form = vec![
        ("client_id", credentials.client_id.as_str()),
        ("code", code),
        ("code_verifier", verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", provider.redirect_uri()),
    ];
    if let Some(secret) = credentials.client_secret.as_deref() {
        form.push(("client_secret", secret));
    }
    if let Some(scope) = provider.token_scope() {
        form.push(("scope", scope));
    }
    token_request(provider, &form)
}

fn token_request(provider: OAuthProvider, form: &[(&str, &str)]) -> Result<TokenSet> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| Error::new(format!("cloud_save_oauth_client: {error}")))?;
    let body = form
        .iter()
        .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    let response = client
        .post(provider.token_url())
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .map_err(|error| Error::new(format!("cloud_save_oauth_request: {error}")))?;
    let status = response.status();
    let body = response
        .text()
        .map_err(|error| Error::new(format!("cloud_save_oauth_response: {error}")))?;
    if !status.is_success() {
        return Err(Error::new(format!(
            "cloud_save_oauth_rejected: {status}: {}",
            body.chars().take(300).collect::<String>()
        )));
    }
    let token: TokenSet = serde_json::from_str(&body)
        .map_err(|error| Error::new(format!("cloud_save_oauth_token: {error}")))?;
    if token.access_token.is_empty() {
        return fail("cloud_save_oauth_token_empty");
    }
    Ok(token)
}

fn authorization_url(
    provider: OAuthProvider,
    credentials: &Credentials,
    state: &str,
    challenge: &str,
) -> Result<reqwest::Url> {
    let mut url = reqwest::Url::parse(provider.authorize_url())
        .map_err(|error| Error::new(format!("cloud_save_oauth_url: {error}")))?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("client_id", &credentials.client_id);
        query.append_pair("redirect_uri", provider.redirect_uri());
        query.append_pair("response_type", "code");
        query.append_pair("scope", provider.scope());
        query.append_pair("state", state);
        query.append_pair("code_challenge", challenge);
        query.append_pair("code_challenge_method", "S256");
        for (key, value) in provider.extra_auth_params() {
            query.append_pair(key, value);
        }
    }
    Ok(url)
}

fn code_verifier() -> String {
    let mut bytes = [0u8; 64];
    for chunk in bytes.chunks_mut(16) {
        chunk.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    URL_SAFE_NO_PAD.encode(bytes)
}

fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn wait_for_code(
    listener: &TcpListener,
    expected_state: &str,
    timeout: Duration,
) -> Result<String> {
    listener
        .set_nonblocking(true)
        .map_err(|error| Error::new(format!("cloud_save_oauth_listener: {error}")))?;
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let request = read_request(&mut stream);
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or_default();
                let (path, query) = target.split_once('?').unwrap_or((target, ""));
                if path != "/oauth2callback" {
                    respond(&mut stream, 404, "Not found");
                    continue;
                }
                let params = parse_query(query);
                let outcome = match (params.get("error"), params.get("state"), params.get("code")) {
                    (Some(error), _, _) => {
                        Err(Error::new(format!("cloud_save_oauth_denied: {error}")))
                    }
                    (None, Some(state), _) if state != expected_state => {
                        Err(Error::new("cloud_save_oauth_state_mismatch"))
                    }
                    (None, _, Some(code)) => Ok(code.clone()),
                    _ => Err(Error::new("cloud_save_oauth_code_missing")),
                };
                match &outcome {
                    Ok(_) => respond(
                        &mut stream,
                        200,
                        "Helix is connected. You can close this window.",
                    ),
                    Err(error) => respond(&mut stream, 400, &error.message),
                }
                return outcome;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return fail("cloud_save_oauth_timeout");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => {
                return Err(Error::new(format!("cloud_save_oauth_listener: {error}")));
            }
        }
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buffer = [0u8; 8192];
    let read = stream.read(&mut buffer).unwrap_or(0);
    String::from_utf8_lossy(&buffer[..read]).into_owned()
}

fn respond(stream: &mut TcpStream, status: u16, message: &str) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Helix</title>\
         <body style=\"font:16px system-ui;background:#111;color:#eee;padding:40px\">\
         <p>{message}</p></body>"
    );
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn parse_query(query: &str) -> std::collections::HashMap<String, String> {
    let mut params = std::collections::HashMap::new();
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        params.insert(percent_decode(key), percent_decode(value));
    }
    params
}

fn form_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'*' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = &value[index + 1..index + 3];
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    let _ = hydra_core::process::command("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = hydra_core::process::command("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = hydra_core::process::command("xdg-open").arg(url).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            code_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorization_url_carries_pkce_and_state() {
        let credentials = Credentials {
            client_id: "client".into(),
            client_secret: None,
        };
        let url = authorization_url(
            OAuthProvider::GoogleDrive,
            &credentials,
            "state",
            "challenge",
        )
        .unwrap();
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query.get("client_id").map(String::as_str), Some("client"));
        assert_eq!(query.get("state").map(String::as_str), Some("state"));
        assert_eq!(
            query.get("code_challenge").map(String::as_str),
            Some("challenge")
        );
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1:53682/oauth2callback")
        );
    }

    #[test]
    fn callback_query_decodes_the_code() {
        let params = parse_query("code=abc%2F123&state=xyz");
        assert_eq!(params.get("code").map(String::as_str), Some("abc/123"));
        assert_eq!(params.get("state").map(String::as_str), Some("xyz"));
    }

    #[test]
    fn providers_have_distinct_loopback_redirects() {
        assert_eq!(OAuthProvider::GoogleDrive.port(), 53682);
        assert_eq!(OAuthProvider::OneDrive.port(), 53683);
        assert_eq!(OAuthProvider::Dropbox.port(), 53684);
    }
}
