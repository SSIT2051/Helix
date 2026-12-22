//! Hydra Library (library.hydra.wiki): the community list of download
//! sources, its reviews and its collections. The launcher keeps a local
//! snapshot and refreshes it once a day.

use std::time::Duration;

use hydra_db::{Db, keys};
use serde::{Deserialize, Deserializer, Serialize};

pub const API: &str = "https://api.hydralibrary.com";
pub const WEBSITE: &str = "https://library.hydra.wiki";
const DAY_SECONDS: i64 = 24 * 60 * 60;

/// A missing or explicit `null` field both take the type's default.
fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    #[serde(default, deserialize_with = "null_default")]
    pub id: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "null_default")]
    pub description: String,
    #[serde(default, deserialize_with = "null_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_default")]
    pub games_count: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub status: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub added_date: String,
    #[serde(default, deserialize_with = "null_default")]
    pub stats: Stats,
    #[serde(default, deserialize_with = "null_default")]
    pub rating: Rating,
    #[serde(default, deserialize_with = "null_default")]
    pub top_download_option: Vec<DownloadOption>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    #[serde(default, deserialize_with = "null_default")]
    pub installs: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub copies: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub recent_activity: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Rating {
    #[serde(default, deserialize_with = "null_default")]
    pub avg: f64,
    #[serde(default, deserialize_with = "null_default")]
    pub total: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DownloadOption {
    #[serde(default, deserialize_with = "null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub count: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Cache {
    pub sources: Vec<Source>,
    pub fetched_at: i64,
    /// Sources that were not in the previous snapshot.
    pub new_ids: Vec<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    #[serde(default, deserialize_with = "null_default")]
    pub id: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub rating: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub nickname: String,
    #[serde(default, deserialize_with = "null_default")]
    pub comment: String,
    #[serde(default, deserialize_with = "null_default")]
    pub time_ago: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reviews {
    #[serde(default, deserialize_with = "null_default")]
    pub rating: Rating,
    #[serde(default, deserialize_with = "null_default")]
    pub comments: Vec<Review>,
}

#[derive(Deserialize)]
struct SourcesPage {
    #[serde(default)]
    sources: Vec<Source>,
    #[serde(default, rename = "totalPages")]
    total_pages: u32,
}

fn client() -> Result<reqwest::blocking::Client, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|error| format!("hydra_library_client: {error}"))
}

fn get<T: for<'de> Deserialize<'de>>(path: &str) -> Result<T, String> {
    let response = client()?
        .get(format!("{API}{path}"))
        .header("accept", "application/json")
        .send()
        .map_err(|error| format!("hydra_library: {error}"))?;
    let status = response.status();
    let body = response
        .text()
        .map_err(|error| format!("hydra_library: {error}"))?;
    if !status.is_success() {
        return Err(format!("hydra_library: request failed ({status})"));
    }
    serde_json::from_str(&body).map_err(|error| format!("hydra_library_response: {error}"))
}

fn bundled_sources() -> Result<Vec<Source>, String> {
    let page: SourcesPage = serde_json::from_str(include_str!("../data/hydra_library.json"))
        .map_err(|error| format!("bundled hydra library: {error}"))?;
    Ok(page.sources)
}

pub fn fetch_sources() -> Result<Vec<Source>, String> {
    // The API rejects limit > 100; page through it instead.
    const LIMIT: u32 = 100;
    let mut sources = Vec::new();
    let mut page_number = 1;
    let remote = loop {
        match get::<SourcesPage>(&format!("/sources?page={page_number}&limit={LIMIT}")) {
            Ok(page) => {
                let count = page.sources.len();
                sources.extend(page.sources);
                if count < LIMIT as usize
                    || (page.total_pages > 0 && page_number >= page.total_pages)
                {
                    break Ok(());
                }
                page_number += 1;
            }
            Err(error) => break Err(error),
        }
    };
    if let Err(error) = remote {
        log::warn!("Hydra Library API unavailable, using the bundled snapshot: {error}");
        sources = bundled_sources()?;
    }
    sources.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(sources)
}

pub fn fetch_reviews(title: &str, page: u32) -> Result<Reviews, String> {
    let title = url_encode(title);
    get(&format!("/ratings?source={title}&page={page}&limit=20"))
}

pub fn cached(db: &Db) -> Option<Cache> {
    db.get(keys::HYDRA_LIBRARY_CACHE)
}

