//! Discord-style profile customization without redistributed assets.
//!
//! The launcher validates imported files and stores a portable manifest. It
//! never bundles Discord Shop files; users import assets they own or install a
//! licensed pack.

use std::fmt;

use serde::{Deserialize, Serialize};

pub const CUSTOMIZATION_VERSION: u32 = 1;
pub const MAX_AVATAR_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_BANNER_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_EFFECT_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_FRAME_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_EFFECT_MS: u64 = 15_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CustomizationKind {
    Avatar,
    Banner,
    Decoration,
    Effect,
    Nameplate,
    Border,
    Widget,
    Theme,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetFormat {
    Png,
    Jpg,
    Webp,
    Gif,
    Apng,
    Webm,
    Mp4,
    Css,
}

impl AssetFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Apng => "apng",
            Self::Webm => "webm",
            Self::Mp4 => "mp4",
            Self::Css => "css",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
            Self::Apng => "image/apng",
            Self::Webm => "video/webm",
            Self::Mp4 => "video/mp4",
            Self::Css => "text/css",
        }
    }

    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpg),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            "apng" => Some(Self::Apng),
            "webm" => Some(Self::Webm),
            "mp4" => Some(Self::Mp4),
            "css" => Some(Self::Css),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetSource {
    User,
    LicensedPack,
    BuiltIn,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomizationAsset {
    pub id: String,
    pub kind: CustomizationKind,
    pub format: AssetFormat,
    pub file_name: String,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub source: AssetSource,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileCustomization {
    pub version: u32,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoration: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nameplate: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<CustomizationAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<CustomizationAsset>,
    pub primary_color: String,
    pub accent_color: String,
}

impl Default for ProfileCustomization {
    fn default() -> Self {
        Self {
            version: CUSTOMIZATION_VERSION,
            updated_at: 0,
            avatar: None,
            banner: None,
            decoration: None,
            effect: None,
            nameplate: None,
            border: None,
            widget: None,
            theme: None,
            primary_color: "#1d2208".into(),
            accent_color: "#729b1b".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomizationError {
    pub code: &'static str,
}

impl CustomizationError {
    fn new(code: &'static str) -> Self {
        Self { code }
    }
}

impl fmt::Display for CustomizationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)
    }
}

impl std::error::Error for CustomizationError {}

pub type Result<T> = std::result::Result<T, CustomizationError>;

fn allowed_formats(kind: CustomizationKind) -> &'static [AssetFormat] {
    use AssetFormat::*;
    match kind {
        CustomizationKind::Avatar => &[Png, Jpg, Webp, Gif],
        CustomizationKind::Banner => &[Png, Jpg, Webp, Gif],
        CustomizationKind::Decoration => &[Png, Webp, Apng],
        CustomizationKind::Effect => &[Apng, Webm],
        CustomizationKind::Nameplate => &[Webm, Mp4, Png],
        CustomizationKind::Border => &[Png, Webp, Css],
        CustomizationKind::Widget => &[Png, Webp, Css],
        CustomizationKind::Theme => &[Css],
    }
}

fn max_bytes(kind: CustomizationKind) -> u64 {
    match kind {
        CustomizationKind::Avatar | CustomizationKind::Decoration => MAX_AVATAR_BYTES,
        CustomizationKind::Banner => MAX_BANNER_BYTES,
        CustomizationKind::Effect | CustomizationKind::Nameplate => MAX_EFFECT_BYTES,
        CustomizationKind::Border | CustomizationKind::Widget | CustomizationKind::Theme => {
            MAX_FRAME_BYTES
        }
    }
}

pub fn safe_file_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > 128
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.chars().any(|ch| ch.is_control())
    {
        return Err(CustomizationError::new("customization_file_name_invalid"));
    }
    Ok(name.to_string())
}

pub fn color(value: &str) -> Result<()> {
    let text = value.trim();
    let valid = text.len() == 7
        && text.starts_with('#')
        && text[1..].chars().all(|ch| ch.is_ascii_hexdigit());
    if valid {
        Ok(())
    } else {
        Err(CustomizationError::new("customization_color_invalid"))
    }
}

pub fn validate_asset(asset: &CustomizationAsset) -> Result<()> {
    if asset.id.trim().is_empty() {
        return Err(CustomizationError::new("customization_asset_id_missing"));
    }
    safe_file_name(&asset.file_name)?;
    if !allowed_formats(asset.kind).contains(&asset.format) {
        return Err(CustomizationError::new("customization_format_not_allowed"));
    }
    if asset.size == 0 || asset.size > max_bytes(asset.kind) {
        return Err(CustomizationError::new("customization_asset_too_large"));
    }
    if asset.width == 0 || asset.height == 0 || asset.width > 8192 || asset.height > 8192 {
        return Err(CustomizationError::new("customization_dimensions_invalid"));
    }
    match asset.kind {
        CustomizationKind::Avatar => {
            if asset.width != asset.height {
                return Err(CustomizationError::new("customization_avatar_not_square"));
            }
        }
        CustomizationKind::Banner => {
            let ratio = asset.width as f64 / asset.height as f64;
            if (ratio - 680.0 / 240.0).abs() > 0.05 {
                return Err(CustomizationError::new("customization_banner_aspect"));
            }
        }
        CustomizationKind::Effect | CustomizationKind::Nameplate => {
            let duration = asset.duration_ms.unwrap_or(0);
            if duration == 0 || duration > MAX_EFFECT_MS {
                return Err(CustomizationError::new("customization_duration_invalid"));
            }
        }
        _ => {}
    }
    Ok(())
}

impl ProfileCustomization {
    pub fn new(updated_at: i64) -> Self {
        Self {
            updated_at,
            ..Self::default()
        }
    }

