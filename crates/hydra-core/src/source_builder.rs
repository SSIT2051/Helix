//! AI-assisted source builder.
//!
//! A source builder is deliberately split into two parts:
//!
//! * a deterministic fetcher that never executes site or model code, and
//! * a model that may only propose a small declarative adapter.
//!
//! The adapter contains CSS selectors, not scripts. The launcher runs the
//! selectors itself, follows same-site detail pages and keeps only links the
//! download engine supports. This makes the feature useful for ordinary sites
//! without handing a model arbitrary code execution.
//!
//! Protected sites are reported, never bypassed. A Cloudflare challenge, a
//! login wall or an age gate produces a stable diagnostic code and a next step
//! (open the page in the user's browser, use an official feed, or ask the site
//! owner for a source URL).

use std::collections::BTreeMap;
use std::time::Duration;

use dom_query::{Document, NodeRef, Selection};
use hydra_db::{Db, keys};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::local_sources;

/// Bumped when the adapter or the model request shape changes.
pub const PROTOCOL: &str = "helix-source-builder/1";
/// `userPreferences.sourceBuilderAi`
pub const PREF_KEY: &str = "sourceBuilderAi";
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_DETAILS: usize = 150;
const MAX_MODEL_HTML: usize = 48_000;

/// A stable diagnostic code. The number is part of the public contract; do
/// not renumber existing codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub summary: String,
    pub detail: String,
    pub url: String,
    pub http_status: Option<u16>,
    pub retryable: bool,
    pub next_step: String,
}

impl Diagnostic {
    fn new(
        code: &'static str,
        summary: impl Into<String>,
        detail: impl Into<String>,
        url: &str,
        status: Option<u16>,
    ) -> Self {
        let (retryable, next_step) = match code {
            "HLX-SRC-002" | "HLX-SRC-013" => (
                true,
                "Wait a moment and retry. If it keeps failing, check the connection or the site's status page.",
            ),
            "HLX-SRC-003" => (
                false,
                "Check the URL. A 404 usually means the page moved; a 5xx is the site's problem.",
            ),
            "HLX-SRC-004" => (
                false,
                "Open the site in a normal browser and complete its challenge. Helix does not bypass Cloudflare or captchas. Prefer an official JSON feed if the site publishes one.",
            ),
            "HLX-SRC-005" => (
                false,
                "This source needs an account. Sign in in the browser, or use a source URL the site publishes for logged-out readers.",
            ),
            "HLX-SRC-006" => (
                false,
                "The site's robots.txt disallows this path. Ask the owner for permission or use a feed they publish.",
            ),
            "HLX-SRC-007" => (
                true,
                "No supported download links were found. Try the AI builder with a listing page, or add a JSON feed directly.",
            ),
            "HLX-SRC-008" | "HLX-SRC-009" => (
                true,
                "Check the provider, model and API key in Settings, then retry.",
            ),
            "HLX-SRC-010" => (
                true,
                "The model proposed selectors that found nothing. Retry with a more specific page, or add the JSON feed by hand.",
            ),
            "HLX-SRC-011" => (
                false,
                "The page is too large to inspect safely. Use a listing page or a feed instead of a huge single page.",
            ),
            "HLX-SRC-012" => (
                false,
                "The URL is not HTML or JSON. Use the site's catalogue page or its published feed.",
            ),
            "HLX-SRC-014" => (
                false,
                "The page needs JavaScript. Helix can follow links and JSON feeds, but it does not run arbitrary page scripts; use the site's API or a browser-visible feed.",
            ),
            "HLX-SRC-015" => (
                true,
                "The source was read but could not be stored. Check free disk space and try again.",
            ),
            "HLX-SRC-016" => (
                false,
                "This page has an age or consent gate. Complete it in your browser, then use a page or feed that is visible without the gate.",
            ),
            _ => (false, "Check the URL and retry."),
        };
        Self {
            code,
            summary: summary.into(),
            detail: detail.into(),
            url: url.to_string(),
            http_status: status,
            retryable,
            next_step: next_step.to_string(),
        }
    }

    pub fn short(&self) -> String {
        match self.http_status {
            Some(status) => format!("{}: {} (HTTP {status})", self.code, self.summary),
            None => format!("{}: {}", self.code, self.summary),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "summary": self.summary,
            "detail": self.detail,
            "url": self.url,
            "httpStatus": self.http_status,
            "retryable": self.retryable,
            "nextStep": self.next_step,
        })
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.short())
    }
}

