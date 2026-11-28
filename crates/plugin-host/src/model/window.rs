//! Window backdrop (theme format 2's `window`): the OS backdrop the
//! desktop client's window shows through where its frame draws with alpha
//! below 1.
//!
//! Only the desktop client has a window behind the app. The phones ignore
//! it; a theme's blurred background image is the closest they offer
//! ([`backdrop_support`]).

use serde::{Deserialize, Serialize};

use super::style::{Platform, Support};

/// The system backdrop behind the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    /// No backdrop: the window is opaque.
    #[default]
    None,
    /// Windows 11's Mica, a blurred, tinted desktop wallpaper.
    Mica,
    /// A translucent, blurred backdrop of whatever is behind the window.
    Acrylic,
}

impl Backdrop {
    pub fn as_str(self) -> &'static str {
        match self {
            Backdrop::None => "none",
            Backdrop::Mica => "mica",
            Backdrop::Acrylic => "acrylic",
        }
    }

    fn parse(s: &str) -> Option<Backdrop> {
        match s {
            "none" => Some(Backdrop::None),
            "mica" => Some(Backdrop::Mica),
            "acrylic" => Some(Backdrop::Acrylic),
            _ => None,
        }
    }
}

/// A theme's `window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Window {
    pub backdrop: Backdrop,
}

/// How much of a window backdrop `platform` draws.
pub fn backdrop_support(platform: Option<Platform>) -> (Support, &'static str) {
    match platform {
        Some(Platform::Desktop) => (Support::Full, ""),
        _ => (
            Support::None,
            "No window sits behind the app on this device; a background image is the closest.",
        ),
    }
}

/// Read a theme file's `window`: an object with a `backdrop`.
pub fn parse_window(at: &str, raw: &serde_json::Value) -> Result<Window, String> {
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("{at}window must be {{\"backdrop\": \"mica\"}}"))?;
    if let Some(extra) = obj.keys().find(|k| *k != "backdrop") {
        return Err(format!("{at}window: unknown field `{extra}`"));
    }
    let backdrop = match obj.get("backdrop") {
        None => Backdrop::None,
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| format!("{at}window.backdrop must be mica, acrylic or none"))?;
            Backdrop::parse(s).ok_or_else(|| {
                format!("{at}window.backdrop: `{s}` isn't a backdrop (mica, acrylic, none)")
            })?
        }
    };
    Ok(Window { backdrop })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_backdrop() {
        let w = parse_window("", &serde_json::json!({"backdrop": "mica"})).unwrap();
        assert_eq!(w.backdrop, Backdrop::Mica);
        let none = parse_window("", &serde_json::json!({})).unwrap();
        assert_eq!(none.backdrop, Backdrop::None);
    }

    #[test]
    fn bad_values_are_errors() {
        assert!(
            parse_window("", &serde_json::json!({"backdrop": "glass"}))
                .unwrap_err()
                .contains("isn't a backdrop")
        );
        assert!(
            parse_window("", &serde_json::json!({"blur": 4}))
                .unwrap_err()
                .contains("unknown field")
        );
    }

    #[test]
    fn only_desktop_draws_it() {
        assert_eq!(backdrop_support(Some(Platform::Desktop)).0, Support::Full);
        assert_eq!(backdrop_support(Some(Platform::Ios)).0, Support::None);
        assert_eq!(backdrop_support(None).0, Support::None);
    }
}
