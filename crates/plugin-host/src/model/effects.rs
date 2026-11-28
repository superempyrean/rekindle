//! Full-window effects (theme format 2's `effects`): a short list of
//! post-processing passes a platform draws over the client's frame, after
//! the surfaces and under nothing.
//!
//! The built-in kinds carry no files: [`Effect::Grain`] adds animated
//! noise, [`Effect::Vignette`] darkens the edges, [`Effect::ColorMatrix`]
//! shifts saturation, hue and sepia, and [`Effect::GradientOverlay`] blends
//! a gradient over the whole window. A `shader` kind (a WGSL pass) is a
//! later version; a theme that names one is read for its `fallback`, which
//! is drawn instead.
//!
//! Desktop draws the list as passes of the client's own renderer. The
//! phones draw the closest their compositor offers ([`effect_support`]).

use serde::{Deserialize, Serialize};

use super::Color;
use super::style::{Platform, Support};

/// Max effects in one layer.
pub const MAX_EFFECTS: usize = 16;

/// How a gradient overlay's colour combines with what is under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
}

impl Blend {
    fn parse(s: &str) -> Option<Blend> {
        Some(match s {
            "normal" => Blend::Normal,
            "multiply" => Blend::Multiply,
            "screen" => Blend::Screen,
            "overlay" => Blend::Overlay,
            "soft-light" => Blend::SoftLight,
            _ => return None,
        })
    }
}

/// One entry of a theme's `effects`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Effect {
    /// Animated noise over the window. `amount` is its strength, 0-1.
    Grain { amount: f32 },
    /// A darkening from the edges inward. `amount` is its strength, 0-1,
    /// and `color` the colour it darkens toward.
    Vignette { amount: f32, color: Color },
    /// A colour shift. `saturation` scales it (1 keeps it, 0 is grey),
    /// `hue` rotates it in degrees (-180 to 180), `sepia` mixes toward
    /// sepia, 0-1.
    ColorMatrix {
        saturation: f32,
        hue: f32,
        sepia: f32,
    },
    /// A gradient blended over the window. `radial` draws it from the
    /// centre; otherwise it runs at `angle` degrees, CSS's. `stops` is two
    /// or more colours.
    GradientOverlay {
        angle: f32,
        radial: bool,
        stops: Vec<Color>,
        blend: Blend,
    },
}

impl Effect {
    /// The kind's name in a theme file.
    pub fn kind(&self) -> &'static str {
        match self {
            Effect::Grain { .. } => "grain",
            Effect::Vignette { .. } => "vignette",
            Effect::ColorMatrix { .. } => "color-matrix",
            Effect::GradientOverlay { .. } => "gradient-overlay",
        }
    }
}

/// How much of `effect` `platform` draws. The kind doesn't change the
/// answer yet; it is taken so it can.
pub fn effect_support(platform: Option<Platform>, _effect: &Effect) -> (Support, &'static str) {
    use Platform::{Android, Desktop, Ios, Preview};
    match platform {
        Some(Desktop | Preview) => (Support::Full, ""),
        // The phones draw the closest their compositor's own filters offer:
        // grain and gradients as drawn layers, a colour matrix and vignette
        // through a render effect.
        Some(Android | Ios) => (
            Support::Approximate,
            "Effects are drawn with the platform's own filters, which may differ a little.",
        ),
        None => (Support::None, "This client draws no effects."),
    }
}

/// Read a theme file's `effects` (or a layer's): an array of effect
/// objects. An unknown kind is a warning and is skipped; a `shader` is read
/// for its `fallback`. A bad value is an error.
pub fn parse_effects(
    at: &str,
    raw: &serde_json::Value,
    warnings: &mut Vec<String>,
) -> Result<Vec<Effect>, String> {
    let list = raw
        .as_array()
        .ok_or_else(|| format!("{at}effects must be an array"))?;
    if list.len() > MAX_EFFECTS {
        return Err(format!(
            "{at}effects: {} effects; the limit is {MAX_EFFECTS}",
            list.len()
        ));
    }
    let mut out = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let here = format!("{at}effects[{i}]");
        if let Some(effect) = effect(&here, e, warnings)? {
            out.push(effect);
        }
    }
    Ok(out)
}

