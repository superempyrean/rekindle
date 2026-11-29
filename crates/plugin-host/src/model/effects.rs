//! Full-window effects (theme format 2's `effects`): a short list of
//! post-processing passes a platform draws over the client's frame, after
//! the surfaces and under nothing.
//!
//! The built-in kinds carry no files: [`Effect::Grain`] adds animated
//! noise, [`Effect::Vignette`] darkens the edges, [`Effect::ColorMatrix`]
//! shifts saturation, hue and sepia, and [`Effect::GradientOverlay`] blends
//! a gradient over the whole window. [`Effect::Shader`] is a custom WGSL
//! pass, placed behind or over the UI or as a filter of what's under it,
//! with a built-in `fallback` for a platform that can't run it.
//!
//! Desktop draws the list as passes of the client's own renderer, custom
//! shaders included: the WGSL is translated to HLSL and compiled with the
//! client's own `D3DCompile`. The phones draw the built-in kinds through
//! their compositor and a shader's `fallback` in its place, until a later
//! version translates WGSL to AGSL and MSL ([`effect_support`]).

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

/// Where a custom shader draws in the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShaderPlace {
    /// Behind the UI, so the surfaces that are translucent show it.
    #[default]
    Behind,
    /// Over the UI.
    Over,
    /// A filter of what is under it: the pass reads the frame so far and
    /// replaces it.
    Filter,
}

impl ShaderPlace {
    fn parse(s: &str) -> Option<ShaderPlace> {
        Some(match s {
            "behind" => ShaderPlace::Behind,
            "over" => ShaderPlace::Over,
            "filter" => ShaderPlace::Filter,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ShaderPlace::Behind => "behind",
            ShaderPlace::Over => "over",
            ShaderPlace::Filter => "filter",
        }
    }
}

/// The primitives a targeted shader draws on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Primitive {
    /// Glyphs.
    Text,
    /// Fills: an element's background, with its rounded corners.
    Background,
    /// Box shadows.
    Shadow,
    /// Images and emoji.
    Image,
    /// Every primitive.
    All,
}

impl Primitive {
    fn parse(s: &str) -> Option<Primitive> {
        Some(match s {
            "text" => Primitive::Text,
            "background" => Primitive::Background,
            "shadow" => Primitive::Shadow,
            "image" => Primitive::Image,
            "all" => Primitive::All,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Primitive::Text => "text",
            Primitive::Background => "background",
            Primitive::Shadow => "shadow",
            Primitive::Image => "image",
            Primitive::All => "all",
        }
    }
}

/// What a shader is limited to: one kind of primitive, on one named surface
/// (`crate::model::ui::SURFACES`), or on every one when `surface` is `None`
/// (`"*"` in a theme file).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderTarget {
    pub primitive: Primitive,
    pub surface: Option<String>,
}

/// Max numbers in a shader's `params`.
pub const MAX_SHADER_PARAMS: usize = 4;

/// A custom shader's code: WGSL the theme carries, or a built-in shader
/// rekindle ships, by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShaderSource {
    /// A WGSL fragment, either inline or an asset path the host resolves
    /// against the theme's files when it draws.
    Wgsl(String),
    /// A built-in shader rekindle ships, by name.
    Builtin(String),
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
    /// A custom WGSL pass. `source` is the WGSL or a built-in's name,
    /// `place` where it draws, and `fallback` a built-in effect a platform
    /// draws when it can't run the shader. With a `target`, the shader draws
    /// on one kind of primitive instead, and `place` doesn't apply.
    /// `params` are up to four numbers the WGSL reads as `rk_param`.
    Shader {
        source: ShaderSource,
        place: ShaderPlace,
        fallback: Box<Effect>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<ShaderTarget>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        params: Vec<f32>,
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
            Effect::Shader { .. } => "shader",
        }
    }

    /// Whether the effect is a built-in kind (not a custom shader). A
    /// shader's `fallback` must be one.
    pub fn is_builtin(&self) -> bool {
        !matches!(self, Effect::Shader { .. })
    }

    /// The effect a `platform` draws for this one: the effect itself where
    /// the platform runs it, else a shader's `fallback` (which is a built-in
    /// kind, so it is drawn directly). A built-in effect is returned as is.
    pub fn for_platform(&self, platform: Option<Platform>) -> &Effect {
        match self {
            Effect::Shader { fallback, .. }
                if effect_support(platform, self).0 != Support::Full =>
            {
                fallback
            }
            e => e,
        }
    }
}

