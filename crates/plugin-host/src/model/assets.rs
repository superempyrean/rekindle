//! What a theme brings besides values (theme format 2): a background
//! image, icon and sound packs, and its fonts' files. A backend receives
//! them from [`crate::theme::apply`] as bytes, under the theme's id.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::style::Platform;
use super::style::Support;

/// A file of a theme, shared between the layers that name it.
pub type Asset = Arc<[u8]>;

/// Where a background image sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Under {
    /// Behind the whole window.
    #[default]
    App,
    /// Behind the messages.
    Chat,
}

/// How a background image fills its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Fill,
}

/// A background image as the backend draws it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundImage {
    /// The image file's bytes: PNG, JPEG or WebP.
    #[serde(skip)]
    pub image: Option<Asset>,
    /// Its name in the theme, for logs.
    pub name: String,
    /// A video drawn in place of the image, looped: MP4 (H.264) or `WebM`.
    /// A backend that can't play it draws the image.
    #[serde(skip)]
    pub video: Option<Asset>,
    /// The video's name in the theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_name: Option<String>,
    pub under: Under,
    pub fit: Fit,
    /// Gaussian blur radius in logical pixels.
    pub blur: f32,
    /// How much black is laid over it, 0-1, so text stays readable.
    pub dim: f32,
    /// 0-1.
    pub opacity: f32,
}

impl std::fmt::Debug for BackgroundImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundImage")
            .field("name", &self.name)
            .field("bytes", &self.image.as_ref().map(|i| i.len()))
            .field("video", &self.video_name)
            .field("video_bytes", &self.video.as_ref().map(|v| v.len()))
            .field("under", &self.under)
            .field("fit", &self.fit)
            .field("blur", &self.blur)
            .field("dim", &self.dim)
            .field("opacity", &self.opacity)
            .finish()
    }
}

/// A theme's files, by the client's own names: an icon's (`Settings`), a
/// sound's (`message1`) or an emoji's (`1f525`).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeAssets {
    pub background: Option<BackgroundImage>,
    /// SVG bytes per icon name.
    #[serde(skip)]
    pub icons: BTreeMap<String, Asset>,
    /// Audio bytes (MP3, OGG or WAV) per sound name.
    #[serde(skip)]
    pub sounds: BTreeMap<String, Asset>,
    /// SVG bytes per Unicode emoji, by its name as [`emoji_name`] gives it.
    #[serde(skip)]
    pub emoji: BTreeMap<String, Asset>,
    /// Where the emoji the theme has no file for are fetched from: an
    /// `https` URL with `{codepoints}` where the emoji's name goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji_url: Option<String>,
}

impl ThemeAssets {
    pub fn is_empty(&self) -> bool {
        self.background.is_none()
            && self.icons.is_empty()
            && self.sounds.is_empty()
            && self.emoji.is_empty()
            && self.emoji_url.is_none()
    }
}

/// A Unicode emoji's name as the clients ask for its image: its
/// codepoints in lowercase hex, `-` between them, without `fe0f` unless
/// the sequence joins with `200d` (twemoji's names: `2764` for a red
/// heart, `1f468-200d-1f4bb` for a technologist). Takes the same with
/// `U+` prefixes, upper case, spaces or `_` between, or `fe0f` kept.
/// `None` for anything that isn't a sequence of codepoints.
pub fn emoji_name(name: &str) -> Option<String> {
    let parts: Vec<String> = name
        .split(['-', '_', ' '])
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.trim_start_matches("U+")
                .trim_start_matches("u+")
                .to_ascii_lowercase()
        })
        .collect();
    let valid = |p: &String| {
        (1..=6).contains(&p.len())
            && u32::from_str_radix(p, 16)
                .ok()
                .and_then(char::from_u32)
                .is_some()
    };
    if parts.is_empty() || parts.len() > 16 || !parts.iter().all(valid) {
        return None;
    }
    let parts: Vec<String> = parts
        .into_iter()
        .map(|p| format!("{:x}", u32::from_str_radix(&p, 16).unwrap_or(0)))
        .collect();
    let joined = parts.iter().any(|p| p == "200d");
    let kept: Vec<&str> = parts
        .iter()
        .map(String::as_str)
        .filter(|p| joined || *p != "fe0f")
        .collect();
    (!kept.is_empty()).then(|| kept.join("-"))
}

