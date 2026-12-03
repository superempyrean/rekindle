//! Themes without code: a `.theme.json` file.
//!
//! Most themes are a table of `token -> value`, and compiling a plugin to
//! hold one is all overhead: a toolchain to install and a component to build
//! and audit, for what is data. A theme file is that table:
//!
//! ```json
//! {
//!   "rekindle-theme": 1,
//!   "id": "dev.you.midnight",
//!   "name": "Midnight",
//!   "version": "1.0.0",
//!   "tokens": { "background-base-low": "#0b0d12", "radius-md": 6, "density": "compact" },
//!   "tint": { "color": "#6d8cff", "amount": 0.06 },
//!   "surfaces": { "nitro-upsell": { "hidden": true } },
//!   "variants": [
//!     { "name": "midnight" },
//!     { "name": "abyss", "label": "Abyss (pure black)", "tokens": { "background-base-low": "#000000" } }
//!   ],
//!   "default-variant": "midnight"
//! }
//! ```
//!
//! - `tokens`: canonical token names or their aliases ([`crate::tokens`]).
//!   A color is `"#rrggbb"` or `"#rrggbbaa"`, a length a number of logical
//!   pixels, a font a family name the client ships, a choice one of the
//!   token's keywords.
//! - `tint`: one color mixed into every surface token (`amount`, 0-1) and
//!   optionally text (`text-amount`).
//! - `surfaces`: named layout surfaces ([`SURFACES`]) to hide or restyle
//!   (`hidden`, `opacity` 0-1, `radius` 0-32, `background`).
//! - `styles` (format 2): rules on named surfaces, each `select`ing a
//!   surface or `surface:state` and setting `background` (a colour or
//!   `{"linear": degrees, "stops": [from, to]}`), `border` (`{"width": n,
//!   "color": c}`), `radius`, `shadow` (`[x, y, blur, spread, color]`),
//!   `opacity` or `hidden`, with an optional `fallback` drawn where the
//!   platform can't draw a property in full ([`crate::model::style`]).
//! - `variants`: optional alternatives layered over the top-level values;
//!   the user picks one on the theme's settings page (a generated `variant`
//!   select), defaulting to `default-variant` or the first.
//! - `description`, `authors`, `updates` mean what they do in a plugin
//!   manifest.
//!
//! A bad value is an error; a token or surface this host doesn't know is a
//! warning (it's skipped), so a theme written for a newer client still loads.
//!
//! The host applies a theme through the same operations a theme plugin calls
//! (`set`, `set-tint`, `set-surface`), under the theme's id, so it layers,
//! resets and unloads like one. A theme holds only the `theming` capability.
//! [`crate::manifest::extract`] reads a theme file as its manifest, so
//! installing, the review screen, signing, trust, updates, the blocklist and
//! the settings page treat it like any plugin, and
//! [`crate::runtime::Runtime::load`] applies it instead of instantiating a
//! component.
//!
//! Whether a file is a theme is decided by its bytes (a component starts with
//! `\0asm`, a theme file with `{`), never by what a manifest says: a
//! component can't claim to be a theme.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::backend::ClientBackend;
use crate::capability::Capability;
use crate::manifest::{self, Manifest, UpdateSource};
use crate::model::assets::{
    Asset, AssetKind, BackgroundImage, Fit, ThemeAssets, Under, asset_support,
};
use crate::model::effects::{self, Effect};
use crate::model::style::{self, Mode, StyleRule, Support};
use crate::model::window::{self, Window};
use crate::model::{Color, SURFACES, SurfaceStyle, ThemeValue, Tint, UiError, UiOp};
use crate::settings::{self, SettingSpec};
use crate::tokens::{self, ThemeError, TokenInfo, TokenKind};

/// The newest `rekindle-theme` format this host reads. It reads format 1
/// too.
pub const FORMAT: u32 = 2;
/// Top-level keys of format 2 that later versions of rekindle draw. A theme
/// that sets one loads with a warning.
const LATER: &[&str] = &["requires", "platform"];
/// The quick theme's id: the CSS the user writes on rekindle's Themes page,
/// shown over every other theme.
pub const QUICK_ID: &str = "local.quick-theme";
/// Its file in the home's `themes` folder.
pub const QUICK_FILE: &str = "quick.theme.css";

/// The quick theme's CSS as a theme file: its rules and custom properties
/// under a header of its own. `None` when it's empty.
pub fn quick_theme(css: &str) -> Option<Vec<u8>> {
    if css.trim().is_empty() {
        return None;
    }
    Some(
        format!(
            "/* @id {QUICK_ID}
   @name Quick theme
   @version 1.0.0
   @description Written on rekindle's Themes page. */
{css}"
        )
        .into_bytes(),
    )
}

/// Whether `name` is a theme file's name: `*.theme.json` or `*.theme.css`.
pub fn is_theme_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".theme.json") || name.ends_with(".theme.css")
}

/// What an installed theme is called (`plugins/<id>/theme.json`).
pub const FILE_NAME: &str = "theme.json";
/// Max size of a theme file, its assets included.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Max size of a layer `theming.set-layer` takes.
pub const MAX_LAYER_BYTES: usize = 256 * 1024;
/// Max size of one asset.
pub const MAX_ASSET_BYTES: usize = 8 * 1024 * 1024;
/// Max tokens in one layer (the top level, or one variant).
pub const MAX_TOKENS: usize = 512;
/// Max variants.
pub const MAX_VARIANTS: usize = 16;
/// The generated setting that picks a variant.
pub const VARIANT_SETTING: &str = "variant";

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Whether `bytes` are a theme file, JSON or CSS (rather than a component).
pub fn is_theme(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
        || crate::theme_css::is_css(bytes)
        || crate::theme_import::is_discord_theme(bytes)
}

/// Whether `name` is a token rekindle knows, or an alias of one.
pub(crate) fn is_token(name: &str) -> bool {
    catalog().contains_key(tokens::canonical(name))
}

/// Values a theme sets, at one level (the top level or a variant).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layer {
    /// Canonical token name -> value.
    pub tokens: BTreeMap<String, ThemeValue>,
    /// A colour for a token this host has no mapping for, by the exact name
    /// the theme gave. The client draws its own token of that name with the
    /// colour; a client without the token ignores it. This passes a
    /// Discord token an imported theme names (`control-connect-background`,
    /// a `badge-*`) straight through instead of dropping it.
    pub client_tokens: BTreeMap<String, Color>,
    pub tint: Option<Tint>,
    pub surfaces: BTreeMap<String, SurfaceStyle>,
    /// In order: a later rule for the same selector wins.
    pub styles: Vec<StyleRule>,
    /// Tokens and styles for the client's dark or light themes only, over
    /// the rest. Empty in a mode's own layer.
    pub modes: BTreeMap<Mode, Layer>,
    /// Font families bundled with the theme: each one's files, by asset
    /// path. Which family each role uses is a font token.
    pub fonts: BTreeMap<String, Vec<String>>,
    /// The background image. `Some(None)` takes one a lower layer set out.
    pub background: Option<Option<Background>>,
    /// The client's icon names, each to an SVG asset.
    pub icons: BTreeMap<String, String>,
    /// The client's sound names, each to an audio asset.
    pub sounds: BTreeMap<String, String>,
    /// Unicode emoji, by [`crate::model::assets::emoji_name`], each to an
    /// SVG asset.
    pub emoji: BTreeMap<String, String>,
    /// Where an emoji without a file is fetched from: an `https` URL with
    /// `{codepoints}` or `{codepoints_noto}`.
    pub emoji_url: Option<String>,
    /// Values for a guild, a channel or one of the client's modes, over
    /// the rest while it is shown.
    pub when: Vec<When>,
    /// The theme's files, by path.
    pub assets: Arc<BTreeMap<String, Asset>>,
    /// Every corner radius the client draws, times this (0-2.5).
    pub radius_scale: Option<f32>,
    /// Full-window effects drawn over the client's frame. `Some` replaces a
    /// lower layer's list, so a variant clears it with `[]`.
    pub effects: Option<Vec<Effect>>,
    /// The desktop window's OS backdrop.
    pub window: Option<Window>,
}

/// A theme's background image, as the theme names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    /// An asset path.
    pub image: String,
    /// An asset path: a video drawn in place of the image where the
    /// platform plays one.
    pub video: Option<String>,
    pub under: Under,
    pub fit: Fit,
    pub blur: f32,
    pub dim: f32,
    pub opacity: f32,
}

/// A layer shown while every condition it names holds.
#[derive(Debug, Clone, PartialEq)]
pub struct When {
    pub mode: Option<Mode>,
    pub guild: Option<u64>,
    pub channel: Option<u64>,
    pub layer: Layer,
}

/// What the client shows, for the `when` conditions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shown {
    pub mode: Option<Mode>,
    pub guild: Option<u64>,
    pub channel: Option<u64>,
}

impl When {
    fn holds(&self, shown: Shown) -> bool {
        self.mode
            .is_none_or(|m| Some(m) == shown.mode.or(Some(Mode::Dark)))
            && self.guild.is_none_or(|g| Some(g) == shown.guild)
            && self.channel.is_none_or(|c| Some(c) == shown.channel)
    }
}

