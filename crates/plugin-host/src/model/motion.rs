//! Transitions between the values a surface's style rules give it (theme
//! format 2's `transition`), and the curves they follow.
//!
//! A rule's `transition` animates the surface into the rule's state: the
//! selector's state, or the surface's plain look for a rule without one. A
//! state whose rules have none uses the plain rule's. Changing back out of
//! a state uses the plain rule's transition, and the state's own where the
//! plain rule has none. A curve maps the time since the change to the
//! progress from the old value to the new one, 0 to 1. A spring can
//! overshoot past 1 before it settles.

use serde::{Deserialize, Serialize};

use super::style::{Platform, Property, Support};

/// The properties a transition animates.
pub const ANIMATED: [Property; 5] = [
    Property::Background,
    Property::Border,
    Property::Radius,
    Property::Opacity,
    Property::Color,
];

/// How a timed curve's progress maps to its value. The names and curves are
/// the phones' motion engine's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Easing {
    Linear,
    /// Quadratic.
    EaseIn,
    /// Quadratic.
    EaseOut,
    /// Quadratic.
    EaseInOut,
    EaseOutCubic,
    /// A CSS cubic Bezier through `(x1, y1, x2, y2)`.
    Bezier([f32; 4]),
}

impl Easing {
    const NAMES: [(&'static str, Easing); 5] = [
        ("linear", Easing::Linear),
        ("ease-in", Easing::EaseIn),
        ("ease-out", Easing::EaseOut),
        ("ease-in-out", Easing::EaseInOut),
        ("ease-out-cubic", Easing::EaseOutCubic),
    ];

    /// `t` is in `0..=1`.
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Easing::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Easing::Bezier([x1, y1, x2, y2]) => bezier(x1, y1, x2, y2, t),
        }
    }
}

/// The curve's `y` where its `x` is `t`: Newton's method for the
/// parameter, then bisection if it didn't converge.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let at = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let slope = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * a + 6.0 * u * s * (b - a) + 3.0 * s * s * (1.0 - b)
    };
    let mut s = t;
    for _ in 0..8 {
        let d = slope(x1, x2, s);
        if d.abs() < 1e-6 {
            break;
        }
        s -= (at(x1, x2, s) - t) / d;
    }
    if !(0.0..=1.0).contains(&s) || (at(x1, x2, s) - t).abs() > 1e-4 {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        s = t;
        for _ in 0..32 {
            if at(x1, x2, s) < t {
                lo = s;
            } else {
                hi = s;
            }
            s = f32::midpoint(lo, hi);
        }
    }
    at(y1, y2, s)
}

/// The time a transition takes, and its curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timing {
    /// `ms` milliseconds along `easing`.
    Curve { ms: u32, easing: Easing },
    /// A spring from rest: `mass` on a spring of `stiffness`, slowed by
    /// `damping`, which takes as long as it needs to settle.
    Spring {
        stiffness: f32,
        damping: f32,
        mass: f32,
    },
}

/// A spring is settled once it is this close to its end and stays there.
const SETTLED: f32 = 0.001;
/// The longest a transition runs.
pub const MAX_MS: u32 = 5000;

impl Timing {
    /// The progress `ms` milliseconds after the change, and whether the
    /// transition has ended. An ended transition is at 1.
    pub fn at(&self, ms: f32) -> (f32, bool) {
        let total = self.duration_ms();
        if ms >= total || total <= 0.0 {
            return (1.0, true);
        }
        let ms = ms.max(0.0);
        match *self {
            Timing::Curve { easing, .. } => (easing.apply(ms / total), false),
            Timing::Spring {
                stiffness,
                damping,
                mass,
            } => (spring(stiffness, damping, mass, ms / 1000.0), false),
        }
    }

    /// How long the transition runs: a spring's until its envelope is within
    /// [`SETTLED`] of the end, at most [`MAX_MS`].
    pub fn duration_ms(&self) -> f32 {
        match *self {
            Timing::Curve { ms, .. } => ms.min(MAX_MS) as f32,
            Timing::Spring {
                stiffness,
                damping,
                mass,
            } => {
                let w0 = (stiffness / mass).sqrt();
                let zeta = damping / (2.0 * (stiffness * mass).sqrt());
                // The slowest decay rate of the motion.
                let decay = if zeta < 1.0 {
                    zeta * w0
                } else {
                    w0 * (zeta - (zeta * zeta - 1.0).sqrt())
                };
                // The critically damped spring's `(1 + w0 t)` factor and an
                // underdamped one's amplitude above 1 settle a little later.
                let t = (1.0 / SETTLED).ln() / decay.max(1e-3) * 1.25;
                (t * 1000.0).min(MAX_MS as f32)
            }
        }
    }

