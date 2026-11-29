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
    /// A video drawn in place of the image, looped: MP4 (H.264) or WebM.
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

/// A theme's files, by the client's own names: an icon's (`Settings`) or a
/// sound's (`message1`).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeAssets {
    pub background: Option<BackgroundImage>,
    /// SVG bytes per icon name.
    #[serde(skip)]
    pub icons: BTreeMap<String, Asset>,
    /// Audio bytes (MP3, OGG or WAV) per sound name.
    #[serde(skip)]
    pub sounds: BTreeMap<String, Asset>,
}

impl ThemeAssets {
    pub fn is_empty(&self) -> bool {
        self.background.is_none() && self.icons.is_empty() && self.sounds.is_empty()
    }
}

impl std::fmt::Debug for ThemeAssets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeAssets")
            .field("background", &self.background)
            .field("icons", &self.icons.keys().collect::<Vec<_>>())
            .field("sounds", &self.sounds.keys().collect::<Vec<_>>())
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
}

impl AssetKind {
    pub const ALL: [AssetKind; 4] = [
        AssetKind::Background,
        AssetKind::Fonts,
        AssetKind::Icons,
        AssetKind::Sounds,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AssetKind::Background => "background",
            AssetKind::Fonts => "fonts",
            AssetKind::Icons => "icons",
            AssetKind::Sounds => "sounds",
        }
    }
}

/// What `platform` draws of a theme's assets of `kind`.
pub fn asset_support(platform: Option<Platform>, kind: AssetKind) -> (Support, &'static str) {
    match (platform, kind) {
        (Some(Platform::Preview), _)
        | (Some(Platform::Desktop), _)
        | (Some(Platform::Android | Platform::Ios), AssetKind::Icons)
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
