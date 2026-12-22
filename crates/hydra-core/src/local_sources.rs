//! Download sources indexed by this machine.
//!
//! A source is still the same public JSON feed the Hydra API accepts:
//! `{ "name": "...", "downloads": [{ "title", "fileSize", "uris", "uploadDate" }] }`.
//! Instead of posting the URL to a server and letting it fetch and match the
//! feed, [`add`] fetches it here, stores the parsed downloads in the local
//! database and [`repacks_for_game`] matches them against the game's title.
//!
//! This keeps the user in control of which sites are read and removes the
//! third-party indexer from the path. A page that links straight to supported
//! downloads is indexed as-is, and a site root or listing page is crawled so
//! its detail pages are indexed too. Sites that hide links behind JavaScript
//! still need a small adapter that emits this JSON shape; a single universal
//! scraper would break on every site that changes its markup.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use dom_query::Document;
use hydra_db::{Db, keys};
use serde_json::{Map, Value, json};

const FETCH_TIMEOUT: Duration = Duration::from_secs(120);
const CRAWL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_DOWNLOADS: usize = 20_000;
pub const REFRESH_DAYS: i64 = 1;
static REFRESHING: AtomicBool = AtomicBool::new(false);

struct RefreshGuard;

impl Drop for RefreshGuard {
    fn drop(&mut self) {
        REFRESHING.store(false, Ordering::SeqCst);
    }
}

/// How hard a crawl works. `Auto` picks a profile from the CPU count so the
/// same code stays light on a low-end laptop and uses spare cores on a desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrawlProfile {
    #[default]
    Auto,
    Low,
    Balanced,
    Fast,
}

impl CrawlProfile {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Low => "low",
            Self::Balanced => "balanced",
            Self::Fast => "fast",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "low" => Self::Low,
            "balanced" => Self::Balanced,
            "fast" => Self::Fast,
            _ => Self::Auto,
        }
    }

    fn resolve(self) -> Self {
        match self {
            Self::Auto => detect_profile(),
            other => other,
        }
    }
}

/// The resource budget of one crawl.
#[derive(Clone, Copy, Debug)]
pub struct CrawlOptions {
    pub profile: CrawlProfile,
    pub max_pages: usize,
    pub max_depth: usize,
    pub delay: Duration,
    pub concurrency: usize,
    pub max_body_bytes: usize,
    pub ignore_robots: bool,
}

impl Default for CrawlOptions {
    fn default() -> Self {
        Self::for_profile(CrawlProfile::Auto)
    }
}

impl CrawlOptions {
    pub fn for_profile(profile: CrawlProfile) -> Self {
        let profile = profile.resolve();
        let (max_pages, max_depth, delay_ms, concurrency, max_body_bytes) = match profile {
            CrawlProfile::Low => (400, 4, 400, 1, 2 * 1024 * 1024),
            CrawlProfile::Balanced => (1_200, 5, 150, 2, 5 * 1024 * 1024),
            CrawlProfile::Fast => (5_000, 6, 50, 4, 10 * 1024 * 1024),
            CrawlProfile::Auto => unreachable!("Auto is resolved above"),
        };
        Self {
            profile,
            max_pages,
            max_depth,
            delay: Duration::from_millis(delay_ms),
            concurrency,
            max_body_bytes,
            ignore_robots: false,
        }
    }

    /// The user can opt out of `robots.txt` on sites they own.
    pub fn with_ignore_robots(mut self, ignore: bool) -> Self {
        self.ignore_robots = ignore;
        self
    }
}

fn detect_profile() -> CrawlProfile {
    let cores = std::thread::available_parallelism()
        .map(|cores| cores.get())
        .unwrap_or(1);
    if cores <= 2 {
        CrawlProfile::Low
    } else if cores <= 4 {
        CrawlProfile::Balanced
    } else {
        CrawlProfile::Fast
    }
}

/// Whether a stored source is indexed locally rather than by the API.
pub fn is_local(source: &Value) -> bool {
    source.get("local").and_then(Value::as_bool) == Some(true)
        || source.get("isRemote").and_then(Value::as_bool) == Some(false)
}

/// A fetched feed, normalized to the fields the launcher uses.
pub struct Feed {
    pub name: String,
    pub downloads: Vec<Value>,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Lowercase alphanumeric words. Punctuation, dots and brackets split words,
/// so `Hollow.Knight.v1.5.78` and `Hollow Knight v1.5.78` share tokens.
fn raw_tokens(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for ch in value.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                word.push(lower);
            }
        } else if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// Roman numerals become digits so `GTA V`, `GTA 5` and `GTA V` match.
fn canonical(token: &str) -> String {
    match token {
        "i" => "1".into(),
        "ii" => "2".into(),
        "iii" => "3".into(),
        "iv" => "4".into(),
        "v" => "5".into(),
        "vi" => "6".into(),
        "vii" => "7".into(),
        "viii" => "8".into(),
        "ix" => "9".into(),
        "x" => "10".into(),
        other => other.to_string(),
    }
}

fn is_stopword(token: &str) -> bool {
    matches!(
        token,
        "the"
            | "a"
            | "an"
            | "and"
            | "of"
            | "for"
            | "with"
            | "to"
            | "in"
            | "on"
            | "at"
            | "by"
            | "or"
            | "is"
            | "it"
            | "as"
    )
}

/// Release, edition, packaging, language and region words. A real game title
/// that happens to contain one of these still matches: the word is removed
/// from both sides.
fn is_noise(token: &str) -> bool {
    // `MULTi14`, `dlc2`, `cs56908`, `part3`: a tag with its number. `cs` is
    // a scene group ID only with four or more digits; `CS2` is a game title.
    for prefix in ["multi", "dlc", "part", "disc"] {
        if let Some(rest) = token.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    if let Some(rest) = token.strip_prefix("cs")
        && rest.len() >= 4
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    matches!(
        token,
        "repack"
            | "repacks"
            | "fitgirl"
            | "dodi"
            | "elamigos"
            | "codex"
            | "plaza"
            | "skidrow"
            | "reloaded"
            | "razor1911"
            | "tenoke"
            | "goldberg"
            | "online"
            | "multiplayer"
            | "multi"
            | "eng"
            | "english"
            | "rus"
            | "russian"
            | "fra"
            | "french"
            | "ger"
            | "german"
            | "spa"
            | "spanish"
            | "ita"
            | "italian"
            | "pol"
            | "polish"
            | "jpn"
            | "japanese"
            | "kor"
            | "korean"
            | "chi"
            | "chinese"
            | "por"
            | "portuguese"
            | "brazilian"
            | "turkish"
            | "dutch"
            | "language"
            | "languages"
            | "audio"
            | "subs"
            | "subtitles"
            | "voice"
            | "voices"
            | "text"
            | "texts"
            | "font"
            | "fonts"
            | "version"
            | "build"
            | "update"
            | "updates"
            | "patch"
            | "hotfix"
            | "fix"
            | "fixed"
            | "crack"
            | "cracked"
            | "uncracked"
            | "preinstalled"
            | "portable"
            | "installer"
            | "setup"
            | "iso"
            | "rar"
            | "zip"
            | "7z"
            | "part"
            | "parts"
            | "split"
            | "compressed"
            | "uncompressed"
            | "selective"
            | "from"
            | "gb"
            | "mb"
            | "kb"
            | "tb"
            | "bytes"
            | "size"
            | "dlc"
            | "dlcs"
            | "bonus"
            | "bonuses"
            | "content"
            | "contents"
            | "redmod"
            | "mod"
            | "mods"
            | "soundtrack"
            | "ost"
            | "artbook"
            | "wallpaper"
            | "wallpapers"
            | "avatars"
            | "guide"
            | "manual"
            | "extras"
            | "extra"
            | "game"
            | "bundle"
            | "edition"
            | "editions"
            | "goty"
            | "year"
            | "anniversary"
            | "definitive"
            | "deluxe"
            | "ultimate"
            | "gold"
            | "premium"
            | "complete"
            | "collector"
            | "collectors"
            | "special"
            | "limited"
            | "enhanced"
            | "remastered"
            | "remaster"
            | "hd"
            | "4k"
            | "8k"
            | "vr"
            | "windows"
            | "win"
            | "pc"
            | "linux"
            | "mac"
            | "macos"
            | "steam"
            | "gog"
            | "epic"
            | "ea"
            | "ubisoft"
            | "origin"
            | "uplay"
            | "battle"
            | "net"
            | "xbox"
            | "playstation"
            | "ps4"
            | "ps5"
            | "switch"
            | "nintendo"
            | "all"
            | "full"
            | "unlocked"
            | "unlocker"
            | "proper"
            | "internal"
            | "readnfo"
            | "nfo"
            | "sample"
            | "demo"
            | "beta"
            | "alpha"
            | "early"
            | "access"
            | "pre"
            | "preorder"
            | "release"
            | "retail"
            | "digital"
            | "download"
            | "downloads"
            | "free"
            | "rip"
            | "direct"
            | "mirror"
            | "mirrors"
            | "torrent"
            | "magnet"
            | "file"
            | "files"
            | "usa"
            | "us"
            | "europe"
            | "eur"
            | "japan"
            | "jp"
            | "asia"
            | "world"
            | "wor"
            | "korea"
            | "china"
            | "taiwan"
            | "brazil"
            | "australia"
            | "canada"
            | "uk"
            | "en"
            | "fr"
            | "de"
            | "es"
            | "it"
            | "nl"
            | "pt"
            | "ru"
            | "pl"
            | "tr"
            | "se"
            | "no"
            | "da"
            | "fi"
            | "cs"
            | "hu"
            | "gr"
            | "ar"
            | "he"
            | "hi"
            | "id"
            | "ms"
            | "th"
            | "vi"
            | "rev"
            | "revision"
            | "ver"
            | "proto"
            | "prototype"
            | "unl"
            | "unlicensed"
            | "aftermarket"
            | "pirate"
            | "bootleg"
            | "hack"
            | "translation"
            | "translated"
            | "fan"
            | "patched"
            | "nointro"
            | "redump"
            | "trurip"
            | "goodset"
            | "goodsnes"
            | "rom"
            | "roms"
            | "chd"
            | "cue"
            | "bin"
            | "wbfs"
            | "nsp"
            | "xci"
            | "3ds"
            | "cia"
            | "gba"
            | "gbc"
            | "nes"
            | "snes"
            | "n64"
            | "nds"
            | "psx"
            | "ps2"
            | "ps3"
            | "psp"
            | "genesis"
            | "megadrive"
            | "mastersystem"
            | "gamegear"
            | "saturn"
            | "dreamcast"
            | "arcade"
            | "mame"
            | "fbneo"
            | "neogeo"
            | "atari"
            | "disc"
            | "discs"
            | "cd"
            | "dvd"
            | "players"
            | "player"
            | "fps"
            | "hz"
            | "bit"
            | "bits"
    )
}

fn is_number(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|c| c.is_ascii_digit())
}

