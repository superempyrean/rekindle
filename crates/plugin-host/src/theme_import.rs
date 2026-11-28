//! Discord themes written for BetterDiscord and Vencord, imported as
//! rekindle themes.
//!
//! Those themes recolour Discord's web client by setting its CSS custom
//! properties (`--background-primary`, `--text-normal`,
//! `--background-base-low` and the rest) on `:root`, `.theme-dark` or
//! `.theme-light`, and restyle its elements with rules on its class names.
//! The client has no web classes, but rekindle's tokens are Discord's own
//! colour names, so the variables carry over. [`import`] reads a theme's
//! variables for the client's dark and light themes, resolves `var()`,
//! `calc()` and every CSS colour syntax, and maps them onto rekindle's
//! tokens ([`vars`]): a variable named like a token sets it, Discord's older
//! names set their successors, and the palettes of a few widely used themes
//! that keep their colours in names of their own are mapped too. The result
//! is a format 2 theme file, with `dark` and `light` values where the
//! theme's differ, and a [`Report`] of what didn't carry over in the shape
//! of `theming.support()`.
//!
//! Many themes are a header and an `@import` of the stylesheet that does
//! the work. [`fetch_imports`] fetches those (https only, size-capped) for
//! the import to read; without them, the report names each file left out.
//! [`fetch_all`] also fetches the picture the theme's variables name as its
//! background, which [`import_with`] keeps in the theme's `assets` and sets
//! as its `background`, under the messages.

mod color;
mod css;
mod vars;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{Context, Result};
use serde_json::{Map, Value as Json, json};

use crate::model::style::{PropertySupport, Support};
use crate::net::{HttpRequest, Method, NetClient, NetLimits};
use crate::tokens::{self, TokenInfo, TokenKind};

/// What an import made: a format 2 theme file and what didn't carry over.
#[derive(Debug, Clone)]
pub struct Imported {
    /// The theme file, as JSON.
    pub json: Json,
    pub report: Report,
}

impl Imported {
    /// The theme file's bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = serde_json::to_vec_pretty(&self.json).expect("a theme is plain JSON");
        b.push(b'\n');
        b
    }

    /// The theme's id.
    pub fn id(&self) -> &str {
        self.json["id"].as_str().unwrap_or_default()
    }
}

/// What an import carried over, and what it didn't.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub name: String,
    /// The theme's variables that set a token.
    pub variables: usize,
    /// rekindle's tokens set, in either mode.
    pub tokens: usize,
    /// Whether the theme has values of its own for the client's light
    /// theme.
    pub light: bool,
    /// The themes whose palette names ([`vars::VOCABULARIES`]) the theme
    /// uses, if it uses one.
    pub vocabulary: Option<&'static str>,
    /// `@import`s that weren't fetched: their colours are missing.
    pub unfetched: Vec<String>,
    /// What isn't drawn, or is drawn approximately, one entry each, as
    /// `theming.support()` gives them.
    pub notes: Vec<PropertySupport>,
}

impl Report {
    /// The report as lines for a person: the summary, then a line per note.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![format!(
            "{} of the theme's variables set {} of rekindle's tokens{}.",
            self.variables,
            self.tokens,
            if self.light {
                ", with values of its own for the light theme"
            } else {
                ""
            }
        )];
        if let Some(v) = self.vocabulary {
            out.push(format!("Its palette is read the way {v} name it."));
        }
        out.extend(self.notes.iter().map(|n| {
            let level = match n.level {
                Support::Full => "",
                Support::Approximate => "approximate: ",
                Support::None => "not drawn: ",
            };
            format!("{}: {level}{}", n.property, n.fallback)
        }));
        out
    }
}

/// A UTF-8 byte order mark.
const BOM: &[u8] = &[0xef, 0xbb, 0xbf];

/// The id namespace of themes the user imported or made: theirs, not a
/// published plugin's.
pub const LOCAL_NAMESPACE: &str = "local";

/// How many of Discord's tokens the report names before it counts the rest.
const LISTED: usize = 10;

/// The most tokens one mode keeps, the mapped ones and the pass-through
/// together, below the theme format's per-layer limit.
const PASS_THROUGH_CAP: usize = 480;

/// Most files [`fetch_imports`] fetches for one theme.
pub const MAX_IMPORTS: usize = 12;
/// Largest file it fetches.
pub const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;

/// Whether `bytes` are a Discord theme's CSS rather than a rekindle theme
/// file: CSS whose first comment has no `@id`, and that doesn't use
/// rekindle's own CSS (`--palette-*`, or a rule on a named surface).
pub fn is_discord_theme(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let t = text.trim_start();
    if t.is_empty() || t.starts_with('{') || t.starts_with('[') || t.starts_with('\0') {
        return false;
    }
    if css::first_comment(t).is_some_and(|c| header(c).contains_key("id")) {
        return false;
    }
    let sheet = css::parse(t);
    if sheet.rules.is_empty() && sheet.imports.is_empty() {
        return false;
    }
    let rekindle = sheet.rules.iter().any(|r| {
        r.decls.iter().any(|(k, _)| k.starts_with("--palette-"))
            || r.selectors.iter().any(|s| {
                let s = s.rsplit(' ').next().unwrap_or(s);
                let surface = s.split(':').next().unwrap_or(s);
                crate::model::SURFACES.contains(&surface)
            })
    });
    !rekindle
}