impl Layer {
    /// `self` with `over` on top: its tokens and surfaces win, its tint
    /// replaces this one's, and its style rules come after this one's.
    pub fn with(&self, over: &Layer) -> Layer {
        let mut out = self.clone();
        out.tokens
            .extend(over.tokens.iter().map(|(k, v)| (k.clone(), v.clone())));
        out.client_tokens
            .extend(over.client_tokens.iter().map(|(k, v)| (k.clone(), *v)));
        if over.tint.is_some() {
            out.tint = over.tint;
        }
        out.surfaces
            .extend(over.surfaces.iter().map(|(k, v)| (k.clone(), *v)));
        out.styles.extend(over.styles.iter().cloned());
        for (mode, l) in &over.modes {
            let merged = match out.modes.get(mode) {
                Some(mine) => mine.with(l),
                None => l.clone(),
            };
            out.modes.insert(*mode, merged);
        }
        out.fonts
            .extend(over.fonts.iter().map(|(k, v)| (k.clone(), v.clone())));
        if over.background.is_some() {
            out.background.clone_from(&over.background);
        }
        out.icons
            .extend(over.icons.iter().map(|(k, v)| (k.clone(), v.clone())));
        out.sounds
            .extend(over.sounds.iter().map(|(k, v)| (k.clone(), v.clone())));
        out.emoji
            .extend(over.emoji.iter().map(|(k, v)| (k.clone(), v.clone())));
        if over.emoji_url.is_some() {
            out.emoji_url.clone_from(&over.emoji_url);
        }
        out.when.extend(over.when.iter().cloned());
        if over.radius_scale.is_some() {
            out.radius_scale = over.radius_scale;
        }
        if over.effects.is_some() {
            out.effects.clone_from(&over.effects);
        }
        if over.window.is_some() {
            out.window = over.window;
        }
        if !over.assets.is_empty() {
            out.assets = over.assets.clone();
        }
        out
    }

    /// What shows while the client shows `shown`: the mode's values, then
    /// each `when` layer whose conditions hold, in order.
    pub fn for_shown(&self, shown: Shown) -> Layer {
        let mode = shown.mode.unwrap_or(Mode::Dark);
        let mut out = self.for_mode(mode);
        out.when.clear();
        for w in self.when.iter().filter(|w| w.holds(shown)) {
            let mut l = w.layer.for_mode(mode);
            l.when.clear();
            out = out.with(&l);
        }
        out
    }

    /// The assets the layer shows, as bytes, for the backend.
    pub fn theme_assets(&self) -> ThemeAssets {
        let get = |path: &String| self.assets.get(path).cloned();
        ThemeAssets {
            background: self.background.clone().flatten().map(|b| BackgroundImage {
                image: get(&b.image),
                name: b.image,
                video: b.video.as_ref().and_then(get),
                video_name: b.video,
                under: b.under,
                fit: b.fit,
                blur: b.blur,
                dim: b.dim,
                opacity: b.opacity,
            }),
            icons: self
                .icons
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), get(v)?)))
                .collect(),
            sounds: self
                .sounds
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), get(v)?)))
                .collect(),
            emoji: self
                .emoji
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), get(v)?)))
                .collect(),
            emoji_url: self.emoji_url.clone(),
        }
    }

    /// What shows while the client shows a theme of `mode`: the mode's
    /// tokens and styles over the rest.
    pub fn for_mode(&self, mode: Mode) -> Layer {
        let mut out = self.clone();
        out.modes.clear();
        match self.modes.get(&mode) {
            Some(m) => out.with(m),
            None => out,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    /// Shown on the settings page.
    pub label: String,
    pub layer: Layer,
}

/// A checked theme file.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
    pub updates: Option<UpdateSource>,
    /// Always applied.
    pub base: Layer,
    /// Alternatives over `base`; the user picks one.
    pub variants: Vec<Variant>,
    /// Index into `variants` (0 when there are none).
    pub default_variant: usize,
    /// What doesn't stop it loading but is probably a mistake: a token or
    /// surface rekindle has no name for (it's skipped).
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawTheme {
    #[serde(rename = "rekindle-theme")]
    format: u32,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    variants: Vec<RawVariant>,
    #[serde(default)]
    default_variant: Option<String>,
    #[serde(default)]
    updates: Option<UpdateSource>,
    /// The theme's files, base64, by path.
    #[serde(default)]
    assets: BTreeMap<String, String>,
    #[serde(flatten)]
    values: RawValues,
    /// Anything else: format 2's keys for later versions ([`LATER`]), or a
    /// mistake.
    #[serde(flatten)]
    later: BTreeMap<String, Json>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawVariant {
    name: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(flatten)]
    values: RawValues,
    #[serde(flatten)]
    later: BTreeMap<String, Json>,
}

/// The values a theme, a variant, a mode or a plugin's layer sets.
#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
struct RawValues {
    #[serde(default)]
    tokens: BTreeMap<String, Json>,
    #[serde(default)]
    palette: Option<RawPalette>,
    #[serde(default)]
    tint: Option<RawTint>,
    #[serde(default)]
    surfaces: BTreeMap<String, RawSurface>,
    #[serde(default)]
    styles: Option<Json>,
    /// Values for the client's dark themes only.
    #[serde(default)]
    dark: Option<Box<RawValues>>,
    /// Values for the client's light theme only.
    #[serde(default)]
    light: Option<Box<RawValues>>,
    /// Families and their files, and `roles`: font token -> family.
    #[serde(default)]
    fonts: Option<BTreeMap<String, Json>>,
    /// `null` takes a lower layer's out, `None` leaves it; the three cases
    /// are distinct.
    #[serde(default, deserialize_with = "some_or_null")]
    #[expect(clippy::option_option, reason = "absent, null and set are distinct")]
    background: Option<Option<RawBackground>>,
    #[serde(default)]
    icons: BTreeMap<String, String>,
    #[serde(default)]
    sounds: BTreeMap<String, String>,
    #[serde(default)]
    emoji: Option<RawEmoji>,
    #[serde(default)]
    when: Vec<RawWhen>,
    #[serde(default)]
    radius_scale: Option<f32>,
    #[serde(default)]
    effects: Option<Json>,
    #[serde(default)]
    window: Option<Json>,
}

/// A present key as `Some`, `null` included.
#[expect(clippy::option_option, reason = "absent, null and set are distinct")]
fn some_or_null<'de, D, T>(d: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawBackground {
    image: String,
    #[serde(default)]
    under: Under,
    #[serde(default)]
    fit: Fit,
    #[serde(default)]
    blur: f32,
    #[serde(default)]
    dim: f32,
    #[serde(default = "one")]
    opacity: f32,
    /// A video drawn in place of the image, which is its still where the
    /// platform plays no video.
    #[serde(default)]
    video: Option<String>,
}

fn one() -> f32 {
    1.0
}

/// An emoji pack: files by emoji name, and a URL for the rest.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawEmoji {
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawWhen {
    #[serde(default)]
    client_theme: Option<Mode>,
    #[serde(default)]
    guild: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(flatten)]
    values: RawValues,
    #[serde(flatten)]
    later: BTreeMap<String, Json>,
}

/// What `theming.set-layer` takes: a theme's values without its header.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawLayer {
    #[serde(flatten)]
    values: RawValues,
    #[serde(flatten)]
    later: BTreeMap<String, Json>,
}

