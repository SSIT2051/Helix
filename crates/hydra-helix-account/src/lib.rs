//! Optional Helix accounts.
//!
//! Helix does not need an account to launch, download, keep a local library
//! or sync saves. An account only unlocks the community and the playtime
//! leaderboard. Supabase owns the password hashing and sessions; this crate
//! stores the session encrypted with the OS key store.
//!
//! Usernames are the login name. Supabase still needs an email-shaped
//! identifier, so the auth email is `<username>@helix.local`; the optional
//! real email is stored only as private profile metadata.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use hydra_db::{Db, keys};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SUPABASE_URL: &str = "https://juqofhvnnzhlewlhlkon.supabase.co";

/// Publishable key. It is safe in a client; row-level security protects data.
pub const SUPABASE_ANON_KEY: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJzdXBhYmFzZSIsInJlZiI6Imp1cW9maHZubnpobGV3bGhsa29uIiwicm9sZSI6ImFub24iLCJpYXQiOjE3OTc2MDk3NjIsImV4cCI6MjExMzE4NTc2Mn0.6AYBXgDOUarUdFF0_oPH81hpEfseqKhJlDFft3l6K9k";

fn env_value(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
}

/// The auth/storage project. A release build can point Helix Cloud at a
/// self-hosted Supabase project without rebuilding the launcher.
pub fn supabase_url() -> String {
    env_value("HELIX_SUPABASE_URL").unwrap_or_else(|| SUPABASE_URL.to_string())
}

pub fn supabase_anon_key() -> String {
    env_value("HELIX_SUPABASE_ANON_KEY").unwrap_or_else(|| SUPABASE_ANON_KEY.to_string())
}

/// `userPreferences.helixAccount`
pub const PREFS_KEY: &str = "helixAccount";

#[derive(Debug, Clone)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Error(message.into()))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds.
    pub expires_at: i64,
    pub user_id: String,
    pub username: String,
}

impl Session {
    pub fn expired(&self) -> bool {
        self.expires_at <= now() + 60
    }
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    value: String,
    encrypted: bool,
}

#[derive(Deserialize)]
struct AuthUser {
    id: String,
    #[serde(default)]
    user_metadata: Value,
    #[serde(default)]
    identities: Vec<Value>,
}

#[derive(Deserialize)]
struct AuthResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    user: Option<AuthUser>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

pub fn validate_username(username: &str) -> Result<String> {
    let username = username.trim().to_lowercase();
    if !(3..=24).contains(&username.len())
        || !username
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return fail("helix_username_invalid");
    }
    Ok(username)
}

pub fn auth_email(username: &str) -> String {
    format!("{}@helix.local", username.trim().to_lowercase())
}

pub fn load(db: &Db) -> Option<Session> {
    let prefs: Value = db.get(keys::USER_PREFERENCES)?;
    let sealed: Sealed = serde_json::from_value(prefs.get(PREFS_KEY)?.clone()).ok()?;
    let plain = hydra_safe_storage::open(&sealed.value, sealed.encrypted)?;
    serde_json::from_str(&plain).ok()
}

pub fn current(db: &Db) -> Option<Session> {
    load(db)
}

pub fn save(db: &Db, session: &Session) -> Result<()> {
    let plain = serde_json::to_string(session).map_err(|e| Error(e.to_string()))?;
    let (value, encrypted) = hydra_safe_storage::seal(&plain)
        .map_err(|e| Error(format!("could not protect the Helix session: {e}")))?;
    let mut prefs: Value = db.get(keys::USER_PREFERENCES).unwrap_or_else(|| json!({}));
    if !prefs.is_object() {
        prefs = json!({});
    }
    prefs[PREFS_KEY] =
        serde_json::to_value(Sealed { value, encrypted }).map_err(|e| Error(e.to_string()))?;
    db.put(keys::USER_PREFERENCES, &prefs)
        .map_err(|e| Error(e.to_string()))
}

pub fn clear(db: &Db) -> Result<()> {
    let mut prefs: Value = db.get(keys::USER_PREFERENCES).unwrap_or_else(|| json!({}));
    if let Some(object) = prefs.as_object_mut() {
        object.remove(PREFS_KEY);
    }
    db.put(keys::USER_PREFERENCES, &prefs)
        .map_err(|e| Error(e.to_string()))
}

fn client() -> Result<reqwest::blocking::Client> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| Error(format!("Helix account client: {e}")))
}

