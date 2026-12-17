//! Generic hoster fallback: follow a page's own download link, or use the
//! final URL when the response is already a file. It covers static hosters
//! and simple pages; JavaScript challenges and captchas still need a
//! dedicated hoster module.

use std::sync::OnceLock;

use regex::Regex;

use crate::errors::{DlError, DlResult};

use super::{Context, client};

fn meta_refresh() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?is)<meta[^>]+http-equiv=["']?refresh["']?[^>]+content=["'][^"']*url=([^"']+)"#,
        )
        .expect("direct meta refresh regex")
    })
}

fn download_attribute() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)<a[^>]+download[^>]*href=["']([^"']+)["']"#)
            .expect("direct download attribute regex")
    })
}

fn file_href() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?is)href=["']([^"']+\.(?:zip|rar|7z|tar|gz|xz|bz2|iso|exe|msi|pkg|dmg|bin|img|nsp|xci|wbfs|apk)(?:\?[^"']*)?)["']"#,
        )
        .expect("direct file href regex")
    })
}

fn json_download() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)"(?:downloadUrl|download_url|directUrl|url)"\s*:\s*"([^"]+)"#)
            .expect("direct JSON regex")
    })
}

fn first_capture(regex: &Regex, html: &str) -> Option<String> {
    regex
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|m| m.as_str().replace("&amp;", "&"))
}

fn resolve_link(base: &str, link: &str) -> Option<String> {
    let link = link.trim();
    if link.starts_with("http://") || link.starts_with("https://") {
        return Some(link.to_string());
    }
    reqwest::Url::parse(base)
        .ok()?
        .join(link)
        .ok()
        .map(|u| u.to_string())
}

/// The first link on a hoster page that looks like the file.
pub fn extract_link(html: &str, base: &str) -> Option<String> {
    let link = first_capture(meta_refresh(), html)
        .or_else(|| first_capture(download_attribute(), html))
        .or_else(|| first_capture(file_href(), html))
        .or_else(|| first_capture(json_download(), html))?;
    resolve_link(base, &link)
}

pub async fn resolve(_ctx: &Context, uri: &str) -> DlResult<String> {
    let mut url = uri.to_string();
    for _ in 0..4 {
        let response = client()
            .get(&url)
            .send()
            .await
            .map_err(|e| DlError::msg(format!("direct hoster: {e}")))?;
        if !response.status().is_success() {
            return Err(DlError::msg(format!(
                "direct hoster returned HTTP {}",
                response.status()
            )));
        }
        let final_url = response.url().to_string();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let attachment = response
            .headers()
            .contains_key(reqwest::header::CONTENT_DISPOSITION);
        if attachment || !content_type.contains("text/html") {
            return Ok(final_url);
        }
        let body = response
            .text()
            .await
            .map_err(|e| DlError::msg(format!("direct hoster page: {e}")))?;
        let Some(next) = extract_link(&body, &final_url) else {
            break;
        };
        if next == url {
            break;
        }
        url = next;
    }
    Err(DlError::msg(
        "no direct download link found on this hoster page",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_meta_refresh_and_file_links() {
        assert_eq!(
            extract_link(
                r#"<meta http-equiv="refresh" content="0; url=/files/game.zip">"#,
                "https://host.example/download/1",
            )
            .as_deref(),
            Some("https://host.example/files/game.zip")
        );
        assert_eq!(
            extract_link(
                r#"<a href="/files/game.rar?token=1">Download</a>"#,
                "https://host.example/download/1",
            )
            .as_deref(),
            Some("https://host.example/files/game.rar?token=1")
        );
    }
}