impl std::error::Error for Diagnostic {}

/// A provider preset. `auth` is `bearer` or `header` (Gemini's key is in the
/// query string, Anthropic's in `x-api-key`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub endpoint: &'static str,
    pub model: &'static str,
}

pub fn presets() -> &'static [Preset] {
    &[
        Preset {
            id: "openai",
            label: "OpenAI / ChatGPT",
            endpoint: "https://api.openai.com/v1",
            model: "gpt-4.1-mini",
        },
        Preset {
            id: "gemini",
            label: "Google Gemini",
            endpoint: "https://generativelanguage.googleapis.com/v1beta",
            model: "gemini-2.5-flash",
        },
        Preset {
            id: "anthropic",
            label: "Anthropic Claude",
            endpoint: "https://api.anthropic.com/v1",
            model: "claude-sonnet-4-5",
        },
        Preset {
            id: "openrouter",
            label: "OpenRouter",
            endpoint: "https://openrouter.ai/api/v1",
            model: "openai/gpt-4.1-mini",
        },
        Preset {
            id: "deepseek",
            label: "DeepSeek",
            endpoint: "https://api.deepseek.com/v1",
            model: "deepseek-chat",
        },
        Preset {
            id: "custom",
            label: "Any OpenAI-compatible API",
            endpoint: "",
            model: "",
        },
    ]
}

pub fn preset(id: &str) -> Option<&'static Preset> {
    presets().iter().find(|preset| preset.id == id)
}

/// The provider and key the user chose. The key is sealed at rest.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiConfig {
    pub provider: String,
    pub endpoint: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    value: String,
    encrypted: bool,
}

pub fn save_ai_config(db: &Db, config: &AiConfig) -> Result<(), String> {
    let (value, encrypted) = hydra_safe_storage::seal(&config.api_key)
        .map_err(|error| format!("could not protect the API key: {error}"))?;
    let mut prefs: Value = db.get(keys::USER_PREFERENCES).unwrap_or_else(|| json!({}));
    if !prefs.is_object() {
        prefs = json!({});
    }
    prefs[PREF_KEY] = json!({
        "provider": config.provider,
        "endpoint": config.endpoint,
        "model": config.model,
        "apiKey": Sealed { value, encrypted },
    });
    db.put(keys::USER_PREFERENCES, &prefs)
        .map_err(|error| format!("store source builder settings: {error}"))
}

pub fn load_ai_config(db: &Db) -> Option<AiConfig> {
    let prefs: Value = db.get(keys::USER_PREFERENCES)?;
    let stored = prefs.get(PREF_KEY)?;
    let sealed: Sealed = serde_json::from_value(stored.get("apiKey")?.clone()).ok()?;
    let api_key = hydra_safe_storage::open(&sealed.value, sealed.encrypted)?;
    Some(AiConfig {
        provider: stored
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        endpoint: stored
            .get("endpoint")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        model: stored
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        api_key,
    })
}

/// A declarative adapter. Selectors are evaluated by `dom_query`; no model
/// text is ever executed.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub name: String,
    /// One item on a listing page (a game card).
    pub item_selector: String,
    #[serde(default)]
    pub title_selector: Option<String>,
    /// A direct download link on the item, or a detail-page link.
    #[serde(default)]
    pub link_selector: Option<String>,
    #[serde(default)]
    pub link_attribute: Option<String>,
    /// When the item links to a detail page, the selector for that page.
    #[serde(default)]
    pub detail_link_selector: Option<String>,
    #[serde(default)]
    pub detail_download_selector: Option<String>,
    #[serde(default)]
    pub date_selector: Option<String>,
    #[serde(default)]
    pub size_selector: Option<String>,
    #[serde(default)]
    pub next_selector: Option<String>,
    #[serde(default)]
    pub notes: String,
}

fn default_version() -> u32 {
    1
}