/// A Discord theme file as a rekindle theme's JSON, with the import's notes
/// as warnings, or `None` for any other file.
pub(crate) fn as_theme(bytes: &[u8]) -> Option<Result<(Json, Vec<String>)>> {
    if !is_discord_theme(bytes) {
        return None;
    }
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    Some((|| {
        let text = std::str::from_utf8(bytes).context("a CSS theme is UTF-8")?;
        let i = import(text, &[]).context("invalid Discord theme")?;
        let notes = i.report.lines().into_iter().skip(1).collect();
        Ok((i.json, notes))
    })())
}

/// A colour in any CSS syntax a theme uses (`rgb()`, `hsl()`, `oklch()`,
/// names), as `#rrggbb` or `#rrggbbaa`.
pub fn css_colour(text: &str) -> Option<String> {
    color::parse(text)
        .filter(|(_, approx)| !approx)
        .map(|(c, _)| c.to_color().to_hex())
}

/// The `@import` URLs of `text` that [`fetch_imports`] would fetch: https,
/// on a public host, and not a web font's stylesheet.
pub fn imports(text: &str) -> Vec<String> {
    css::parse(text)
        .imports
        .into_iter()
        .filter(|u| fetchable(u).is_ok())
        .collect()
}

/// Why `url` isn't fetched, if it isn't.
fn fetchable(url: &str) -> Result<(), &'static str> {
    let Ok(u) = url::Url::parse(url) else {
        return Err("it isn't an absolute URL");
    };
    if u.scheme() != "https" {
        return Err("only https files are fetched");
    }
    let Some(url::Host::Domain(host)) = u.host() else {
        return Err("it names an address rather than a host");
    };
    if !host.contains('.') || host.rsplit('.').next() == Some("local") {
        return Err("it isn't on the internet");
    }
    if host == "fonts.googleapis.com" || host == "fonts.bunny.net" {
        return Err("web fonts aren't loaded; the client draws the fonts it ships");
    }
    Ok(())
}

/// One file [`fetch_imports`] fetched, or why it couldn't.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub url: String,
    pub text: Result<String, String>,
}

/// A picture [`fetch_all`] fetched for the theme's background, or why it
/// couldn't.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub url: String,
    pub bytes: Result<Vec<u8>, String>,
}

/// Everything an import reads from the web: the stylesheets a theme
/// imports, and its background picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fetches {
    pub sheets: Vec<Fetched>,
    pub pictures: Vec<Picture>,
}

/// The stylesheets `text` imports ([`fetch_imports`]), then the picture its
/// variables name as the background, which the import embeds. Blocking.
pub fn fetch_all(text: &str, net: &dyn NetClient) -> Fetches {
    let sheets = fetch_imports(text, net);
    let (_, v, _) = read(text, &sheets);
    let pictures = background_url(&v)
        .filter(|(_, url)| fetchable(url).is_ok())
        .map(|(_, url)| {
            let bytes = fetch_bytes(&url, net, crate::theme::MAX_ASSET_BYTES).and_then(|b| {
                picture_ext(&b)
                    .map(|_| b)
                    .ok_or_else(|| "it isn't a PNG, JPEG, GIF or WebP picture".to_string())
            });
            Picture { url, bytes }
        })
        .into_iter()
        .collect();
    Fetches { sheets, pictures }
}

