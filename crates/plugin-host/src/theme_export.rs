//! A theme written back out as a `.theme.json` or `.theme.css` file, for
//! the theme editor's export.
//!
//! The JSON form is the theme file itself: a JSON theme as it is, a CSS
//! theme compiled, a Discord theme imported. It loses nothing. The CSS form
//! holds tokens, the palette's result, dark and light values, style rules
//! and `radius-scale`, with the theme's default variant. It has no
//! variants, tint, fonts, files, background, icons, sounds, `when` layers
//! or rule fallbacks, so those are left out and [`Export::dropped`] names
//! them.

use std::fmt::Write as _;

use anyhow::{Context, Result};
use serde_json::Value as Json;

use crate::model::style::{Fill, Mode, StyleProps, StyleRule};
use crate::model::{SurfaceStyle, ThemeValue};
use crate::theme::{Layer, Theme};

/// A theme file written out.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    pub text: String,
    /// What the file can't hold, a line each.
    pub dropped: Vec<String>,
}

/// The theme file `bytes` as format 2 JSON: as it is when it is JSON, else
/// compiled from its CSS.
pub fn to_json(bytes: &[u8]) -> Result<Export> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let json: Json = if crate::theme_import::is_discord_theme(bytes) {
        crate::theme_import::import(std::str::from_utf8(bytes)?, &[])?.json
    } else if crate::theme_css::is_css(bytes) {
        crate::theme_css::compile(std::str::from_utf8(bytes).context("a CSS theme is UTF-8")?)?
    } else {
        serde_json::from_slice(bytes).context("a theme file is JSON")?
    };
    let mut text = serde_json::to_string_pretty(&json)?;
    text.push('\n');
    Ok(Export {
        text,
        dropped: Vec::new(),
    })
}

fn surface_rule(surface: &str, s: &SurfaceStyle) -> StyleRule {
    StyleRule {
        select: crate::model::style::Selector {
            surface: surface.to_string(),
            state: None,
        },
        props: StyleProps {
            background: s.background.map(Fill::Solid),
            radius: s.radius,
            opacity: s.opacity,
            hidden: s.hidden,
            ..StyleProps::default()
        },
        fallback: StyleProps::default(),
        transition: None,
    }
}

fn css_value(v: &ThemeValue) -> String {
    match v {
        ThemeValue::Color(c) => c.to_hex(),
        ThemeValue::Length(n) => format!("{n}px"),
        ThemeValue::Font(f) => format!("\"{}\"", f.replace('"', "")),
        ThemeValue::Choice(k) => k.clone(),
    }
}

/// A rule's properties as CSS declarations.
fn css_props(p: &StyleProps) -> Vec<String> {
    let mut out = Vec::new();
    match p.background {
        Some(Fill::Solid(c)) => out.push(format!("background: {}", c.to_hex())),
        Some(Fill::Linear { angle, from, to }) => out.push(format!(
            "background: linear-gradient({angle}deg, {}, {})",
            from.to_hex(),
            to.to_hex()
        )),
        None => {}
    }
    if let Some(b) = p.border {
        out.push(format!("border: {}px solid {}", b.width, b.color.to_hex()));
    }
    if let Some(r) = p.radius {
        out.push(format!("border-radius: {r}px"));
    }
    if let Some(s) = p.shadow {
        out.push(format!(
            "box-shadow: {}px {}px {}px {}px {}",
            s.x,
            s.y,
            s.blur,
            s.spread,
            s.color.to_hex()
        ));
    }
    if let Some(o) = p.opacity {
        out.push(format!("opacity: {o}"));
    }
    if let Some(c) = p.color {
        out.push(format!("color: {}", c.to_hex()));
    }
    if let Some(r) = p.backdrop_blur {
        out.push(format!("backdrop-filter: blur({r}px)"));
    }
    if let Some(w) = p.width {
        out.push(format!("width: {w}px"));
    }
    if let Some(o) = p.order {
        out.push(format!("order: {o}"));
    }
    if p.hidden {
        out.push("display: none".into());
    }
    out
}

fn css_block(out: &mut String, selector: &str, decls: &[String]) {
    if decls.is_empty() {
        return;
    }
    let _ = writeln!(out, "{selector} {{");
    for d in decls {
        let _ = writeln!(out, "  {d};");
    }
    out.push_str("}\n");
}

/// What of `l` the CSS form can't hold, a line each.
fn not_in_css(theme: &Theme, l: &Layer) -> Vec<String> {
    let mut out = Vec::new();
    if !theme.variants.is_empty() {
        out.push(format!(
            "Only the default variant, {}, is in the CSS form.",
            theme.variants[theme.default_variant].label
        ));
    }
    let mut missing: Vec<String> = Vec::new();
    let mut lacks = |what: &str, has: bool| {
        if has {
            missing.push(what.to_string());
        }
    };
    lacks("the tint", l.tint.is_some());
    lacks("fonts", !l.fonts.is_empty());
    lacks("the background image", l.background.is_some());
    lacks("icons", !l.icons.is_empty());
    lacks("sounds", !l.sounds.is_empty());
    lacks("`when` layers", !l.when.is_empty());
    lacks("the theme's files", !l.assets.is_empty());
    lacks(
        "style rules' fallbacks",
        std::iter::once(l)
            .chain(l.modes.values())
            .any(|m| m.styles.iter().any(|r| !r.fallback.is_empty())),
    );
    lacks(
        "moves (`move-to`)",
        std::iter::once(l)
            .chain(l.modes.values())
            .any(|m| m.styles.iter().any(|r| r.props.move_to.is_some())),
    );
    lacks("`updates`", theme.updates.is_some());
    if !missing.is_empty() {
        out.push(format!(
            "The CSS form has no {}: export as .theme.json to keep them.",
            crate::review::and_list(&missing)
        ));
    }
    out
}