impl Adapter {
    fn validate(&self) -> Result<(), Diagnostic> {
        if self.version != 1 {
            return Err(Diagnostic::new(
                "HLX-SRC-010",
                "Unsupported adapter version",
                format!(
                    "The model returned version {}. Helix supports version 1.",
                    self.version
                ),
                "",
                None,
            ));
        }
        if self.item_selector.trim().is_empty() {
            return Err(Diagnostic::new(
                "HLX-SRC-010",
                "The adapter has no item selector",
                "The model did not name the repeating game card. Retry with a listing page.",
                "",
                None,
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildOutcome {
    pub source_id: String,
    pub name: String,
    pub downloads: usize,
    pub method: String,
    pub adapter: Option<Adapter>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct Fetched {
    status: u16,
    headers: BTreeMap<String, String>,
    body: String,
    final_url: String,
}

fn client() -> Result<reqwest::blocking::Client, Diagnostic> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!(
            "Helix/",
            env!("CARGO_PKG_VERSION"),
            " (source builder; respectful)"
        ))
        .redirect(reqwest::redirect::Policy::limited(8))
        .build()
        .map_err(|error| {
            Diagnostic::new(
                "HLX-SRC-002",
                "Could not start the HTTP client",
                error.to_string(),
                "",
                None,
            )
        })
}

fn fetch_page(url: &str) -> Result<Fetched, Diagnostic> {
    let parsed = reqwest::Url::parse(url).map_err(|error| {
        Diagnostic::new(
            "HLX-SRC-001",
            "That is not a valid URL",
            error.to_string(),
            url,
            None,
        )
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Diagnostic::new(
            "HLX-SRC-001",
            "Only http and https URLs are supported",
            format!("The URL scheme is {}.", parsed.scheme()),
            url,
            None,
        ));
    }
    let response = client()?.get(parsed).send().map_err(|error| {
        let text = error.to_string();
        let (code, summary) = if text.contains("dns") || text.contains("resolve") {
            ("HLX-SRC-002", "The site's host could not be resolved")
        } else if text.contains("timed out") || text.contains("timeout") {
            ("HLX-SRC-002", "The site took too long to answer")
        } else {
            ("HLX-SRC-002", "The page could not be fetched")
        };
        Diagnostic::new(code, summary, text, url, None)
    })?;
    let status = response.status().as_u16();
    let final_url = response.url().to_string();
    let mut headers = BTreeMap::new();
    for (name, value) in response.headers() {
        if let Ok(value) = value.to_str() {
            headers.insert(name.as_str().to_ascii_lowercase(), value.to_string());
        }
    }
    if let Some(length) = response.content_length()
        && length > MAX_PAGE_BYTES as u64
    {
        return Err(Diagnostic::new(
            "HLX-SRC-011",
            "The page is too large",
            format!("The server says the page is {length} bytes; the limit is {MAX_PAGE_BYTES}."),
            url,
            Some(status),
        ));
    }
    let mut body = String::new();
    use std::io::Read;
    response
        .take(MAX_PAGE_BYTES as u64 + 1)
        .read_to_string(&mut body)
        .map_err(|error| {
            Diagnostic::new(
                "HLX-SRC-002",
                "The page body could not be read",
                error.to_string(),
                url,
                Some(status),
            )
        })?;
    if body.len() > MAX_PAGE_BYTES {
        return Err(Diagnostic::new(
            "HLX-SRC-011",
            "The page is too large",
            format!("The body exceeded the {MAX_PAGE_BYTES} byte limit."),
            url,
            Some(status),
        ));
    }
    Ok(Fetched {
        status,
        headers,
        body,
        final_url,
    })
}

fn header<'a>(fetched: &'a Fetched, name: &str) -> &'a str {
    fetched.headers.get(name).map(String::as_str).unwrap_or("")
}

fn block_diagnostic(url: &str, fetched: &Fetched) -> Option<Diagnostic> {
    let body = fetched.body.to_ascii_lowercase();
    let server = header(fetched, "server").to_ascii_lowercase();
    let mitigated = header(fetched, "cf-mitigated").to_ascii_lowercase();
    let status = Some(fetched.status);

    let challenge = mitigated.contains("challenge")
        || (server.contains("cloudflare")
            && (body.contains("just a moment")
                || body.contains("checking your browser")
                || body.contains("cf-challenge")
                || body.contains("attention required")))
        || body.contains("cf-challenge")
        || body.contains("just a moment...");
    if challenge {
        return Some(Diagnostic::new(
            "HLX-SRC-004",
            "The site is behind a Cloudflare challenge",
            "Helix reached the page but the site asked for a browser challenge. Helix does not bypass it.",
            url,
            status,
        ));
    }
    if fetched.status == 429 {
        return Some(Diagnostic::new(
            "HLX-SRC-013",
            "The site is rate-limiting requests",
            "The site answered 429 Too Many Requests.",
            url,
            status,
        ));
    }
    if body.contains("enable javascript") && body.contains("cookie") && body.len() < 20_000 {
        return Some(Diagnostic::new(
            "HLX-SRC-014",
            "The page needs JavaScript",
            "The page is a JavaScript shell with no links in the HTML.",
            url,
            status,
        ));
    }
    let age_gate = body.contains("age verification")
        || body.contains("are you 18")
        || body.contains("18+")
        || body.contains("adult content")
        || body.contains("consent");
    if age_gate && body.len() < 40_000 {
        return Some(Diagnostic::new(
            "HLX-SRC-016",
            "The page has an age or consent gate",
            "The download links are hidden until the gate is completed.",
            url,
            status,
        ));
    }
    let login_wall = (body.contains("sign in to continue")
        || body.contains("log in to continue")
        || body.contains("login to continue")
        || body.contains("you must be logged in")
        || body.contains("members only"))
        && !body.contains("logout");
    if login_wall {
        return Some(Diagnostic::new(
            "HLX-SRC-005",
            "The source is behind a login",
            "The page asks for an account before it shows downloads.",
            url,
            status,
        ));
    }
    None
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn node_text(node: &NodeRef<'_>) -> String {
    clean_text(&node.text())
}

fn select_text(item: &NodeRef<'_>, selector: Option<&str>) -> String {
    let Some(selector) = selector.filter(|s| !s.trim().is_empty()) else {
        return node_text(item);
    };
    let selection = Selection::from(item.clone());
    selection
        .select(selector)
        .nodes()
        .first()
        .map(node_text)
        .unwrap_or_default()
}

fn select_attr(item: &NodeRef<'_>, selector: Option<&str>, attribute: &str) -> Option<String> {
    let selection = Selection::from(item.clone());
    match selector.filter(|s| !s.trim().is_empty()) {
        Some(selector) => selection
            .select(selector)
            .nodes()
            .first()
            .and_then(|node| node.attr(attribute))
            .map(|value| value.trim().to_string()),
        None => item.attr(attribute).map(|value| value.trim().to_string()),
    }
}

fn absolute(base: &str, href: &str) -> Option<String> {
    if href.starts_with("magnet:") {
        return Some(href.to_string());
    }
    reqwest::Url::parse(base)
        .ok()?
        .join(href)
        .ok()
        .map(|url| url.to_string())
}

fn same_site(base: &str, candidate: &str) -> bool {
    let host = |value: &str| {
        reqwest::Url::parse(value).ok().and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.").to_string())
        })
    };
    match (host(base), host(candidate)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn supported_links(html: &str, base: &str, selector: Option<&str>) -> Vec<String> {
    let document = Document::from(html);
    let selection = match selector.filter(|s| !s.trim().is_empty()) {
        Some(selector) => document.select(selector),
        None => document.select("a[href]"),
    };
    let mut links = Vec::new();
    for node in selection.nodes() {
        let Some(href) = node.attr("href") else {
            continue;
        };
        let Some(url) = absolute(base, href.trim()) else {
            continue;
        };
        if !same_site(base, &url) && !url.starts_with("magnet:") {
            continue;
        }
        if !crate::repacks::downloaders_for_uri(&url).is_empty() {
            links.push(url);
        }
    }
    links.sort();
    links.dedup();
    links
}

/// Extract the downloads a declarative adapter describes. Detail pages are
/// followed only on the same site and only up to [`MAX_DETAILS`].
pub fn extract_adapter(
    html: &str,
    base: &str,
    adapter: &Adapter,
) -> Result<Vec<Value>, Diagnostic> {
    adapter.validate()?;
    let document = Document::from(html);
    let items = document.select(&adapter.item_selector).nodes().to_vec();
    if items.is_empty() {
        return Err(Diagnostic::new(
            "HLX-SRC-010",
            "The adapter found no items",
            format!(
                "The selector {:?} matched nothing on this page.",
                adapter.item_selector
            ),
            base,
            None,
        ));
    }
    let link_attribute = adapter.link_attribute.as_deref().unwrap_or("href");
    let mut downloads = Vec::new();
    let mut details_fetched = 0usize;
    for item in items.iter().take(MAX_DETAILS * 4) {
        let mut title = select_text(item, adapter.title_selector.as_deref());
        if title.is_empty() {
            title = node_text(item);
        }
        if title.is_empty() {
            continue;
        }
        let direct = select_attr(item, adapter.link_selector.as_deref(), link_attribute)
            .and_then(|href| absolute(base, &href));
        let detail = select_attr(item, adapter.detail_link_selector.as_deref(), "href")
            .and_then(|href| absolute(base, &href));
        let mut uris = Vec::new();
        if let Some(direct) = direct
            && !crate::repacks::downloaders_for_uri(&direct).is_empty()
        {
            uris.push(direct);
        }
        if uris.is_empty()
            && let Some(detail) = detail
            && same_site(base, &detail)
            && details_fetched < MAX_DETAILS
        {
            details_fetched += 1;
            if let Ok(page) = fetch_page(&detail) {
                uris.extend(supported_links(
                    &page.body,
                    &page.final_url,
                    adapter.detail_download_selector.as_deref(),
                ));
            }
        }
        if uris.is_empty() {
            continue;
        }
        let mut record = json!({
            "title": title,
            "uris": uris,
        });
        if let Some(size) = adapter
            .size_selector
            .as_deref()
            .map(|selector| select_text(item, Some(selector)))
            .filter(|value| !value.is_empty())
        {
            record["fileSize"] = json!(size);
        }
        if let Some(date) = adapter
            .date_selector
            .as_deref()
            .map(|selector| select_text(item, Some(selector)))
            .filter(|value| !value.is_empty())
        {
            record["uploadDate"] = json!(date);
        }
        downloads.push(record);
    }
    downloads.sort_by(|a, b| {
        a.get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .cmp(b.get("title").and_then(Value::as_str).unwrap_or_default())
    });
    downloads.dedup_by(|a, b| {
        a.get("title").and_then(Value::as_str) == b.get("title").and_then(Value::as_str)
    });
    if downloads.is_empty() {
        return Err(Diagnostic::new(
            "HLX-SRC-007",
            "The adapter found no supported download links",
            "The selectors matched cards but not links the launcher can download.",
            base,
            None,
        ));
    }
    Ok(downloads)
}

fn model_prompt(url: &str, html: &str) -> String {
    let mut sample = html.chars().take(MAX_MODEL_HTML).collect::<String>();
    if html.chars().count() > MAX_MODEL_HTML {
        sample.push_str("\n<!-- HTML truncated -->");
    }
    format!(
        "You are building a declarative download-source adapter for Helix, a game launcher.\n\
         Return ONE JSON object and nothing else. Do not return code, JavaScript or prose.\n\
         The object must use this exact shape:\n\
         {{\"version\":1,\"name\":\"Site name\",\"item_selector\":\"CSS selector for one game card\",\
         \"title_selector\":\"CSS selector inside the card, or null\",\
         \"link_selector\":\"CSS selector for a direct download link inside the card, or null\",\
         \"link_attribute\":\"href\",\
         \"detail_link_selector\":\"CSS selector for a detail-page link, or null\",\
         \"detail_download_selector\":\"CSS selector for download links on the detail page, or null\",\
         \"date_selector\":null,\"size_selector\":null,\"next_selector\":null,\"notes\":\"short note\"}}\n\
         Rules:\n\
         - Only use CSS selectors. Never write scripts.\n\
         - Prefer a listing page with many game cards.\n\
         - If cards link to detail pages, set detail_link_selector and detail_download_selector.\n\
         - Do not invent selectors. Inspect the HTML below.\n\
         - If the page is a JSON feed, return {{\"version\":1,\"feed\":true}} instead.\n\
         - If the page is behind a login, Cloudflare challenge or age gate, return \
         {{\"version\":1,\"blocked\":\"cloudflare|login|age|javascript\"}}.\n\
         Page URL: {url}\n\
         HTML:\n{sample}"
    )
}

fn json_from_model(text: &str) -> Result<Value, Diagnostic> {
    let trimmed = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Ok(value);
    }
    let start = trimmed.find('{');
    let end = trimmed.rfind('}');
    if let (Some(start), Some(end)) = (start, end)
        && end > start
        && let Ok(value) = serde_json::from_str::<Value>(&trimmed[start..=end])
    {
        return Ok(value);
    }
    Err(Diagnostic::new(
        "HLX-SRC-009",
        "The model did not return JSON",
        "The response was not a JSON object. Try a model that follows JSON instructions.",
        "",
        None,
    ))
}

fn provider_request(config: &AiConfig, prompt: &str) -> Result<String, Diagnostic> {
    if config.api_key.trim().is_empty() {
        return Err(Diagnostic::new(
            "HLX-SRC-008",
            "No API key is configured",
            "Add an API key for the selected provider.",
            "",
            None,
        ));
    }
    let endpoint = config.endpoint.trim_end_matches('/');
    if endpoint.is_empty() || config.model.trim().is_empty() {
        return Err(Diagnostic::new(
            "HLX-SRC-008",
            "The provider is incomplete",
            "Set both the API endpoint and the model name.",
            "",
            None,
        ));
    }
    let client = client()?;
    let provider = config.provider.as_str();
    let request = match provider {
        "gemini" => {
            let url = format!(
                "{endpoint}/models/{}:generateContent?key={}",
                config.model, config.api_key
            );
            client.post(url).json(&json!({
                "contents": [{ "parts": [{ "text": prompt }] }],
                "generationConfig": { "temperature": 0.1, "responseMimeType": "application/json" }
            }))
        }
        "anthropic" => {
            let url = format!("{endpoint}/messages");
            client
                .post(url)
                .header("x-api-key", &config.api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": config.model,
                    "max_tokens": 2048,
                    "temperature": 0.1,
                    "messages": [{ "role": "user", "content": prompt }]
                }))
        }
        _ => {
            let url = format!("{endpoint}/chat/completions");
            client.post(url).bearer_auth(&config.api_key).json(&json!({
                "model": config.model,
                "temperature": 0.1,
                "messages": [{ "role": "user", "content": prompt }],
                "response_format": { "type": "json_object" }
            }))
        }
    };
    let response = request.send().map_err(|error| {
        Diagnostic::new(
            "HLX-SRC-009",
            "The AI provider could not be reached",
            error.to_string(),
            "",
            None,
        )
    })?;
    let status = response.status().as_u16();
    let body = response.text().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(Diagnostic::new(
            "HLX-SRC-009",
            "The AI provider rejected the request",
            body.chars().take(600).collect::<String>(),
            "",
            Some(status),
        ));
    }
    let value: Value = serde_json::from_str(&body).map_err(|error| {
        Diagnostic::new(
            "HLX-SRC-009",
            "The AI provider returned an unexpected response",
            error.to_string(),
            "",
            Some(status),
        )
    })?;
    let text = match provider {
        "gemini" => value
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("content"))
            .and_then(|content| content.get("parts"))
            .and_then(Value::as_array)
            .and_then(|parts| parts.first())
            .and_then(|part| part.get("text"))
            .and_then(Value::as_str),
        "anthropic" => value
            .get("content")
            .and_then(Value::as_array)
            .and_then(|parts| parts.first())
            .and_then(|part| part.get("text"))
            .and_then(Value::as_str),
        _ => value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
            .and_then(|choice| choice.get("message"))
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str),
    }
    .ok_or_else(|| {
        Diagnostic::new(
            "HLX-SRC-009",
            "The AI provider returned no text",
            "The response did not contain a message body.",
            "",
            Some(status),
        )
    })?;
    Ok(text.to_string())
}