    pub fn set(&mut self, asset: CustomizationAsset) -> Result<()> {
        validate_asset(&asset)?;
        match asset.kind {
            CustomizationKind::Avatar => self.avatar = Some(asset),
            CustomizationKind::Banner => self.banner = Some(asset),
            CustomizationKind::Decoration => self.decoration = Some(asset),
            CustomizationKind::Effect => self.effect = Some(asset),
            CustomizationKind::Nameplate => self.nameplate = Some(asset),
            CustomizationKind::Border => self.border = Some(asset),
            CustomizationKind::Widget => self.widget = Some(asset),
            CustomizationKind::Theme => self.theme = Some(asset),
        }
        Ok(())
    }

    pub fn assets(&self) -> impl Iterator<Item = &CustomizationAsset> {
        [
            &self.avatar,
            &self.banner,
            &self.decoration,
            &self.effect,
            &self.nameplate,
            &self.border,
            &self.widget,
            &self.theme,
        ]
        .into_iter()
        .flatten()
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != CUSTOMIZATION_VERSION {
            return Err(CustomizationError::new("customization_version_unsupported"));
        }
        color(&self.primary_color)?;
        color(&self.accent_color)?;
        for asset in self.assets() {
            validate_asset(asset)?;
        }
        Ok(())
    }

    pub fn export_json(&self) -> Result<String> {
        self.validate()?;
        serde_json::to_string_pretty(self)
            .map_err(|_| CustomizationError::new("customization_export_failed"))
    }

    pub fn import_json(text: &str) -> Result<Self> {
        let value: Self = serde_json::from_str(text)
            .map_err(|_| CustomizationError::new("customization_import_failed"))?;
        value.validate()?;
        Ok(value)
    }

    /// The files an export must include, with their safe names.
    pub fn file_manifest(&self) -> Vec<(&str, &str)> {
        self.assets()
            .map(|asset| (asset.id.as_str(), asset.file_name.as_str()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(kind: CustomizationKind, format: AssetFormat) -> CustomizationAsset {
        let (width, height, duration) = match kind {
            CustomizationKind::Avatar => (512, 512, None),
            CustomizationKind::Banner => (680, 240, None),
            CustomizationKind::Effect | CustomizationKind::Nameplate => (1024, 512, Some(4_000)),
            _ => (512, 512, None),
        };
        CustomizationAsset {
            id: format!("{kind:?}-1").to_lowercase(),
            kind,
            format,
            file_name: format!("asset.{}", format.extension()),
            size: 1024,
            width,
            height,
            duration_ms: duration,
            source: AssetSource::User,
        }
    }

    #[test]
    fn accepts_a_square_avatar_and_a_680_by_240_banner() {
        assert!(validate_asset(&asset(CustomizationKind::Avatar, AssetFormat::Png)).is_ok());
        assert!(validate_asset(&asset(CustomizationKind::Banner, AssetFormat::Webp)).is_ok());
    }

    #[test]
    fn rejects_avatar_formats_that_are_not_images() {
        let mut bad = asset(CustomizationKind::Avatar, AssetFormat::Png);
        bad.format = AssetFormat::Webm;
        assert_eq!(
            validate_asset(&bad).unwrap_err().code,
            "customization_format_not_allowed"
        );
    }

    #[test]
    fn rejects_non_square_avatars_and_wrong_banners() {
        let mut avatar = asset(CustomizationKind::Avatar, AssetFormat::Png);
        avatar.width = 600;
        assert_eq!(
            validate_asset(&avatar).unwrap_err().code,
            "customization_avatar_not_square"
        );

        let mut banner = asset(CustomizationKind::Banner, AssetFormat::Png);
        banner.height = 100;
        assert_eq!(
            validate_asset(&banner).unwrap_err().code,
            "customization_banner_aspect"
        );
    }

    #[test]
    fn rejects_oversized_effects_and_bad_durations() {
        let mut effect = asset(CustomizationKind::Effect, AssetFormat::Webm);
        effect.duration_ms = Some(MAX_EFFECT_MS + 1);
        assert_eq!(
            validate_asset(&effect).unwrap_err().code,
            "customization_duration_invalid"
        );

        effect.duration_ms = Some(4_000);
        effect.size = MAX_EFFECT_BYTES + 1;
        assert_eq!(
            validate_asset(&effect).unwrap_err().code,
            "customization_asset_too_large"
        );
    }

    #[test]
    fn rejects_unsafe_file_names() {
        for name in ["", "../avatar.png", "a/b.png", "a\\b.png", "bad\nname.png"] {
            assert!(safe_file_name(name).is_err(), "{name}");
        }
        assert_eq!(safe_file_name("avatar.png").unwrap(), "avatar.png");
    }

    #[test]
    fn customization_roundtrips_and_validates_colors() {
        let mut customization = ProfileCustomization::new(42);
        customization
            .set(asset(CustomizationKind::Avatar, AssetFormat::Png))
            .unwrap();
        customization
            .set(asset(CustomizationKind::Effect, AssetFormat::Webm))
            .unwrap();
        let json = customization.export_json().unwrap();
        let imported = ProfileCustomization::import_json(&json).unwrap();
        assert_eq!(customization, imported);
        assert_eq!(customization.file_manifest().len(), 2);

        let mut bad = customization;
        bad.accent_color = "lime".into();
        assert_eq!(
            bad.validate().unwrap_err().code,
            "customization_color_invalid"
        );
    }

    #[test]
    fn import_rejects_unknown_versions() {
        let mut customization = ProfileCustomization::new(1);
        customization.version = 99;
        let json = serde_json::to_string(&customization).unwrap();
        assert_eq!(
            ProfileCustomization::import_json(&json).unwrap_err().code,
            "customization_version_unsupported"
        );
    }
}
