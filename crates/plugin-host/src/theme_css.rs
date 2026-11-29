//! Theme files written as CSS (`.theme.css`), compiled to the JSON of
//! [`crate::theme`] format 2 and checked as one.
//!
//! ```css
//! /* @id dev.you.nebula
//!    @name Nebula
//!    @version 1.0.0
//!    @description Purple, with frosted side bars. */
//! :root {
//!   --palette-base: #12101c;
//!   --palette-accent: #8a6dff;
//!   --radius-md: 10px;
//! }
//! .theme-light { --palette-base: #f4f1ff; }
//! channel-list {
//!   background: linear-gradient(180deg, #0b0d12e6, #1b1430cc);
//!   border: 1px solid #8a6dff55;
//!   border-radius: 12px;
//!   box-shadow: 0 4px 24px 0 #00000066;
//!   opacity: 0.95;
//! }
//! .theme-dark guild-list:hover { background: var(--hover); }
//! nitro-upsell { display: none; }
//! ```
//!
//! - The first comment's `@id`, `@name`, `@version`, `@description` and
//!   `@author` lines are the header.
//! - `:root`, `.theme-dark` and `.theme-light` hold custom properties:
//!   `--<token>` sets a token, `--palette-<colour>` a palette colour, and
//!   any other `--name` is a variable for `var(--name)` or
//!   `var(--name, fallback)`.
//! - Any other selector is a style rule on a named surface, alone or after
//!   `.theme-dark` or `.theme-light`. Its properties are `background`,
//!   `border`, `border-radius`, `box-shadow`, `opacity`, `display: none`,
//!   `width` and `order`.
//!
//! Colours are `#rrggbb` or `#rrggbbaa`, lengths numbers with or without
//! `px`.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value as Json, json};

/// Whether `text` (a theme file with no `{` first) is a CSS theme.
pub fn is_css(bytes: &[u8]) -> bool {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map_or(&[][..], |i| &bytes[i..]);
    start.starts_with(b"/*") || start.starts_with(b":root") || start.starts_with(b".theme-")
}

/// Compile a CSS theme to the JSON of a format 2 theme file.
pub fn compile(text: &str) -> Result<Json> {
    let (header, body) = header(text)?;
    let body = strip_comments(body);
    let mut theme = Map::new();
    theme.insert("rekindle-theme".into(), json!(2));
    for key in ["id", "name", "version"] {
        let v = header
            .get(key)
            .with_context(|| format!("the first comment has no `@{key}`"))?;
        theme.insert(key.into(), json!(v));
    }
    if let Some(d) = header.get("description") {
        theme.insert("description".into(), json!(d));
    }
    if let Some(a) = header.get("author") {
        theme.insert("authors".into(), json!([a]));
    }

    let blocks = blocks(&body)?;
    // Variables first, so a rule can use one declared after it.
    let mut vars: BTreeMap<(Scope, String), String> = BTreeMap::new();
    for b in &blocks {
        if let Some(scope) = custom_scope(&b.selector) {
            for (k, v) in &b.decls {
                if let Some(name) = k.strip_prefix("--") {
                    vars.insert((scope, name.to_string()), v.clone());
                }
            }
        }
    }
    let mut values: BTreeMap<Scope, Map<String, Json>> = BTreeMap::new();
    for b in &blocks {
        let at = format!("`{}`", b.selector);
        if let Some(scope) = custom_scope(&b.selector) {
            let out = values.entry(scope).or_default();
            for (k, v) in &b.decls {
                let Some(name) = k.strip_prefix("--") else {
                    bail!("{at}: `{k}` isn't a custom property (write `--{k}`)");
                };
                let v = resolve(v, scope, &vars).with_context(|| format!("{at} {k}"))?;
                if name == "radius-scale" {
                    out.insert("radius-scale".into(), token_value(&v));
                } else if let Some(colour) = name.strip_prefix("palette-") {
                    entry(out, "palette").insert(colour.into(), json!(v));
                } else if crate::theme::is_token(name) {
                    entry(out, "tokens").insert(name.into(), token_value(&v));
                }
            }
            continue;
        }
        let (scope, select) = match b.selector.split_once(char::is_whitespace) {
            Some((".theme-dark", rest)) => (Scope::Dark, rest.trim()),
            Some((".theme-light", rest)) => (Scope::Light, rest.trim()),
            _ => (Scope::Root, b.selector.as_str()),
        };
        if select.contains(|c: char| c.is_whitespace() || c == '>' || c == ',') {
            bail!("{at}: a rule names one surface, as `channel-list` or `channel-list:hover`");
        }
        let mut rule = Map::new();
        rule.insert("select".into(), json!(select));
        for (k, v) in &b.decls {
            let v = resolve(v, scope, &vars).with_context(|| format!("{at} {k}"))?;
            let (key, value) = property(k, &v).with_context(|| format!("{at} {k}"))?;
            rule.insert(key.into(), value);
        }
        let out = values.entry(scope).or_default();
        match out
            .entry("styles")
            .or_insert_with(|| Json::Array(Vec::new()))
        {
            Json::Array(a) => a.push(Json::Object(rule)),
            _ => unreachable!("styles is an array"),
        }
    }
    for (scope, v) in values {
        match scope {
            Scope::Root => theme.extend(v),
            Scope::Dark => {
                theme.insert("dark".into(), Json::Object(v));
            }
            Scope::Light => {
                theme.insert("light".into(), Json::Object(v));
            }
        }
    }
    Ok(Json::Object(theme))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Scope {
    Root,
    Dark,
    Light,
}

fn custom_scope(selector: &str) -> Option<Scope> {
    match selector {
        ":root" => Some(Scope::Root),
        ".theme-dark" => Some(Scope::Dark),
        ".theme-light" => Some(Scope::Light),
        _ => None,
    }
}

fn entry<'a>(m: &'a mut Map<String, Json>, key: &str) -> &'a mut Map<String, Json> {
    match m.entry(key).or_insert_with(|| Json::Object(Map::new())) {
        Json::Object(o) => o,
        _ => unreachable!("an object"),
    }
}