fn propose_adapter(url: &str, html: &str, config: &AiConfig) -> Result<Adapter, Diagnostic> {
    let prompt = model_prompt(url, html);
    let text = provider_request(config, &prompt)?;
    let value = json_from_model(&text)?;
    if value.get("feed").and_then(Value::as_bool) == Some(true) {
        return Err(Diagnostic::new(
            "HLX-SRC-007",
            "The model says this is a JSON feed",
            "Use the feed URL directly instead of an adapter.",
            url,
            None,
        ));
    }
    if let Some(blocked) = value.get("blocked").and_then(Value::as_str) {
        let code = match blocked {
            "cloudflare" => "HLX-SRC-004",
            "login" => "HLX-SRC-005",
            "age" => "HLX-SRC-016",
            "javascript" => "HLX-SRC-014",
            _ => "HLX-SRC-007",
        };
        return Err(Diagnostic::new(
            code,
            "The model could not see usable links",
            format!("The model reported: {blocked}."),
            url,
            None,
        ));
    }
    let adapter: Adapter = serde_json::from_value(value).map_err(|error| {
        Diagnostic::new(
            "HLX-SRC-010",
            "The model returned an invalid adapter",
            error.to_string(),
            url,
            None,
        )
    })?;
    adapter.validate()?;
    Ok(adapter)
}