fn auth_error(status: u16, body: &str) -> Error {
    let value: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let message = value
        .get("msg")
        .or_else(|| value.get("error_description"))
        .or_else(|| value.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("request failed");
    if message.to_lowercase().contains("database error")
        || message.to_lowercase().contains("already")
    {
        return Error("helix_username_taken".into());
    }
    if message.to_lowercase().contains("invalid login")
        || message.to_lowercase().contains("invalid credentials")
    {
        return Error("helix_invalid_credentials".into());
    }
    Error(format!("helix_auth_{status}: {message}"))
}

fn post_json(path: &str, body: &Value, token: Option<&str>) -> Result<(u16, String)> {
    let client = client()?;
    let mut request = client
        .post(format!("{}{path}", supabase_url()))
        .header("apikey", supabase_anon_key())
        .json(body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .map_err(|e| Error(format!("helix_auth_network: {e}")))?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .map_err(|e| Error(format!("helix_auth_read: {e}")))?;
    Ok((status, body))
}

fn get_json(path: &str, token: &str) -> Result<(u16, String)> {
    let client = client()?;
    let response = client
        .get(format!("{}{path}", supabase_url()))
        .header("apikey", supabase_anon_key())
        .bearer_auth(token)
        .send()
        .map_err(|e| Error(format!("helix_auth_network: {e}")))?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .map_err(|e| Error(format!("helix_auth_read: {e}")))?;
    Ok((status, body))
}

/// Adopt a session created by the website (the "Login with Helix" page).
///
/// The token is checked against `/auth/v1/user` before it is stored, so a
/// deep link cannot plant an arbitrary session. The website only passes the
/// tokens; the user id and username come from Supabase's answer.
pub fn adopt_session(
    db: &Db,
    access_token: &str,
    refresh_token: &str,
    expires_at: Option<i64>,
) -> Result<Session> {
    if access_token.trim().is_empty() || refresh_token.trim().is_empty() {
        return fail("helix_auth_missing_tokens");
    }
    let (status, body) = get_json("/auth/v1/user", access_token)?;
    if status != 200 {
        return fail(format!(
            "helix_auth_{status}: {}",
            auth_error(status, &body)
        ));
    }
    let user: Value =
        serde_json::from_str(&body).map_err(|e| Error(format!("helix_auth_response: {e}")))?;
    let user_id = user
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error("helix_auth_response: no user id".into()))?;
    let username = user
        .get("user_metadata")
        .and_then(|metadata| metadata.get("username"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            user.get("email")
                .and_then(Value::as_str)
                .and_then(|email| email.split('@').next().map(str::to_string))
        })
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| Error("helix_auth_response: no username".into()))?;
    let session = Session {
        access_token: access_token.to_string(),
        refresh_token: refresh_token.to_string(),
        expires_at: expires_at.unwrap_or_else(|| now() + 3600),
        user_id: user_id.to_string(),
        username: username.to_lowercase(),
    };
    save(db, &session)?;
    Ok(session)
}

fn session_from(body: &str, username: &str) -> Result<Session> {
    let response: AuthResponse =
        serde_json::from_str(body).map_err(|e| Error(format!("helix_auth_response: {e}")))?;
    let user = response
        .user
        .ok_or_else(|| Error("helix_auth_response: no user".into()))?;
    if response.access_token.is_none() && user.identities.is_empty() {
        return fail("helix_username_taken");
    }
    let access_token = response
        .access_token
        .ok_or_else(|| Error("helix_auth_confirmation_required".into()))?;
    let refresh_token = response
        .refresh_token
        .ok_or_else(|| Error("helix_auth_response: no refresh token".into()))?;
    let username = user
        .user_metadata
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or(username)
        .to_lowercase();
    Ok(Session {
        access_token,
        refresh_token,
        expires_at: now() + response.expires_in.unwrap_or(3600),
        user_id: user.id,
        username,
    })
}

pub fn sign_up(
    db: &Db,
    username: &str,
    password: &str,
    contact_email: Option<&str>,
) -> Result<Session> {
    let username = validate_username(username)?;
    if password.len() < 8 {
        return fail("helix_password_short");
    }
    let contact = contact_email
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let (status, body) = post_json(
        "/auth/v1/signup",
        &json!({
            "email": auth_email(&username),
            "password": password,
            "data": {
                "username": username,
                "contact_email": contact,
                "email_optional": contact.is_none(),
            }
        }),
        None,
    )?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body));
    }
    let session = session_from(&body, &username)?;
    save(db, &session)?;
    Ok(session)
}

pub fn sign_in(db: &Db, username: &str, password: &str) -> Result<Session> {
    let username = validate_username(username)?;
    let (status, body) = post_json(
        "/auth/v1/token?grant_type=password",
        &json!({ "email": auth_email(&username), "password": password }),
        None,
    )?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body));
    }
    let session = session_from(&body, &username)?;
    save(db, &session)?;
    Ok(session)
}

fn refresh(refresh_token: &str) -> Result<Session> {
    let (status, body) = post_json(
        "/auth/v1/token?grant_type=refresh_token",
        &json!({ "refresh_token": refresh_token }),
        None,
    )?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body));
    }
    let response: AuthResponse =
        serde_json::from_str(&body).map_err(|e| Error(format!("helix_auth_response: {e}")))?;
    let user = response
        .user
        .ok_or_else(|| Error("helix_auth_response: no user".into()))?;
    Ok(Session {
        access_token: response
            .access_token
            .ok_or_else(|| Error("helix_auth_response: no access token".into()))?,
        refresh_token: response
            .refresh_token
            .ok_or_else(|| Error("helix_auth_response: no refresh token".into()))?,
        expires_at: now() + response.expires_in.unwrap_or(3600),
        user_id: user.id,
        username: user
            .user_metadata
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase(),
    })
}

