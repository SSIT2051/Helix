//! OAuth 2.0 authorization-code flow with PKCE for the cloud save providers.
//! The `oauth2` crate builds the consent URL and token requests; Helix only
//! runs the loopback listener and opens the provider's own consent page.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use oauth2::basic::{BasicClient, BasicTokenResponse};
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, RefreshToken, Scope, TokenResponse, TokenUrl,
};

use crate::error::{fail, Error, Result};

type OAuthClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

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
            Self::Dropbox => {
                "files.content.read files.content.write files.metadata.read account_info.read"
            }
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

/// The token endpoint's response, normalized for the rest of the save engine.
#[derive(Clone, Debug)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i64>,
    pub token_type: Option<String>,
    pub scope: Option<String>,
}

impl TokenSet {
    pub fn expires_in_seconds(&self) -> u64 {
        self.expires_in.unwrap_or(3600).max(60) as u64
    }
}

fn oauth_client(provider: OAuthProvider, credentials: &Credentials) -> Result<OAuthClient> {
    let client = BasicClient::new(ClientId::new(credentials.client_id.clone()))
        .set_auth_uri(
            AuthUrl::new(provider.authorize_url().to_string())
                .map_err(|error| Error::new(format!("cloud_save_oauth_url: {error}")))?,
        )
        .set_token_uri(
            TokenUrl::new(provider.token_url().to_string())
                .map_err(|error| Error::new(format!("cloud_save_oauth_url: {error}")))?,
        )
        .set_redirect_uri(
            RedirectUrl::new(provider.redirect_uri().to_string())
                .map_err(|error| Error::new(format!("cloud_save_oauth_url: {error}")))?,
        );
    Ok(
        match credentials
            .client_secret
            .as_deref()
            .filter(|secret| !secret.is_empty())
        {
            Some(secret) => client.set_client_secret(ClientSecret::new(secret.to_string())),
            None => client,
        },
    )
}

fn http_client() -> Result<oauth2::reqwest::blocking::Client> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    oauth2::reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        // Following redirects would open the token exchange up to SSRF.
        .redirect(oauth2::reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| Error::new(format!("cloud_save_oauth_client: {error}")))
}

fn authorization_url(
    provider: OAuthProvider,
    credentials: &Credentials,
    state: CsrfToken,
    challenge: PkceCodeChallenge,
) -> Result<reqwest::Url> {
    let client = oauth_client(provider, credentials)?;
    let mut request = client.authorize_url(|| state).set_pkce_challenge(challenge);
    for scope in provider.scope().split_whitespace() {
        request = request.add_scope(Scope::new(scope.to_string()));
    }
    for (key, value) in provider.extra_auth_params() {
        request = request.add_extra_param(*key, *value);
    }
    Ok(request.url().0)
}

fn token_set(token: &BasicTokenResponse) -> Result<TokenSet> {
    let access_token = token.access_token().secret().to_string();
    if access_token.is_empty() {
        return fail("cloud_save_oauth_token_empty");
    }
    Ok(TokenSet {
        access_token,
        refresh_token: token
            .refresh_token()
            .map(|token| token.secret().to_string()),
        expires_in: token.expires_in().map(|duration| duration.as_secs() as i64),
        token_type: Some(token.token_type().as_ref().to_string()),
        scope: token.scopes().map(|scopes| {
            scopes
                .iter()
                .map(|scope| scope.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        }),
    })
}

/// Opens the provider's consent page and waits for the loopback callback.
pub fn authorize(provider: OAuthProvider, credentials: &Credentials) -> Result<TokenSet> {
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let state = CsrfToken::new_random();
    let listener = TcpListener::bind(("127.0.0.1", provider.port())).map_err(|error| {
        Error::new(format!(
            "cloud_save_oauth_port: cannot listen on {}: {error}",
            provider.redirect_uri()
        ))
    })?;
    let url = authorization_url(provider, credentials, state.clone(), challenge)?;
    log::info!("Opening {} sign-in page", provider.kind());
    open_browser(url.as_str());
    let code = wait_for_code(&listener, state.secret(), Duration::from_secs(300))?;
    exchange_code(provider, credentials, code, verifier)
}

pub fn refresh(
    provider: OAuthProvider,
    credentials: &Credentials,
    refresh_token: &str,
) -> Result<TokenSet> {
    let client = oauth_client(provider, credentials)?;
    let http = http_client()?;
    let refresh_token = RefreshToken::new(refresh_token.to_string());
    let mut request = client.exchange_refresh_token(&refresh_token);
    if let Some(scope) = provider.token_scope() {
        request = request.add_scope(Scope::new(scope.to_string()));
    }
    let token = request
        .request(&http)
        .map_err(|error| Error::new(format!("cloud_save_oauth_rejected: {error}")))?;
    token_set(&token)
}

fn exchange_code(
    provider: OAuthProvider,
    credentials: &Credentials,
    code: String,
    verifier: PkceCodeVerifier,
) -> Result<TokenSet> {
    let client = oauth_client(provider, credentials)?;
    let http = http_client()?;
    let token = client
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(verifier)
        .request(&http)
        .map_err(|error| Error::new(format!("cloud_save_oauth_rejected: {error}")))?;
    token_set(&token)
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
        let verifier =
            PkceCodeVerifier::new("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string());
        assert_eq!(
            PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorization_url_carries_pkce_and_state() {
        let credentials = Credentials {
            client_id: "client".into(),
            client_secret: None,
        };
        let (challenge, _verifier) = PkceCodeChallenge::new_random_sha256();
        let expected_challenge = challenge.as_str().to_string();
        let url = authorization_url(
            OAuthProvider::GoogleDrive,
            &credentials,
            CsrfToken::new("state".to_string()),
            challenge,
        )
        .unwrap();
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query.get("client_id").map(String::as_str), Some("client"));
        assert_eq!(query.get("state").map(String::as_str), Some("state"));
        assert_eq!(
            query.get("code_challenge").map(String::as_str),
            Some(expected_challenge.as_str())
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