fn local_source_for_url(db: &Db, url: &str) -> Option<Value> {
    db.values::<Value>(keys::DOWNLOAD_SOURCES)
        .unwrap_or_default()
        .into_iter()
        .find(|source| {
            local_sources::is_local(source)
                && source.get("url").and_then(Value::as_str) == Some(url)
        })
}

/// Build a source from a site URL. It first tries the deterministic readers
/// (JSON feed, advertised feed, direct links and a polite crawl). If those
/// find nothing and an AI config is supplied, the model may propose an adapter
/// that Helix validates and runs itself.
pub fn build(db: &Db, url: &str, ai: Option<&AiConfig>) -> Result<BuildOutcome, Diagnostic> {
    let url = url.trim();
    if url.is_empty() {
        return Err(Diagnostic::new(
            "HLX-SRC-001",
            "Enter a site URL",
            "The URL is empty.",
            url,
            None,
        ));
    }
    let fetched = fetch_page(url)?;
    if !(200..300).contains(&fetched.status) {
        return Err(Diagnostic::new(
            "HLX-SRC-003",
            format!("The site answered HTTP {}", fetched.status),
            format!("The final URL was {}.", fetched.final_url),
            url,
            Some(fetched.status),
        ));
    }
    if let Some(diagnostic) = block_diagnostic(url, &fetched) {
        return Err(diagnostic);
    }

    // Deterministic path first: feeds, advertised feeds, direct links, crawl.
    if local_sources::add_source(db, url).is_ok()
        && let Some(stored) = local_source_for_url(db, url)
    {
        let downloads = stored
            .get("downloadCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if downloads > 0 {
            return Ok(BuildOutcome {
                source_id: stored
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                name: stored
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(url)
                    .to_string(),
                downloads,
                method: "deterministic".into(),
                adapter: None,
                warnings: Vec::new(),
            });
        }
    }

    let Some(ai) = ai else {
        return Err(Diagnostic::new(
            "HLX-SRC-007",
            "No source could be built from this page",
            "Helix found no JSON feed, advertised feed or supported links. Configure an AI provider to let a model propose an adapter.",
            url,
            Some(fetched.status),
        ));
    };

    let adapter = propose_adapter(&fetched.final_url, &fetched.body, ai)?;
    let downloads = extract_adapter(&fetched.body, &fetched.final_url, &adapter)?;
    let name = if adapter.name.trim().is_empty() {
        reqwest::Url::parse(&fetched.final_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_else(|| "Custom source".to_string())
    } else {
        adapter.name.clone()
    };
    let source_id =
        local_sources::import_downloads(db, url, &name, downloads.clone()).map_err(|error| {
            Diagnostic::new(
                "HLX-SRC-015",
                "The source could not be stored",
                error,
                url,
                None,
            )
        })?;
    Ok(BuildOutcome {
        source_id,
        name,
        downloads: downloads.len(),
        method: "ai-adapter".into(),
        adapter: Some(adapter),
        warnings: Vec::new(),
    })
}

/// The MCP-style tool list the builder exposes. Keeping the schema in core
/// means the desktop UI, the CLI and an MCP host all describe the same tools.
pub fn mcp_tools() -> Value {
    json!([
        {
            "name": "helix_source_diagnose",
            "description": "Fetch a URL and return a stable HLX-SRC diagnostic without saving anything.",
            "inputSchema": {
                "type": "object",
                "properties": { "url": { "type": "string" } },
                "required": ["url"]
            }
        },
        {
            "name": "helix_source_build",
            "description": "Build and store a download source from a site URL. Uses an AI adapter only when configured.",
            "inputSchema": {
                "type": "object",
                "properties": { "url": { "type": "string" } },
                "required": ["url"]
            }
        },
        {
            "name": "helix_source_list",
            "description": "List the download sources stored by this launcher.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

/// Run one MCP-style tool. This is deliberately a small, safe surface; it
/// cannot read arbitrary files or execute model output.
pub fn call_mcp_tool(db: &Db, name: &str, arguments: &Value) -> Result<Value, Diagnostic> {
    match name {
        "helix_source_diagnose" => {
            let url = arguments
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let fetched = fetch_page(url)?;
            if let Some(diagnostic) = block_diagnostic(url, &fetched) {
                return Ok(json!({ "ok": false, "diagnostic": diagnostic.to_json() }));
            }
            Ok(json!({
                "ok": true,
                "url": url,
                "status": fetched.status,
                "bytes": fetched.body.len(),
                "contentType": header(&fetched, "content-type"),
            }))
        }
        "helix_source_build" => {
            let url = arguments
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let config = load_ai_config(db);
            let outcome = build(db, url, config.as_ref())?;
            Ok(json!({ "ok": true, "source": outcome }))
        }
        "helix_source_list" => {
            let sources: Vec<Value> = db
                .values(keys::DOWNLOAD_SOURCES)
                .unwrap_or_default()
                .into_iter()
                .filter(|source| local_sources::is_local(source))
                .map(|source| {
                    json!({
                        "id": source.get("id"),
                        "name": source.get("name"),
                        "url": source.get("url"),
                        "downloads": source.get("downloadCount"),
                        "indexedAt": source.get("indexedAt"),
                    })
                })
                .collect();
            Ok(json!({ "ok": true, "sources": sources }))
        }
        other => Err(Diagnostic::new(
            "HLX-SRC-001",
            "Unknown tool",
            format!("No tool named {other}."),
            "",
            None,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_has_an_id_and_label() {
        assert!(presets().iter().all(|preset| !preset.id.is_empty()));
        assert!(presets().iter().all(|preset| !preset.label.is_empty()));
        assert!(preset("openai").is_some());
        assert!(preset("missing").is_none());
    }

    #[test]
    fn extracts_a_declarative_listing() {
        let html = r#"
            <html><body>
              <article class="game">
                <h2><a href="/games/one">Game One</a></h2>
                <a class="download" href="https://gofile.io/d/abc">Download</a>
              </article>
              <article class="game">
                <h2><a href="/games/two">Game Two</a></h2>
                <a class="download" href="https://pixeldrain.com/u/xyz">Download</a>
              </article>
            </body></html>
        "#;
        let adapter = Adapter {
            version: 1,
            item_selector: "article.game".into(),
            title_selector: Some("h2 a".into()),
            link_selector: Some("a.download".into()),
            link_attribute: Some("href".into()),
            ..Default::default()
        };
        let downloads = extract_adapter(html, "https://example.com/", &adapter).unwrap();
        assert_eq!(downloads.len(), 2);
        assert_eq!(downloads[0]["title"], "Game One");
        assert_eq!(downloads[0]["uris"][0], "https://gofile.io/d/abc");
    }

    #[test]
    fn rejects_an_adapter_with_no_items() {
        let adapter = Adapter {
            version: 1,
            item_selector: ".missing".into(),
            ..Default::default()
        };
        let error = extract_adapter("<html></html>", "https://example.com/", &adapter).unwrap_err();
        assert_eq!(error.code, "HLX-SRC-010");
    }

    #[test]
    fn diagnostic_codes_are_stable_and_have_next_steps() {
        let diagnostic = Diagnostic::new(
            "HLX-SRC-004",
            "challenge",
            "detail",
            "https://example.com",
            Some(403),
        );
        assert_eq!(diagnostic.code, "HLX-SRC-004");
        assert!(!diagnostic.retryable);
        assert!(diagnostic.next_step.contains("Cloudflare"));
        assert!(diagnostic.short().contains("HTTP 403"));
    }

    #[test]
    fn model_json_accepts_a_code_fence() {
        let value =
            json_from_model("```json\n{\"version\":1,\"item_selector\":\"a\"}\n```").unwrap();
        assert_eq!(value["version"], 1);
    }

    #[test]
    fn mcp_tools_are_described() {
        let tools = mcp_tools();
        assert_eq!(tools.as_array().unwrap().len(), 3);
        assert_eq!(tools[0]["name"], "helix_source_diagnose");
    }

    #[test]
    fn config_round_trips_with_the_key_sealed() {
        let dir = std::env::temp_dir().join(format!(
            "helix-source-ai-test-{}-{}",
            std::process::id(),
            crate::library_actions::now_iso().replace(':', "-")
        ));
        let db = Db::open(&dir).unwrap();
        let config = AiConfig {
            provider: "openai".into(),
            endpoint: "https://api.openai.com/v1".into(),
            model: "gpt-4.1-mini".into(),
            api_key: "sk-test".into(),
        };
        save_ai_config(&db, &config).unwrap();
        assert_eq!(load_ai_config(&db).unwrap(), config);
        let prefs: Value = db.get(keys::USER_PREFERENCES).unwrap();
        if prefs[PREF_KEY]["apiKey"]["encrypted"].as_bool() == Some(true) {
            assert!(
                !prefs[PREF_KEY]["apiKey"]["value"]
                    .as_str()
                    .unwrap()
                    .contains("sk-test")
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