/// The file extension of a picture's bytes, if they are one rekindle draws.
fn picture_ext(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG") {
        Some("png")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if b.starts_with(b"GIF8") {
        Some("gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// The variable that holds the theme's background picture, and its URL, in
/// the client's dark themes.
fn background_url(v: &Variables) -> Option<(String, String)> {
    vars::IMAGES.iter().find_map(|n| {
        let val = v
            .raw(Scope::Dark, n)
            .and_then(|raw| v.resolve(Scope::Dark, raw, 0))?;
        let url = url_in(&val)?;
        Some(((*n).to_string(), url))
    })
}

/// The URL of the first `url(...)` in `value`, if it isn't empty.
fn url_in(value: &str) -> Option<String> {
    let at = value.find("url(")?;
    let rest = &value[at + 4..];
    let end = rest.find(')')?;
    let url = rest[..end].trim().trim_matches(['"', '\'']).trim();
    (!url.is_empty()).then(|| url.to_string())
}

/// Fetch the stylesheets `text` imports, and theirs, at most
/// [`MAX_IMPORTS`] of them, in the order CSS applies them: a file's own
/// imports before it. Blocking.
pub fn fetch_imports(text: &str, net: &dyn NetClient) -> Vec<Fetched> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for url in css::parse(text).imports {
        visit(&url, 0, net, &mut seen, &mut out);
    }
    out
}

fn visit(
    url: &str,
    depth: usize,
    net: &dyn NetClient,
    seen: &mut BTreeSet<String>,
    out: &mut Vec<Fetched>,
) {
    if depth > 3 || seen.len() >= MAX_IMPORTS || !seen.insert(url.to_string()) {
        return;
    }
    if fetchable(url).is_err() {
        return;
    }
    let text = fetch(url, net);
    if let Ok(t) = &text {
        let base = url::Url::parse(url).ok();
        for child in css::parse(t).imports {
            let child = base
                .as_ref()
                .and_then(|b| b.join(&child).ok())
                .map_or(child, |u| u.to_string());
            visit(&child, depth + 1, net, seen, out);
        }
    }
    out.push(Fetched {
        url: url.to_string(),
        text,
    });
}

fn fetch(url: &str, net: &dyn NetClient) -> Result<String, String> {
    let body = fetch_bytes(url, net, MAX_IMPORT_BYTES)?;
    String::from_utf8(body).map_err(|_| "it isn't text".to_string())
}

fn fetch_bytes(url: &str, net: &dyn NetClient, max: usize) -> Result<Vec<u8>, String> {
    let req = HttpRequest {
        method: Method::Get,
        url: url.to_string(),
        headers: vec![("accept".into(), "text/css,image/*,*/*".into())],
        body: None,
    };
    let limits = NetLimits {
        max_response_bytes: max,
        timeout: std::time::Duration::from_secs(15),
        ..NetLimits::default()
    };
    let mut req = req;
    // Pages hosts move files with a redirect; follow a few, to https only.
    for _ in 0..4 {
        let resp = net.send(&req, &limits).map_err(|e| e.to_string())?;
        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            let to = resp
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                .map(|(_, v)| v.clone())
                .ok_or("a redirect with nowhere to go")?;
            let to = url::Url::parse(&req.url)
                .and_then(|b| b.join(&to))
                .map_err(|e| e.to_string())?
                .to_string();
            fetchable(&to).map_err(str::to_string)?;
            req.url = to;
            continue;
        }
        if resp.status != 200 {
            return Err(format!("the host answered {}", resp.status));
        }
        return Ok(resp.body);
    }
    Err("too many redirects".into())
}

/// Which of the client's themes a rule's variables apply in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Scope {
    /// Every theme.
    Root,
    /// `.theme-dark`.
    Dark,
    /// `.theme-darker`, `.theme-midnight`: drawn as dark, under
    /// `.theme-dark`'s values.
    DarkOther,
    Light,
}

/// The client's themes the selector's variables apply in, or `None` for a
/// selector on the page's elements rather than its root.
fn scopes(selector: &str) -> Option<Vec<Scope>> {
    let alternatives = expand(selector)?;
    alternatives.iter().map(|a| scope_of(a)).collect()
}

/// A selector with its `:is()` and `:where()` lists spread into one
/// alternative each, and `:not()` taken out.
fn expand(selector: &str) -> Option<Vec<String>> {
    let lower = selector.to_ascii_lowercase();
    for f in [":is(", ":where(", ":not("] {
        if let Some(at) = lower.find(f) {
            let open = at + f.len() - 1;
            let close = close_paren(&lower, open)?;
            let (head, tail) = (&selector[..at], &selector[close + 1..]);
            if f == ":not(" {
                return expand(&format!("{head}{tail}"));
            }
            let mut out = Vec::new();
            for alt in color::split_top(&selector[open + 1..close], ',') {
                out.extend(expand(&format!("{head}{alt}{tail}"))?);
            }
            return Some(out);
        }
    }
    Some(vec![selector.to_string()])
}