/// Eight colours that set every surface, accent and text token
/// ([`palette_tokens`]).
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) struct RawPalette {
    #[serde(default)]
    tertiary: Option<String>,
    #[serde(default)]
    secondary: Option<String>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    elevated: Option<String>,
    #[serde(default)]
    accent: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    muted: Option<String>,
    #[serde(default)]
    border: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawTint {
    color: String,
    #[serde(default)]
    amount: f32,
    #[serde(default)]
    text_amount: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawSurface {
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    opacity: Option<f32>,
    #[serde(default)]
    radius: Option<f32>,
    #[serde(default)]
    background: Option<String>,
}

/// Read and check a theme file.
pub fn parse(bytes: &[u8]) -> Result<Theme> {
    if bytes.len() > MAX_BYTES {
        bail!(
            "theme file is {} bytes; the limit is {MAX_BYTES}",
            bytes.len()
        );
    }
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    // A Discord theme's notes are its warnings.
    let (v, imported) = if let Some(i) = crate::theme_import::as_theme(bytes) {
        i?
    } else if crate::theme_css::is_css(bytes) {
        let text = std::str::from_utf8(bytes).context("a CSS theme is UTF-8")?;
        let json = crate::theme_css::compile(text).context("invalid CSS theme")?;
        (json, Vec::new())
    } else {
        let json = serde_json::from_slice(bytes).context("theme file is not valid JSON")?;
        (json, Vec::new())
    };
    match v.get("rekindle-theme") {
        None => bail!("not a rekindle theme: it has no `\"rekindle-theme\": {FORMAT}`"),
        Some(Json::Number(n))
            if n.as_u64()
                .is_some_and(|f| (1..=u64::from(FORMAT)).contains(&f)) => {}
        Some(other) => {
            bail!("unsupported theme format {other} (this rekindle reads 1 to {FORMAT})")
        }
    }
    let raw: RawTheme = serde_json::from_value(v).context("invalid theme file")?;
    let v2 = raw.format >= 2;

    let catalog = catalog();
    let mut warnings = imported;
    later_keys("", &raw.later, v2, &mut warnings)?;
    let assets = Arc::new(decode_assets(&raw.assets, v2)?);
    let cx = Cx {
        v2,
        catalog: &catalog,
        assets: Some(&assets),
    };
    let mut base = values("", &raw.values, &cx, true, &mut warnings)?;
    base.assets = assets.clone();

    if raw.variants.len() > MAX_VARIANTS {
        bail!(
            "{} variants; the limit is {MAX_VARIANTS}",
            raw.variants.len()
        );
    }
    let mut variants: Vec<Variant> = Vec::with_capacity(raw.variants.len());
    for v in &raw.variants {
        check_variant_name(&v.name)?;
        if variants.iter().any(|seen| seen.name == v.name) {
            bail!("two variants are called `{}`", v.name);
        }
        let label = v.label.clone().unwrap_or_else(|| v.name.clone());
        if label.trim().is_empty()
            || label.chars().count() > 64
            || label.chars().any(char::is_control)
        {
            bail!(
                "variant `{}`: `label` must be 1-64 printable characters",
                v.name
            );
        }
        if variants.iter().any(|seen| seen.label == label) {
            bail!("two variants are labelled `{label}`");
        }
        let at = format!("variants[{}].", v.name);
        later_keys(&at, &v.later, v2, &mut warnings)?;
        let mut layer = values(&at, &v.values, &cx, true, &mut warnings)?;
        layer.assets = assets.clone();
        variants.push(Variant {
            name: v.name.clone(),
            label,
            layer,
        });
    }
    let default_variant = match &raw.default_variant {
        None => 0,
        Some(_) if variants.is_empty() => {
            bail!("`default-variant` is set but there are no `variants`")
        }
        Some(name) => variants
            .iter()
            .position(|v| &v.name == name)
            .with_context(|| {
                format!("`default-variant` is `{name}`, which isn't one of the variants")
            })?,
    };

    let theme = Theme {
        id: raw.id,
        name: raw.name,
        version: raw.version,
        description: raw.description,
        authors: raw.authors,
        updates: raw.updates,
        base,
        variants,
        default_variant,
        warnings,
    };
    theme.manifest().validate()?;
    Ok(theme)
}

/// Read the values `theming.set-layer` takes: `tokens`, `tint`, `surfaces`
/// and `styles`, as in a theme file. Returns the layer and its warnings.
pub fn parse_layer(json: &str) -> Result<(Layer, Vec<String>)> {
    if json.len() > MAX_LAYER_BYTES {
        bail!(
            "the layer is {} bytes; the limit is {MAX_LAYER_BYTES}",
            json.len()
        );
    }
    let raw: RawLayer = serde_json::from_str(json).context("invalid layer")?;
    let mut warnings = Vec::new();
    if let Some(key) = raw.later.keys().next() {
        bail!("invalid layer: unknown field `{key}`");
    }
    let catalog = catalog();
    let cx = Cx {
        v2: true,
        catalog: &catalog,
        assets: None,
    };
    let out = values("", &raw.values, &cx, true, &mut warnings)?;
    Ok((out, warnings))
}

/// What reading a theme's values needs besides them.
struct Cx<'a> {
    v2: bool,
    catalog: &'a BTreeMap<String, TokenInfo>,
    /// The theme's files. A plugin's layer has none.
    assets: Option<&'a BTreeMap<String, Asset>>,
}

impl Cx<'_> {
    fn asset(&self, at: &str, path: &str) -> Result<String> {
        match self.assets {
            None => bail!("{at}: a layer has no files; a plugin registers its own"),
            Some(a) if a.contains_key(path) => Ok(path.to_string()),
            Some(_) => bail!("{at}: the theme has no file `{path}` in its `assets`"),
        }
    }
}

fn decode_assets(raw: &BTreeMap<String, String>, v2: bool) -> Result<BTreeMap<String, Asset>> {
    use base64::Engine as _;
    if !raw.is_empty() && !v2 {
        bail!("assets: write `\"rekindle-theme\": 2` to use it");
    }
    raw.iter()
        .map(|(path, b64)| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .with_context(|| format!("assets.{path} isn't base64"))?;
            if bytes.len() > MAX_ASSET_BYTES {
                bail!(
                    "assets.{path} is {} bytes; the limit is {MAX_ASSET_BYTES}",
                    bytes.len()
                );
            }
            Ok((path.clone(), Arc::from(bytes)))
        })
        .collect()
}

/// A theme file with each file it names, read from beside it by `read`,
/// put into its `assets`. For a theme the user keeps as a folder.
pub fn with_files(bytes: &[u8], read: impl Fn(&str) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    use base64::Engine as _;
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    let mut v: Json = if crate::theme_css::is_css(bytes) {
        crate::theme_css::compile(std::str::from_utf8(bytes)?)?
    } else {
        serde_json::from_slice(bytes)?
    };
    let mut paths = BTreeSet::new();
    collect_paths(&v, &mut paths);
    let assets = v
        .as_object_mut()
        .context("a theme file is an object")?
        .entry("assets")
        .or_insert_with(|| Json::Object(serde_json::Map::new()));
    if let Some(map) = assets.as_object_mut() {
        for p in paths {
            if map.contains_key(&p) {
                continue;
            }
            if let Some(b) = read(&p) {
                map.insert(
                    p,
                    Json::String(base64::engine::general_purpose::STANDARD.encode(b)),
                );
            }
        }
    }
    Ok(serde_json::to_vec(&v)?)
}

/// The asset paths a theme's values name: font files, the background
/// image, icons and sounds, at any level.
fn collect_paths(v: &Json, out: &mut BTreeSet<String>) {
    let Some(o) = v.as_object() else { return };
    if let Some(Json::Object(fonts)) = o.get("fonts") {
        for (k, files) in fonts {
            if k == "roles" {
                continue;
            }
            for f in files.as_array().into_iter().flatten() {
                if let Some(f) = f.as_str() {
                    out.insert(f.to_string());
                }
            }
        }
    }
    for key in ["image", "video"] {
        if let Some(path) = o
            .get("background")
            .and_then(|b| b.get(key))
            .and_then(Json::as_str)
        {
            out.insert(path.to_string());
        }
    }
    for key in ["icons", "sounds"] {
        if let Some(Json::Object(m)) = o.get(key) {
            out.extend(m.values().filter_map(Json::as_str).map(str::to_string));
        }
    }
    if let Some(Json::Object(m)) = o.get("emoji").and_then(|e| e.get("files")) {
        out.extend(m.values().filter_map(Json::as_str).map(str::to_string));
    }
    for key in ["dark", "light"] {
        if let Some(sub) = o.get(key) {
            collect_paths(sub, out);
        }
    }
    for list in ["variants", "when"] {
        for sub in o.get(list).and_then(Json::as_array).into_iter().flatten() {
            collect_paths(sub, out);
        }
    }
}

