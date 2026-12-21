//! Direct SteamGridDB API v2 client: default artwork and the artwork picker.
//!
//! No Hydra subscription is involved. A free SteamGridDB API key is read from
//! `STEAMGRIDDB_API_KEY`, else the `steamgriddbApiKey` preference (Settings >
//! Artwork). Without a key the default artwork falls back to the store's own
//! capsule (Steam's CDN for Steam games).

use std::time::Duration;

use hydra_db::{Db, keys};
use serde_json::Value;

pub const API_BASE: &str = "https://www.steamgriddb.com/api/v2";
pub const KEY_ENV: &str = "STEAMGRIDDB_API_KEY";
pub const KEY_PREF: &str = "steamgriddbApiKey";
const TIMEOUT: Duration = Duration::from_secs(10);
const PAGE_LIMIT: usize = 50;
const PORTRAIT_GRID_DIMENSIONS: &str = "600x900,342x482,660x930";

/// One shared blocking client for SteamGridDB requests.
pub fn http_client() -> reqwest::blocking::Client {
    static CLIENT: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .user_agent(concat!("Helix/", env!("CARGO_PKG_VERSION")))
                .timeout(TIMEOUT)
                .build()
                .expect("SteamGridDB HTTP client")
        })
        .clone()
}

/// The user's SteamGridDB API key: the environment first, then the pref.
pub fn api_key(db: &Db) -> Option<String> {
    std::env::var(KEY_ENV)
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
        .or_else(|| {
            db.get::<serde_json::Map<String, Value>>(keys::USER_PREFERENCES)?
                .get(KEY_PREF)?
                .as_str()
                .map(str::trim)
                .filter(|key| !key.is_empty())
                .map(str::to_string)
        })
}

/// The game's title, from its library record or its cached shop assets.
pub fn title(db: &Db, shop: &str, object_id: &str) -> Option<String> {
    let key = keys::game(shop, object_id);
    let text = |value: Option<Value>| {
        value
            .as_ref()
            .and_then(|v| v.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_string)
    };
    text(db.get_in(keys::GAMES, &key)).or_else(|| text(db.get_in(keys::GAME_SHOP_ASSETS, &key)))
}

/// What [`default_assets`] found. Missing kinds keep the store's own art.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefaultAssets {
    pub icon: Option<String>,
    pub logo: Option<String>,
    pub hero: Option<String>,
    /// A portrait grid.
    pub cover: Option<String>,
    /// A landscape grid.
    pub library: Option<String>,
}

impl DefaultAssets {
    pub fn is_empty(&self) -> bool {
        self.icon.is_none()
            && self.logo.is_none()
            && self.hero.is_none()
            && self.cover.is_none()
            && self.library.is_none()
    }
}

/// One SteamGridDB image.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i64,
    pub url: String,
    pub thumb: String,
    pub score: f64,
    pub width: f64,
    pub height: f64,
    pub style: String,
    pub nsfw: bool,
    pub humor: bool,
}

impl Item {
    fn safe(&self) -> bool {
        !self.nsfw
            && !self.humor
            && self
                .url
                .get(..8)
                .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    }

    fn area(&self) -> f64 {
        self.width * self.height
    }
}

/// One page of artwork.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub items: Vec<Item>,
    pub has_more: bool,
}

/// What the client reaches over the network; tests replace it.
pub trait Source {
    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, String>;
}

/// The live SteamGridDB API.
pub struct Live<'a> {
    client: &'a reqwest::blocking::Client,
    key: String,
}

impl<'a> Live<'a> {
    pub fn new(client: &'a reqwest::blocking::Client, key: impl Into<String>) -> Self {
        Live {
            client,
            key: key.into(),
        }
    }
}

impl Source for Live<'_> {
    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, String> {
        let mut url =
            reqwest::Url::parse(&format!("{API_BASE}{path}")).map_err(|e| e.to_string())?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.key)
            .timeout(TIMEOUT)
            .send()
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let body: Value = response.json().unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(format!("SteamGridDB {path}: {status}"));
        }
        if body.get("success").and_then(Value::as_bool) != Some(true) {
            let errors = body
                .get("errors")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            return Err(format!("SteamGridDB {path}: {errors}"));
        }
        Ok(body)
    }
}

/// SteamGridDB's platform name for a shop.
fn platform(shop: &str) -> Option<&'static str> {
    match shop {
        "steam" => Some("steam"),
        "epic" => Some("egs"),
        "origin" | "ea" => Some("origin"),
        "uplay" | "ubisoft" => Some("uplay"),
        "battlenet" | "bnet" => Some("bnet"),
        "nintendo" | "eshop" => Some("eshop"),
        "flashpoint" => Some("flashpoint"),
        _ => None,
    }
}