fn close_paren(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices().skip_while(|(i, _)| *i < open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Classes Discord puts on its root elements.
fn is_root_class(class: &str) -> bool {
    const EXACT: &[&str] = &[
        "visual-refresh",
        "full-motion",
        "reduce-motion",
        "app-focused",
        "mouse-mode",
        "keyboard-mode",
        "custom-theme-background",
        "disable-forced-colors",
        "is-mobile",
    ];
    const PREFIX: &[&str] = &[
        "theme-",
        "platform-",
        "images-",
        "density-",
        "font-size-",
        "decorations-",
    ];
    EXACT.contains(&class) || PREFIX.iter().any(|p| class.starts_with(p))
}

/// The scope of one selector with no `:is()`, or `None` when any part of
/// it isn't a root element.
fn scope_of(selector: &str) -> Option<Scope> {
    let mut scope = Scope::Root;
    for compound in selector
        .split(|c: char| c.is_whitespace() || c == '>' || c == '+' || c == '~')
        .filter(|c| !c.is_empty())
    {
        let mut rest = compound;
        while !rest.is_empty() {
            let (part, next) = simple(rest)?;
            rest = next;
            let lower = part.to_ascii_lowercase();
            match lower.as_str() {
                ":root" | "html" | "body" | "#app-mount" | "*" => {}
                s if s.starts_with('.') && is_root_class(&s[1..]) => {
                    scope = match &s[1..] {
                        "theme-light" => Scope::Light,
                        "theme-dark" => Scope::Dark,
                        "theme-darker" | "theme-midnight" | "theme-amoled" => Scope::DarkOther,
                        _ => scope,
                    };
                }
                _ => return None,
            }
        }
    }
    Some(scope)
}

/// The first simple selector of a compound one, and the rest.
fn simple(s: &str) -> Option<(&str, &str)> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    let mut end = s.len();
    for (i, c) in chars {
        if c == '.' || c == '#' || c == '[' || (c == ':' && first != ':') {
            end = i;
            break;
        }
        if c == ':' && first == ':' && i > 1 {
            end = i;
            break;
        }
    }
    Some((&s[..end], &s[end..]))
}

/// A theme's variables in each scope, in the order the cascade applies
/// them (a later declaration wins).
#[derive(Default)]
struct Variables {
    by_scope: BTreeMap<Scope, BTreeMap<String, String>>,
    /// Variables some other variable refers to.
    referenced: BTreeSet<String>,
    component_rules: usize,
    page_properties: usize,
    images: BTreeSet<String>,
}

impl Variables {
    fn read(&mut self, sheet: &css::Sheet) {
        for r in &sheet.rules {
            self.component_rules += r.nested;
            let mut scopes_of_rule = BTreeSet::new();
            let mut component = false;
            for s in &r.selectors {
                match scopes(s) {
                    Some(list) => scopes_of_rule.extend(list),
                    None => component = true,
                }
            }
            if scopes_of_rule.is_empty() {
                if component {
                    self.component_rules += 1;
                }
                continue;
            }
            for (k, v) in &r.decls {
                let Some(name) = k.strip_prefix("--") else {
                    self.page_properties += 1;
                    if k.starts_with("background") && v.contains("url(") {
                        self.images.insert(k.clone());
                    }
                    continue;
                };
                for s in &scopes_of_rule {
                    self.by_scope
                        .entry(*s)
                        .or_default()
                        .insert(name.to_string(), v.clone());
                }
                let mut rest = v.as_str();
                while let Some(at) = rest.find("var(--") {
                    let after = &rest[at + 6..];
                    let end = after
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                        .unwrap_or(after.len());
                    self.referenced.insert(after[..end].to_string());
                    rest = &after[end..];
                }
            }
        }
    }

    /// The value of `--name` in `mode`, as written.
    fn raw(&self, mode: Scope, name: &str) -> Option<&str> {
        let order: &[Scope] = match mode {
            Scope::Light => &[Scope::Light, Scope::Root],
            _ => &[Scope::Dark, Scope::DarkOther, Scope::Root],
        };
        order
            .iter()
            .find_map(|s| self.by_scope.get(s)?.get(name))
            .map(String::as_str)
    }

    /// Every variable name set in `mode`.
    fn names(&self, mode: Scope) -> BTreeSet<&str> {
        let order: &[Scope] = match mode {
            Scope::Light => &[Scope::Light, Scope::Root],
            _ => &[Scope::Dark, Scope::DarkOther, Scope::Root],
        };
        order
            .iter()
            .filter_map(|s| self.by_scope.get(s))
            .flat_map(|m| m.keys().map(String::as_str))
            .collect()
    }

    /// `value` with every `var()` replaced, in `mode`.
    fn resolve(&self, mode: Scope, value: &str, depth: usize) -> Option<String> {
        if depth > 24 {
            return None;
        }
        let mut out = value.to_string();
        for _ in 0..64 {
            let Some(at) = out.find("var(") else {
                return Some(out);
            };
            let close = close_paren(&out, at + 3)?;
            let inner = out[at + 4..close].trim().to_string();
            let (name, fallback) = match inner.split_once(',') {
                Some((n, f)) => (n.trim().to_string(), Some(f.trim().to_string())),
                None => (inner, None),
            };
            let name = name.strip_prefix("--")?;
            let found = match self.raw(mode, name) {
                Some(v) => self.resolve(mode, v, depth + 1),
                None => None,
            };
            let found = match (found, fallback) {
                (Some(v), _) => v,
                (None, Some(f)) => self.resolve(mode, &f, depth + 1)?,
                (None, None) => return None,
            };
            out.replace_range(at..=close, &found);
        }
        None
    }

    /// Whether `name` is set in any scope.
    fn has(&self, name: &str) -> bool {
        self.by_scope.values().any(|m| m.contains_key(name))
    }
}

/// `@name`, `@author`, `@version` and the rest of a theme's first comment.
fn header(comment: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in comment.lines() {
        let line = line.trim().trim_start_matches('*').trim();
        if let Some(tag) = line.strip_prefix('@') {
            let (k, v) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
            out.entry(k.to_ascii_lowercase())
                .or_insert_with(|| v.trim().to_string());
        }
    }
    out
}

/// `name` as the last segment of an id: lowercase letters, digits and `-`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let mut out: String = out.trim_matches('-').chars().take(40).collect();
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "imported".into()
    } else {
        out
    }
}