/// A usable access token, refreshed first when it is about to expire.
pub fn access_token(db: &Db) -> Result<String> {
    let mut session = load(db).ok_or_else(|| Error("helix_account_required".into()))?;
    if session.expired() {
        session = refresh(&session.refresh_token)?;
        save(db, &session)?;
    }
    Ok(session.access_token)
}

pub fn sign_out(db: &Db) {
    if let Some(session) = load(db) {
        let _ = post_json("/auth/v1/logout", &json!({}), Some(&session.access_token));
    }
    let _ = clear(db);
}

/// One row of the public playtime chart.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ChartEntry {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub playtime_seconds: i64,
    #[serde(default)]
    pub games_played: i64,
}

fn parse_chart(body: &str) -> Result<Vec<ChartEntry>> {
    serde_json::from_str(body).map_err(|e| Error(format!("helix_chart_response: {e}")))
}

/// The public playtime chart. It needs no session: the view exposes only
/// username, display name, avatar and totals.
pub fn global_chart(limit: usize) -> Result<Vec<ChartEntry>> {
    let limit = limit.clamp(1, 100);
    let client = client()?;
    let url = format!(
        "{}/rest/v1/public_profiles?select=id,username,display_name,avatar_url,playtime_seconds,games_played&playtime_seconds=gt.0&order=playtime_seconds.desc,games_played.desc,created_at.asc&limit={limit}",
        supabase_url().trim_end_matches('/')
    );
    let response = client
        .get(url)
        .header("apikey", supabase_anon_key())
        .bearer_auth(supabase_anon_key())
        .send()
        .map_err(|e| Error(format!("helix_chart_network: {e}")))?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .map_err(|e| Error(format!("helix_chart_read: {e}")))?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body));
    }
    parse_chart(&body)
}

/// Add one finished session to the account's leaderboard totals.
pub fn record_playtime(
    db: &Db,
    shop: &str,
    object_id: &str,
    title: &str,
    seconds: i64,
) -> Result<()> {
    if seconds <= 0 {
        return Ok(());
    }
    let token = access_token(db)?;
    let (status, body) = post_json(
        "/rest/v1/rpc/record_playtime",
        &json!({
            "p_shop": shop,
            "p_object_id": object_id,
            "p_title": title,
            "p_seconds": seconds.min(86_400),
        }),
        Some(&token),
    )?;
    if !(200..300).contains(&status) {
        return Err(auth_error(status, &body));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_are_normalized_and_checked() {
        assert_eq!(validate_username("  Alice_1 ").unwrap(), "alice_1");
        assert!(validate_username("ab").is_err());
        assert!(validate_username("bad name").is_err());
        assert!(validate_username("ümlaut").is_err());
        assert_eq!(auth_email("Alice_1"), "alice_1@helix.local");
    }

    #[test]
    #[ignore = "needs HELIX_TEST_USER and HELIX_TEST_PASSWORD"]
    fn live_sign_in_and_session_roundtrip() {
        let username = std::env::var("HELIX_TEST_USER").unwrap();
        let password = std::env::var("HELIX_TEST_PASSWORD").unwrap();
        let dir = std::env::temp_dir().join(format!("helix-account-test-{}", std::process::id()));
        let db = Db::open(&dir).unwrap();
        let session = sign_in(&db, &username, &password).unwrap();
        assert_eq!(session.username, username.to_lowercase());
        assert!(!session.access_token.is_empty());
        let loaded = load(&db).unwrap();
        assert_eq!(loaded.user_id, session.user_id);
        assert!(!access_token(&db).unwrap().is_empty());
        clear(&db).unwrap();
        assert!(load(&db).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "needs HELIX_TEST_USER and HELIX_TEST_PASSWORD"]
    fn live_record_playtime() {
        let username = std::env::var("HELIX_TEST_USER").unwrap();
        let password = std::env::var("HELIX_TEST_PASSWORD").unwrap();
        let dir = std::env::temp_dir().join(format!("helix-playtime-test-{}", std::process::id()));
        let db = Db::open(&dir).unwrap();
        sign_in(&db, &username, &password).unwrap();
        record_playtime(&db, "helix-test", "smoke", "Helix smoke test", 6).unwrap();
        clear(&db).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chart_rows_parse_from_the_public_view() {
        let rows = parse_chart(
            r#"[{"id":"u1","username":"alice","display_name":"Alice","avatar_url":null,"playtime_seconds":7260,"games_played":3}]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].username, "alice");
        assert_eq!(rows[0].playtime_seconds, 7260);
        assert_eq!(rows[0].games_played, 3);
        assert!(rows[0].display_name.as_deref() == Some("Alice"));
    }

    #[test]
    fn chart_rejects_a_non_array() {
        assert!(parse_chart("{}").is_err());
    }

    #[test]
    fn session_round_trips() {
        let session = Session {
            access_token: "a".into(),
            refresh_token: "r".into(),
            expires_at: 42,
            user_id: "u".into(),
            username: "name".into(),
        };
        let plain = serde_json::to_string(&session).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&plain).unwrap(), session);
    }
}
