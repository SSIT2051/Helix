//! The Helix community forum (Cloudflare Worker + D1).
//!
//! The website and the launcher read the same API. Writes need a Helix
//! account; reads do not.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const API: &str = "https://helix-community-api.pns2051gaimer.workers.dev";
pub const WEBSITE: &str = "https://helix-launcher.pages.dev/community";

#[derive(Clone, Debug, Deserialize)]
pub struct Post {
    pub id: String,
    pub author_username: String,
    pub title: String,
    pub body: String,
    pub game_title: Option<String>,
    pub score: i64,
    pub comment_count: i64,
    pub created_at: i64,
    pub user_vote: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Comment {
    pub author_username: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Thread {
    pub post: Post,
    pub comments: Vec<Comment>,
}

#[derive(Deserialize)]
struct PostsPage {
    posts: Vec<Post>,
}

#[derive(Serialize)]
struct NewPost<'a> {
    title: &'a str,
    body: &'a str,
    #[serde(rename = "gameTitle", skip_serializing_if = "Option::is_none")]
    game_title: Option<&'a str>,
}

fn client() -> Result<reqwest::blocking::Client, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| format!("community client: {error}"))
}

fn request<T: DeserializeOwned>(
    method: reqwest::Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<T, String> {
    let mut request = client()?
        .request(method, format!("{API}{path}"))
        .header("accept", "application/json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .map_err(|error| format!("community: {error}"))?;
    let status = response.status();
    let text = response
        .text()
        .map_err(|error| format!("community: {error}"))?;
    if !status.is_success() {
        let message = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("request failed ({status})"));
        return Err(message);
    }
    serde_json::from_str(&text).map_err(|error| format!("community response: {error}"))
}

pub fn list(sort: &str, token: Option<&str>) -> Result<Vec<Post>, String> {
    let sort = if sort == "top" { "top" } else { "new" };
    let page: PostsPage = request(
        reqwest::Method::GET,
        &format!("/posts?sort={sort}&limit=50"),
        token,
        None,
    )?;
    Ok(page.posts)
}

pub fn thread(id: &str, token: Option<&str>) -> Result<Thread, String> {
    request(reqwest::Method::GET, &format!("/posts/{id}"), token, None)
}

pub fn create(title: &str, body: &str, token: &str) -> Result<Post, String> {
    request(
        reqwest::Method::POST,
        "/posts",
        Some(token),
        Some(
            serde_json::to_value(NewPost {
                title,
                body,
                game_title: None,
            })
            .map_err(|error| error.to_string())?,
        ),
    )
}

pub fn comment(post_id: &str, body: &str, token: &str) -> Result<Comment, String> {
    request(
        reqwest::Method::POST,
        &format!("/posts/{post_id}/comments"),
        Some(token),
        Some(serde_json::json!({ "body": body })),
    )
}

pub fn vote(kind: &str, id: &str, value: i64, token: &str) -> Result<Value, String> {
    request(
        reqwest::Method::POST,
        &format!("/{kind}s/{id}/vote"),
        Some(token),
        Some(serde_json::json!({ "value": value })),
    )
}