    /// A named spring: `gentle`, `snappy` or `bouncy`.
    pub fn spring_named(name: &str) -> Option<Timing> {
        let (stiffness, damping) = match name {
            "gentle" => (120.0, 14.0),
            "snappy" => (300.0, 30.0),
            "bouncy" => (180.0, 12.0),
            _ => return None,
        };
        Some(Timing::Spring {
            stiffness,
            damping,
            mass: 1.0,
        })
    }

    /// The curve as `n + 1` samples, `0` to the end in equal steps, for a
    /// host that interpolates a table rather than evaluating the curve.
    pub fn samples(&self, n: usize) -> Vec<f32> {
        let total = self.duration_ms();
        (0..=n)
            .map(|i| self.at(total * i as f32 / n.max(1) as f32).0)
            .collect()
    }
}

/// The position of a spring from 0 to 1, starting at rest, `t` seconds in.
fn spring(stiffness: f32, damping: f32, mass: f32, t: f32) -> f32 {
    let w0 = (stiffness / mass).sqrt();
    let zeta = damping / (2.0 * (stiffness * mass).sqrt());
    if (zeta - 1.0).abs() < 1e-4 {
        return 1.0 - (-w0 * t).exp() * (1.0 + w0 * t);
    }
    if zeta < 1.0 {
        let wd = w0 * (1.0 - zeta * zeta).sqrt();
        let e = (-zeta * w0 * t).exp();
        return 1.0 - e * ((wd * t).cos() + zeta * w0 / wd * (wd * t).sin());
    }
    let root = (zeta * zeta - 1.0).sqrt();
    let r1 = -w0 * (zeta - root);
    let r2 = -w0 * (zeta + root);
    1.0 - (r2 * (r1 * t).exp() - r1 * (r2 * t).exp()) / (r2 - r1)
}

/// A rule's `transition`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    /// The properties animated. A theme that names none animates every one
    /// of [`ANIMATED`].
    pub properties: Vec<Property>,
    pub timing: Timing,
}

impl Transition {
    pub fn animates(&self, p: Property) -> bool {
        self.properties.contains(&p)
    }
}

/// What `platform` animates of `property`, and what it does instead.
pub fn transition_support(
    platform: Option<Platform>,
    property: Property,
) -> (Support, &'static str) {
    use Platform::{Android, Desktop, Ios};
    use Property::{Background, Border, Color, Opacity, Radius};
    let none = (
        Support::None,
        "Transitions aren't drawn on this device; the surface changes at once.",
    );
    match (platform, property) {
        // The phones ease a state's look on the client's motion engine, a
        // button's through its own worklet and a row's or a selection's
        // through one of rekindle's. The engine moves one radius a view, so
        // corners that differ at rest change at once.
        (Some(Desktop), Background | Border | Radius | Color)
        | (Some(Android | Ios), Background | Opacity) => (Support::Full, ""),
        // The frames of a transition change what the client drew last,
        // which holds the surface's own fill, border and text, not its
        // children's.
        (Some(Desktop), Opacity) => (
            Support::Approximate,
            "During an opacity transition the surface's children keep their opacity, and take the new one when it ends.",
        ),
        (Some(Android | Ios), Radius) => (
            Support::Approximate,
            "A radius eases where the surface's corners are equal; corners that differ change at once.",
        ),
        (Some(Android | Ios), Border) => (
            Support::Approximate,
            "A border's colour eases and its width changes at once.",
        ),
        (Some(Android | Ios), Color) => (
            Support::Approximate,
            "A text's colour eases on the text a rule selects; the text inside another part changes at once.",
        ),
        _ => none,
    }
}