/// A [`Layer`] from `raw`: its palette, then its tokens over it, its tint,
/// surfaces and styles, and (where `modes` allows them) its dark and light
/// values.
#[expect(
    clippy::too_many_lines,
    reason = "one block per kind of value a layer sets"
)]
fn values(
    at: &str,
    raw: &RawValues,
    cx: &Cx<'_>,
    modes: bool,
    warnings: &mut Vec<String>,
) -> Result<Layer> {
    let (v2, catalog) = (cx.v2, cx.catalog);
    let later = raw.radius_scale.is_some()
        || raw.fonts.is_some()
        || raw.background.is_some()
        || !raw.icons.is_empty()
        || !raw.sounds.is_empty()
        || raw.emoji.is_some()
        || !raw.when.is_empty()
        || raw.effects.is_some()
        || raw.window.is_some();
    if later && !v2 {
        bail!(
            "{at}fonts, background, icons, sounds, emoji, when, effects and window: write `\"rekindle-theme\": 2` to use them"
        );
    }
    let mut out = layer(
        at,
        &raw.tokens,
        raw.tint.as_ref(),
        &raw.surfaces,
        catalog,
        warnings,
    )?;
    out.styles = styles(at, raw.styles.as_ref(), v2, warnings)?;
    if let Some(p) = &raw.palette {
        if !v2 {
            bail!("{at}palette: write `\"rekindle-theme\": 2` to use it");
        }
        for (token, c) in palette_tokens(p).with_context(|| format!("{at}palette"))? {
            if catalog.contains_key(token) {
                out.tokens
                    .entry(token.to_string())
                    .or_insert(ThemeValue::Color(c));
            }
        }
    }
    for (mode, raw_mode) in [(Mode::Dark, &raw.dark), (Mode::Light, &raw.light)] {
        let Some(raw_mode) = raw_mode else { continue };
        let name = mode.as_str();
        if !v2 {
            bail!("{at}{name}: write `\"rekindle-theme\": 2` to use it");
        }
        if !modes {
            bail!("{at}{name}: dark and light values can't be nested");
        }
        if raw_mode.tint.is_some() || !raw_mode.surfaces.is_empty() {
            bail!("{at}{name}: takes `tokens`, `palette` and `styles` only");
        }
        let layer = values(&format!("{at}{name}."), raw_mode, cx, false, warnings)?;
        out.modes.insert(mode, layer);
    }
    if let Some(fonts) = &raw.fonts {
        for (key, v) in fonts {
            let here = format!("{at}fonts.{key}");
            match key.as_str() {
                "roles" => {
                    let roles = v
                        .as_object()
                        .with_context(|| format!("{here} must map font tokens to families"))?;
                    for (token, family) in roles {
                        let family = family
                            .as_str()
                            .with_context(|| format!("{here}.{token} must be a family name"))?;
                        let canonical = tokens::canonical(token);
                        match catalog.get(canonical) {
                            Some(info) if info.kind == TokenKind::Font => {
                                out.tokens.insert(
                                    canonical.to_string(),
                                    ThemeValue::Font(family.to_string()),
                                );
                            }
                            _ => bail!(
                                "{here}.{token} isn't a font token (font-primary, font-headline, font-code)"
                            ),
                        }
                    }
                }
                "scale" | "letter-spacing" | "line-height" => warnings.push(format!(
                    "{here}: this version of rekindle doesn't draw it yet; it is skipped"
                )),
                family => {
                    let files = v
                        .as_array()
                        .with_context(|| format!("{here} must list the family's files"))?;
                    let mut paths = Vec::new();
                    for f in files {
                        let f = f
                            .as_str()
                            .with_context(|| format!("{here} must list file paths"))?;
                        paths.push(cx.asset(&here, f)?);
                    }
                    out.fonts.insert(family.to_string(), paths);
                }
            }
        }
    }
    if let Some(bg) = &raw.background {
        out.background = Some(match bg {
            None => None,
            Some(b) => {
                let here = format!("{at}background");
                let unit = |x: f32, what: &str| -> Result<f32> {
                    if (0.0..=1.0).contains(&x) {
                        Ok(x)
                    } else {
                        bail!("{here}.{what} must be between 0 and 1, not {x}")
                    }
                };
                if !(0.0..=64.0).contains(&b.blur) {
                    bail!("{here}.blur must be between 0 and 64, not {}", b.blur);
                }
                Some(Background {
                    image: cx.asset(&here, &b.image)?,
                    video: match &b.video {
                        Some(v) => Some(cx.asset(&format!("{here}.video"), v)?),
                        None => None,
                    },
                    under: b.under,
                    fit: b.fit,
                    blur: b.blur,
                    dim: unit(b.dim, "dim")?,
                    opacity: unit(b.opacity, "opacity")?,
                })
            }
        });
    }
    if let Some(x) = raw.radius_scale {
        if !(0.0..=2.5).contains(&x) {
            bail!("{at}radius-scale must be between 0 and 2.5, not {x}");
        }
        out.radius_scale = Some(x);
    }
    if let Some(e) = &raw.effects {
        out.effects = Some(effects::parse_effects(at, e, warnings).map_err(|e| anyhow!(e))?);
    }
    if let Some(w) = &raw.window {
        out.window = Some(window::parse_window(at, w).map_err(|e| anyhow!(e))?);
    }
    for (name, path) in &raw.icons {
        out.icons
            .insert(name.clone(), cx.asset(&format!("{at}icons.{name}"), path)?);
    }
    for (name, path) in &raw.sounds {
        out.sounds
            .insert(name.clone(), cx.asset(&format!("{at}sounds.{name}"), path)?);
    }
    if let Some(e) = &raw.emoji {
        for (name, path) in &e.files {
            let here = format!("{at}emoji.files.{name}");
            let Some(key) = crate::model::assets::emoji_name(name) else {
                bail!(
                    "{here}: an emoji is named by its codepoints in hex, as `1f525` or `2764-fe0f`"
                );
            };
            out.emoji.insert(key, cx.asset(&here, path)?);
        }
        if let Some(url) = &e.url {
            let host = url
                .strip_prefix("https://")
                .and_then(|r| r.split('/').next())
                .unwrap_or("");
            if host.is_empty() || crate::model::assets::emoji_placeholder(url).is_none() {
                bail!(
                    "{at}emoji.url: an `https` URL with `{{codepoints}}` or `{{codepoints_noto}}` where the emoji's name goes, not {url:?}"
                );
            }
            out.emoji_url = Some(url.clone());
        }
    }
    for (i, w) in raw.when.iter().enumerate() {
        let here = format!("{at}when[{i}].");
        if !modes {
            bail!("{here}: `when` can't be nested");
        }
        let id = |v: &Option<String>, what: &str| -> Result<Option<u64>> {
            v.as_deref()
                .map(|s| {
                    s.parse::<u64>()
                        .with_context(|| format!("{here}{what} must be an id, as a string"))
                })
                .transpose()
        };
        if let Some(key) = w.later.keys().next() {
            bail!("{here}: unknown field `{key}`");
        }
        let (guild, channel) = (id(&w.guild, "guild")?, id(&w.channel, "channel")?);
        if w.client_theme.is_none() && guild.is_none() && channel.is_none() {
            bail!("{here}: names no condition (`client-theme`, `guild` or `channel`)");
        }
        let layer = values(&here, &w.values, cx, false, warnings)?;
        out.when.push(When {
            mode: w.client_theme,
            guild,
            channel,
            layer,
        });
    }
    Ok(out)
}

fn catalog() -> BTreeMap<String, TokenInfo> {
    tokens::default_tokens()
        .into_iter()
        .map(|(i, _)| (i.name.clone(), i))
        .collect()
}

/// The tokens a palette sets. Steps between two of its colours are mixed
/// toward `text`, so they lighten in a dark theme and darken in a light
/// one. Tokens the client doesn't have are left out by the caller.
#[expect(
    clippy::too_many_lines,
    reason = "one block per palette colour, each listing the tokens it sets"
)]
pub(crate) fn palette_tokens(p: &RawPalette) -> Result<Vec<(&'static str, Color)>> {
    let get = |v: &Option<String>| v.as_deref().map(color).transpose();
    let text = get(&p.text)?;
    let toward = |c: Color, t: f32| match text {
        Some(text) => mix(c, text, t),
        None => c,
    };
    let mut out: Vec<(&'static str, Color)> = Vec::new();
    let mut set = |names: &[&'static str], c: Color| out.extend(names.iter().map(|n| (*n, c)));
    if let Some(c) = get(&p.tertiary)? {
        set(&["background-base-lowest"], c);
    }
    if let Some(c) = get(&p.secondary)? {
        set(
            &[
                "background-base-lower",
                "app-frame-background",
                "input-background-default",
            ],
            c,
        );
    }
    if let Some(c) = get(&p.base)? {
        set(&["background-base-low", "chat-background-default"], c);
    }
    if let Some(c) = get(&p.elevated)? {
        set(
            &[
                "background-surface-high",
                "background-floating",
                "modal-background",
                "card-background-default",
                "toast-background",
            ],
            c,
        );
        set(&["background-surface-higher"], toward(c, 0.04));
        set(&["background-surface-highest"], toward(c, 0.08));
    }
    if let Some(c) = get(&p.accent)? {
        set(
            &[
                "background-brand",
                "text-brand",
                "text-link",
                "icon-brand",
                "icon-link",
                "border-focus",
                "mention-foreground",
                "switch-background-active",
                "control-primary-background-default",
            ],
            c,
        );
        set(&["control-primary-background-hover"], toward(c, 0.12));
        set(&["control-primary-background-active"], toward(c, 0.24));
    }
    if let Some(c) = text {
        set(
            &[
                "text-default",
                "text-strong",
                "icon-default",
                "icon-strong",
                "interactive-text-default",
                "interactive-text-hover",
                "interactive-text-active",
                "interactive-icon-default",
                "interactive-icon-hover",
                "interactive-icon-active",
                "input-text-default",
            ],
            c,
        );
        for (name, alpha) in [
            ("background-mod-muted", 0x0a),
            ("background-mod-subtle", 0x0f),
            ("background-mod-normal", 0x1a),
            ("background-mod-strong", 0x29),
        ] {
            set(&[name], Color { a: alpha, ..c });
        }
    }
    if let Some(c) = get(&p.muted)? {
        set(
            &[
                "text-muted",
                "text-subtle",
                "icon-muted",
                "icon-subtle",
                "input-placeholder-text-default",
            ],
            c,
        );
    }
    if let Some(c) = get(&p.border)? {
        set(
            &[
                "border-subtle",
                "border-muted",
                "border-normal",
                "input-border-default",
            ],
            c,
        );
        set(&["border-strong"], toward(c, 0.12));
    }
    Ok(out)
}

/// `a` moved `t` (0-1) of the way to `b`, alpha included.
fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: a.a,
    }
}

/// Check the keys serde didn't know: format 2's keys for later versions
/// are a warning (an error in a format 1 file), anything else an error.
fn later_keys(
    at: &str,
    keys: &BTreeMap<String, Json>,
    v2: bool,
    warnings: &mut Vec<String>,
) -> Result<()> {
    for key in keys.keys() {
        if !LATER.contains(&key.as_str()) {
            bail!("invalid theme file: {at}unknown field `{key}`");
        }
        if !v2 {
            bail!("{at}{key}: write `\"rekindle-theme\": 2` to use it");
        }
        warnings.push(format!(
            "{at}{key}: this version of rekindle doesn't draw it yet; it is skipped"
        ));
    }
    Ok(())
}