/// A version as semver: `1.2` is `1.2.0`, nothing or nonsense `1.0.0`.
fn version(v: Option<&String>) -> String {
    let parts: Vec<u64> = v
        .map(|v| {
            v.trim()
                .trim_start_matches('v')
                .split('.')
                .map_while(|p| {
                    p.chars()
                        .take_while(char::is_ascii_digit)
                        .collect::<String>()
                        .parse()
                        .ok()
                })
                .take(3)
                .collect()
        })
        .unwrap_or_default();
    match parts.as_slice() {
        [] => "1.0.0".into(),
        [a] => format!("{a}.0.0"),
        [a, b] => format!("{a}.{b}.0"),
        [a, b, c, ..] => format!("{a}.{b}.{c}"),
    }
}

/// A token's value from a variable's resolved value, and whether it was
/// approximated.
fn token_value(info: &TokenInfo, value: &str) -> Option<(Json, bool)> {
    match info.kind {
        TokenKind::Color => {
            let (c, approx) = color::parse(value)?;
            Some((json!(c.to_color().to_hex()), approx))
        }
        TokenKind::Length => {
            let px = color::length(value)?;
            let (lo, hi) = info.range.unwrap_or((0.0, 999.0));
            (lo..=hi)
                .contains(&px)
                .then(|| (json!(f64::from(px)), false))
        }
        TokenKind::Font => {
            let first = color::split_top(value, ',').into_iter().next()?;
            let family = first.trim().trim_matches(['"', '\'']).trim();
            let generic = [
                "sans-serif",
                "serif",
                "monospace",
                "system-ui",
                "inherit",
                "initial",
                "unset",
                "",
            ];
            (!generic.contains(&family.to_ascii_lowercase().as_str()) && family.len() <= 64)
                .then(|| (json!(family), false))
        }
        TokenKind::Choice => None,
    }
}

/// What one mode of the theme sets: tokens and surface backgrounds, and
/// the variable each came from.
#[derive(Default)]
struct Mapped {
    tokens: BTreeMap<String, Json>,
    surfaces: BTreeMap<String, Json>,
    /// Token or `surface:<name>` -> the variable that set it.
    from: BTreeMap<String, String>,
    /// Every variable whose value a token took, even one a later variable
    /// then set again.
    read: BTreeSet<String>,
    approximated: BTreeSet<String>,
}

fn map_mode(
    v: &Variables,
    mode: Scope,
    vocabularies: &[&vars::Vocabulary],
    catalog: &BTreeMap<String, TokenInfo>,
) -> Mapped {
    let mut out = Mapped::default();
    let names = v.names(mode);
    let set = |source: &str, target: &str, out: &mut Mapped| {
        let Some(raw) = v.raw(mode, source) else {
            return;
        };
        let Some(value) = v.resolve(mode, raw, 0) else {
            return;
        };
        if let Some(surface) = target.strip_prefix("surface:") {
            if let Some((c, approx)) = color::parse(&value) {
                out.surfaces
                    .insert(surface.to_string(), json!(c.to_color().to_hex()));
                out.from.insert(target.to_string(), source.to_string());
                out.read.insert(source.to_string());
                if approx {
                    out.approximated.insert(source.to_string());
                }
            }
            return;
        }
        let Some(info) = catalog.get(target) else {
            return;
        };
        if let Some((value, approx)) = token_value(info, &value) {
            out.tokens.insert(target.to_string(), value);
            out.from.insert(target.to_string(), source.to_string());
            out.read.insert(source.to_string());
            if approx {
                out.approximated.insert(source.to_string());
            }
        }
    };
    for vocab in vocabularies {
        for (source, targets) in vocab.map {
            if names.contains(source) {
                for t in *targets {
                    set(source, t, &mut out);
                }
            }
        }
    }
    for (source, targets) in vars::DISCORD {
        if names.contains(source) {
            for t in *targets {
                set(source, t, &mut out);
            }
        }
    }
    for name in &names {
        if tokens::canonical(name) == *name && catalog.contains_key(*name) {
            set(name, name, &mut out);
        }
    }
    // Pass through Discord's own tokens that no contract token or surface
    // took, after every mapping: the client draws a token of that name with
    // the imported colour (the theme format's client-token pass-through).
    // Capped so a theme that defines hundreds of colours still fits one
    // layer.
    for &source in &names {
        if out.read.contains(source) || out.tokens.len() >= PASS_THROUGH_CAP {
            continue;
        }
        if source.len() < 3 {
            continue;
        }
        let Some(raw) = v.raw(mode, source) else {
            continue;
        };
        let Some(value) = v.resolve(mode, raw, 0) else {
            continue;
        };
        if let Some((c, _)) = color::parse(&value) {
            out.tokens
                .insert(source.to_string(), json!(c.to_color().to_hex()));
            out.from.insert(source.to_string(), source.to_string());
            out.read.insert(source.to_string());
        }
    }
    for (source, targets) in vars::CURRENT {
        if names.contains(source) {
            for t in *targets {
                set(source, t, &mut out);
            }
        }
    }
    out
}