/// One effect, or `None` for one skipped with a warning.
fn effect(
    at: &str,
    raw: &serde_json::Value,
    warnings: &mut Vec<String>,
) -> Result<Option<Effect>, String> {
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("{at} must be an object with a `kind`"))?;
    let kind = obj
        .get("kind")
        .and_then(|k| k.as_str())
        .ok_or_else(|| format!("{at} has no `kind`"))?;
    match kind {
        "grain" => {
            reject_extra(at, obj, &["kind", "amount"])?;
            Ok(Some(Effect::Grain {
                amount: number(&format!("{at}.amount"), obj.get("amount"), 0.0, 1.0)?,
            }))
        }
        "vignette" => {
            reject_extra(at, obj, &["kind", "amount", "color"])?;
            Ok(Some(Effect::Vignette {
                amount: number(&format!("{at}.amount"), obj.get("amount"), 0.0, 1.0)?,
                color: match obj.get("color") {
                    None => Color::rgb(0, 0, 0),
                    Some(v) => color(&format!("{at}.color"), Some(v))?,
                },
            }))
        }
        "color-matrix" => {
            reject_extra(at, obj, &["kind", "saturation", "hue", "sepia"])?;
            let opt = |k: &str, lo, hi, dflt| match obj.get(k) {
                None => Ok(dflt),
                some => number(&format!("{at}.{k}"), some, lo, hi),
            };
            Ok(Some(Effect::ColorMatrix {
                saturation: opt("saturation", 0.0, 4.0, 1.0)?,
                hue: opt("hue", -180.0, 180.0, 0.0)?,
                sepia: opt("sepia", 0.0, 1.0, 0.0)?,
            }))
        }
        "gradient-overlay" => {
            reject_extra(at, obj, &["kind", "angle", "radial", "stops", "blend"])?;
            let stops = obj
                .get("stops")
                .and_then(|s| s.as_array())
                .filter(|s| s.len() >= 2)
                .ok_or_else(|| format!("{at}.stops must be two or more colours"))?;
            let stops = stops
                .iter()
                .enumerate()
                .map(|(j, c)| color(&format!("{at}.stops[{j}]"), Some(c)))
                .collect::<Result<Vec<_>, _>>()?;
            let radial = match obj.get("radial") {
                None => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| format!("{at}.radial must be true or false"))?,
            };
            let blend = match obj.get("blend") {
                None => Blend::Normal,
                Some(v) => {
                    let s = v
                        .as_str()
                        .ok_or_else(|| format!("{at}.blend must be a blend mode"))?;
                    Blend::parse(s).ok_or_else(|| {
                        format!(
                            "{at}.blend: `{s}` isn't a blend mode (normal, multiply, screen, overlay, soft-light)"
                        )
                    })?
                }
            };
            Ok(Some(Effect::GradientOverlay {
                angle: match obj.get("angle") {
                    None => 180.0,
                    some => number(&format!("{at}.angle"), some, -360.0, 360.0)?,
                },
                radial,
                stops,
                blend,
            }))
        }
        "shader" => {
            // A custom WGSL pass is a later version. The theme's `fallback`
            // effect is drawn in its place.
            warnings.push(format!(
                "{at}: this version of rekindle doesn't draw a custom shader; its `fallback` is drawn"
            ));
            match obj.get("fallback") {
                None => Ok(None),
                Some(f) => effect(&format!("{at}.fallback"), f, warnings),
            }
        }
        other => {
            warnings.push(format!(
                "{at}: rekindle has no effect `{other}`; it is skipped"
            ));
            Ok(None)
        }
    }
}