/// `@key value` lines of the first comment, and the text after it.
fn header(text: &str) -> Result<(BTreeMap<String, String>, &str)> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    let Some(rest) = t.strip_prefix("/*") else {
        bail!("a CSS theme starts with a comment holding its `@id`, `@name` and `@version`");
    };
    let end = rest.find("*/").context("the first comment isn't closed")?;
    let mut out = BTreeMap::new();
    for line in rest[..end].lines() {
        let line = line.trim().trim_start_matches('*').trim();
        if let Some(tag) = line.strip_prefix('@') {
            let (k, v) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
            out.insert(k.to_string(), v.trim().to_string());
        }
    }
    Ok((out, &rest[end + 2..]))
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i + 2..]
            .find("*/")
            .map_or("", |j| &rest[i + 2 + j + 2..]);
    }
    out.push_str(rest);
    out
}

struct Block {
    selector: String,
    decls: Vec<(String, String)>,
}

fn blocks(body: &str) -> Result<Vec<Block>> {
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let rest_trim = rest.trim_start();
        if rest_trim.is_empty() {
            return Ok(out);
        }
        let open = rest_trim
            .find('{')
            .with_context(|| format!("`{}` has no `{{`", first_line(rest_trim)))?;
        let close = rest_trim[open..]
            .find('}')
            .map(|c| c + open)
            .with_context(|| format!("`{}` isn't closed", rest_trim[..open].trim()))?;
        let selector = rest_trim[..open]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if selector.is_empty() {
            bail!("a block has no selector");
        }
        let mut decls = Vec::new();
        for d in rest_trim[open + 1..close].split(';') {
            let d = d.trim();
            if d.is_empty() {
                continue;
            }
            let (k, v) = d
                .split_once(':')
                .with_context(|| format!("`{selector}`: `{d}` isn't `name: value`"))?;
            decls.push((k.trim().to_string(), v.trim().to_string()));
        }
        out.push(Block { selector, decls });
        rest = &rest_trim[close + 1..];
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("").trim()
}

/// `value` with each `var(--name)` or `var(--name, fallback)` replaced, the
/// mode's variables first and then `:root`'s.
fn resolve(value: &str, scope: Scope, vars: &BTreeMap<(Scope, String), String>) -> Result<String> {
    let mut out = value.to_string();
    for _ in 0..8 {
        let Some(i) = out.find("var(") else {
            return Ok(out);
        };
        let end = out[i..].find(')').context("`var(` isn't closed")? + i;
        let inner = &out[i + 4..end];
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        let name = name
            .strip_prefix("--")
            .context("`var()` names a `--property`")?;
        let found = vars
            .get(&(scope, name.to_string()))
            .or_else(|| vars.get(&(Scope::Root, name.to_string())))
            .map(String::as_str)
            .or(fallback)
            .with_context(|| format!("`--{name}` isn't declared"))?
            .to_string();
        out.replace_range(i..=end, &found);
    }
    bail!("`var()` refers to itself")
}

/// A token's value: a number (lengths, with or without `px`) or a string.
fn token_value(v: &str) -> Json {
    match number(v) {
        Some(n) => json!(n),
        None => json!(v.trim_matches(['"', '\''])),
    }
}

fn number(v: &str) -> Option<f64> {
    v.trim().trim_end_matches("px").trim().parse().ok()
}

