//! Yamata Launcher's community source catalogue and its mirror of the Hydra
//! source feeds. Yamata feeds use the same `{ title, downloads }` shape as
//! Hydra, with extra ROM fields that [`crate::local_sources`] keeps as-is.

use std::{collections::HashMap, sync::OnceLock, time::Duration};

use serde::{Deserialize, Deserializer, Serialize};

pub const INDEX_URL: &str = "https://raw.githubusercontent.com/PowerIndex-x/yamata-launcher-links/main/sources/download-sources.json";
pub const HYDRA_MIRROR_URL: &str = "https://raw.githubusercontent.com/PowerIndex-x/yamata-launcher-links/main/public/data/hydra-links-mirror.json";

fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    #[serde(deserialize_with = "null_default")]
    pub tags: Vec<String>,
}

fn get(url: &str) -> Result<String, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| format!("yamata_client: {error}"))?
        .get(url)
        .header("accept", "application/json")
        .send()
        .map_err(|error| format!("yamata_sources: {error}"))?;
    let status = response.status();
    let body = response
        .text()
        .map_err(|error| format!("yamata_sources: {error}"))?;
    if !status.is_success() {
        return Err(format!("yamata_sources: request failed ({status})"));
    }
    Ok(body)
}

pub fn parse_index(body: &str) -> Result<Vec<Source>, String> {
    let mut sources: Vec<Source> =
        serde_json::from_str(body).map_err(|error| format!("yamata_sources_response: {error}"))?;
    sources
        .retain(|source| source.url.starts_with("https://") || source.url.starts_with("http://"));
    Ok(sources)
}

pub fn fetch_index() -> Result<Vec<Source>, String> {
    match get(INDEX_URL).and_then(|body| parse_index(&body)) {
        Ok(sources) => Ok(sources),
        Err(error) => {
            log::warn!("Yamata source index unavailable, using the bundled snapshot: {error}");
            parse_index(include_str!("../data/yamata_sources.json"))
        }
    }
}

pub fn parse_hydra_mirror(body: &str) -> HashMap<String, String> {
    serde_json::from_str(body).unwrap_or_default()
}

/// The Yamata project's backup URL for a Hydra source feed, when it has one.
pub fn hydra_mirror(url: &str) -> Option<String> {
    static MIRROR: OnceLock<HashMap<String, String>> = OnceLock::new();
    MIRROR
        .get_or_init(|| {
            get(HYDRA_MIRROR_URL)
                .map(|body| parse_hydra_mirror(&body))
                .unwrap_or_default()
        })
        .get(url)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_yamata_catalogue() {
        let sources = parse_index(
            r#"[
                {"title":"Archive.org","description":"ROMs","url":"https://example.com/archive.json","tags":["verified"]},
                {"title":"No URL"}
            ]"#,
        )
        .unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].title, "Archive.org");
        assert_eq!(sources[0].tags, ["verified"]);
    }

    #[test]
    fn parses_the_hydra_mirror() {
        let mirror = parse_hydra_mirror(
            r#"{"https://hydralinks.cloud/sources/fitgirl.json":"https://example.com/fitgirl.json"}"#,
        );
        assert_eq!(
            mirror.get("https://hydralinks.cloud/sources/fitgirl.json"),
            Some(&"https://example.com/fitgirl.json".to_string())
        );
    }
}