/// Read a rule's `transition`: `{"properties": [...], "ms": 200, "easing":
/// "ease-out"}` or `{"spring": "gentle"}`. A property that isn't animated is
/// a warning and is left out.
pub fn parse(
    at: &str,
    v: &serde_json::Value,
    warnings: &mut Vec<String>,
) -> Result<Transition, String> {
    let o = v.as_object().ok_or_else(|| {
        format!("{at} must be {{\"ms\": n, \"easing\": e}} or {{\"spring\": name}}")
    })?;
    if let Some(extra) = o
        .keys()
        .find(|k| !["properties", "ms", "easing", "spring"].contains(&k.as_str()))
    {
        return Err(format!("{at}: unknown field `{extra}`"));
    }
    let mut properties = Vec::new();
    match o.get("properties") {
        None => properties.extend(ANIMATED),
        Some(list) => {
            let list = list
                .as_array()
                .ok_or_else(|| format!("{at}.properties must be an array of names"))?;
            for (i, p) in list.iter().enumerate() {
                let name = p
                    .as_str()
                    .ok_or_else(|| format!("{at}.properties[{i}] must be a name"))?;
                match ANIMATED.iter().find(|q| q.as_str() == name) {
                    Some(q) if !properties.contains(q) => properties.push(*q),
                    Some(_) => {}
                    None if super::style::Property::ALL
                        .iter()
                        .any(|q| q.as_str() == name) =>
                    {
                        warnings.push(format!(
                            "{at}.properties[{i}]: `{name}` isn't animated; it changes at once"
                        ));
                    }
                    None => {
                        return Err(format!("{at}.properties[{i}]: unknown property `{name}`"));
                    }
                }
            }
        }
    }
    let timing = match (o.get("spring"), o.get("ms")) {
        (Some(_), Some(_)) => return Err(format!("{at} takes `ms` or `spring`, not both")),
        (Some(s), None) => {
            if o.contains_key("easing") {
                return Err(format!("{at}: a spring has no `easing`"));
            }
            spring_of(&format!("{at}.spring"), s)?
        }
        (None, Some(ms)) => {
            let ms = ms
                .as_u64()
                .filter(|ms| *ms <= u64::from(MAX_MS))
                .ok_or_else(|| format!("{at}.ms must be a whole number from 0 to {MAX_MS}"))?;
            let easing = match o.get("easing") {
                None => Easing::EaseOut,
                Some(e) => easing(&format!("{at}.easing"), e)?,
            };
            Timing::Curve {
                ms: ms as u32,
                easing,
            }
        }
        (None, None) => return Err(format!("{at} needs `ms` or `spring`")),
    };
    Ok(Transition { properties, timing })
}

fn easing(at: &str, v: &serde_json::Value) -> Result<Easing, String> {
    if let Some(name) = v.as_str() {
        return Easing::NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, e)| *e)
            .ok_or_else(|| {
                format!(
                    "{at}: `{name}` isn't an easing (linear, ease-in, ease-out, ease-in-out, ease-out-cubic or [x1, y1, x2, y2])"
                )
            });
    }
    let a = v
        .as_array()
        .filter(|a| a.len() == 4)
        .ok_or_else(|| format!("{at} must be a name or [x1, y1, x2, y2]"))?;
    let mut p = [0f32; 4];
    for (i, x) in a.iter().enumerate() {
        let x = x
            .as_f64()
            .ok_or_else(|| format!("{at}[{i}] must be a number"))? as f32;
        // The x of each control point stays in 0..=1, as in CSS, so the
        // curve is a function of time.
        let range = if i % 2 == 0 { 0.0..=1.0 } else { -2.0..=3.0 };
        if !range.contains(&x) {
            return Err(format!(
                "{at}[{i}] must be between {} and {}, not {x}",
                range.start(),
                range.end()
            ));
        }
        p[i] = x;
    }
    Ok(Easing::Bezier(p))
}