fn styles(
    at: &str,
    raw: Option<&Json>,
    v2: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<StyleRule>> {
    match raw {
        None => Ok(Vec::new()),
        Some(_) if !v2 => bail!("{at}styles: write `\"rekindle-theme\": 2` to use it"),
        Some(raw) => style::parse_rules(at, raw, warnings).map_err(|e| anyhow!(e)),
    }
}

fn check_variant_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        bail!("variant name `{name}` must be 1-32 lowercase letters, digits or `-`");
    }
    Ok(())
}

fn layer(
    at: &str,
    raw_tokens: &BTreeMap<String, Json>,
    raw_tint: Option<&RawTint>,
    raw_surfaces: &BTreeMap<String, RawSurface>,
    catalog: &BTreeMap<String, TokenInfo>,
    warnings: &mut Vec<String>,
) -> Result<Layer> {
    if raw_tokens.len() > MAX_TOKENS {
        bail!(
            "{at}tokens: {} tokens; the limit is {MAX_TOKENS}",
            raw_tokens.len()
        );
    }
    let mut out = Layer::default();
    for (name, raw) in raw_tokens {
        let canonical = tokens::canonical(name);
        let Some(info) = catalog.get(canonical) else {
            // A token this host has no mapping for. A colour passes through
            // as a client token, recoloured by its name on a client that
            // has it; anything else is skipped.
            match raw.as_str().map(color) {
                Some(Ok(c)) => {
                    out.client_tokens.insert(name.clone(), c);
                }
                _ => warnings.push(format!(
                    "{at}tokens: rekindle has no token `{name}`; it is skipped"
                )),
            }
            continue;
        };
        let value = token_value(info, raw).with_context(|| format!("{at}tokens.{name}"))?;
        tokens::validate(info, &value)
            .map_err(|e| anyhow!("{at}tokens.{name}: {}", explain(e, info, &value)))?;
        if out.tokens.insert(canonical.to_string(), value).is_some() {
            bail!(
                "{at}tokens: `{name}` sets `{canonical}`, which another name in the same list sets too"
            );
        }
    }
    if let Some(t) = raw_tint {
        let unit = |x: f32, what: &str| -> Result<f32> {
            if (0.0..=1.0).contains(&x) {
                Ok(x)
            } else {
                bail!("{at}tint.{what} must be between 0 and 1, not {x}")
            }
        };
        out.tint = Some(Tint {
            color: color(&t.color).with_context(|| format!("{at}tint.color"))?,
            amount: unit(t.amount, "amount")?,
            text_amount: unit(t.text_amount, "text-amount")?,
        });
    }
    for (name, s) in raw_surfaces {
        if !SURFACES.contains(&name.as_str()) {
            warnings.push(format!(
                "{at}surfaces: rekindle has no surface `{name}`; it is skipped"
            ));
            continue;
        }
        let ranged = |x: Option<f32>, hi: f32, what: &str| -> Result<Option<f32>> {
            match x {
                Some(v) if !(0.0..=hi).contains(&v) => {
                    bail!("{at}surfaces.{name}.{what} must be between 0 and {hi}, not {v}")
                }
                x => Ok(x),
            }
        };
        let style = SurfaceStyle {
            hidden: s.hidden,
            opacity: ranged(s.opacity, 1.0, "opacity")?,
            radius: ranged(s.radius, 32.0, "radius")?,
            background: s
                .background
                .as_deref()
                .map(color)
                .transpose()
                .with_context(|| format!("{at}surfaces.{name}.background"))?,
        };
        out.surfaces.insert(name.clone(), style);
    }
    Ok(out)
}

fn color(s: &str) -> Result<Color> {
    Color::parse(s).with_context(|| format!("`{s}` is not a color (write #rrggbb or #rrggbbaa)"))
}

fn token_value(info: &TokenInfo, raw: &Json) -> Result<ThemeValue> {
    Ok(match (info.kind, raw) {
        (TokenKind::Color, Json::String(s)) => ThemeValue::Color(color(s)?),
        (TokenKind::Length, Json::Number(n)) => {
            ThemeValue::Length(n.as_f64().context("not a number")? as f32)
        }
        (TokenKind::Font, Json::String(s)) => ThemeValue::Font(s.clone()),
        (TokenKind::Choice, Json::String(s)) => ThemeValue::Choice(s.clone()),
        (kind, v) => {
            let want = match kind {
                TokenKind::Color => "a color like \"#0b0d12\"",
                TokenKind::Length => "a number (logical pixels)",
                TokenKind::Font => "a font family name",
                TokenKind::Choice => "a keyword",
            };
            bail!("expected {want}, not {v}")
        }
    })
}

fn explain(e: ThemeError, info: &TokenInfo, value: &ThemeValue) -> String {
    match (e, value) {
        (ThemeError::OutOfRange, ThemeValue::Length(x)) => match info.range {
            Some((lo, hi)) => format!("{x} is outside {lo}-{hi}"),
            None => format!("{x} is out of range"),
        },
        (ThemeError::OutOfRange, ThemeValue::Choice(k)) => {
            format!("`{k}` isn't one of {}", info.choices.join(", "))
        }
        (ThemeError::OutOfRange, ThemeValue::Font(_)) => {
            "a font family name must be 1-64 characters".into()
        }
        (e, _) => e.to_string(),
    }
}

impl Theme {
    /// The manifest the rest of rekindle sees: the `theming` capability
    /// only, and a `variant` select setting when there are variants.
    pub fn manifest(&self) -> Manifest {
        let settings = if self.variants.is_empty() {
            Vec::new()
        } else {
            vec![self.variant_setting()]
        };
        Manifest {
            schema: manifest::SCHEMA,
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            description: self.description.clone(),
            authors: self.authors.clone(),
            capabilities: vec![Capability::Theming],
            network: Vec::new(),
            wit: manifest::rekindle_wit_version().to_string(),
            settings,
            strings: BTreeMap::new(),
            compose_uploads: false,
            elements: manifest::DeclaredElements::default(),
            updates: self.updates.clone(),
            theme: true,
            platforms: Vec::new(),
        }
    }

    fn variant_setting(&self) -> SettingSpec {
        let options: Vec<&str> = self.variants.iter().map(|v| v.label.as_str()).collect();
        let raw = serde_json::json!([{
            "key": VARIANT_SETTING,
            "type": "select",
            "label": "Variant",
            "options": options,
            "default": self.default_variant,
        }]);
        settings::parse_schema(&raw)
            .expect("the generated variant setting is valid")
            .remove(0)
    }

    /// What to show with variant `selected` (an index, as the `variant`
    /// setting stores it; out of range or `None` means the default).
    pub fn resolved(&self, selected: Option<usize>) -> Layer {
        let pick = selected
            .filter(|i| *i < self.variants.len())
            .unwrap_or(self.default_variant);
        match self.variants.get(pick) {
            Some(v) => self.base.with(&v.layer),
            None => self.base.clone(),
        }
    }
}

/// What a theme has set in a backend, so the next application undoes what
/// it no longer sets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub tokens: BTreeSet<String>,
    /// Client tokens set by name (the pass-through), to reset the ones a
    /// later theme no longer sets.
    pub client_tokens: BTreeSet<String>,
    pub tint: bool,
    pub surfaces: BTreeSet<String>,
    pub styles: bool,
    /// The font families registered.
    pub fonts: BTreeSet<String>,
    pub assets: bool,
    pub radius_scale: bool,
    /// Whether the theme's post-processing effects are set on the client.
    pub effects: bool,
    /// What the client draws approximately or not at all of the style
    /// rules and assets, a line each, for the theme's settings page.
    pub approximated: Vec<String>,
}