/// How much of `effect` `platform` draws.
pub fn effect_support(platform: Option<Platform>, effect: &Effect) -> (Support, &'static str) {
    use Platform::{Android, Desktop, Ios, Preview};
    // A custom shader runs on desktop, where the WGSL is translated to HLSL
    // and compiled with the client's own `D3DCompile`. The phones draw its
    // `fallback` until a later version translates WGSL to AGSL and MSL.
    if matches!(effect, Effect::Shader { .. }) {
        return match platform {
            Some(Desktop | Preview) => (Support::Full, ""),
            Some(Android | Ios) => (
                Support::None,
                "A custom shader is drawn as its fallback effect on this device.",
            ),
            None => (Support::None, "This client draws no shaders."),
        };
    }
    match platform {
        Some(Desktop | Preview) => (Support::Full, ""),
        // The phones draw a gradient over the app as a layer of the
        // client's own, which has no blend mode, and a vignette as a radial
        // one.
        Some(Android | Ios) => match effect {
            Effect::GradientOverlay { .. } | Effect::Vignette { .. } => (
                Support::Approximate,
                "Gradients and vignettes are drawn as a layer over the app, without a blend mode.",
            ),
            _ => (
                Support::None,
                "Grain and colour shifts aren't drawn on this device.",
            ),
        },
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
        "shader" => shader(at, obj, warnings).map(Some),
        other => {
            warnings.push(format!(
                "{at}: rekindle has no effect `{other}`; it is skipped"
            ));
            Ok(None)
        }
    }
}