/// Fetch the list, compare it with the last snapshot and store both.
pub fn sync(db: &Db) -> Result<Cache, String> {
    let previous = cached(db).unwrap_or_default();
    let sources = fetch_sources()?;
    let known: std::collections::HashSet<i64> = previous.sources.iter().map(|s| s.id).collect();
    let new_ids = sources
        .iter()
        .filter(|source| !known.is_empty() && !known.contains(&source.id))
        .map(|source| source.id)
        .collect();
    let cache = Cache {
        sources,
        fetched_at: chrono::Utc::now().timestamp(),
        new_ids,
    };
    db.put(keys::HYDRA_LIBRARY_CACHE, &cache)
        .map_err(|error| format!("hydra_library_cache: {error}"))?;
    Ok(cache)
}

pub fn due(cache: &Cache) -> bool {
    chrono::Utc::now().timestamp() - cache.fetched_at >= DAY_SECONDS
}

/// The cached list, refreshed first when the snapshot is a day old (or
/// missing). Blocking: call it from a worker.
pub fn ensure_daily(db: &Db) -> Result<Cache, String> {
    match cached(db) {
        Some(cache) if !due(&cache) => Ok(cache),
        _ => sync(db),
    }
}

/// The API's source status labels, in the order the site shows them.
pub fn status_label(status: &str) -> &str {
    match status {
        "Trusted" => "trusted",
        "Safe For Use" => "safe",
        "Use At Your Own Risk" => "risky",
        "Classics" => "classics",
        "Software" => "software",
        "NSFW" => "nsfw",
        other => other,
    }
}

pub fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn url_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_sources_page() {
        let page: SourcesPage = serde_json::from_str(
            r#"{"sources":[{"id":7,"title":"FitGirl","description":"Repacks","url":"https://fitgirl-repacks.site","gamesCount":1234,"status":["Trusted"],"addedDate":"2024-01-02","stats":{"installs":10,"copies":3,"recentActivity":1},"rating":{"avg":4.5,"total":20},"topDownloadOption":[{"name":"direct","count":8}]}]}"#,
        )
        .unwrap();
        let source = &page.sources[0];
        assert_eq!(source.title, "FitGirl");
        assert_eq!(source.games_count, 1234);
        assert_eq!(source.status, ["Trusted"]);
        assert_eq!(source.stats.installs, 10);
        assert_eq!(source.rating.total, 20);
        assert_eq!(source.top_download_option[0].name, "direct");
    }

    #[test]
    fn parses_explicit_nulls_as_defaults() {
        let page: SourcesPage = serde_json::from_str(
            r#"{"sources":[{"id":8,"title":"Tiny-Repacks","description":null,"url":"https://example.com","status":null,"stats":null,"rating":null,"topDownloadOption":null}]}"#,
        )
        .unwrap();
        let source = &page.sources[0];
        assert_eq!(source.title, "Tiny-Repacks");
        assert_eq!(source.description, "");
        assert!(source.status.is_empty());
        assert_eq!(source.stats.installs, 0);
    }

    #[test]
    fn the_bundled_snapshot_parses() {
        let sources = bundled_sources().unwrap();
        assert!(sources.len() > 50);
        assert!(sources.iter().all(|source| !source.url.is_empty()));
    }

    #[test]
    fn parses_reviews_with_camel_case_fields() {
        let reviews: Reviews = serde_json::from_str(
            r#"{"rating":{"avg":3.8,"total":2},"comments":[{"id":1,"rating":5,"nickname":"a","comment":"<p>ok</p>","timeAgo":"1 day ago"}]}"#,
        )
        .unwrap();
        assert_eq!(reviews.rating.total, 2);
        assert_eq!(reviews.comments[0].time_ago, "1 day ago");
    }

    #[test]
    fn strips_html_and_entities() {
        assert_eq!(strip_html("<p>Hello &amp; bye</p>"), "Hello & bye");
        assert_eq!(strip_html("no tags"), "no tags");
    }

    #[test]
    fn a_snapshot_is_due_after_a_day() {
        let now = chrono::Utc::now().timestamp();
        assert!(!due(&Cache {
            fetched_at: now,
            ..Cache::default()
        }));
        assert!(due(&Cache {
            fetched_at: now - DAY_SECONDS,
            ..Cache::default()
        }));
    }

    #[test]
    fn status_labels_match_the_site() {
        assert_eq!(status_label("Trusted"), "trusted");
        assert_eq!(status_label("Safe For Use"), "safe");
        assert_eq!(status_label("Use At Your Own Risk"), "risky");
        assert_eq!(status_label("Other"), "Other");
    }
}