fn spring_of(at: &str, v: &serde_json::Value) -> Result<Timing, String> {
    if let Some(name) = v.as_str() {
        return Timing::spring_named(name)
            .ok_or_else(|| format!("{at}: `{name}` isn't a spring (gentle, snappy or bouncy)"));
    }
    let o = v.as_object().ok_or_else(|| {
        format!("{at} must be a name or {{\"stiffness\": n, \"damping\": n, \"mass\": n}}")
    })?;
    if let Some(extra) = o
        .keys()
        .find(|k| !["stiffness", "damping", "mass"].contains(&k.as_str()))
    {
        return Err(format!("{at}: unknown field `{extra}`"));
    }
    let num = |name: &str, lo: f32, hi: f32, default: Option<f32>| -> Result<f32, String> {
        let here = format!("{at}.{name}");
        let x = match (o.get(name), default) {
            (None, Some(d)) => return Ok(d),
            (None, None) => return Err(format!("{here} is missing")),
            (Some(v), _) => {
                v.as_f64()
                    .ok_or_else(|| format!("{here} must be a number"))? as f32
            }
        };
        if !(lo..=hi).contains(&x) {
            return Err(format!("{here} must be between {lo} and {hi}, not {x}"));
        }
        Ok(x)
    };
    Ok(Timing::Spring {
        stiffness: num("stiffness", 1.0, 2000.0, None)?,
        damping: num("damping", 0.5, 500.0, None)?,
        mass: num("mass", 0.1, 10.0, Some(1.0))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> (Result<Transition, String>, Vec<String>) {
        let mut w = Vec::new();
        let r = parse("t", &serde_json::from_str(json).unwrap(), &mut w);
        (r, w)
    }

    #[test]
    fn a_curve_runs_its_milliseconds() {
        let t = read(r#"{"properties": ["background", "radius"], "ms": 200, "easing": "linear"}"#)
            .0
            .unwrap();
        assert_eq!(t.properties, [Property::Background, Property::Radius]);
        assert!((t.timing.at(100.0).0 - 0.5).abs() < 1e-6);
        assert_eq!(t.timing.at(200.0), (1.0, true));
        assert!(!t.timing.at(199.0).1);
        // No properties named is every animated one, ease-out by default.
        let t = read(r#"{"ms": 150}"#).0.unwrap();
        assert_eq!(t.properties, ANIMATED);
        assert!(t.timing.at(75.0).0 > 0.5);
    }

    #[test]
    fn a_spring_overshoots_and_settles() {
        let t = read(r#"{"spring": "bouncy"}"#).0.unwrap();
        let total = t.timing.duration_ms();
        assert!(total > 300.0 && total < MAX_MS as f32, "{total}");
        let peak = (1..100)
            .map(|i| t.timing.at(total * i as f32 / 100.0).0)
            .fold(0.0f32, f32::max);
        assert!(peak > 1.05, "{peak}");
        assert!((t.timing.at(total * 0.99).0 - 1.0).abs() < 0.01);
        let gentle = Timing::spring_named("gentle").unwrap();
        assert!(gentle.at(0.0).0.abs() < 1e-6);
        let stiff = read(r#"{"spring": {"stiffness": 400, "damping": 40}}"#)
            .0
            .unwrap();
        assert!(stiff.timing.duration_ms() < gentle.duration_ms());
    }

    #[test]
    fn bezier_matches_its_end_points_and_css_ease() {
        let ease = Easing::Bezier([0.25, 0.1, 0.25, 1.0]);
        assert!(ease.apply(0.0).abs() < 1e-4);
        assert!((ease.apply(1.0) - 1.0).abs() < 1e-4);
        // CSS `ease` at half time is about 0.8024.
        assert!(
            (ease.apply(0.5) - 0.8024).abs() < 2e-3,
            "{}",
            ease.apply(0.5)
        );
        let samples = Timing::Curve {
            ms: 100,
            easing: ease,
        }
        .samples(4);
        assert_eq!(samples.len(), 5);
        assert!((samples[4] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn bad_transitions_are_errors_and_still_properties_warnings() {
        let err = |j: &str| read(j).0.unwrap_err();
        assert!(err(r#"{"ms": 9000}"#).contains("0 to 5000"));
        assert!(err(r#"{"ms": 100, "spring": "gentle"}"#).contains("not both"));
        assert!(err(r#"{"easing": "linear"}"#).contains("needs"));
        assert!(err(r#"{"ms": 100, "easing": "wobble"}"#).contains("isn't an easing"));
        assert!(err(r#"{"spring": "limp"}"#).contains("isn't a spring"));
        assert!(err(r#"{"ms": 100, "properties": ["glow"]}"#).contains("unknown property"));
        assert!(err(r#"{"ms": 100, "easing": [2, 0, 1, 1]}"#).contains("between 0 and 1"));
        let (t, w) = read(r#"{"ms": 100, "properties": ["shadow", "opacity"]}"#);
        assert_eq!(t.unwrap().properties, [Property::Opacity]);
        assert_eq!(w.len(), 1, "{w:?}");
    }

    #[test]
    fn each_platform_says_what_it_animates() {
        let desktop = Some(Platform::Desktop);
        assert_eq!(
            transition_support(desktop, Property::Background).0,
            Support::Full
        );
        assert_eq!(
            transition_support(desktop, Property::Opacity).0,
            Support::Approximate
        );
        assert_eq!(
            transition_support(Some(Platform::Android), Property::Radius).0,
            Support::Approximate
        );
        assert_eq!(
            transition_support(Some(Platform::Preview), Property::Radius).0,
            Support::None
        );
    }
}