fn num(v: &str) -> Result<Json> {
    number(v)
        .map(|n| json!(n))
        .with_context(|| format!("`{v}` isn't a number"))
}

/// A CSS property as the theme file's.
fn property(k: &str, v: &str) -> Result<(&'static str, Json)> {
    Ok(match k {
        "background" | "background-color" => ("background", background(v)?),
        "border" => {
            // `1px solid #rrggbb`: the style is ignored.
            let parts: Vec<&str> = v.split_whitespace().collect();
            let width = parts.iter().find_map(|p| number(p)).context("no width")?;
            let color = parts
                .iter()
                .find(|p| p.starts_with('#'))
                .context("no colour")?;
            ("border", json!({ "width": width, "color": color }))
        }
        "border-radius" => ("radius", num(v)?),
        "box-shadow" => {
            let parts: Vec<&str> = v.split_whitespace().collect();
            let color = parts
                .iter()
                .find(|p| p.starts_with('#'))
                .context("no colour")?;
            let n: Vec<f64> = parts.iter().filter_map(|p| number(p)).collect();
            let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
            ("shadow", json!([at(0), at(1), at(2), at(3), color]))
        }
        "opacity" => ("opacity", num(v)?),
        "color" => ("color", json!(v)),
        "display" if v == "none" => ("hidden", json!(true)),
        "width" => ("width", num(v)?),
        "order" => (
            "order",
            json!(
                v.trim()
                    .parse::<i64>()
                    .with_context(|| format!("`{v}` isn't a whole number"))?
            ),
        ),
        _ => bail!("rekindle doesn't draw `{k}: {v}`"),
    })
}

fn background(v: &str) -> Result<Json> {
    let Some(inner) = v
        .strip_prefix("linear-gradient(")
        .and_then(|r| r.strip_suffix(')'))
    else {
        return Ok(json!(v));
    };
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    let [angle, from, to] = parts.as_slice() else {
        bail!("a gradient is `linear-gradient(<deg>deg, <from>, <to>)`");
    };
    let angle: f64 = angle
        .trim_end_matches("deg")
        .parse()
        .with_context(|| format!("`{angle}` isn't an angle in degrees"))?;
    Ok(json!({ "linear": angle, "stops": [from, to] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEBULA: &str = r"/* @id dev.test.nebula
   @name Nebula
   @version 1.0.0
   @author someone */
:root {
  --palette-base: #12101c;
  --palette-accent: #8a6dff;
  --radius-md: 10px;
  --hover: #ffffff0a;
}
.theme-light { --palette-base: #f4f1ff; --hover: #0000000a; }
channel-list {
  background: linear-gradient(180deg, #0b0d12e6, #1b1430cc);
  border: 1px solid #8a6dff55;
  border-radius: 12px;
  box-shadow: 0 4px 24px 0 #00000066;
  opacity: 0.95;
}
/* a comment between rules */
.theme-light guild-list { background: var(--hover); }
nitro-upsell { display: none; }
";

    #[test]
    fn compiles_to_the_same_theme_model() {
        assert!(is_css(NEBULA.as_bytes()));
        let json = compile(NEBULA).unwrap();
        assert_eq!(json["palette"]["base"], "#12101c");
        assert_eq!(json["tokens"]["radius-md"], 10.0);
        assert!(json["tokens"].get("hover").is_none());
        assert_eq!(json["light"]["palette"]["base"], "#f4f1ff");
        assert_eq!(
            json["styles"][0]["shadow"],
            json!([0.0, 4.0, 24.0, 0.0, "#00000066"])
        );
        assert_eq!(json["styles"][0]["background"]["linear"], 180.0);
        assert_eq!(json["light"]["styles"][0]["background"], "#0000000a");
        assert_eq!(json["styles"][1]["hidden"], true);

        let t = crate::theme::parse(NEBULA.as_bytes()).unwrap();
        assert_eq!(t.id, "dev.test.nebula");
        assert_eq!(t.base.styles.len(), 2);
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    }

    #[test]
    fn mistakes_are_errors() {
        let head = "/* @id dev.test.x\n@name X\n@version 1 */\n";
        let err = |body: &str| format!("{:#}", compile(&format!("{head}{body}")).unwrap_err());
        assert!(err("channel-list { filter: blur(2px); }").contains("doesn't draw"));
        assert!(err("channel-list > x { opacity: 1; }").contains("one surface"));
        assert!(err("channel-list { background: var(--nope); }").contains("isn't declared"));
        assert!(err(":root { radius-md: 4; }").contains("custom property"));
        assert!(
            format!("{:#}", compile(":root {}").unwrap_err()).contains("starts with a comment")
        );
    }
}