/// `term` as one URL path segment.
fn encoded(term: &str) -> String {
    let mut url = reqwest::Url::parse("http://q/").expect("static URL");
    if let Ok(mut segments) = url.path_segments_mut() {
        segments.push(term);
    }
    url.path().trim_start_matches('/').to_string()
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The SteamGridDB game id for a shop id, else the best title match.
pub fn game_id(
    source: &dyn Source,
    shop: &str,
    object_id: &str,
    title: &str,
) -> Result<i64, String> {
    if let Some(platform) = platform(shop)
        && let Ok(body) = source.get(&format!("/games/{platform}/{object_id}"), &[])
        && let Some(id) = body.pointer("/data/id").and_then(Value::as_i64)
    {
        return Ok(id);
    }
    let title = title.trim();
    if title.is_empty() {
        return Err("SteamGridDB: the game has no title".into());
    }
    let body = source.get(&format!("/search/autocomplete/{}", encoded(title)), &[])?;
    let games = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or("SteamGridDB: no search results")?;
    let id = |game: &Value| game.get("id").and_then(Value::as_i64);
    games
        .iter()
        .find(|game| {
            game.get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| same_name(name, title))
        })
        .and_then(id)
        .or_else(|| games.first().and_then(id))
        .ok_or_else(|| format!("SteamGridDB: no game matches {title}"))
}

fn number(item: &Value, key: &str) -> f64 {
    item.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn flag(item: &Value, key: &str) -> bool {
    match item.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(value)) => !value.is_empty(),
        Some(_) => true,
    }
}

fn parse_items(body: &Value) -> Vec<Item> {
    body.get("data")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_i64()?;
                    let url = item.get("url")?.as_str()?.to_string();
                    let thumb = item
                        .get("thumb")
                        .and_then(Value::as_str)
                        .unwrap_or(&url)
                        .to_string();
                    Some(Item {
                        id,
                        url,
                        thumb,
                        score: number(item, "score"),
                        width: number(item, "width"),
                        height: number(item, "height"),
                        style: item
                            .get("style")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        nsfw: flag(item, "nsfw"),
                        humor: flag(item, "humor"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn query(asset_type: &str, page: usize, dimensions: Option<&str>) -> Vec<(&'static str, String)> {
    let mut query = vec![
        ("nsfw", "false".to_string()),
        ("humor", "false".to_string()),
        ("types", "static".to_string()),
        ("limit", PAGE_LIMIT.to_string()),
        ("page", page.to_string()),
    ];
    let mimes = match asset_type {
        "grid" | "hero" => "image/png,image/jpeg,image/webp",
        "logo" => "image/png,image/webp",
        _ => "image/png,image/vnd.microsoft.icon",
    };
    query.push(("mimes", mimes.to_string()));
    if let Some(dimensions) = dimensions {
        query.push(("dimensions", dimensions.to_string()));
    }
    query
}

/// The API's collection for an asset type.
fn collection(asset_type: &str) -> &'static str {
    match asset_type {
        "grid" => "grids",
        "hero" => "heroes",
        "logo" => "logos",
        _ => "icons",
    }
}

/// One page of the artwork picker. A grid page asks for the portrait sizes
/// the app draws; the default artwork asks for both orientations.
pub fn fetch_page(
    source: &dyn Source,
    game_id: i64,
    asset_type: &str,
    page: usize,
    portrait_grids: bool,
) -> Result<Page, String> {
    let dimensions = (asset_type == "grid" && portrait_grids).then_some(PORTRAIT_GRID_DIMENSIONS);
    let body = source.get(
        &format!("/{}/game/{game_id}", collection(asset_type)),
        &query(asset_type, page, dimensions),
    )?;
    let items = parse_items(&body);
    let total = body.get("total").and_then(Value::as_u64);
    let has_more = total.map_or(items.len() == PAGE_LIMIT, |total| {
        (page as u64 + 1) * PAGE_LIMIT as u64 <= total
    });
    Ok(Page { items, has_more })
}

fn best(items: &[Item], orientation: Option<bool>) -> Option<&Item> {
    let rank = |item: &Item| match orientation {
        None => 0,
        Some(_) if item.width <= 0.0 || item.height <= 0.0 => 1,
        Some(portrait) if (item.height > item.width) == portrait => 0,
        Some(_) => 2,
    };
    let mut candidates: Vec<&Item> = items.iter().filter(|item| item.safe()).collect();
    candidates.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.area().total_cmp(&b.area()))
    });
    candidates.first().copied()
}

/// The best icon: highest score, then the smallest. An ICO reports 0x0 and
/// is drawn from its bounded PNG thumbnail.
fn best_icon(items: &[Item]) -> Option<&Item> {
    let mut candidates: Vec<&Item> = items.iter().filter(|item| item.safe()).collect();
    candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.area().total_cmp(&b.area()))
    });
    candidates.first().copied()
}

fn icon_url(item: &Item) -> String {
    if (item.width <= 0.0 || item.height <= 0.0) && !item.thumb.is_empty() {
        item.thumb.clone()
    } else {
        item.url.clone()
    }
}