/// Read a Discord theme's CSS as a rekindle theme. `fetched` holds the
/// stylesheets it imports ([`fetch_imports`]), applied before the theme's
/// own rules as CSS applies them.
pub fn import(text: &str, fetched: &[Fetched]) -> Result<Imported> {
    import_with(
        text,
        &Fetches {
            sheets: fetched.to_vec(),
            pictures: Vec::new(),
        },
    )
}

/// The header, the variables and the `@import`s of `text` and the
/// stylesheets fetched for it.
fn read(text: &str, fetched: &[Fetched]) -> (BTreeMap<String, String>, Variables, Vec<String>) {
    let text = text.trim_start_matches('\u{feff}');
    let meta = css::first_comment(text).map(header).unwrap_or_default();
    let mut v = Variables::default();
    let mut import_urls: Vec<String> = Vec::new();
    for f in fetched {
        if let Ok(t) = &f.text {
            let sheet = css::parse(t);
            import_urls.extend(sheet.imports.iter().cloned());
            v.read(&sheet);
        }
    }
    let own = css::parse(text);
    import_urls.extend(own.imports.iter().cloned());
    v.read(&own);
    (meta, v, import_urls)
}

/// [`import`] with what [`fetch_all`] fetched: the stylesheets, and the
/// background picture, which goes into the theme's `assets`.
#[expect(
    clippy::too_many_lines,
    reason = "the import, then its report: one block per kind of note"
)]
pub fn import_with(text: &str, fetches: &Fetches) -> Result<Imported> {
    let fetched = fetches.sheets.as_slice();
    let (meta, v, import_urls) = read(text, fetched);
    let name = meta
        .get("name")
        .filter(|n| !n.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| "Imported theme".into());
    let name: String = name.chars().filter(|c| !c.is_control()).take(64).collect();

    let vocabularies: Vec<&vars::Vocabulary> = vars::VOCABULARIES
        .iter()
        .filter(|voc| voc.signature.iter().all(|s| v.has(s)))
        .collect();
    let catalog: BTreeMap<String, TokenInfo> = tokens::default_tokens()
        .into_iter()
        .map(|(i, _)| (i.name.clone(), i))
        .collect();
    let dark = map_mode(&v, Scope::Dark, &vocabularies, &catalog);
    let light = map_mode(&v, Scope::Light, &vocabularies, &catalog);

    // A value both modes share is the theme's; the rest go under `dark`
    // or `light`.
    let mut theme = Map::new();
    theme.insert("rekindle-theme".into(), json!(2));
    theme.insert(
        "id".into(),
        json!(format!("{LOCAL_NAMESPACE}.{}", slug(&name))),
    );
    theme.insert("name".into(), json!(name));
    theme.insert("version".into(), json!(version(meta.get("version"))));
    let mut description = meta.get("description").cloned().unwrap_or_default();
    if let Some(src) = meta.get("source").or_else(|| meta.get("website")) {
        if !description.is_empty() {
            description.push(' ');
        }
        let _ = write!(description, "Imported from {src}.");
    }
    if !description.is_empty() {
        theme.insert("description".into(), json!(description));
    }
    if let Some(a) = meta.get("author").filter(|a| !a.is_empty()) {
        theme.insert("authors".into(), json!([a]));
    }

    let split = |d: &BTreeMap<String, Json>, l: &BTreeMap<String, Json>| {
        let mut both = Map::new();
        let (mut only_d, mut only_l) = (Map::new(), Map::new());
        for (k, dv) in d {
            match l.get(k) {
                Some(lv) if lv == dv => {
                    both.insert(k.clone(), dv.clone());
                }
                _ => {
                    only_d.insert(k.clone(), dv.clone());
                }
            }
        }
        for (k, lv) in l {
            if d.get(k) != Some(lv) {
                only_l.insert(k.clone(), lv.clone());
            }
        }
        (both, only_d, only_l)
    };
    let (tokens_both, tokens_dark, tokens_light) = split(&dark.tokens, &light.tokens);
    let (surf_both, surf_dark, surf_light) = split(&dark.surfaces, &light.surfaces);
    let styles = |m: &Map<String, Json>| -> Vec<Json> {
        m.iter()
            .map(|(s, c)| json!({ "select": s, "background": c }))
            .collect()
    };
    let block = |t: Map<String, Json>, s: &Map<String, Json>| {
        let mut b = Map::new();
        if !t.is_empty() {
            b.insert("tokens".into(), Json::Object(t));
        }
        if !s.is_empty() {
            b.insert("styles".into(), json!(styles(s)));
        }
        b
    };
    let base = block(tokens_both, &surf_both);
    theme.extend(base);
    let light_values = !tokens_light.is_empty() || !surf_light.is_empty();
    for (key, t, s) in [
        ("dark", tokens_dark, &surf_dark),
        ("light", tokens_light, &surf_light),
    ] {
        let b = block(t, s);
        if !b.is_empty() {
            theme.insert(key.into(), Json::Object(b));
        }
    }

    // What carried over.
    let used: BTreeSet<&String> = dark.read.union(&light.read).collect();
    let set_tokens: BTreeSet<&String> = dark.tokens.keys().chain(light.tokens.keys()).collect();
    let fetched_urls: BTreeSet<&str> = fetched.iter().map(|f| f.url.as_str()).collect();
    let mut report = Report {
        name: theme["name"].as_str().unwrap_or_default().to_string(),
        variables: used.len(),
        tokens: set_tokens.len(),
        light: light_values,
        vocabulary: vocabularies.first().map(|voc| voc.themes),
        ..Report::default()
    };
    let mut note = |property: String, level: Support, why: String| {
        report.notes.push(PropertySupport {
            property,
            level,
            fallback: why,
        });
    };
    for url in dedup(&import_urls) {
        if fetched_urls.contains(url.as_str()) {
            continue;
        }
        match fetchable(&url) {
            Ok(()) => {
                report.unfetched.push(url.clone());
                note(
                    format!("@import {url}"),
                    Support::None,
                    "The theme loads its colours from this file, which wasn't fetched. Import it again with its files fetched to get them.".into(),
                );
            }
            Err(why) => note(
                format!("@import {url}"),
                Support::None,
                format!("Not loaded: {why}."),
            ),
        }
    }
    for f in fetched.iter().filter(|f| f.text.is_err()) {
        let why = f.text.as_ref().err().cloned().unwrap_or_default();
        note(
            format!("@import {}", f.url),
            Support::None,
            format!("It couldn't be fetched ({why}), so the colours it sets are missing."),
        );
    }
    for src in dark.approximated.union(&light.approximated) {
        note(
            format!("--{src}"),
            Support::Approximate,
            "A gradient, drawn as its first colour.".into(),
        );
    }
    let differs = |s: Scope| {
        v.by_scope.get(&s).is_some_and(|m| {
            m.iter()
                .any(|(k, val)| v.by_scope.get(&Scope::Dark).and_then(|d| d.get(k)) != Some(val))
        })
    };
    if v.by_scope.contains_key(&Scope::Dark) && differs(Scope::DarkOther) {
        note(
            ".theme-darker, .theme-midnight".into(),
            Support::Approximate,
            "Values for Discord's Darker and Midnight themes are drawn in every dark theme, under the Dark theme's own.".into(),
        );
    }
    // The background picture, embedded when it was fetched.
    let background = background_url(&v);
    let mut embedded = None;
    if let Some((var, url)) = &background {
        match fetches.pictures.iter().find(|p| p.url == *url) {
            Some(Picture { bytes: Ok(b), .. }) => {
                use base64::Engine as _;
                let ext = picture_ext(b).unwrap_or("png");
                let path = format!("images/background.{ext}");
                theme.insert(
                    "assets".into(),
                    json!({ path.clone(): base64::engine::general_purpose::STANDARD.encode(b) }),
                );
                // Under the messages: the client's own surfaces are opaque,
                // where the theme's web rules made them clear, so a picture
                // under the whole window wouldn't show.
                theme.insert(
                    "background".into(),
                    json!({ "image": path, "under": "chat", "fit": "cover", "dim": shading(&v) }),
                );
                note(
                    format!("--{var}"),
                    Support::Approximate,
                    "The background picture is drawn under the messages. The rest of the client keeps its own surfaces, which the theme made clear with rules on the web client's classes.".into(),
                );
                embedded = Some(var.clone());
            }
            Some(Picture {
                bytes: Err(why), ..
            }) => note(
                format!("--{var}"),
                Support::None,
                format!("The background picture couldn't be fetched ({why})."),
            ),
            None => {}
        }
    }
    let images: BTreeSet<String> = vars::IMAGES
        .iter()
        .filter(|n| embedded.as_deref() != Some(**n))
        .filter(|n| {
            [Scope::Dark, Scope::Light].iter().any(|m| {
                v.raw(*m, n)
                    .and_then(|raw| v.resolve(*m, raw, 0))
                    .is_some_and(|val| {
                        val.contains("url(")
                            && !val.contains("url('')")
                            && !val.contains("url(\"\")")
                    })
            })
        })
        .map(|n| format!("--{n}"))
        .chain(v.images.iter().cloned())
        .collect();
    for i in images {
        let why = if embedded.is_some() {
            "rekindle draws one background picture, under the whole window, and this isn't it."
        } else {
            "The background picture wasn't fetched. Import the theme with its files fetched to bring it in."
        };
        note(i, Support::None, why.into());
    }
    // Variables of Discord's own that set nothing here, and the theme's
    // own colours that nothing maps.
    let mut discord_missing: Vec<String> = Vec::new();
    let mut own_unused = 0usize;
    let all_names: BTreeSet<&str> = v
        .names(Scope::Dark)
        .union(&v.names(Scope::Light))
        .copied()
        .collect();
    for n in all_names {
        if used.iter().any(|u| u.as_str() == n) || v.referenced.contains(n) {
            continue;
        }
        if vocabularies
            .iter()
            .any(|voc| voc.map.iter().any(|(s, _)| *s == n))
        {
            continue;
        }
        let colour = [Scope::Dark, Scope::Light].iter().any(|m| {
            v.raw(*m, n)
                .and_then(|raw| v.resolve(*m, raw, 0))
                .is_some_and(|val| color::parse(&val).is_some())
        });
        if !colour {
            if n.starts_with("elevation-") || n.starts_with("shadow-") {
                note(
                    format!("--{n}"),
                    Support::None,
                    "Shadows set as variables aren't drawn. A theme's style rules can give a surface one.".into(),
                );
            }
            continue;
        }
        if vars::is_discords(n) {
            discord_missing.push(format!("--{n}"));
        } else {
            own_unused += 1;
        }
    }
    for n in discord_missing.iter().take(LISTED) {
        note(
            n.clone(),
            Support::None,
            "rekindle's themes have no token for this colour of Discord's yet.".into(),
        );
    }
    if discord_missing.len() > LISTED {
        note(
            format!("{} more", discord_missing.len() - LISTED),
            Support::None,
            "More of Discord's colours rekindle's themes have no token for yet.".into(),
        );
    }
    if own_unused > 0 {
        note(
            "the theme's own colours".into(),
            Support::None,
            format!(
                "{own_unused} colours of the theme's own aren't used by any variable rekindle maps."
            ),
        );
    }
    if v.component_rules > 0 {
        note(
            "rules".into(),
            Support::None,
            format!(
                "{} rules style the classes of Discord's web client, which this client doesn't have.",
                v.component_rules
            ),
        );
    }
    if v.page_properties > 0 {
        note(
            ":root, body".into(),
            Support::None,
            format!(
                "{} properties on the page itself (not variables) aren't drawn.",
                v.page_properties
            ),
        );
    }

    let json = Json::Object(theme);
    crate::theme::parse(&serde_json::to_vec(&json)?)
        .context("the imported theme doesn't load (this is a bug in the import)")?;
    Ok(Imported { json, report })
}