fn is_counted_noise(token: &str) -> bool {
    matches!(
        token,
        "dlc"
            | "dlcs"
            | "bonus"
            | "bonuses"
            | "content"
            | "contents"
            | "gb"
            | "mb"
            | "kb"
            | "tb"
            | "bit"
            | "bits"
            | "player"
            | "players"
            | "fps"
            | "hz"
            | "disc"
            | "discs"
            | "cd"
            | "dvd"
            | "part"
            | "parts"
            | "windows"
            | "win"
            | "fix"
            | "build"
            | "update"
            | "patch"
            | "version"
    )
}

/// `v1.5`, `build 123`, `update 2`, `rev 4`, `part 2`: not part of the name.
fn is_version_token(token: &str, next: Option<&str>) -> bool {
    if token.len() > 1
        && (token.starts_with('v') || token.starts_with('r'))
        && token[1..].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    if token.len() > 5
        && token.starts_with("build")
        && token[5..].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    match token {
        "ver" | "version" | "build" | "update" | "patch" | "hotfix" | "rev" | "revision" => true,
        "v" | "r" | "part" | "disc" | "cd" | "dvd" => next.is_some_and(is_number),
        _ => false,
    }
}

/// The words that name the game, with release noise and version runs
/// removed. A sequel's extra word stays, so "Hollow Knight" does not match
/// "Hollow Knight Silksong".
fn core_tokens(value: &str, game: &[String]) -> Vec<String> {
    let raw = raw_tokens(value);
    let mut out = Vec::new();
    let mut version_run = false;
    for (i, token) in raw.iter().enumerate() {
        let token = token.as_str();
        let next = raw.get(i + 1).map(String::as_str);
        if is_version_token(token, next) {
            version_run = true;
            continue;
        }
        if version_run && is_number(token) {
            continue;
        }
        version_run = false;
        let token = canonical(token);
        if is_stopword(&token) || is_noise(&token) {
            continue;
        }
        if is_number(&token) {
            // A quantity: `1.5 GB` (two tokens), `31 GB`, or `from 31`.
            if next.is_some_and(is_counted_noise)
                || (next.is_some_and(is_number)
                    && raw.get(i + 2).is_some_and(|word| is_counted_noise(word)))
                || (i > 0 && raw[i - 1] == "from")
            {
                continue;
            }
            if token.len() == 4
                && (1970..=2100).contains(&token.parse::<u32>().unwrap_or(0))
                && !game.iter().any(|word| word == &token)
            {
                continue;
            }
        }
        out.push(token);
    }
    out
}

/// The download's title is the game title plus release noise. Matching is on
/// the cleaned words, so FitGirl-style titles and Yamata region tags match
/// while sequels and DLC names do not.
pub fn title_matches(game_title: &str, download_title: &str) -> bool {
    let game = core_tokens(game_title, &[]);
    if game.is_empty() {
        return false;
    }
    core_tokens(download_title, &game) == game
}

fn uri_string(value: &Value) -> Option<String> {
    match value {
        Value::String(uri) => {
            let uri = uri.trim();
            (!uri.is_empty()).then(|| uri.to_string())
        }
        Value::Object(map) => [
            "url",
            "uri",
            "link",
            "download",
            "downloadUrl",
            "directUrl",
            "magnet",
        ]
        .iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|uri| !uri.is_empty())
        .map(str::to_string),
        _ => None,
    }
}

fn download_uris(download: &Map<String, Value>) -> Vec<String> {
    let mut uris: Vec<String> = Vec::new();
    for key in ["uris", "links", "files", "downloads"] {
        if let Some(items) = download.get(key).and_then(Value::as_array) {
            for item in items {
                if let Some(uri) = uri_string(item)
                    && !uris.contains(&uri)
                {
                    uris.push(uri);
                }
            }
        }
    }
    for key in [
        "uri",
        "url",
        "link",
        "download",
        "downloadUrl",
        "directUrl",
        "magnet",
    ] {
        if let Some(uri) = download.get(key).and_then(Value::as_str) {
            let uri = uri.trim();
            if !uri.is_empty() && !uris.iter().any(|known| known == uri) {
                uris.push(uri.to_string());
            }
        }
    }
    uris
}