/// Make `backend` show `want` for `plugin`, resetting whatever of `prev` it
/// no longer sets. Returns what is now applied, and what this client build
/// didn't take (a token or surface it doesn't have).
#[expect(
    clippy::too_many_lines,
    reason = "one block per theme facet applied and reset"
)]
pub fn apply(
    backend: &mut dyn ClientBackend,
    plugin: &str,
    want: &Layer,
    prev: &Applied,
) -> (Applied, Vec<String>) {
    let mut now = Applied::default();
    let mut missing = Vec::new();
    let shown = {
        let sel = backend.selection();
        Shown {
            mode: backend.client_mode(),
            guild: sel.guild,
            channel: sel.channel,
        }
    };
    let want = &want.for_shown(shown);

    for t in prev.tokens.iter().filter(|t| !want.tokens.contains_key(*t)) {
        backend.reset_value(plugin, t);
    }
    for (t, v) in &want.tokens {
        match backend.set_value(plugin, t, v.clone()) {
            Ok(()) => {
                now.tokens.insert(t.clone());
            }
            Err(ThemeError::UnknownToken) => {
                missing.push(format!("this client has no token `{t}`"));
            }
            Err(e) => missing.push(format!("this client refused `{t}`: {e}")),
        }
    }

    // Client tokens the theme named directly, recoloured by name. A client
    // without a token of that name reports it unknown, which the theme's
    // page lists, rather than failing the theme.
    for t in prev
        .client_tokens
        .iter()
        .filter(|t| !want.client_tokens.contains_key(*t))
    {
        backend.reset_value(plugin, t);
    }
    for (t, c) in &want.client_tokens {
        match backend.set_value(plugin, t, ThemeValue::Color(*c)) {
            Ok(()) => {
                now.client_tokens.insert(t.clone());
            }
            Err(ThemeError::UnknownToken) => {
                missing.push(format!("this client has no token `{t}`"));
            }
            Err(e) => missing.push(format!("this client refused `{t}`: {e}")),
        }
    }

    match want.tint {
        Some(t) => {
            backend.set_tint(plugin, Some(t));
            now.tint = true;
        }
        None if prev.tint => backend.set_tint(plugin, None),
        None => {}
    }

    for s in prev
        .surfaces
        .iter()
        .filter(|s| !want.surfaces.contains_key(*s))
    {
        // A surface this build can't restyle was never set, so a failed
        // reset has nothing to undo.
        let _ = backend.ui_update(plugin, UiOp::ResetSurface { surface: s.clone() });
    }
    let mut no_surfaces = false;
    for (s, style) in &want.surfaces {
        match backend.set_surface(plugin, s, *style) {
            Ok(()) => {
                now.surfaces.insert(s.clone());
            }
            Err(UiError::Unavailable) => no_surfaces = true,
            Err(_) => missing.push(format!("this client can't restyle `{s}`")),
        }
    }
    if no_surfaces {
        missing.push("this client can't restyle surfaces".into());
    }

    let (rules, approximated) = style::for_platform(backend.style_platform(), &want.styles);
    now.approximated = approximated;
    if !rules.is_empty() || prev.styles {
        let any = !rules.is_empty();
        match backend.set_styles(plugin, rules) {
            Ok(()) => now.styles = any,
            Err(_) if any => missing.push("this client can't draw style rules".into()),
            Err(_) => {}
        }
    }
    let platform = backend.style_platform();
    let assets = want.theme_assets();
    let used = [
        (AssetKind::Background, assets.background.is_some()),
        (AssetKind::Fonts, !want.fonts.is_empty()),
        (AssetKind::Icons, !assets.icons.is_empty()),
        (AssetKind::Sounds, !assets.sounds.is_empty()),
        (
            AssetKind::Emoji,
            !assets.emoji.is_empty() || assets.emoji_url.is_some(),
        ),
    ];
    for (kind, used) in used {
        let (level, why) = asset_support(platform, kind);
        if used && level != Support::Full && !why.is_empty() {
            now.approximated.push(why.to_string());
        }
    }
    now.fonts.clone_from(&prev.fonts);
    for (family, files) in &want.fonts {
        if now.fonts.contains(family) {
            continue;
        }
        for f in files {
            if let Some(bytes) = want.assets.get(f)
                && let Err(e) = backend.register_font(plugin, family, bytes.to_vec())
            {
                missing.push(format!("the font `{family}` wasn't registered: {e}"));
            }
        }
        now.fonts.insert(family.clone());
    }
    if want.radius_scale.is_some() {
        let (level, why) = style::radius_scale_support(platform);
        if level != Support::Full {
            now.approximated.push(why.to_string());
        }
    }
    if want.radius_scale.is_some() || prev.radius_scale {
        let scale = want.radius_scale;
        match backend.ui_update(plugin, UiOp::SetRadiusScale { scale }) {
            Ok(()) => now.radius_scale = scale.is_some(),
            Err(_) if scale.is_some() => {
                missing.push("this client can't scale corner radii".into());
            }
            Err(_) => {}
        }
    }
    if !assets.is_empty() || prev.assets {
        let any = !assets.is_empty();
        match backend.ui_update(plugin, UiOp::SetThemeAssets { assets }) {
            Ok(()) => now.assets = any,
            Err(_) if any => missing.push("this client can't show a theme's files".into()),
            Err(_) => {}
        }
    }

    // A custom shader is `Full` only on desktop; elsewhere `for_platform`
    // gives its built-in fallback. Other effect kinds pass through as they
    // are, for the platform to draw what it can.
    let effects: Vec<Effect> = want
        .effects
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|e| e.for_platform(platform).clone())
        .collect();
    if !effects.is_empty() || prev.effects {
        let any = !effects.is_empty();
        match backend.ui_update(plugin, UiOp::SetEffects { effects }) {
            Ok(()) => now.effects = any,
            Err(_) if any => missing.push("this client can't draw a theme's effects".into()),
            Err(_) => {}
        }
    }
    (now, missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockBackend;
    use crate::settings::SettingKind;

    fn file(extra: &str) -> Vec<u8> {
        format!(r#"{{"rekindle-theme": 1, "id": "dev.test.theme", "name": "Test", "version": "1.0.0"{extra}}}"#).into_bytes()
    }

    fn err(extra: &str) -> String {
        format!("{:#}", parse(&file(extra)).unwrap_err())
    }

    #[test]
    fn detects_by_bytes() {
        assert!(is_theme(b"  \n{\"rekindle-theme\": 1}"));
        assert!(is_theme(b"\xEF\xBB\xBF{}"));
        assert!(!is_theme(b"\0asm\x01\0\0\0"));
        assert!(!is_theme(b""));
        assert!(!is_theme(b"[1]"));
    }

    #[test]
    fn values_by_token_kind() {
        let t = parse(&file(
            r##", "tokens": {"background-base-low": "#0b0d12", "text-default": "#d6dce880", "radius-md": 6,
                 "font-primary": "Inter", "density": "compact", "accent": "#6d8cff"}"##,
        ))
        .unwrap();
        let tok = |n: &str| t.base.tokens.get(n).cloned();
        assert_eq!(
            tok("background-base-low"),
            Some(ThemeValue::Color(Color::rgb(0x0b, 0x0d, 0x12)))
        );
        assert_eq!(
            tok("text-default"),
            Some(ThemeValue::Color(Color {
                r: 0xd6,
                g: 0xdc,
                b: 0xe8,
                a: 0x80
            }))
        );
        assert_eq!(tok("radius-md"), Some(ThemeValue::Length(6.0)));
        assert_eq!(tok("font-primary"), Some(ThemeValue::Font("Inter".into())));
        assert_eq!(tok("density"), Some(ThemeValue::Choice("compact".into())));
        // An alias is stored under its canonical name.
        assert_eq!(
            tok(tokens::canonical("accent")),
            Some(ThemeValue::Color(Color::rgb(0x6d, 0x8c, 0xff)))
        );
        assert!(t.warnings.is_empty());
    }

    #[test]
    fn bad_values_are_errors() {
        assert!(err(r#", "tokens": {"background-base-low": "navy"}"#).contains("not a color"));
        assert!(err(r#", "tokens": {"background-base-low": 3}"#).contains("expected a color"));
        assert!(err(r#", "tokens": {"radius-md": 999}"#).contains("outside 0-64"));
        assert!(
            err(r#", "tokens": {"density": "roomy"}"#)
                .contains("isn't one of compact, cozy, default")
        );
        assert!(err(r#", "tokens": {"font-primary": ""}"#).contains("font family"));
        assert!(
            err(r##", "tint": {"color": "#000000", "amount": 2}"##).contains("between 0 and 1")
        );
        assert!(
            err(r#", "surfaces": {"member-list": {"opacity": 4}}"#).contains("between 0 and 1")
        );
        // Two names for the same token.
        let canon = tokens::canonical("accent");
        assert!(
            err(&format!(
                r##", "tokens": {{"accent": "#000000", "{canon}": "#111111"}}"##
            ))
            .contains("another name")
        );
        // Typos in the file's own keys are caught, not ignored.
        assert!(err(r#", "token": {}"#).contains("unknown field"));
        assert!(
            err(r##", "tint": {"color": "#000000", "amonut": 0.1}"##).contains("unknown field")
        );
    }

    #[test]
    fn unknown_colour_tokens_pass_through_unknown_surfaces_warn() {
        let t = parse(&file(r##", "tokens": {"control-connect-background": "#ff00ff", "radius-ish": "wat"}, "surfaces": {"sidebar-of-doom": {"hidden": true}}"##)).unwrap();
        // A token this host has no mapping for isn't a contract token, but
        // its colour passes through under its own name to recolour a client
        // token of that name.
        assert!(t.base.tokens.is_empty() && t.base.surfaces.is_empty());
        assert_eq!(
            t.base.client_tokens.get("control-connect-background"),
            Color::parse("#ff00ff").as_ref()
        );
        assert!(!t.base.client_tokens.contains_key("radius-ish"));
        // A non-colour unknown token and an unknown surface still warn.
        assert_eq!(t.warnings.len(), 2, "{:?}", t.warnings);
        assert!(t.warnings.iter().any(|w| w.contains("radius-ish")));
        assert!(t.warnings.iter().any(|w| w.contains("sidebar-of-doom")));
    }

    #[test]
    fn header_checks() {
        assert!(
            format!("{:#}", parse(b"{\"id\": \"x\"}").unwrap_err())
                .contains("not a rekindle theme")
        );
        assert!(
            format!("{:#}", parse(b"{\"rekindle-theme\": 3}").unwrap_err())
                .contains("unsupported theme format 3")
        );
        assert!(format!("{:#}", parse(b"{nope").unwrap_err()).contains("not valid JSON"));
        let bad_id = br#"{"rekindle-theme": 1, "id": "Not An Id", "name": "x", "version": "1"}"#;
        assert!(parse(bad_id).is_err());
        assert!(parse(&vec![b' '; MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn variants_become_a_setting() {
        let t = parse(&file(
            r##", "tokens": {"text-default": "#eeeeee"},
                 "variants": [{"name": "midnight", "tokens": {"background-base-low": "#0b0d12"}},
                              {"name": "abyss", "label": "Abyss", "tokens": {"background-base-low": "#000000"}, "tint": {"color": "#9b8cff", "amount": 0.1}}],
                 "default-variant": "abyss""##,
        ))
        .unwrap();
        assert_eq!(t.default_variant, 1);
        let m = t.manifest();
        assert!(m.theme);
        assert_eq!(m.capabilities, vec![Capability::Theming]);
        assert_eq!(m.settings.len(), 1);
        let s = &m.settings[0];
        assert_eq!(
            (s.key.as_str(), s.kind),
            (VARIANT_SETTING, SettingKind::Select)
        );
        assert_eq!(s.options, vec!["midnight".to_string(), "Abyss".to_string()]);
        assert_eq!(
            settings::default_value(s),
            settings::SettingValue::Selected(1)
        );

        // The default (abyss) over the base; then midnight.
        let abyss = t.resolved(None);
        assert_eq!(
            abyss.tokens["background-base-low"],
            ThemeValue::Color(Color::rgb(0, 0, 0))
        );
        assert_eq!(
            abyss.tokens["text-default"],
            ThemeValue::Color(Color::rgb(0xee, 0xee, 0xee))
        );
        assert!(abyss.tint.is_some());
        let midnight = t.resolved(Some(0));
        assert_eq!(
            midnight.tokens["background-base-low"],
            ThemeValue::Color(Color::rgb(0x0b, 0x0d, 0x12))
        );
        assert!(midnight.tint.is_none());
        assert_eq!(
            t.resolved(Some(99)),
            abyss,
            "out of range falls back to the default"
        );
    }

    #[test]
    fn variant_checks() {
        assert!(err(r#", "variants": [{"name": "a"}, {"name": "a"}]"#).contains("two variants"));
        assert!(err(r#", "variants": [{"name": "Big Name"}]"#).contains("lowercase"));
        assert!(
            err(r#", "variants": [{"name": "a", "label": "X"}, {"name": "b", "label": "X"}]"#)
                .contains("labelled")
        );
        let label = |l: String| format!(r#", "variants": [{{"name": "a", "label": "{l}"}}]"#);
        assert!(parse(&file(&label("é".repeat(64)))).is_ok());
        assert!(err(&label("é".repeat(65))).contains("1-64 printable characters"));
        assert!(err(r#", "default-variant": "a""#).contains("no `variants`"));
        assert!(
            err(r#", "variants": [{"name": "a"}], "default-variant": "b""#)
                .contains("isn't one of")
        );
        let many: Vec<String> = (0..=MAX_VARIANTS)
            .map(|i| format!(r#"{{"name": "v{i}"}}"#))
            .collect();
        assert!(err(&format!(r#", "variants": [{}]"#, many.join(","))).contains("the limit"));
    }

    fn file2(extra: &str) -> Vec<u8> {
        format!(r#"{{"rekindle-theme": 2, "id": "dev.test.theme", "name": "Test", "version": "1.0.0"{extra}}}"#).into_bytes()
    }

    #[test]
    fn format_2_adds_styles_and_reads_format_1() {
        let t = parse(&file2(
            r#", "styles": [{"select": "channel-list", "radius": 12, "opacity": 0.9}],
                 "effects": [], "variants": [{"name": "a", "styles": [{"select": "member-list", "hidden": true}], "requires": []}]"#,
        ))
        .unwrap();
        assert_eq!(t.base.styles.len(), 1);
        // The variant's `requires` is for a later version.
        assert_eq!(t.warnings.len(), 1, "{:?}", t.warnings);
        assert_eq!(t.resolved(None).styles.len(), 2);
        // Format 1 has none of it.
        assert!(err(r#", "styles": []"#).contains("\"rekindle-theme\": 2"));
        assert!(err(r#", "effects": []"#).contains("\"rekindle-theme\": 2"));
        assert!(
            format!("{:#}", parse(&file2(r#", "fontz": {}"#)).unwrap_err())
                .contains("unknown field `fontz`")
        );
    }

    #[test]
    fn format_2_reads_effects_and_a_window_backdrop() {
        let t = parse(&file2(
            r#", "effects": [{"kind": "grain", "amount": 0.03}, {"kind": "vignette", "amount": 0.4}],
                 "window": {"backdrop": "mica"},
                 "variants": [{"name": "plain", "effects": [], "window": {"backdrop": "none"}}]"#,
        ))
        .unwrap();
        let base = t.base.effects.as_deref().unwrap();
        assert_eq!(base.len(), 2);
        assert_eq!(t.base.window.unwrap().backdrop, window::Backdrop::Mica);
        // A variant's `[]` clears the effects and its `none` turns the
        // backdrop off.
        let plain = t.base.with(&t.variants[0].layer);
        assert!(plain.effects.unwrap().is_empty());
        assert_eq!(plain.window.unwrap().backdrop, window::Backdrop::None);
        assert!(
            format!(
                "{:#}",
                parse(&file2(r#", "window": {"backdrop": "glass"}"#)).unwrap_err()
            )
            .contains("isn't a backdrop")
        );
    }

    #[test]
    fn a_shader_effect_is_applied_and_cleared() {
        // A theme with a custom shader effect: `apply` emits it (reduced to
        // the backend's platform) and reports it applied.
        let t = parse(&file2(
            r#", "effects": [{"kind": "shader", "builtin": "aurora", "place": "over",
                 "fallback": {"kind": "vignette", "amount": 0.3}}]"#,
        ))
        .unwrap();
        let mut b = MockBackend::new();
        let (applied, missing) = apply(&mut b, "dev.test.theme", &t.base, &Applied::default());
        assert!(applied.effects, "the shader effect should be applied");
        assert!(missing.is_empty(), "{missing:?}");
        // The effect going away clears it.
        let plain = parse(&file2("")).unwrap();
        let (after, _) = apply(&mut b, "dev.test.theme", &plain.base, &applied);
        assert!(!after.effects, "no effect should be applied now");
    }

    #[test]
    fn a_layer_is_a_theme_without_its_header() {
        let (l, w) = parse_layer(
            r##"{"tokens": {"background-base-low": "#000000"}, "styles": [{"select": "guild-list", "background": "#101010"}]}"##,
        )
        .unwrap();
        assert!(w.is_empty());
        assert_eq!((l.tokens.len(), l.styles.len()), (1, 1));
        assert!(parse_layer(r#"{"id": "x"}"#).is_err());
    }

    #[test]
    fn a_palette_sets_every_family_and_tokens_win_over_it() {
        let t = parse(&file2(
            r##", "palette": {"base": "#1e1e2e", "secondary": "#181825", "tertiary": "#11111b", "elevated": "#313244",
                              "accent": "#cba6f7", "text": "#cdd6f4", "muted": "#a6adc8", "border": "#45475a"},
                 "tokens": {"text-link": "#89b4fa"}"##,
        ))
        .unwrap();
        let tok = |n: &str| t.base.tokens.get(n).cloned();
        assert_eq!(
            tok("background-base-low"),
            Some(ThemeValue::Color(Color::hex(0x1e1e2e)))
        );
        assert_eq!(
            tok("background-brand"),
            Some(ThemeValue::Color(Color::hex(0xcba6f7)))
        );
        assert_eq!(
            tok("text-link"),
            Some(ThemeValue::Color(Color::hex(0x89b4fa)))
        );
        // A step between two surfaces moves toward the text colour.
        let Some(ThemeValue::Color(higher)) = tok("background-surface-higher") else {
            panic!()
        };
        assert!(higher.r > 0x31 && higher.r < 0xcd);
        assert!(t.base.tokens.len() > 30, "{}", t.base.tokens.len());
        assert!(err(r##", "palette": {"base": "#000000"}"##).contains("rekindle-theme"));
        assert!(
            format!(
                "{:#}",
                parse(&file2(r##", "palette": {"bg": "#000000"}"##)).unwrap_err()
            )
            .contains("unknown field")
        );
    }

    #[test]
    fn dark_and_light_values_follow_the_client() {
        let t = parse(&file2(
            r##", "tokens": {"text-default": "#eeeeee"},
                 "dark": {"tokens": {"background-base-low": "#000000"}},
                 "light": {"palette": {"base": "#ffffff"}, "styles": [{"select": "guild-list", "radius": 4}]}"##,
        ))
        .unwrap();
        let l = t.resolved(None);
        let dark = l.for_mode(Mode::Dark);
        let light = l.for_mode(Mode::Light);
        assert_eq!(
            dark.tokens["background-base-low"],
            ThemeValue::Color(Color::hex(0))
        );
        assert_eq!(
            light.tokens["background-base-low"],
            ThemeValue::Color(Color::hex(0xffffff))
        );
        assert_eq!((dark.styles.len(), light.styles.len()), (0, 1));
        assert!(light.tokens.contains_key("text-default"));

        let mut b = MockBackend::new();
        let (applied, _) = apply(&mut b, "dev.test.theme", &l, &Applied::default());
        assert_eq!(
            b.get_value("background-base-low"),
            Some(ThemeValue::Color(Color::hex(0)))
        );
        b.set_client_mode(Some(Mode::Light));
        apply(&mut b, "dev.test.theme", &l, &applied);
        assert_eq!(
            b.get_value("background-base-low"),
            Some(ThemeValue::Color(Color::hex(0xffffff)))
        );
        assert!(err(r#", "dark": {}"#).contains("rekindle-theme"));
        assert!(
            format!(
                "{:#}",
                parse(&file2(r#", "dark": {"light": {}}"#)).unwrap_err()
            )
            .contains("nested")
        );
    }

    #[test]
    fn an_emoji_pack_names_its_files_by_codepoints() {
        let svg = "PHN2Zy8+";
        let t = parse(&file2(&format!(
            r#", "assets": {{"emoji/fire.svg": "{svg}", "emoji/heart.svg": "{svg}"}},
                 "emoji": {{"files": {{"U+1F525": "emoji/fire.svg", "2764-fe0f": "emoji/heart.svg"}},
                           "url": "https://packs.example/twemoji/{{codepoints}}.svg"}}"#
        )))
        .unwrap();
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
        let assets = t.resolved(None).theme_assets();
        let names: Vec<&str> = assets.emoji.keys().map(String::as_str).collect();
        assert_eq!(names, ["1f525", "2764"]);
        assert_eq!(
            assets.emoji_url.as_deref(),
            Some("https://packs.example/twemoji/{codepoints}.svg")
        );
        let bad = |extra: &str| format!("{:#}", parse(&file2(extra)).unwrap_err());
        assert!(
            bad(&format!(
                r#", "assets": {{"x.svg": "{svg}"}}, "emoji": {{"files": {{"fire": "x.svg"}}}}"#
            ))
            .contains("codepoints")
        );
        assert!(
            bad(r#", "emoji": {"url": "http://packs.example/{codepoints}.svg"}"#).contains("https")
        );
        assert!(
            bad(r#", "emoji": {"url": "https://packs.example/fire.svg"}"#).contains("{codepoints}")
        );
        assert!(err(r#", "emoji": {}"#).contains("rekindle-theme"));
        // A theme kept as a folder reads its pack's files from beside it.
        let folder = with_files(
            &file2(r#", "emoji": {"files": {"1f525": "emoji/1f525.svg"}}"#),
            |p| (p == "emoji/1f525.svg").then(|| b"<svg/>".to_vec()),
        )
        .unwrap();
        assert_eq!(
            &*parse(&folder).unwrap().resolved(None).theme_assets().emoji["1f525"],
            b"<svg/>"
        );
    }

    #[test]
    fn assets_when_layers_and_folders() {
        // A 1x1 PNG's first bytes are enough: assets aren't decoded here.
        let png = "iVBORw0KGgo=";
        let svg = "PHN2Zy8+";
        let t = parse(&file2(&format!(
            r##", "assets": {{"bg.png": "{png}", "gear.svg": "{svg}", "Inter.ttf": "AAEAAA==",
                              "loop.mp4": "AAAAIGZ0eXA="}},
                 "fonts": {{"Inter": ["Inter.ttf"], "roles": {{"font-primary": "Inter"}}}},
                 "background": {{"image": "bg.png", "video": "loop.mp4", "under": "chat", "blur": 6, "dim": 0.3}},
                 "icons": {{"Settings": "gear.svg"}},
                 "when": [{{"guild": "42", "tokens": {{"background-brand": "#ff0000"}}}},
                          {{"client-theme": "light", "background": null}}]"##
        )))
        .unwrap();
        let l = t.resolved(None);
        assert_eq!(l.fonts["Inter"], ["Inter.ttf"]);
        assert_eq!(l.tokens["font-primary"], ThemeValue::Font("Inter".into()));
        let assets = l.theme_assets();
        assert_eq!(
            assets.background.as_ref().map(|b| b.under),
            Some(Under::Chat)
        );
        let bg = assets.background.as_ref().unwrap();
        assert_eq!(bg.video_name.as_deref(), Some("loop.mp4"));
        assert_eq!(bg.video.as_deref().map(<[u8]>::len), Some(8));
        assert!(bg.image.is_some(), "the image stays, as the video's still");
        let no_video = format!(
            "{:#}",
            parse(&file2(&format!(
                r#", "assets": {{"bg.png": "{png}"}},
                     "background": {{"image": "bg.png", "video": "gone.mp4"}}"#
            )))
            .unwrap_err()
        );
        assert!(no_video.contains("no file `gone.mp4`"), "{no_video}");
        assert!(assets.icons.contains_key("Settings"));
        let in_guild = l.for_shown(Shown {
            guild: Some(42),
            ..Shown::default()
        });
        assert_eq!(
            in_guild.tokens["background-brand"],
            ThemeValue::Color(Color::hex(0xff0000))
        );
        let light = l.for_shown(Shown {
            mode: Some(Mode::Light),
            ..Shown::default()
        });
        assert!(light.theme_assets().background.is_none());
        assert!(
            !l.for_shown(Shown::default())
                .tokens
                .contains_key("background-brand")
        );

        let missing = format!(
            "{:#}",
            parse(&file2(r#", "icons": {"Settings": "nope.svg"}"#)).unwrap_err()
        );
        assert!(missing.contains("no file `nope.svg`"), "{missing}");
        assert!(parse_layer(r#"{"icons": {"Settings": "x.svg"}}"#).is_err());
        assert!(err(r#", "icons": {"Settings": "x.svg"}"#).contains("rekindle-theme"));

        // A theme kept as a folder: its files are read from beside it.
        let folder = with_files(&file2(r#", "icons": {"Settings": "gear.svg"}"#), |p| {
            (p == "gear.svg").then(|| b"<svg/>".to_vec())
        })
        .unwrap();
        let t = parse(&folder).unwrap();
        assert_eq!(
            &*t.resolved(None).theme_assets().icons["Settings"],
            b"<svg/>"
        );

        let mut b = MockBackend::new();
        let (applied, _) = apply(
            &mut b,
            "dev.test.theme",
            &t.resolved(None),
            &Applied::default(),
        );
        assert!(applied.assets);
        assert_eq!(b.theme_assets().len(), 1);
    }

    #[test]
    fn apply_sets_style_rules_and_notes_the_approximations() {
        let mut b = MockBackend::new();
        let (l, _) = parse_layer(
            r##"{"styles": [{"select": "channel-list", "shadow": [0, 4, 24, 0, "#00000066"]}]}"##,
        )
        .unwrap();
        let (applied, missing) = apply(&mut b, "dev.test.theme", &l, &Applied::default());
        assert!(missing.is_empty() && applied.styles && applied.approximated.is_empty());
        assert_eq!(b.style_rules().len(), 1);
        let (applied, _) = apply(&mut b, "dev.test.theme", &Layer::default(), &applied);
        assert!(!applied.styles);
        assert!(b.style_rules().is_empty());
    }

    #[test]
    fn apply_sets_then_undoes_only_what_changed() {
        let mut b = MockBackend::new();
        let id = "dev.test.theme";
        let base = b.get_value("background-base-low").unwrap();
        let radius = b.get_value("radius-md").unwrap();

        let mut first = Layer::default();
        first.tokens.insert(
            "background-base-low".into(),
            ThemeValue::Color(Color::rgb(1, 2, 3)),
        );
        first
            .tokens
            .insert("radius-md".into(), ThemeValue::Length(0.0));
        first.surfaces.insert(
            "member-list".into(),
            SurfaceStyle {
                hidden: true,
                opacity: None,
                radius: None,
                background: None,
            },
        );
        let (applied, missing) = apply(&mut b, id, &first, &Applied::default());
        assert!(missing.is_empty(), "{missing:?}");
        assert_eq!(
            b.get_value("background-base-low"),
            Some(ThemeValue::Color(Color::rgb(1, 2, 3)))
        );
        assert_eq!(b.get_value("radius-md"), Some(ThemeValue::Length(0.0)));
        assert!(applied.surfaces.contains("member-list"));
        assert_eq!(
            b.surface_style("member-list").map(|(p, s)| (p, s.hidden)),
            Some((id, true))
        );

        // The next application keeps the background, drops the radius.
        let mut second = Layer::default();
        second.tokens.insert(
            "background-base-low".into(),
            ThemeValue::Color(Color::rgb(9, 9, 9)),
        );
        let (applied, _) = apply(&mut b, id, &second, &applied);
        assert_eq!(
            b.get_value("background-base-low"),
            Some(ThemeValue::Color(Color::rgb(9, 9, 9)))
        );
        assert_eq!(b.get_value("radius-md"), Some(radius));
        assert_eq!(applied.tokens.len(), 1);
        assert!(applied.surfaces.is_empty());
        assert!(b.surface_style("member-list").is_none());

        let (applied, _) = apply(&mut b, id, &Layer::default(), &applied);
        assert_eq!(b.get_value("background-base-low"), Some(base));
        assert_eq!(applied, Applied::default());
    }
}