/// One `shader` effect: its WGSL or built-in name, where it draws, and its
/// required built-in `fallback`.
fn shader(
    at: &str,
    obj: &serde_json::Map<String, serde_json::Value>,
    warnings: &mut Vec<String>,
) -> Result<Effect, String> {
    reject_extra(
        at,
        obj,
        &[
            "kind", "wgsl", "builtin", "place", "fallback", "target", "params",
        ],
    )?;
    let source = match (obj.get("wgsl"), obj.get("builtin")) {
        (Some(_), Some(_)) => return Err(format!("{at}: set `wgsl` or `builtin`, not both")),
        (Some(w), None) => ShaderSource::Wgsl(
            w.as_str()
                .ok_or_else(|| format!("{at}.wgsl must be WGSL source or an asset path"))?
                .to_string(),
        ),
        (None, Some(b)) => ShaderSource::Builtin(
            b.as_str()
                .ok_or_else(|| format!("{at}.builtin must be a built-in shader's name"))?
                .to_string(),
        ),
        (None, None) => return Err(format!("{at} has no `wgsl` or `builtin`")),
    };
    let place = match obj.get("place") {
        None => ShaderPlace::Behind,
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| format!("{at}.place must be behind, over or filter"))?;
            ShaderPlace::parse(s)
                .ok_or_else(|| format!("{at}.place: `{s}` isn't behind, over or filter"))?
        }
    };
    // The fallback is required and must be a built-in effect, so a platform
    // that can't run the shader always has one to draw.
    let fallback = obj
        .get("fallback")
        .ok_or_else(|| format!("{at} has no `fallback` (a built-in effect)"))?;
    let fallback = effect(&format!("{at}.fallback"), fallback, warnings)?
        .ok_or_else(|| format!("{at}.fallback isn't an effect this rekindle knows"))?;
    if !fallback.is_builtin() {
        return Err(format!("{at}.fallback can't be another shader"));
    }
    let target = match obj.get("target") {
        None => None,
        Some(t) => Some(target(&format!("{at}.target"), t)?),
    };
    let params = match obj.get("params") {
        None => Vec::new(),
        Some(v) => {
            let list = v
                .as_array()
                .filter(|l| l.len() <= MAX_SHADER_PARAMS)
                .ok_or_else(|| format!("{at}.params must be up to {MAX_SHADER_PARAMS} numbers"))?;
            list.iter()
                .enumerate()
                .map(|(i, n)| {
                    n.as_f64()
                        .map(|n| n as f32)
                        .ok_or_else(|| format!("{at}.params[{i}] must be a number"))
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    Ok(Effect::Shader {
        source,
        place,
        fallback: Box::new(fallback),
        target,
        params,
    })
}

/// A shader's `target`: `{"primitive": "text", "surface": "message.content"}`,
/// with `surface` `"*"` or left out for every surface.
fn target(at: &str, raw: &serde_json::Value) -> Result<ShaderTarget, String> {
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("{at} must be an object with a `primitive`"))?;
    reject_extra(at, obj, &["primitive", "surface"])?;
    let p = obj
        .get("primitive")
        .and_then(|p| p.as_str())
        .ok_or_else(|| format!("{at} has no `primitive`"))?;
    let primitive = Primitive::parse(p).ok_or_else(|| {
        format!("{at}.primitive: `{p}` isn't text, background, shadow, image or all")
    })?;
    let surface = match obj.get("surface").map(|v| v.as_str()) {
        None | Some(Some("*")) => None,
        Some(Some(s)) if crate::model::ui::SURFACES.contains(&s) => Some(s.to_string()),
        Some(Some(s)) => return Err(format!("{at}.surface: rekindle has no surface `{s}`")),
        Some(None) => return Err(format!("{at}.surface must be a surface's name or `*`")),
    };
    Ok(ShaderTarget { primitive, surface })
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
    fn a_shader_is_read_with_its_place_and_fallback() {
        let (r, w) = effects(
            r##"[{"kind": "shader", "place": "behind", "wgsl": "assets/aurora.wgsl",
                  "fallback": {"kind": "gradient-overlay", "radial": true,
                               "stops": ["#8a6dff33", "#00000000"]}}]"##,
        );
        let r = r.unwrap();
        assert!(w.is_empty(), "{w:?}");
        let Effect::Shader {
            source,
            place,
            fallback,
            ..
        } = &r[0]
        else {
            panic!("not a shader: {:?}", r[0]);
        };
        assert_eq!(*source, ShaderSource::Wgsl("assets/aurora.wgsl".into()));
        assert_eq!(*place, ShaderPlace::Behind);
        assert!(matches!(
            **fallback,
            Effect::GradientOverlay { radial: true, .. }
        ));
        assert!(fallback.is_builtin());
    }

    #[test]
    fn a_builtin_shader_names_a_shader() {
        let (r, _) = effects(
            r#"[{"kind": "shader", "builtin": "scanline", "place": "over",
                 "fallback": {"kind": "grain", "amount": 0.05}}]"#,
        );
        let r = r.unwrap();
        assert!(matches!(
            &r[0],
            Effect::Shader { source: ShaderSource::Builtin(n), place: ShaderPlace::Over, .. }
                if n == "scanline"
        ));
    }

    #[test]
    fn a_shader_falls_back_off_desktop() {
        let (r, _) = effects(
            r#"[{"kind": "shader", "builtin": "scanline",
                 "fallback": {"kind": "grain", "amount": 0.05}}]"#,
        );
        let shader = &r.unwrap()[0];
        // Desktop runs the shader itself; the phones draw the fallback.
        assert!(matches!(
            shader.for_platform(Some(Platform::Desktop)),
            Effect::Shader { .. }
        ));
        assert_eq!(
            shader.for_platform(Some(Platform::Android)),
            &Effect::Grain { amount: 0.05 }
        );
    }

    #[test]
    fn a_shader_needs_a_builtin_fallback_and_one_source() {
        let err = |j: &str| effects(j).0.unwrap_err();
        assert!(
            err(r#"[{"kind": "shader", "wgsl": "x"}]"#).contains("no `fallback`"),
            "missing fallback"
        );
        assert!(
            err(r#"[{"kind": "shader", "fallback": {"kind": "grain", "amount": 0.1}}]"#)
                .contains("no `wgsl` or `builtin`")
        );
        assert!(
            err(r#"[{"kind": "shader", "wgsl": "x", "builtin": "y",
                     "fallback": {"kind": "grain", "amount": 0.1}}]"#)
            .contains("not both")
        );
        assert!(
            err(r#"[{"kind": "shader", "wgsl": "x",
                     "fallback": {"kind": "shader", "wgsl": "y",
                                  "fallback": {"kind": "grain", "amount": 0.1}}}]"#)
            .contains("can't be another shader")
        );
        assert!(
            err(r#"[{"kind": "shader", "wgsl": "x", "place": "sideways",
                     "fallback": {"kind": "grain", "amount": 0.1}}]"#)
            .contains("isn't behind, over or filter")
        );
    }

    #[test]
    fn a_shader_can_target_a_primitive_on_a_surface() {
        let (r, w) = effects(
            r#"[{"kind": "shader", "builtin": "gradient-text", "params": [0.5, 2],
                 "target": {"primitive": "text", "surface": "message.content"},
                 "fallback": {"kind": "grain", "amount": 0.0}},
                {"kind": "shader", "builtin": "animated-background",
                 "target": {"primitive": "background", "surface": "*"},
                 "fallback": {"kind": "grain", "amount": 0.0}}]"#,
        );
        let r = r.unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert!(matches!(
            &r[0],
            Effect::Shader {
                target: Some(ShaderTarget { primitive: Primitive::Text, surface: Some(s) }),
                params,
                ..
            } if s == "message.content" && params == &[0.5, 2.0]
        ));
        assert!(matches!(
            &r[1],
            Effect::Shader {
                target: Some(ShaderTarget {
                    primitive: Primitive::Background,
                    surface: None
                }),
                ..
            }
        ));
        let err = |j: &str| effects(j).0.unwrap_err();
        assert!(
            err(
                r#"[{"kind": "shader", "builtin": "x", "target": {"primitive": "glyphs"},
                     "fallback": {"kind": "grain", "amount": 0.1}}]"#
            )
            .contains("isn't text, background")
        );
        assert!(
            err(r#"[{"kind": "shader", "builtin": "x", "target": {"primitive": "text", "surface": "sidebar"},
                     "fallback": {"kind": "grain", "amount": 0.1}}]"#)
            .contains("no surface `sidebar`")
        );
        assert!(
            err(
                r#"[{"kind": "shader", "builtin": "x", "params": [1, 2, 3, 4, 5],
                     "fallback": {"kind": "grain", "amount": 0.1}}]"#
            )
            .contains("up to 4 numbers")
        );
    }

    #[test]
    fn unknown_kinds_still_warn() {
        let (r, w) = effects(r#"[{"kind": "sparkles", "amount": 1}]"#);
        assert!(r.unwrap().is_empty());
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("no effect `sparkles`"));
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
        assert_eq!(effect_support(Some(Platform::Android), &e).0, Support::None);
        let g = Effect::GradientOverlay {
            angle: 0.0,
            radial: true,
            stops: Vec::new(),
            blend: Blend::Screen,
        };
        assert_eq!(
            effect_support(Some(Platform::Ios), &g).0,
            Support::Approximate
        );
        assert_eq!(effect_support(None, &e).0, Support::None);
    }
}