fn title_of(map: &Map<String, Value>) -> String {
    ["title", "name", "game", "gameName", "displayName"]
        .iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// A nested `downloads` array under a game object inherits the parent's
/// title, so custom sources can group their links per game.
fn flatten_item(item: Value) -> Vec<Value> {
    let Value::Object(map) = &item else {
        return vec![item];
    };
    let Some(nested) = map.get("downloads").and_then(Value::as_array) else {
        return vec![item];
    };
    let parent = title_of(map);
    nested
        .iter()
        .cloned()
        .map(|mut child| {
            if let Value::Object(child_map) = &mut child
                && title_of(child_map).is_empty()
                && !parent.is_empty()
            {
                child_map.insert("title".into(), json!(parent));
            }
            child
        })
        .collect()
}

/// Parse a feed from a JSON value. Accepts the Hydra object, a bare array,
/// Yamata's `{ "title", "downloads" }` object and custom objects whose items
/// use `name`/`url`/`links` instead of `title`/`uris`.
pub fn parse(value: Value, fallback_name: &str) -> Result<Feed, String> {
    let (name, list) = match value {
        Value::Array(list) => (fallback_name.to_string(), list),
        Value::Object(mut map) => {
            let name = ["name", "title", "sourceName", "source_name"]
                .iter()
                .find_map(|key| map.get(*key).and_then(Value::as_str))
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(fallback_name)
                .to_string();
            let list = ["downloads", "items", "sources", "games"]
                .iter()
                .find_map(|key| map.remove(*key))
                .and_then(|value| value.as_array().cloned())
                .unwrap_or_default();
            (name, list)
        }
        _ => return Err("the source is not a JSON object or array".into()),
    };
    if list.is_empty() {
        return Err("the source has no downloads".into());
    }
    let downloads: Vec<Value> = list
        .into_iter()
        .take(MAX_DOWNLOADS)
        .flat_map(flatten_item)
        .take(MAX_DOWNLOADS)
        .filter_map(|item| {
            let Value::Object(mut map) = item else {
                return None;
            };
            let title = title_of(&map);
            if title.is_empty() {
                return None;
            }
            let uris = download_uris(&map);
            if uris.is_empty() {
                return None;
            }
            map.insert("title".into(), json!(title));
            map.insert("uris".into(), Value::from(uris));
            Some(Value::Object(map))
        })
        .collect();
    if downloads.is_empty() {
        return Err("the source has no downloads with links".into());
    }
    Ok(Feed { name, downloads })
}

fn client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let _ = rustls::crypto::ring::default_provider().install_default();
            reqwest::blocking::Client::builder()
                .timeout(FETCH_TIMEOUT)
                .connect_timeout(Duration::from_secs(10))
                .user_agent(concat!(
                    "Helix/",
                    env!("CARGO_PKG_VERSION"),
                    " (local source indexer)"
                ))
                .build()
                .map_err(|e| format!("http client: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn crawl_client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let _ = rustls::crypto::ring::default_provider().install_default();
            reqwest::blocking::Client::builder()
                .timeout(CRAWL_TIMEOUT)
                .connect_timeout(Duration::from_secs(10))
                .pool_max_idle_per_host(2)
                .user_agent(concat!(
                    "Helix/",
                    env!("CARGO_PKG_VERSION"),
                    " (local source indexer; polite)"
                ))
                .build()
                .map_err(|e| format!("http client: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn get_limited(
    url: &str,
    max_bytes: usize,
    client: &'static reqwest::blocking::Client,
) -> Result<String, String> {
    let response = client
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/json;q=0.9,*/*;q=0.8",
        )
        .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.8")
        .send()
        .map_err(|e| format!("fetch {url}: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS
            || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
        {
            let wait = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(5)
                .min(30);
            std::thread::sleep(Duration::from_secs(wait));
        }
        return Err(format!("fetch {url}: HTTP {status}"));
    }
    if let Some(length) = response.content_length()
        && length > max_bytes as u64
    {
        return Err(format!("fetch {url}: page too large ({length} bytes)"));
    }
    let mut body = String::new();
    response
        .take(max_bytes as u64 + 1)
        .read_to_string(&mut body)
        .map_err(|e| format!("read {url}: {e}"))?;
    if body.len() > max_bytes {
        return Err(format!("fetch {url}: page too large"));
    }
    Ok(body)
}

fn get(url: &str) -> Result<String, String> {
    // Yamata's largest feeds are around 36 MB; Hydra's FitGirl feed is ~20 MB.
    get_limited(url, 64 * 1024 * 1024, client()?)
}

fn get_page(url: &str, max_bytes: usize) -> Result<String, String> {
    get_limited(url, max_bytes, crawl_client()?)
}

/// Hydra's own source host now answers non-browser clients with a Cloudflare
/// challenge. The same feeds are mirrored on GitHub, so fall back to those.
fn mirror_urls(url: &str) -> Vec<String> {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return Vec::new();
    };
    if parsed.host_str() != Some("hydralinks.cloud") {
        return Vec::new();
    }
    let Some(name) = parsed.path().strip_prefix("/sources/") else {
        return Vec::new();
    };
    if name.is_empty() || name.contains('/') || !name.ends_with(".json") {
        return Vec::new();
    }
    vec![
        format!("https://raw.githubusercontent.com/voip1337/hydralinks-backup/main/{name}"),
        format!("https://raw.githubusercontent.com/ArnamentGames/HydraLinks/main/{name}"),
        format!("https://raw.githubusercontent.com/nexuslinksfast/worker-nexus/main/public/{name}"),
    ]
}

fn get_source(url: &str) -> Result<String, String> {
    match get(url) {
        Ok(body) => Ok(body),
        Err(error) => {
            // Yamata keeps a complete map of Hydra's feeds, including hosts
            // other than hydralinks.cloud that also sit behind Cloudflare.
            if let Some(mirror) = crate::yamata_sources::hydra_mirror(url)
                && let Ok(body) = get(&mirror)
            {
                return Ok(body);
            }
            for mirror in mirror_urls(url) {
                if let Ok(body) = get(&mirror) {
                    return Ok(body);
                }
            }
            Err(error)
        }
    }
}

fn parse_body(body: &str, url: &str) -> Result<Feed, String> {
    match serde_json::from_str(body) {
        Ok(value) => parse(value, url),
        Err(_error) if body.contains('<') => html_feed(body, url),
        Err(error) => Err(format!("parse {url}: {error}")),
    }
}

/// Fetch and parse a feed from a public http(s) URL on this machine.
pub fn fetch(url: &str) -> Result<Feed, String> {
    parse_body(&get_source(url)?, url)
}

/// Whether the URL is a site root, which is indexed as a whole site.
pub fn is_root(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| url.path() == "/" || url.path().is_empty())
}

fn absolute(base: &str, href: &str) -> Option<String> {
    if href.starts_with("magnet:") {
        return Some(href.to_string());
    }
    reqwest::Url::parse(base)
        .ok()?
        .join(href)
        .ok()
        .map(|u| u.to_string())
}

fn is_generic_title(title: &str) -> bool {
    let title = title.trim().to_ascii_lowercase();
    if title.is_empty() {
        return true;
    }
    const LABELS: &[&str] = &[
        "download",
        "downloads",
        "download now",
        "mirror",
        "mirrors",
        "here",
        "link",
        "links",
        "get",
        "click here",
        "mega",
        "pixeldrain",
        "gofile",
        "mediafire",
        "workupload",
        "datanodes",
        "vikingfile",
        "1fichier",
        "buzzheavier",
        "sendspace",
        "filefactory",
        "uploadhaven",
        "rootz",
        "filekeeper",
        "fuckingfast",
        "fileknot",
        "anonzip",
        "torrent",
        "magnet",
        "direct",
        "server",
        "cdn",
    ];
    LABELS.contains(&title.as_str())
        || title.starts_with("download ")
        || title.starts_with("mirror ")
}

fn first_text(node: &dom_query::Node) -> String {
    for child in node.children() {
        let text = child.text().trim().to_string();
        if !text.is_empty() {
            return text;
        }
    }
    node.text().trim().to_string()
}

fn clean_title(title: &str) -> String {
    let mut title = title.trim();
    // A leading store/engine tag such as "[Ren'Py]" is not the game name.
    while let Some(rest) = title.strip_prefix('[')
        && let Some((_, rest)) = rest.split_once(']')
    {
        title = rest.trim();
    }
    title
        .split(" | ")
        .next()
        .unwrap_or(title)
        .split(" — ")
        .next()
        .unwrap_or(title)
        .split(" – ")
        .next()
        .unwrap_or(title)
        .trim()
        .to_string()
}

fn title_text(document: &Document) -> String {
    // The heading is the game title; og:title often appends the store, version
    // and "free download" text that would stop the title from matching.
    if let Some(node) = document.select("h1").nodes().first() {
        let title = clean_title(&first_text(node));
        if !title.is_empty() {
            return title;
        }
    }
    for selector in [
        "title",
        "meta[property='og:title']",
        "meta[name='twitter:title']",
    ] {
        let title = document
            .select(selector)
            .nodes()
            .first()
            .map(|node| clean_title(&first_text(node)))
            .or_else(|| {
                document
                    .select(selector)
                    .attr("content")
                    .as_deref()
                    .map(clean_title)
            })
            .unwrap_or_default();
        if !title.is_empty() {
            return title;
        }
    }
    String::new()
}

fn site_name(document: &Document, fallback: &str) -> String {
    document
        .select("meta[property='og:site_name']")
        .attr("content")
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .or_else(|| {
            let title = title_text(document);
            (!title.is_empty()).then_some(title)
        })
        .unwrap_or_else(|| fallback.to_string())
}

/// The direct download links on a page, paired with the title they belong to.
fn direct_links(document: &Document, url: &str, page_title: &str) -> Vec<(String, String)> {
    let mut links = Vec::new();
    for node in document.select("a[href]").nodes() {
        let Some(href) = node.attr("href") else {
            continue;
        };
        let Some(uri) = absolute(url, href.trim()) else {
            continue;
        };
        if crate::repacks::downloaders_for_uri(&uri).is_empty() {
            continue;
        }
        let mut title = node.text().trim().to_string();
        if title.is_empty() {
            title = node
                .attr("title")
                .map(|t| t.trim().to_string())
                .unwrap_or_default();
        }
        if is_generic_title(&title) {
            title = page_title.to_string();
        }
        if is_generic_title(&title) {
            continue;
        }
        links.push((title, uri));
    }
    links
}

/// A site that advertises its Hydra source JSON, either with a
/// `link rel="alternate"` or a link to a `.json` file.
fn feed_link(html: &str, base: &str) -> Option<String> {
    let document = Document::from(html);
    for selector in [
        "link[rel='helix-source']",
        "link[rel='alternate'][type='application/json']",
        "link[type='application/json']",
    ] {
        if let Some(href) = document.select(selector).attr("href")
            && let Some(url) = absolute(base, href.trim())
        {
            return Some(url);
        }
    }
    for node in document.select("a[href]").nodes() {
        let Some(href) = node.attr("href") else {
            continue;
        };
        let path = href.split(['?', '#']).next().unwrap_or_default();
        if path.to_ascii_lowercase().ends_with(".json")
            && let Some(url) = absolute(base, href.trim())
        {
            return Some(url);
        }
    }
    None
}

/// A site can embed its feed as `<script id="helix-source"
/// type="application/json">`, so one tag is all a template needs.
fn embedded_feed(html: &str, url: &str) -> Option<Feed> {
    let document = Document::from(html);
    let selection = document.select("script#helix-source");
    let node = selection.nodes().first()?;
    let value: Value = serde_json::from_str(node.text().trim()).ok()?;
    parse(value, url).ok()
}

/// A site-wide feed at `/.well-known/helix-source.json`.
fn well_known_feed(url: &str) -> Option<String> {
    let base = reqwest::Url::parse(url).ok()?;
    let feed = base.join("/.well-known/helix-source.json").ok()?;
    let body = get(feed.as_str()).ok()?;
    serde_json::from_str::<Value>(&body).ok()?;
    Some(feed.to_string())
}

/// A page that links straight to supported downloads. This is the generic
/// site indexer: it reads the page on this machine and keeps only links the
/// launcher can actually download. Sites that hide links behind detail pages
/// or JavaScript need a small adapter that emits the JSON feed instead.
fn html_feed(html: &str, url: &str) -> Result<Feed, String> {
    let document = Document::from(html);
    let page_title = title_text(&document);
    let mut downloads = Vec::new();
    for (title, uri) in direct_links(&document, url, &page_title) {
        downloads.push(json!({ "title": title, "uris": [uri] }));
    }
    if downloads.is_empty() {
        return Err(format!("no download links found on {url}"));
    }
    Ok(Feed {
        name: url.to_string(),
        downloads,
    })
}

fn host_key(url: &reqwest::Url) -> Option<String> {
    url.host_str()
        .map(|host| host.trim_start_matches("www.").to_ascii_lowercase())
}

fn same_site(base: &reqwest::Url, candidate: &reqwest::Url) -> bool {
    host_key(base).is_some() && host_key(base) == host_key(candidate)
}

/// Links that are site chrome, not a game or a catalogue page.
fn should_follow(url: &reqwest::Url, base: &reqwest::Url, depth: usize, max_depth: usize) -> bool {
    if depth > max_depth || !same_site(base, url) {
        return false;
    }
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let path = url.path().to_ascii_lowercase();
    const SKIP: [&str; 22] = [
        "/login",
        "/signin",
        "/signup",
        "/register",
        "/logout",
        "/account",
        "/profile",
        "/cart",
        "/checkout",
        "/wp-admin",
        "/wp-login",
        "/search",
        "/author/",
        "/feed",
        "/comments",
        "/privacy",
        "/terms",
        "/dmca",
        "/contact",
        "/faq",
        "/rules",
        "/cdn-cgi/",
    ];
    if SKIP.iter().any(|skip| path.contains(skip)) {
        return false;
    }
    const FILE_EXTENSIONS: [&str; 18] = [
        ".zip", ".rar", ".7z", ".tar", ".gz", ".xz", ".bz2", ".iso", ".exe", ".msi", ".pkg",
        ".dmg", ".bin", ".img", ".nsp", ".xci", ".wbfs", ".apk",
    ];
    if FILE_EXTENSIONS.iter().any(|ext| path.ends_with(ext)) {
        return false;
    }
    if let Some(query) = url.query() {
        let query = query.to_ascii_lowercase();
        let paged = [
            "page=",
            "p=",
            "start=",
            "offset=",
            "genre=",
            "category=",
            "platform=",
            "year=",
            "sort=",
            "filter=",
            "letter=",
        ]
        .iter()
        .any(|key| query.contains(key));
        if !paged {
            return false;
        }
    }
    path.split('/').filter(|part| !part.is_empty()).count() <= 5
}

fn robots_disallows(base: &reqwest::Url) -> Vec<String> {
    let Ok(mut robots) = base.clone().join("/robots.txt") else {
        return Vec::new();
    };
    robots.set_query(None);
    robots.set_fragment(None);
    let Ok(body) = get_page(robots.as_str(), 1024 * 1024) else {
        return Vec::new();
    };
    let mut disallows = Vec::new();
    let mut applies = false;
    for line in body.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "user-agent" => applies = value.trim() == "*",
            "disallow" if applies => {
                let value = value.trim();
                if !value.is_empty() {
                    disallows.push(value.to_string());
                }
            }
            _ => {}
        }
    }
    disallows
}

fn sitemap_urls(base: &reqwest::Url) -> Vec<String> {
    let mut pending: Vec<String> = ["/sitemap.xml", "/sitemap_index.xml", "/sitemap-index.xml"]
        .into_iter()
        .filter_map(|path| base.join(path).ok().map(|url| url.to_string()))
        .collect();
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    let mut sitemaps = 0;
    while let Some(sitemap) = pending.pop() {
        if sitemaps >= 20 || urls.len() >= 50_000 {
            break;
        }
        if !seen.insert(sitemap.clone()) {
            continue;
        }
        let Ok(body) = get_page(&sitemap, 8 * 1024 * 1024) else {
            continue;
        };
        sitemaps += 1;
        for chunk in body.split("<loc>").skip(1) {
            let loc = chunk.split("</loc>").next().unwrap_or_default().trim();
            if !(loc.starts_with("http://") || loc.starts_with("https://")) {
                continue;
            }
            if loc.ends_with(".xml") {
                if pending.len() < 20 {
                    pending.push(loc.to_string());
                }
            } else if urls.len() < 50_000 {
                urls.push(loc.to_string());
            }
        }
    }
    urls
}

fn allowed_by_robots(url: &reqwest::Url, disallows: &[String]) -> bool {
    !disallows
        .iter()
        .any(|disallow| disallow == "/" || url.path().starts_with(disallow))
}

struct CrawlState {
    queue: VecDeque<(String, usize)>,
    seen: HashSet<String>,
    active: usize,
    stop: bool,
}

type CrawlShared = Arc<(Mutex<CrawlState>, Condvar)>;

#[derive(Default)]
struct CrawlEntries {
    list: Vec<(String, Vec<String>)>,
    by_title: HashMap<String, usize>,
}

impl CrawlEntries {
    fn push(&mut self, title: String, uri: String) {
        if let Some(index) = self.by_title.get(&title).copied() {
            let uris = &mut self.list[index].1;
            if !uris.contains(&uri) {
                uris.push(uri);
            }
        } else {
            self.by_title.insert(title.clone(), self.list.len());
            self.list.push((title, vec![uri]));
        }
    }
}

fn release(shared: &CrawlShared) {
    let (lock, cvar) = &**shared;
    if let Ok(mut state) = lock.lock() {
        state.active = state.active.saturating_sub(1);
        cvar.notify_all();
    }
}

fn jitter_ms(url: &str, delay: u64) -> u64 {
    if delay == 0 {
        return 0;
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash % (delay / 2).max(1)
}

#[allow(clippy::too_many_arguments)]
fn crawl_worker(
    base_url: &reqwest::Url,
    disallows: &[String],
    options: CrawlOptions,
    shared: &CrawlShared,
    entries: &Arc<Mutex<CrawlEntries>>,
    name: &Arc<Mutex<String>>,
    pages: &Arc<AtomicUsize>,
    first_body: &Arc<Mutex<Option<String>>>,
) {
    loop {
        let (url, depth) = {
            let (lock, cvar) = &**shared;
            let Ok(mut state) = lock.lock() else {
                return;
            };
            loop {
                if state.stop {
                    return;
                }
                if let Some(item) = state.queue.pop_front() {
                    if pages.fetch_add(1, Ordering::Relaxed) >= options.max_pages {
                        state.stop = true;
                        cvar.notify_all();
                        return;
                    }
                    state.active += 1;
                    break item;
                }
                if state.active == 0 {
                    state.stop = true;
                    cvar.notify_all();
                    return;
                }
                state = match cvar.wait(state) {
                    Ok(state) => state,
                    Err(_) => return,
                };
            }
        };

        let Ok(parsed) = reqwest::Url::parse(&url) else {
            release(shared);
            continue;
        };
        if !options.ignore_robots && !allowed_by_robots(&parsed, disallows) {
            release(shared);
            continue;
        }

        let preloaded = if depth == 0 {
            first_body.lock().ok().and_then(|mut body| body.take())
        } else {
            None
        };
        let body = match preloaded {
            Some(body) => Ok(body),
            None => get_page(&url, options.max_body_bytes),
        };
        let body = match body {
            Ok(body) => body,
            Err(error) => {
                log::warn!("Site crawl skipped {url}: {error}");
                release(shared);
                continue;
            }
        };

        let document = Document::from(body.as_str());
        if depth == 0 {
            let current = name.lock().map(|name| name.clone()).unwrap_or_default();
            let found = site_name(&document, &current);
            if let Ok(mut name) = name.lock() {
                *name = found;
            }
        }

        let page_title = title_text(&document);
        let found = direct_links(&document, &url, &page_title);
        if !found.is_empty()
            && let Ok(mut entries) = entries.lock()
        {
            for (title, uri) in found {
                entries.push(title, uri);
            }
        }

        let mut next = Vec::new();
        for node in document.select("a[href]").nodes() {
            let Some(href) = node.attr("href") else {
                continue;
            };
            let Some(absolute) = absolute(&url, href.trim()) else {
                continue;
            };
            let Ok(mut candidate) = reqwest::Url::parse(&absolute) else {
                continue;
            };
            if !should_follow(&candidate, base_url, depth + 1, options.max_depth) {
                continue;
            }
            candidate.set_fragment(None);
            next.push((candidate.to_string(), depth + 1));
        }

        {
            let (lock, cvar) = &**shared;
            if let Ok(mut state) = lock.lock() {
                for (candidate, depth) in next {
                    if state.seen.insert(candidate.clone())
                        && state.queue.len() < options.max_pages * 4
                    {
                        state.queue.push_back((candidate, depth));
                    }
                }
                state.active = state.active.saturating_sub(1);
                cvar.notify_all();
            }
        }

        if !options.delay.is_zero() {
            let jitter = jitter_ms(&url, options.delay.as_millis() as u64);
            std::thread::sleep(options.delay + Duration::from_millis(jitter));
        }
    }
}

/// Crawl a site from `base`, following same-site links, and turn the direct
/// download links it finds into one local source feed.
pub fn crawl(base: &str, first_body: Option<&str>, options: CrawlOptions) -> Result<Feed, String> {
    let base_url = reqwest::Url::parse(base).map_err(|e| format!("invalid site URL: {e}"))?;
    let disallows = if options.ignore_robots {
        Vec::new()
    } else {
        robots_disallows(&base_url)
    };
    let mut queue = VecDeque::from([(base_url.to_string(), 0usize)]);
    let mut seen = HashSet::from([base_url.to_string()]);
    for loc in sitemap_urls(&base_url) {
        let Ok(candidate) = reqwest::Url::parse(&loc) else {
            continue;
        };
        let path = candidate.path().to_ascii_lowercase();
        if !same_site(&base_url, &candidate)
            || !matches!(candidate.scheme(), "http" | "https")
            || path.ends_with(".xml")
            || path.ends_with(".zip")
            || path.ends_with(".rar")
            || path.ends_with(".7z")
        {
            continue;
        }
        let key = candidate.to_string();
        if seen.insert(key) && queue.len() < options.max_pages * 4 {
            queue.push_back((candidate.to_string(), 1));
        }
    }

    let shared: CrawlShared = Arc::new((
        Mutex::new(CrawlState {
            queue,
            seen,
            active: 0,
            stop: false,
        }),
        Condvar::new(),
    ));
    let entries: Arc<Mutex<CrawlEntries>> = Arc::new(Mutex::new(CrawlEntries::default()));
    let name = Arc::new(Mutex::new(
        host_key(&base_url).unwrap_or_else(|| base.to_string()),
    ));
    let pages = Arc::new(AtomicUsize::new(0));
    let first = Arc::new(Mutex::new(first_body.map(str::to_string)));

    let base_ref = &base_url;
    let disallows_ref = disallows.as_slice();
    std::thread::scope(|scope| {
        for _ in 0..options.concurrency.max(1) {
            let shared = Arc::clone(&shared);
            let entries = Arc::clone(&entries);
            let name = Arc::clone(&name);
            let pages = Arc::clone(&pages);
            let first = Arc::clone(&first);
            scope.spawn(move || {
                crawl_worker(
                    base_ref,
                    disallows_ref,
                    options,
                    &shared,
                    &entries,
                    &name,
                    &pages,
                    &first,
                );
            });
        }
    });

    let entries = Arc::try_unwrap(entries)
        .map(|entries| entries.into_inner().unwrap_or_default().list)
        .unwrap_or_default();
    let name = Arc::try_unwrap(name)
        .map(|name| name.into_inner().unwrap_or_default())
        .unwrap_or_else(|_| base.to_string());

    if entries.is_empty() {
        return Err(format!(
            "no download links found on {base} (the site may need JavaScript or a JSON adapter)"
        ));
    }
    let now = crate::library_actions::now_iso();
    let downloads = entries
        .into_iter()
        .take(MAX_DOWNLOADS)
        .map(|(title, uris)| {
            json!({
                "title": title,
                "uris": uris,
                "uploadDate": now,
            })
        })
        .collect();
    Ok(Feed { name, downloads })
}

fn hash_for(value: &str) -> String {
    // FNV-1a: stable, short, no extra dependency.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn id_for(url: &str) -> String {
    format!("local-{}", hash_for(url))
}

fn store_feed_with(
    db: &Db,
    id: &str,
    url: &str,
    feed: Feed,
    crawl: bool,
    options: CrawlOptions,
    auto_refresh: bool,
) -> Result<String, String> {
    let Feed { name, downloads } = feed;
    let now = crate::library_actions::now_iso();
    let record = json!({
        "id": id,
        "name": name,
        "url": url,
        "local": true,
        "isRemote": false,
        "crawl": crawl,
        "ignoreRobots": options.ignore_robots,
        "crawlProfile": options.profile.name(),
        "autoRefresh": auto_refresh,
        "refreshIntervalDays": REFRESH_DAYS,
        "status": "LOCAL",
        "createdAt": now,
        "indexedAt": now,
        "downloadCount": downloads.len(),
        "downloads": downloads,
    });
    db.put_in(keys::DOWNLOAD_SOURCES, id, &record)
        .map_err(|e| format!("store source: {e}"))?;
    Ok(id.to_string())
}

fn store_feed(
    db: &Db,
    url: &str,
    feed: Feed,
    crawl: bool,
    options: CrawlOptions,
) -> Result<String, String> {
    store_feed_with(db, &id_for(url), url, feed, crawl, options, true)
}

/// Store downloads produced by an adapter or the AI source builder.
///
/// The downloads are normalized through [`parse`] first, so an adapter cannot
/// store a record the launcher could not otherwise read.
pub fn import_downloads(
    db: &Db,
    url: &str,
    name: &str,
    downloads: Vec<Value>,
) -> Result<String, String> {
    let feed = parse(json!({ "name": name, "downloads": downloads }), url)?;
    store_feed_with(
        db,
        &id_for(url),
        url,
        feed,
        false,
        CrawlOptions::default(),
        true,
    )
}

/// Store a source pasted as JSON instead of fetched from a URL. Imported
/// sources have no URL, so the background refresh skips them.
pub fn import_json(db: &Db, name: &str, body: &str) -> Result<String, String> {
    let value: Value = serde_json::from_str(body).map_err(|e| format!("parse JSON: {e}"))?;
    let fallback = name.trim();
    let fallback = if fallback.is_empty() {
        "Imported source"
    } else {
        fallback
    };
    let mut feed = parse(value, fallback)?;
    if !name.trim().is_empty() {
        feed.name = name.trim().to_string();
    }
    let id = format!("import-{}", hash_for(body));
    store_feed_with(db, &id, "", feed, false, CrawlOptions::default(), false)
}

fn existing_local(db: &Db, url: &str) -> Option<String> {
    db.values::<Value>(keys::DOWNLOAD_SOURCES)
        .unwrap_or_default()
        .iter()
        .find(|s| is_local(s) && text(s, "url") == url)
        .and_then(|s| s.get("id"))
        .map(|id| {
            id.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| id.to_string())
        })
}

fn load(
    url: &str,
    crawl_site: bool,
    first_body: Option<&str>,
    options: CrawlOptions,
) -> Result<Feed, String> {
    let body = match first_body {
        Some(body) => body.to_string(),
        None => get_source(url)?,
    };
    if body.contains('<') {
        if let Some(feed) = embedded_feed(&body, url) {
            return Ok(feed);
        }
        if let Some(feed_url) = feed_link(&body, url).or_else(|| well_known_feed(url)) {
            if let Ok(feed) = fetch(&feed_url) {
                return Ok(feed);
            }
        }
    }
    if crawl_site {
        return crawl(url, Some(&body), options);
    }
    parse_body(&body, url)
}

/// Fetch a feed locally and store it. Returns the source id.
///
/// A site root is crawled as a whole site; a JSON feed or a single page is
/// indexed as it is.
pub fn add(db: &Db, url: &str) -> Result<String, String> {
    add_with(db, url, CrawlOptions::default())
}

/// Fetch a JSON feed (or a page that links one) without crawling the site.
pub fn add_feed(db: &Db, url: &str) -> Result<String, String> {
    if let Some(existing) = existing_local(db, url) {
        return Ok(existing);
    }
    let body = get_source(url)?;
    if body.contains('<') {
        if let Some(feed) = embedded_feed(&body, url) {
            return store_feed(db, url, feed, false, CrawlOptions::default());
        }
        if let Some(feed_url) = feed_link(&body, url).or_else(|| well_known_feed(url))
            && let Ok(feed) = fetch(&feed_url)
        {
            return store_feed(db, url, feed, false, CrawlOptions::default());
        }
        return Err(format!("fetch {url}: not a JSON source"));
    }
    let feed = parse_body(&body, url)?;
    store_feed(db, url, feed, false, CrawlOptions::default())
}

/// A list of sources (Hydra's `/sources` response or a Yamata
/// `download-sources.json`) whose entries point at JSON feeds.
fn source_index(value: &Value) -> Option<Vec<String>> {
    let list = match value {
        Value::Array(list) => list,
        Value::Object(map) => map.get("sources")?.as_array()?,
        _ => return None,
    };
    let urls: Vec<String> = list
        .iter()
        .filter_map(|item| item.get("url").and_then(Value::as_str))
        .filter(|url| {
            (url.starts_with("http://") || url.starts_with("https://"))
                && (url.ends_with(".json") || url.contains(".json?"))
        })
        .map(str::to_string)
        .collect();
    (!urls.is_empty()).then_some(urls)
}

/// Add one feed, or every feed listed by a Hydra/Yamata source index.
pub fn add_source(db: &Db, url: &str) -> Result<usize, String> {
    if existing_local(db, url).is_some() {
        return Ok(1);
    }
    let body = get_source(url)?;
    if let Ok(value) = serde_json::from_str::<Value>(&body)
        && let Some(urls) = source_index(&value)
    {
        let mut added = 0;
        let mut last_error = None;
        for feed_url in urls {
            match add_feed(db, &feed_url) {
                Ok(_) => added += 1,
                Err(error) => last_error = Some(error),
            }
        }
        if added > 0 {
            return Ok(added);
        }
        return Err(last_error.unwrap_or_else(|| "the source index is empty".into()));
    }
    if body.contains('<') {
        // A feed link or embedded feed is used as it is; a plain site is
        // crawled and indexed locally.
        add_with_body(db, url, &body, CrawlOptions::default())?;
        return Ok(1);
    }
    let feed = parse_body(&body, url)?;
    store_feed(db, url, feed, false, CrawlOptions::default())?;
    Ok(1)
}

/// [`add`] with a specific resource budget.
pub fn add_with(db: &Db, url: &str, options: CrawlOptions) -> Result<String, String> {
    if let Some(existing) = existing_local(db, url) {
        return Ok(existing);
    }
    let body = get_source(url)?;
    add_with_body(db, url, &body, options)
}

/// [`add_with`] for a body already fetched (a source root is checked once).
fn add_with_body(db: &Db, url: &str, body: &str, options: CrawlOptions) -> Result<String, String> {
    if body.contains('<') {
        if let Some(feed) = embedded_feed(body, url) {
            return store_feed(db, url, feed, false, options);
        }
        if let Some(feed_url) = feed_link(body, url).or_else(|| well_known_feed(url)) {
            if let Ok(feed) = fetch(&feed_url) {
                return store_feed(db, url, feed, false, options);
            }
        }
    }
    let crawl_site = is_root(url) && body.contains('<');
    let feed = match load(url, crawl_site, Some(body), options) {
        Ok(feed) => feed,
        Err(error) if body.contains('<') && !crawl_site => {
            // A listing page has no download links itself; index the site it
            // belongs to instead of rejecting the URL.
            crawl(url, Some(body), options).map_err(|_| error)?
        }
        Err(error) => return Err(error),
    };
    store_feed(db, url, feed, crawl_site, options)
}

/// Crawl a site and store its catalogue as one local source.
pub fn index_site(db: &Db, url: &str, options: CrawlOptions) -> Result<String, String> {
    if let Some(existing) = existing_local(db, url) {
        return Ok(existing);
    }
    let feed = crawl(url, None, options)?;
    store_feed(db, url, feed, true, options)
}

fn crawl_options_from(source: &Value) -> CrawlOptions {
    let profile = CrawlProfile::from_name(
        source
            .get("crawlProfile")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    );
    let mut options = CrawlOptions::for_profile(profile);
    options.ignore_robots = source
        .get("ignoreRobots")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    options
}

fn refresh_sources(db: &Db, due_days: Option<i64>) -> Result<usize, String> {
    if REFRESHING.swap(true, Ordering::SeqCst) {
        return Ok(0);
    }
    let _guard = RefreshGuard;
    let stored: Vec<Value> = db.values(keys::DOWNLOAD_SOURCES).unwrap_or_default();
    let now = chrono::Utc::now().timestamp_millis();
    let mut refreshed = 0;
    let mut last_error = None;
    for source in stored.iter().filter(|s| is_local(s)) {
        let Some(id) = source.get("id").map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        }) else {
            continue;
        };
        let url = text(source, "url").to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(days) = due_days {
            if source.get("autoRefresh").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let interval = source
                .get("refreshIntervalDays")
                .and_then(Value::as_i64)
                .unwrap_or(days);
            let indexed = crate::library::parse_iso_millis(text(source, "indexedAt")).unwrap_or(0);
            if now.saturating_sub(indexed) < interval.saturating_mul(86_400_000) {
                continue;
            }
        }
        let crawl = source
            .get("crawl")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| is_root(&url));
        let options = crawl_options_from(source);
        match load(&url, crawl, None, options) {
            Ok(Feed { name, downloads }) => {
                let now = crate::library_actions::now_iso();
                let count = downloads.len();
                db.update_in(keys::DOWNLOAD_SOURCES, &id, |record| {
                    if let Some(map) = record.as_object_mut() {
                        map.insert("name".into(), json!(name));
                        map.insert("indexedAt".into(), json!(now));
                        map.insert("downloadCount".into(), json!(count));
                        map.insert("downloads".into(), Value::from(downloads));
                        map.remove("indexError");
                    }
                })
                .map_err(|e| format!("store source {id}: {e}"))?;
                refreshed += 1;
            }
            Err(error) => {
                log::warn!("Local source {url} could not be refreshed: {error}");
                let message = error.clone();
                let _ = db.update_in(keys::DOWNLOAD_SOURCES, &id, |record| {
                    if let Some(map) = record.as_object_mut() {
                        map.insert("indexError".into(), json!(message));
                    }
                });
                last_error = Some(error);
            }
        }
    }
    if refreshed == 0
        && let Some(error) = last_error
    {
        return Err(error);
    }
    Ok(refreshed)
}

/// Re-fetch every local source, keeping the last good index when one fails.
pub fn refresh_all(db: &Db) -> Result<usize, String> {
    refresh_sources(db, None)
}

/// Re-fetch only sources whose weekly interval has passed.
pub fn refresh_due(db: &Db, days: i64) -> Result<usize, String> {
    refresh_sources(db, Some(days))
}

/// The local source as the public feed JSON, for sharing or backup.
pub fn to_json(source: &Value) -> String {
    let name = source
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| source.get("url").and_then(Value::as_str))
        .unwrap_or("Local source");
    let downloads = source
        .get("downloads")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    serde_json::to_string_pretty(&json!({
        "name": name,
        "downloads": downloads,
    }))
    .unwrap_or_default()
}

/// The source's downloads that name this game, as repacks the UI can render.
pub fn repacks_for_game(source: &Value, game_title: &str) -> Vec<Value> {
    let source_id = source
        .get("id")
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        })
        .unwrap_or_default();
    let source_name = source
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| source.get("url").and_then(Value::as_str))
        .unwrap_or_default();
    let Some(downloads) = source.get("downloads").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen: HashSet<String> = HashSet::new();
    downloads
        .iter()
        .filter(|download| title_matches(game_title, text(download, "title")))
        .filter_map(|download| {
            let title = text(download, "title").to_string();
            let uris = download_uris(download.as_object()?);
            if uris.is_empty() {
                return None;
            }
            let key = format!("{title}|{}", uris.join("|"));
            if !seen.insert(key) {
                return None;
            }
            let mut repack = Map::new();
            repack.insert("id".into(), json!(format!("{source_id}:{title}")));
            repack.insert("title".into(), json!(title));
            repack.insert("uris".into(), Value::from(uris));
            for field in ["fileSize", "uploadDate"] {
                if let Some(value) = download.get(field) {
                    repack.insert(field.into(), value.clone());
                }
            }
            repack.insert("downloadSourceId".into(), Value::String(source_id.clone()));
            repack.insert("downloadSourceName".into(), json!(source_name));
            Some(Value::Object(repack))
        })
        .collect()
}

/// Merge local repacks into the API's list, newest first.
pub fn merge(options: &mut Vec<Value>, local: Vec<Value>) {
    if local.is_empty() {
        return;
    }
    options.extend(local);
    options.sort_by(|a, b| {
        let date = |v: &Value| text(v, "uploadDate").to_string();
        date(b).cmp(&date(a))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_documented_feed() {
        let feed = parse(
            json!({
                "name": "Mine",
                "downloads": [
                    { "title": "Hollow Knight", "uris": ["magnet:?xt=urn:btih:abc"], "fileSize": "1 GB" },
                    { "title": "No links", "uris": [] },
                ],
            }),
            "fallback",
        )
        .unwrap();
        assert_eq!(feed.name, "Mine");
        assert_eq!(feed.downloads.len(), 1);
    }

    #[test]
    fn accepts_a_bare_array() {
        let feed = parse(
            json!([{ "title": "Celeste", "uris": ["magnet:?xt=urn:btih:def"] }]),
            "fallback",
        )
        .unwrap();
        assert_eq!(feed.name, "fallback");
        assert_eq!(feed.downloads.len(), 1);
    }

    #[test]
    fn matches_the_game_title_not_another_game() {
        assert!(title_matches("Hollow Knight", "Hollow.Knight.v1.5.78"));
        assert!(!title_matches("Hollow Knight", "Hollow Knight Silksong"));
        assert!(!title_matches("Hollow Knight", "Celeste"));
    }

    #[test]
    fn matches_real_release_titles() {
        assert!(title_matches(
            "Cyberpunk 2077",
            "Cyberpunk 2077: Ultimate Edition – v2.3 + All DLCs + Bonus Content + REDmod"
        ));
        assert!(title_matches(
            "ELDEN RING",
            "ELDEN RING: Deluxe Edition (v1.10.1 + DLC + Bonus Content + Windows 7 Fix)"
        ));
        assert!(title_matches(
            "Resident Evil 7: Biohazard",
            "Resident Evil 7: Biohazard – Gold Edition – v1.0.0.7 + 16 DLCs/Bonuses"
        ));
        assert!(title_matches(
            "Grand Theft Auto V",
            "Grand Theft Auto V: Premium Edition"
        ));
        assert!(title_matches(
            "Dark Souls III",
            "Dark Souls 3 Deluxe Edition"
        ));
        assert!(title_matches(
            "Sonic the Hedgehog 2",
            "Sonic the Hedgehog 2"
        ));
        assert!(title_matches(
            "The Witcher 3: Wild Hunt",
            "The Witcher 3: Wild Hunt - Complete Edition (GOG/Steam v4.00 + All DLCs + Bonus Content, MULTi17) [FitGirl Repack, Selective Download - from 31.7 GB]"
        ));
        assert!(title_matches(
            "Sekiro™: Shadows Die Twice - GOTY Edition",
            "Sekiro: Shadows Die Twice – Game of the Year Edition – v1.06 + Bonus Content"
        ));
        assert!(!title_matches("Sonic the Hedgehog", "Sonic the Hedgehog 2"));
        assert!(!title_matches("DOOM", "DOOM Eternal"));
        assert!(!title_matches(
            "Blasphemous",
            "Blasphemous 2: Complete Sacrament Edition"
        ));
        assert!(!title_matches("Lies of P", "Lies of P: Overture Bundle"));
        assert!(title_matches("CS2", "CS2"));
        assert!(title_matches("CS2", "CS2 v1.0.0.0"));
        assert!(title_matches("Hollow Knight", "Hollow Knight cs56908"));
    }

    #[test]
    fn parses_yamata_sources() {
        let feed = parse(
            json!({
                "title": "Lolroms-genesis",
                "description": "LolRoms hosted Sega Mega Drive",
                "downloads": [{
                    "title": "007 Shitou - The Duel (Japan) (En)",
                    "uris": ["https://archive.org/download/nointro.md/007.7z"],
                    "uploadDate": "2026-03-12",
                    "console": "genesis"
                }]
            }),
            "fallback",
        )
        .unwrap();
        assert_eq!(feed.name, "Lolroms-genesis");
        assert_eq!(feed.downloads[0]["console"], "genesis");
        assert!(title_matches(
            "007 Shitou - The Duel",
            "007 Shitou - The Duel (Japan) (En)"
        ));
    }

    #[test]
    fn reads_a_yamata_source_index() {
        let urls = source_index(&json!([
            { "title": "Archive.org", "url": "https://example.com/downloads/archive.json" },
            { "title": "LoLRoms", "url": "https://example.com/downloads/lolroms.json" },
        ]))
        .unwrap();
        assert_eq!(urls.len(), 2);
    }

    #[test]
    fn reads_a_hydra_library_response() {
        let urls = source_index(&json!({
            "sources": [
                { "id": 5, "title": "FitGirl", "url": "https://hydralinks.cloud/sources/fitgirl.json" }
            ],
            "totalPages": 1
        }))
        .unwrap();
        assert_eq!(urls, vec!["https://hydralinks.cloud/sources/fitgirl.json"]);
    }

    #[test]
    fn mirrors_hydralinks_feeds() {
        let mirrors = mirror_urls("https://hydralinks.cloud/sources/fitgirl.json");
        assert!(mirrors[0].ends_with("/voip1337/hydralinks-backup/main/fitgirl.json"));
        assert!(mirror_urls("https://example.com/fitgirl.json").is_empty());
    }

    #[test]
    fn parses_custom_sources() {
        let feed = parse(
            json!({
                "name": "Custom",
                "downloads": [{
                    "name": "Celeste",
                    "url": "https://example.com/celeste.zip",
                    "console": "pc"
                }]
            }),
            "fallback",
        )
        .unwrap();
        assert_eq!(feed.name, "Custom");
        assert_eq!(feed.downloads[0]["title"], "Celeste");
        assert_eq!(
            feed.downloads[0]["uris"][0],
            "https://example.com/celeste.zip"
        );
        assert_eq!(feed.downloads[0]["console"], "pc");
    }

    #[test]
    fn flattens_nested_custom_downloads() {
        let feed = parse(
            json!({
                "name": "Nested",
                "games": [{
                    "name": "Celeste",
                    "downloads": [{ "url": "https://example.com/celeste.zip" }]
                }]
            }),
            "fallback",
        )
        .unwrap();
        assert_eq!(feed.downloads.len(), 1);
        assert_eq!(feed.downloads[0]["title"], "Celeste");
    }

    #[test]
    fn imports_json_without_a_url() {
        let dir = std::env::temp_dir().join(format!(
            "helix-import-test-{}-{}",
            std::process::id(),
            crate::library_actions::now_iso().replace(':', "-")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir).unwrap();
        let id = import_json(
            &db,
            "Pasted",
            r#"{"title":"Yamata","downloads":[{"title":"Celeste","uris":["https://example.com/celeste.zip"],"console":"pc"}]}"#,
        )
        .unwrap();
        let source = db.get_in::<Value>(keys::DOWNLOAD_SOURCES, &id).unwrap();
        assert_eq!(source["name"], "Pasted");
        assert_eq!(source["url"], "");
        assert_eq!(source["autoRefresh"], false);
        assert_eq!(source["downloads"][0]["console"], "pc");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fetches_a_feed_over_http() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            let body = r#"{"name":"Local","downloads":[{"title":"Celeste","uris":["magnet:?xt=urn:btih:abc"]}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let feed = fetch(&format!("http://{addr}/source.json")).unwrap();
        assert_eq!(feed.name, "Local");
        assert_eq!(feed.downloads.len(), 1);
    }

    #[test]
    fn indexes_a_page_with_direct_links() {
        let feed = html_feed(
            r#"<html><body>
                <a href="magnet:?xt=urn:btih:abc">Hollow Knight</a>
                <a href="/about">About</a>
                <a href="magnet:?xt=urn:btih:def">Download</a>
            </body></html>"#,
            "https://example.com/games",
        )
        .unwrap();
        assert_eq!(feed.downloads.len(), 1);
        assert_eq!(feed.downloads[0]["title"], "Hollow Knight");
    }

    fn serve_site(routes: Vec<(&'static str, &'static str)>) -> String {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..20 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut request = [0; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let route = routes.iter().find(|(route, _)| *route == path);
                let (status, body) = route
                    .map(|(_, body)| ("200 OK", *body))
                    .unwrap_or(("404 Not Found", ""));
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{addr}/")
    }

    #[test]
    fn profiles_scale_down_for_small_machines() {
        let low = CrawlOptions::for_profile(CrawlProfile::Low);
        let fast = CrawlOptions::for_profile(CrawlProfile::Fast);
        assert_eq!(low.concurrency, 1);
        assert!(low.max_pages < fast.max_pages);
        assert!(!low.ignore_robots);
        assert!(low.with_ignore_robots(true).ignore_robots);
    }

    #[test]
    fn crawl_entries_deduplicate_titles_and_links() {
        let mut entries = CrawlEntries::default();
        entries.push("Celeste".into(), "magnet:?xt=urn:btih:a".into());
        entries.push("Celeste".into(), "magnet:?xt=urn:btih:a".into());
        entries.push("Celeste".into(), "https://pixeldrain.com/u/a".into());
        assert_eq!(entries.list.len(), 1);
        assert_eq!(entries.list[0].1.len(), 2);
    }

    #[test]
    fn finds_an_advertised_feed() {
        assert_eq!(
            feed_link(
                r#"<link rel="alternate" type="application/json" href="/source.json">"#,
                "https://example.com/games",
            )
            .as_deref(),
            Some("https://example.com/source.json")
        );
        assert_eq!(
            feed_link(
                r#"<link rel="helix-source" href="/helix-source.json">"#,
                "https://example.com/games",
            )
            .as_deref(),
            Some("https://example.com/helix-source.json")
        );
        assert_eq!(
            feed_link(
                r#"<a href="downloads.json">Download source</a>"#,
                "https://example.com/games",
            )
            .as_deref(),
            Some("https://example.com/downloads.json")
        );
    }

    #[test]
    fn reads_an_embedded_helix_source() {
        let feed = embedded_feed(
            r#"<script id="helix-source" type="application/json">
                {"name":"Embedded","downloads":[{"title":"Game","uris":["https://example.com/game.zip"]}]}
            </script>"#,
            "https://example.com/games",
        )
        .unwrap();
        assert_eq!(feed.name, "Embedded");
        assert_eq!(feed.downloads.len(), 1);
    }

    #[test]
    fn hoster_labels_use_the_page_title() {
        let feed = html_feed(
            r#"<html><head><title>Game One</title></head><body>
                <h1>Game One</h1>
                <a href="https://pixeldrain.com/u/abc">PIXELDRAIN</a>
                <a href="https://gofile.io/d/abc">GOFILE</a>
            </body></html>"#,
            "https://example.com/game/one",
        )
        .unwrap();
        assert_eq!(feed.downloads.len(), 2);
        assert!(feed.downloads.iter().all(|d| d["title"] == "Game One"));
    }

    #[test]
    fn crawls_a_site_into_one_feed() {
        let base = serve_site(vec![
            (
                "/",
                r#"<html><head><title>My Site</title></head><body>
                    <a href="/game/one">Game One</a>
                    <a href="/game/two">Game Two</a>
                    <a href="/about">About</a>
                </body></html>"#,
            ),
            (
                "/game/one",
                r#"<html><body><h1>Game One</h1>
                    <a href="magnet:?xt=urn:btih:one">Download</a>
                </body></html>"#,
            ),
            (
                "/game/two",
                r#"<html><head><title>Game Two</title></head><body>
                    <a href="https://pixeldrain.com/u/abc">Download</a>
                </body></html>"#,
            ),
        ]);
        let feed = crawl(&base, None, CrawlOptions::for_profile(CrawlProfile::Fast)).unwrap();
        assert_eq!(feed.name, "My Site");
        assert_eq!(feed.downloads.len(), 2);
        let titles: Vec<&str> = feed
            .downloads
            .iter()
            .map(|d| d["title"].as_str().unwrap())
            .collect();
        assert!(titles.contains(&"Game One"));
        assert!(titles.contains(&"Game Two"));
    }

    #[test]
    fn a_listing_page_is_crawled_instead_of_rejected() {
        let base = serve_site(vec![
            (
                "/games/",
                r#"<html><head><title>Games</title></head><body>
                    <a href="/game/one">Game One</a>
                </body></html>"#,
            ),
            (
                "/game/one",
                r#"<html><head><title>Game One</title></head><body>
                    <h1>Game One</h1>
                    <a href="https://pixeldrain.com/u/abc">Download</a>
                </body></html>"#,
            ),
        ]);
        let dir = std::env::temp_dir().join(format!("helix-source-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir).unwrap();
        add_with(
            &db,
            &format!("{base}games/"),
            CrawlOptions::for_profile(CrawlProfile::Fast),
        )
        .unwrap();
        let sources: Vec<Value> = db.values(keys::DOWNLOAD_SOURCES).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["downloads"][0]["title"], "Game One");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn adding_a_site_root_crawls_it_locally() {
        let base = serve_site(vec![
            (
                "/",
                r#"<html><head><title>My Site</title></head><body>
                    <a href="/game/one">Game One</a>
                </body></html>"#,
            ),
            (
                "/game/one",
                r#"<html><head><title>Game One</title></head><body>
                    <h1>Game One</h1>
                    <a href="https://pixeldrain.com/u/abc">Download</a>
                </body></html>"#,
            ),
        ]);
        let dir = std::env::temp_dir().join(format!(
            "helix-source-root-test-{}-{}",
            std::process::id(),
            crate::library_actions::now_iso().replace(':', "-")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir).unwrap();
        assert_eq!(add_source(&db, &base).unwrap(), 1);
        let sources: Vec<Value> = db.values(keys::DOWNLOAD_SOURCES).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["downloads"][0]["title"], "Game One");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn repacks_carry_the_source() {
        let source = json!({
            "id": "local-1",
            "name": "Mine",
            "downloads": [
                { "title": "Hollow Knight", "uris": ["magnet:?xt=urn:btih:abc"], "fileSize": "1 GB" }
            ],
        });
        let repacks = repacks_for_game(&source, "Hollow Knight");
        assert_eq!(repacks.len(), 1);
        assert_eq!(repacks[0]["downloadSourceId"], "local-1");
        assert_eq!(repacks[0]["downloadSourceName"], "Mine");
    }
}