impl std::fmt::Debug for ThemeAssets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeAssets")
            .field("background", &self.background)
            .field("icons", &self.icons.keys().collect::<Vec<_>>())
            .field("sounds", &self.sounds.keys().collect::<Vec<_>>())
            .field("emoji", &self.emoji.len())
            .field("emoji_url", &self.emoji_url)
            .finish()
    }
}

/// A kind of theme asset, for the support table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    Background,
    Fonts,
    Icons,
    Sounds,
    Emoji,
}

impl AssetKind {
    pub const ALL: [AssetKind; 5] = [
        AssetKind::Background,
        AssetKind::Fonts,
        AssetKind::Icons,
        AssetKind::Sounds,
        AssetKind::Emoji,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AssetKind::Background => "background",
            AssetKind::Fonts => "fonts",
            AssetKind::Icons => "icons",
            AssetKind::Sounds => "sounds",
            AssetKind::Emoji => "emoji",
        }
    }
}

/// What `platform` draws of a theme's assets of `kind`.
pub fn asset_support(platform: Option<Platform>, kind: AssetKind) -> (Support, &'static str) {
    match (platform, kind) {
        (Some(Platform::Desktop | Platform::Android | Platform::Ios), AssetKind::Emoji) => (
            Support::Approximate,
            "The pack's files are drawn; an emoji it has no file for keeps the client's, since its URL isn't fetched yet.",
        ),
        (Some(Platform::Android), AssetKind::Fonts) => (
            Support::Approximate,
            "A font change reaches all text at the next launch; until then, text already shown may keep the old one.",
        ),
        (_, AssetKind::Emoji) => (
            Support::None,
            "The theme's emoji aren't drawn on this device yet.",
        ),
        (Some(Platform::Preview | Platform::Desktop), _)
        | (Some(Platform::Android | Platform::Ios), AssetKind::Icons | AssetKind::Sounds)
        | (Some(Platform::Ios), AssetKind::Fonts) => (Support::Full, ""),
        (Some(Platform::Android | Platform::Ios), AssetKind::Background) => (
            Support::Approximate,
            "The background image is drawn without its blur, and in place of a video.",
        ),
        (_, AssetKind::Background) => (
            Support::None,
            "The background image isn't drawn on this device yet.",
        ),
        (_, AssetKind::Fonts) => (
            Support::None,
            "The theme's fonts aren't used on this device yet.",
        ),
        (_, AssetKind::Icons) => (
            Support::None,
            "The theme's icons aren't drawn on this device yet.",
        ),
        (_, AssetKind::Sounds) => (
            Support::None,
            "The theme's sounds aren't played on this device yet.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_is_named_as_the_clients_ask_for_it() {
        assert_eq!(emoji_name("1f525").as_deref(), Some("1f525"));
        assert_eq!(emoji_name("U+1F525").as_deref(), Some("1f525"));
        // A lone variation selector goes; one in a joined sequence stays.
        assert_eq!(emoji_name("2764-fe0f").as_deref(), Some("2764"));
        assert_eq!(
            emoji_name("1F3F3_FE0F_200D_1F308").as_deref(),
            Some("1f3f3-fe0f-200d-1f308")
        );
        assert_eq!(emoji_name("0023 20e3").as_deref(), Some("23-20e3"));
        for bad in ["", "fire", "1f525.svg", "110000", "d800", "fe0f"] {
            assert_eq!(emoji_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn emoji_are_drawn_from_the_packs_files() {
        for platform in [Platform::Desktop, Platform::Android, Platform::Ios] {
            let (level, why) = asset_support(Some(platform), AssetKind::Emoji);
            assert_eq!(level, Support::Approximate);
            assert!(why.contains("URL"));
        }
        let (level, _) = asset_support(None, AssetKind::Emoji);
        assert_eq!(level, Support::None);
    }
}