fn reject_extra(
    at: &str,
    obj: &serde_json::Map<String, serde_json::Value>,
    allowed: &[&str],
) -> Result<(), String> {
    if let Some(extra) = obj.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("{at}: unknown field `{extra}`"));
    }
    Ok(())
}

fn number(at: &str, v: Option<&serde_json::Value>, lo: f32, hi: f32) -> Result<f32, String> {
    let x = v
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| format!("{at} must be a number"))? as f32;
    if !(lo..=hi).contains(&x) {
        return Err(format!("{at} must be between {lo} and {hi}, not {x}"));
    }
    Ok(x)
}

fn color(at: &str, v: Option<&serde_json::Value>) -> Result<Color, String> {
    let s = v
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{at} must be a colour like \"#0b0d12\""))?;
    Color::parse(s)
        .ok_or_else(|| format!("{at}: `{s}` is not a colour (write #rrggbb or #rrggbbaa)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effects(json: &str) -> (Result<Vec<Effect>, String>, Vec<String>) {
        let mut w = Vec::new();
        let r = parse_effects("", &serde_json::from_str(json).unwrap(), &mut w);
        (r, w)
    }

    #[test]
    fn reads_the_built_in_effects() {
        let (r, w) = effects(
            r##"[{"kind": "grain", "amount": 0.03},
                 {"kind": "vignette", "amount": 0.4},
                 {"kind": "color-matrix", "saturation": 1.2, "hue": 20},
                 {"kind": "gradient-overlay", "radial": true, "stops": ["#8a6dff33", "#00000000"], "blend": "screen"}]"##,
        );
        let r = r.unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(r.len(), 4);
        assert_eq!(r[0], Effect::Grain { amount: 0.03 });
        assert!(matches!(r[1], Effect::Vignette { color, .. } if color == Color::rgb(0, 0, 0)));
        assert!(matches!(r[2], Effect::ColorMatrix { sepia, .. } if sepia == 0.0));
        assert!(
            matches!(&r[3], Effect::GradientOverlay { radial, stops, blend, .. }
                if *radial && stops.len() == 2 && *blend == Blend::Screen)
        );
    }

    #[test]
    fn a_shader_falls_back_and_unknown_kinds_warn() {
        let (r, w) = effects(
            r##"[{"kind": "shader", "wgsl": "x.wgsl", "fallback": {"kind": "grain", "amount": 0.05}},
                 {"kind": "sparkles", "amount": 1}]"##,
        );
        let r = r.unwrap();
        assert_eq!(r, vec![Effect::Grain { amount: 0.05 }]);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("custom shader"));
        assert!(w[1].contains("no effect `sparkles`"));
    }

    #[test]
    fn bad_values_are_errors() {
        let err = |j: &str| effects(j).0.unwrap_err();
        assert!(err(r#"[{"kind": "grain", "amount": 2}]"#).contains("between 0 and 1"));
        assert!(err(r#"[{"kind": "grain", "amount": 0.1, "x": 1}]"#).contains("unknown field"));
        assert!(
            err(r##"[{"kind": "gradient-overlay", "stops": ["#000000"]}]"##)
                .contains("two or more")
        );
        assert!(
            err(r##"[{"kind": "gradient-overlay", "stops": ["#000000", "#ffffff"], "blend": "glow"}]"##)
                .contains("isn't a blend mode")
        );
        assert!(err(r#"[{"amount": 1}]"#).contains("no `kind`"));
    }

    #[test]
    fn support_is_full_on_desktop() {
        let e = Effect::Grain { amount: 0.1 };
        assert_eq!(effect_support(Some(Platform::Desktop), &e).0, Support::Full);
        assert_eq!(
            effect_support(Some(Platform::Android), &e).0,
            Support::Approximate
        );
        assert_eq!(effect_support(None, &e).0, Support::None);
    }
}