/// How dark the theme lays a colour over its background picture, 0-1: the
/// alpha of a translucent black it calls its shading, else none.
fn shading(v: &Variables) -> f64 {
    ["background-shading", "background-overlay", "bg-overlay"]
        .iter()
        .find_map(|n| {
            let val = v
                .raw(Scope::Dark, n)
                .and_then(|raw| v.resolve(Scope::Dark, raw, 0))?;
            let (c, _) = color::parse(&val)?;
            (c.r + c.g + c.b < 0.3).then_some((c.a * 100.0).round() / 100.0)
        })
        .unwrap_or(0.0)
}

fn dedup(urls: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    urls.iter()
        .filter(|u| seen.insert(u.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_by_scope() {
        let s = |sel: &str| scopes(sel);
        assert_eq!(s(":root"), Some(vec![Scope::Root]));
        assert_eq!(s("html.theme-dark"), Some(vec![Scope::Dark]));
        assert_eq!(
            s(".visual-refresh.theme-light:not(.custom-user-profile-theme)"),
            Some(vec![Scope::Light])
        );
        assert_eq!(s(".theme-light .theme-dark"), Some(vec![Scope::Dark]));
        assert_eq!(
            s(":is(.theme-light, .theme-dark .theme-light)"),
            Some(vec![Scope::Light, Scope::Light])
        );
        assert_eq!(s(".theme-midnight"), Some(vec![Scope::DarkOther]));
        assert_eq!(s("body"), Some(vec![Scope::Root]));
        assert_eq!(s(".theme-dark .container_abc"), None);
        assert_eq!(s(".app_de4237"), None);
        assert_eq!(s("[class^=sidebar]"), None);
    }

    #[test]
    fn an_unmapped_discord_token_passes_through() {
        let css = ":root { --background-primary: #000000; --control-connect-background: #ff00ff; }";
        let out = import(css, &[]).unwrap();
        let tokens = out.json.get("tokens").and_then(|t| t.as_object()).unwrap();
        // The mapped Discord variable became a contract token.
        assert!(tokens.contains_key("background-base-low"), "{tokens:?}");
        // The one no contract token took passes through under its own name,
        // for the theme format's client-token recolour.
        assert_eq!(
            tokens
                .get("control-connect-background")
                .and_then(|v| v.as_str()),
            Some("#ff00ff")
        );
    }

    #[test]
    fn header_slug_and_version() {
        let h = header("*\n * @name Midnight Blue\n * @version 1.2\n * @author someone\n");
        assert_eq!(h["name"], "Midnight Blue");
        assert_eq!(slug(&h["name"]), "midnight-blue");
        assert_eq!(
            slug("  ¡ClearVision V7 for BetterDiscord! "),
            "clearvision-v7-for-betterdiscord"
        );
        assert_eq!(slug("~~~"), "imported");
        assert_eq!(version(h.get("version")), "1.2.0");
        assert_eq!(version(Some(&"v2.1.1-beta".into())), "2.1.1");
        assert_eq!(version(None), "1.0.0");
    }
}