/// `theme` as a `.theme.css`, with its default variant.
pub fn to_css(theme: &Theme) -> Export {
    let mut l = theme.resolved(None);
    let dropped = not_in_css(theme, &l);
    // A format 1 surface style is a style rule here.
    let surfaces = std::mem::take(&mut l.surfaces);
    l.styles
        .splice(0..0, surfaces.iter().map(|(s, st)| surface_rule(s, st)));
    let mut out = String::new();
    let line = |s: &str| s.replace("*/", "* /").replace('\n', " ");
    let _ = writeln!(out, "/* @id {}", theme.id);
    let _ = writeln!(out, "   @name {}", line(&theme.name));
    let _ = write!(out, "   @version {}", theme.version);
    if !theme.description.is_empty() {
        let _ = write!(out, "\n   @description {}", line(&theme.description));
    }
    if let Some(a) = theme.authors.first() {
        let _ = write!(out, "\n   @author {}", line(a));
    }
    out.push_str(" */\n");
    let tokens = |m: &Layer| -> Vec<String> {
        let mut d: Vec<String> = m
            .tokens
            .iter()
            .map(|(k, v)| format!("--{k}: {}", css_value(v)))
            .collect();
        if let Some(x) = m.radius_scale {
            d.push(format!("--radius-scale: {x}"));
        }
        d
    };
    css_block(&mut out, ":root", &tokens(&l));
    for mode in [Mode::Dark, Mode::Light] {
        if let Some(m) = l.modes.get(&mode) {
            css_block(&mut out, &format!(".theme-{}", mode.as_str()), &tokens(m));
        }
    }
    for r in &l.styles {
        css_block(&mut out, &r.select.to_string(), &css_props(&r.props));
    }
    for mode in [Mode::Dark, Mode::Light] {
        if let Some(m) = l.modes.get(&mode) {
            for r in &m.styles {
                css_block(
                    &mut out,
                    &format!(".theme-{} {}", mode.as_str(), r.select),
                    &css_props(&r.props),
                );
            }
        }
    }
    Export { text: out, dropped }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Color;

    const THEME: &str = r##"{"rekindle-theme": 2, "id": "local.test", "name": "Test theme", "version": "1.2.0",
        "description": "Two modes.", "authors": ["someone"],
        "tokens": {"background-base-low": "#101418", "radius-md": 10, "font-primary": "Inter", "density": "compact"},
        "radius-scale": 1.5,
        "dark": {"tokens": {"text-default": "#eeeeee"}, "styles": [{"select": "guild-list", "radius": 6}]},
        "light": {"tokens": {"text-default": "#111111"}},
        "styles": [{"select": "channel-list", "background": {"linear": 180, "stops": ["#000000cc", "#20202099"]},
                    "border": {"width": 1, "color": "#ffffff22"}, "radius": 12, "shadow": [0, 4, 24, 0, "#00000066"],
                    "opacity": 0.9, "color": "#ffeeaa"},
                   {"select": "nitro-upsell", "hidden": true}]}"##;

    #[test]
    fn both_forms_read_back_as_the_same_theme() {
        let t = crate::theme::parse(THEME.as_bytes()).unwrap();
        let want = t.resolved(None);
        let css = to_css(&t);
        assert!(css.dropped.is_empty(), "{:?}", css.dropped);
        for text in [to_json(THEME.as_bytes()).unwrap().text, css.text.clone()] {
            let back = crate::theme::parse(text.as_bytes())
                .unwrap_or_else(|err| panic!("{err:#}\n{text}"));
            assert_eq!(back.resolved(None), want, "{text}");
            assert_eq!(back.name, t.name);
            assert_eq!(back.authors, t.authors);
        }
        // The CSS form compiled back to JSON is the same theme too.
        let json = to_json(css.text.as_bytes()).unwrap();
        assert_eq!(
            crate::theme::parse(json.text.as_bytes())
                .unwrap()
                .resolved(None),
            want
        );
    }

    #[test]
    fn what_the_css_form_cant_hold_is_said() {
        let t = crate::theme::parse(
            br##"{"rekindle-theme": 1, "id": "local.old", "name": "Old", "version": "1.0.0",
                 "tint": {"color": "#6d8cff", "amount": 0.06},
                 "surfaces": {"member-list": {"hidden": true}},
                 "variants": [{"name": "a"}, {"name": "b", "tokens": {"background-base-low": "#000000"}}],
                 "default-variant": "b"}"##,
        )
        .unwrap();
        let e = to_css(&t);
        assert_eq!(e.dropped.len(), 2, "{:?}", e.dropped);
        assert!(e.dropped[1].contains("the tint"), "{:?}", e.dropped);
        let back = crate::theme::parse(e.text.as_bytes())
            .unwrap()
            .resolved(None);
        assert_eq!(
            back.tokens["background-base-low"],
            ThemeValue::Color(Color::hex(0))
        );
        assert!(back.styles[0].props.hidden);
    }
}