/// The default artwork for a game: the best SteamGridDB result per kind,
/// with Steam's own capsule left in place for anything SteamGridDB lacks.
/// Blocking; call it on a worker.
pub fn default_assets(
    db: &Db,
    client: &reqwest::blocking::Client,
    shop: &str,
    object_id: &str,
    title: &str,
) -> Option<DefaultAssets> {
    let key = api_key(db)?;
    let source = Live::new(client, key);
    let game_id = game_id(&source, shop, object_id, title).ok()?;
    let mut assets = DefaultAssets::default();
    if let Ok(page) = fetch_page(&source, game_id, "grid", 0, false) {
        assets.cover = best(&page.items, Some(true)).map(|item| item.url.clone());
        assets.library = best(&page.items, Some(false)).map(|item| item.url.clone());
    }
    if let Ok(page) = fetch_page(&source, game_id, "hero", 0, false) {
        assets.hero = best(&page.items, None).map(|item| item.url.clone());
    }
    if let Ok(page) = fetch_page(&source, game_id, "logo", 0, false) {
        assets.logo = best(&page.items, None).map(|item| item.url.clone());
    }
    if let Ok(page) = fetch_page(&source, game_id, "icon", 0, false) {
        assets.icon = best_icon(&page.items).map(icon_url);
    }
    (!assets.is_empty()).then_some(assets)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;

    struct Fake {
        answers: HashMap<String, Value>,
    }

    impl Fake {
        fn new(answers: Vec<(&str, Value)>) -> Self {
            Fake {
                answers: answers
                    .into_iter()
                    .map(|(path, body)| (path.to_string(), body))
                    .collect(),
            }
        }
    }

    impl Source for Fake {
        fn get(&self, path: &str, _query: &[(&str, String)]) -> Result<Value, String> {
            self.answers
                .get(path)
                .cloned()
                .ok_or_else(|| format!("no answer for {path}"))
        }
    }

    fn grid(id: i64, score: i64, width: i64, height: i64, style: &str) -> Value {
        json!({
            "id": id,
            "score": score,
            "width": width,
            "height": height,
            "style": style,
            "url": format!("https://cdn2.steamgriddb.com/grid/{id}.png"),
            "thumb": format!("https://cdn2.steamgriddb.com/thumb/{id}.png"),
        })
    }

    #[test]
    fn the_best_portrait_grid_wins() {
        let items = [
            grid(1, 9, 920, 430, "no_logo"),
            grid(2, 3, 600, 900, "no_logo"),
            grid(3, 8, 600, 900, "alternate"),
        ];
        let parsed: Vec<Item> = items
            .iter()
            .flat_map(|item| parse_items(&json!({ "data": [item] })))
            .collect();
        assert_eq!(
            best(&parsed, Some(true)).map(|item| item.id),
            Some(3),
            "the highest score among portrait grids"
        );
        assert_eq!(
            best(&parsed, Some(false)).map(|item| item.id),
            Some(1),
            "the landscape grid for the library image"
        );
    }

    #[test]
    fn unsafe_items_are_skipped() {
        let items = parse_items(&json!({
            "data": [
                { "id": 1, "score": 99, "width": 600, "height": 900, "url": "https://x/1.png", "nsfw": true },
                { "id": 2, "score": 98, "width": 600, "height": 900, "url": "http://x/2.png" },
                { "id": 3, "score": 1, "width": 600, "height": 900, "url": "https://x/3.png" }
            ]
        }));
        assert_eq!(best(&items, Some(true)).map(|item| item.id), Some(3));
    }

    #[test]
    fn a_platform_id_avoids_the_title_search() {
        let source = Fake::new(vec![(
            "/games/steam/220",
            json!({ "success": true, "data": { "id": 42, "name": "Half-Life 2" } }),
        )]);
        assert_eq!(game_id(&source, "steam", "220", "Half-Life 2"), Ok(42));
    }

    #[test]
    fn the_title_search_prefers_an_exact_name() {
        let source = Fake::new(vec![(
            "/search/autocomplete/Half-Life%202",
            json!({
                "success": true,
                "data": [
                    { "id": 7, "name": "Half-Life 2: Episode One" },
                    { "id": 42, "name": "Half-Life 2" }
                ]
            }),
        )]);
        assert_eq!(game_id(&source, "gog", "x", "Half-Life 2"), Ok(42));
    }

    #[test]
    fn pages_carry_their_total() {
        let source = Fake::new(vec![(
            "/icons/game/42",
            json!({
                "success": true,
                "total": 120,
                "data": [
                    { "id": 1, "score": 1, "width": 64, "height": 64, "url": "https://x/1.png" }
                ]
            }),
        )]);
        let page = fetch_page(&source, 42, "icon", 0, false).expect("page");
        assert_eq!(page.items.len(), 1);
        assert!(page.has_more);
    }
}
