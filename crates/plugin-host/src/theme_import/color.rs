//! CSS colour values as a Discord theme writes them, evaluated to sRGB:
//! hex, `rgb()`, `hsl()`, `hwb()`, `oklab()`, `oklch()`, `color-mix()`,
//! named colours, bare `r, g, b` triplets and `calc()` inside any of them.
//! `var()` is resolved before a value gets here.

use crate::model::Color;

/// A colour with components 0-1, straight alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    pub(crate) fn to_color(self) -> Color {
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0 + 1e-9).round() as u8;
        Color {
            r: byte(self.r),
            g: byte(self.g),
            b: byte(self.b),
            a: byte(self.a),
        }
    }

    fn from_bytes(r: u8, g: u8, b: u8, a: u8) -> Rgba {
        Rgba {
            r: f64::from(r) / 255.0,
            g: f64::from(g) / 255.0,
            b: f64::from(b) / 255.0,
            a: f64::from(a) / 255.0,
        }
    }
}

/// The colour `value` names, if it is one. A gradient gives its first
/// stop's colour, with `true` to say it was approximated.
pub(crate) fn parse(value: &str) -> Option<(Rgba, bool)> {
    let v = calc_all(value.trim())?;
    let v = v.trim();
    if let Some(inner) = function(v, &["linear-gradient", "radial-gradient", "conic-gradient"]) {
        let stops = split_top(inner, ',');
        let first = stops.iter().find_map(|s| {
            let words = split_words(s);
            words.iter().find_map(|w| colour(w))
        })?;
        return Some((first, true));
    }
    colour(v).map(|c| (c, false))
}

/// One colour, no gradient.
fn colour(v: &str) -> Option<Rgba> {
    let v = v.trim();
    let lower = v.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix('#') {
        return parse_hex(hex);
    }
    if let Some(inner) = function(&lower, &["rgb", "rgba"]) {
        return rgb(inner);
    }
    if let Some(inner) = function(&lower, &["hsl", "hsla"]) {
        return hsl(inner);
    }
    if let Some(inner) = function(&lower, &["hwb"]) {
        return hwb(inner);
    }
    if let Some(inner) = function(&lower, &["oklch"]) {
        return oklch(inner);
    }
    if let Some(inner) = function(&lower, &["oklab"]) {
        return oklab(inner);
    }
    if let Some(inner) = function(&lower, &["color-mix"]) {
        return color_mix(inner);
    }
    if lower == "transparent" {
        return Some(Rgba::TRANSPARENT);
    }
    if let Some(hex) = named(&lower) {
        let c = Color::hex(hex);
        return Some(Rgba::from_bytes(c.r, c.g, c.b, 255));
    }
    triplet(&lower)
}

/// The inside of `name(...)` when `v` is a call of one of `names`.
fn function<'a>(v: &'a str, names: &[&str]) -> Option<&'a str> {
    let open = v.find('(')?;
    let name = v[..open].trim();
    if !names.iter().any(|n| name.eq_ignore_ascii_case(n)) || !v.ends_with(')') {
        return None;
    }
    let inner = &v[open + 1..v.len() - 1];
    // `rgb(a) rgb(b)` isn't one call.
    (matching_close(v, open) == Some(v.len() - 1)).then_some(inner)
}

/// The index of the `)` that closes the `(` at `open`.
fn matching_close(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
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

/// `s` split at `sep` outside parentheses.
pub(crate) fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

/// `s` split at whitespace outside parentheses.
fn split_words(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = None;
    for (i, c) in s.char_indices() {
        match c {
            '(' => {
                depth += 1;
                start.get_or_insert(i);
            }
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => {
                if let Some(st) = start.take() {
                    out.push(&s[st..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

fn parse_hex(h: &str) -> Option<Rgba> {
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let nib = |i: usize| u8::from_str_radix(&h[i..=i], 16).ok().map(|v| v * 17);
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    let (r, g, b, a) = match h.len() {
        3 => (nib(0)?, nib(1)?, nib(2)?, 255),
        4 => (nib(0)?, nib(1)?, nib(2)?, nib(3)?),
        6 => (byte(0)?, byte(2)?, byte(4)?, 255),
        8 => (byte(0)?, byte(2)?, byte(4)?, byte(6)?),
        _ => return None,
    };
    Some(Rgba::from_bytes(r, g, b, a))
}

/// The arguments of a colour function: three components and an optional
/// alpha, written `a, b, c[, alpha]` or `a b c [/ alpha]`.
fn args(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
    let (main, alpha) = match inner.split_once('/') {
        Some((m, a)) => (m, Some(a.trim())),
        None => (inner, None),
    };
    let parts: Vec<&str> = if main.contains(',') {
        main.split(',').map(str::trim).collect()
    } else {
        main.split_whitespace().collect()
    };
    match (parts.len(), alpha) {
        (3, a) => Some((parts, a)),
        (4, None) => Some((parts[..3].to_vec(), Some(parts[3]))),
        _ => None,
    }
}

/// A number, a percentage of `full`, or `none` (0).
fn num(s: &str, full: f64) -> Option<f64> {
    let s = s.trim();
    if s == "none" {
        return Some(0.0);
    }
    if let Some(p) = s.strip_suffix('%') {
        return p.trim().parse::<f64>().ok().map(|v| v / 100.0 * full);
    }
    s.parse().ok()
}

fn alpha(a: Option<&str>) -> Option<f64> {
    match a {
        None => Some(1.0),
        Some(a) => num(a, 1.0).map(|v| v.clamp(0.0, 1.0)),
    }
}

/// A hue in degrees: a number, `deg`, `turn`, `rad` or `grad`.
fn hue(s: &str) -> Option<f64> {
    let s = s.trim();
    if s == "none" {
        return Some(0.0);
    }
    let (n, scale) = if let Some(n) = s.strip_suffix("deg") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("grad") {
        (n, 0.9)
    } else if let Some(n) = s.strip_suffix("rad") {
        (n, 180.0 / std::f64::consts::PI)
    } else if let Some(n) = s.strip_suffix("turn") {
        (n, 360.0)
    } else {
        (s, 1.0)
    };
    n.trim()
        .parse::<f64>()
        .ok()
        .map(|v| (v * scale).rem_euclid(360.0))
}

fn rgb(inner: &str) -> Option<Rgba> {
    let (p, a) = args(inner)?;
    let c = |s: &str| num(s, 255.0).map(|v| (v / 255.0).clamp(0.0, 1.0));
    Some(Rgba {
        r: c(p[0])?,
        g: c(p[1])?,
        b: c(p[2])?,
        a: alpha(a)?,
    })
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let f = |n: f64| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    (f(0.0), f(8.0), f(4.0))
}

fn hsl(inner: &str) -> Option<Rgba> {
    let (p, a) = args(inner)?;
    let h = hue(p[0])?;
    // Modern syntax allows bare numbers for s and l, on a 0-100 scale.
    let pct = |s: &str| {
        if s.ends_with('%') {
            num(s, 1.0)
        } else {
            num(s, 1.0).map(|v| v / 100.0)
        }
    };
    let (r, g, b) = hsl_to_rgb(h, pct(p[1])?.clamp(0.0, 1.0), pct(p[2])?.clamp(0.0, 1.0));
    Some(Rgba {
        r,
        g,
        b,
        a: alpha(a)?,
    })
}

fn hwb(inner: &str) -> Option<Rgba> {
    let (p, a) = args(inner)?;
    let h = hue(p[0])?;
    let (mut w, mut bl) = (num(p[1], 1.0)?, num(p[2], 1.0)?);
    if w + bl >= 1.0 {
        let grey = w / (w + bl);
        return Some(Rgba {
            r: grey,
            g: grey,
            b: grey,
            a: alpha(a)?,
        });
    }
    w = w.clamp(0.0, 1.0);
    bl = bl.clamp(0.0, 1.0);
    let (r, g, b) = hsl_to_rgb(h, 1.0, 0.5);
    let f = |c: f64| c * (1.0 - w - bl) + w;
    Some(Rgba {
        r: f(r),
        g: f(g),
        b: f(b),
        a: alpha(a)?,
    })
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(c: f64) -> f64 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab_to_rgb(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let l_ = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m_ = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s_ = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    let r = 4.076_741_662_1 * l_ - 3.307_711_591_3 * m_ + 0.230_969_929_2 * s_;
    let g = -1.268_438_004_6 * l_ + 2.609_757_401_1 * m_ - 0.341_319_396_5 * s_;
    let bl = -0.004_196_086_3 * l_ - 0.703_418_614_7 * m_ + 1.707_614_701 * s_;
    (
        from_linear(r).clamp(0.0, 1.0),
        from_linear(g).clamp(0.0, 1.0),
        from_linear(bl).clamp(0.0, 1.0),
    )
}

fn rgb_to_oklab(c: Rgba) -> (f64, f64, f64) {
    let (r, g, b) = (to_linear(c.r), to_linear(c.g), to_linear(c.b));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    (
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    )
}

fn oklab(inner: &str) -> Option<Rgba> {
    let (p, a) = args(inner)?;
    let (r, g, b) = oklab_to_rgb(num(p[0], 1.0)?, num(p[1], 0.4)?, num(p[2], 0.4)?);
    Some(Rgba {
        r,
        g,
        b,
        a: alpha(a)?,
    })
}

fn oklch(inner: &str) -> Option<Rgba> {
    let (p, a) = args(inner)?;
    let (l, c, h) = (num(p[0], 1.0)?, num(p[1], 0.4)?, hue(p[2])?);
    let (sin, cos) = h.to_radians().sin_cos();
    let (r, g, b) = oklab_to_rgb(l, c * cos, c * sin);
    Some(Rgba {
        r,
        g,
        b,
        a: alpha(a)?,
    })
}

/// `color-mix(in <space>, a [p%], b [q%])`, mixed with premultiplied
/// alpha in sRGB, or in `OKLab` for the `ok*` and `lab`/`lch` spaces. A
/// mix of a colour with `transparent`, the usual case in themes, comes out
/// the same in every space.
fn color_mix(inner: &str) -> Option<Rgba> {
    let parts = split_top(inner, ',');
    let [space, a, b] = parts.as_slice() else {
        return None;
    };
    let space = space.strip_prefix("in")?.trim();
    let oklab = ["oklab", "oklch", "lab", "lch"]
        .iter()
        .any(|s| space.starts_with(s));
    let stop = |s: &str| -> Option<(Rgba, Option<f64>)> {
        let words = split_words(s);
        let mut colour_part = None;
        let mut pct = None;
        for w in words {
            if let Some(p) = w.strip_suffix('%')
                && let Ok(v) = p.parse::<f64>()
            {
                pct = Some(v / 100.0);
            } else {
                colour_part = Some(w);
            }
        }
        Some((self::colour(colour_part?)?, pct))
    };
    let (ca, pa) = stop(a)?;
    let (cb, pb) = stop(b)?;
    let (pa, pb) = match (pa, pb) {
        (None, None) => (0.5, 0.5),
        (Some(p), None) => (p, 1.0 - p),
        (None, Some(q)) => (1.0 - q, q),
        (Some(p), Some(q)) => (p, q),
    };
    let sum = pa + pb;
    if sum <= 0.0 {
        return None;
    }
    let (wa, wb) = (pa / sum, pb / sum);
    let alpha_scale = sum.min(1.0);
    let a_out = ca.a * wa + cb.a * wb;
    if a_out <= 0.0 {
        return Some(Rgba::TRANSPARENT);
    }
    let mix = |x: f64, y: f64| (x * ca.a * wa + y * cb.a * wb) / a_out;
    let (r, g, bl) = if oklab {
        let (la, aa, ba) = rgb_to_oklab(ca);
        let (lb, ab, bb) = rgb_to_oklab(cb);
        oklab_to_rgb(mix(la, lb), mix(aa, ab), mix(ba, bb))
    } else {
        (mix(ca.r, cb.r), mix(ca.g, cb.g), mix(ca.b, cb.b))
    };
    Some(Rgba {
        r,
        g,
        b: bl,
        a: a_out * alpha_scale,
    })
}

/// `88, 101, 242` or `88 101 242`: the bare channels that themes keep in a
/// variable and use as `rgb(var(--accent))`.
fn triplet(v: &str) -> Option<Rgba> {
    let parts: Vec<&str> = if v.contains(',') {
        v.split(',').map(str::trim).collect()
    } else {
        v.split_whitespace().collect()
    };
    if parts.len() != 3 || parts.iter().any(|p| p.contains('%')) {
        return None;
    }
    let c = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|v| (0.0..=255.0).contains(v))
            .map(|v| v / 255.0)
    };
    Some(Rgba {
        r: c(parts[0])?,
        g: c(parts[1])?,
        b: c(parts[2])?,
        a: 1.0,
    })
}

// ---- calc() ----

/// `v` with every `calc(...)` replaced by its value. `None` when one can't
/// be evaluated.
pub(crate) fn calc_all(v: &str) -> Option<String> {
    let mut out = v.to_string();
    for _ in 0..32 {
        let lower = out.to_ascii_lowercase();
        let Some(at) = lower.find("calc(") else {
            return Some(out);
        };
        let open = at + 4;
        let close = matching_close(&out, open)?;
        let value = eval(&out[open + 1..close])?;
        out.replace_range(at..=close, &value.to_css());
    }
    None
}

/// A number with its unit (`""` for none).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Quantity {
    pub n: f64,
    pub unit: String,
}

impl Quantity {
    fn to_css(&self) -> String {
        let n = (self.n * 10_000.0).round() / 10_000.0;
        format!("{n}{}", self.unit)
    }
}

/// Evaluate a `calc()` body: `+ - * /`, parentheses, and numbers with
/// units. Adding a unitless 0 to a length is allowed, as CSS allows 0.
pub(crate) fn eval(expr: &str) -> Option<Quantity> {
    let tokens = lex(expr)?;
    let mut p = Parser { t: &tokens, i: 0 };
    let v = p.sum()?;
    (p.i == tokens.len()).then_some(v)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(Quantity),
    Op(char),
    Open,
    Close,
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if c == ')' {
            out.push(Tok::Close);
            i += 1;
        } else if "*/+".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else if c == '-' && !matches!(out.last(), None | Some(Tok::Op(_) | Tok::Open)) {
            out.push(Tok::Op('-'));
            i += 1;
        } else if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let n: f64 = s[start..i].parse().ok()?;
            let ustart = i;
            while i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'%') {
                i += 1;
            }
            out.push(Tok::Num(Quantity {
                n,
                unit: s[ustart..i].to_ascii_lowercase(),
            }));
        } else if s[i..].starts_with("calc(") {
            // A nested `calc(` is a parenthesis.
            out.push(Tok::Open);
            i += 5;
        } else {
            return None;
        }
    }
    Some(out)
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
}

impl Parser<'_> {
    fn sum(&mut self) -> Option<Quantity> {
        let mut v = self.product()?;
        while let Some(Tok::Op(op @ ('+' | '-'))) = self.t.get(self.i) {
            let op = *op;
            self.i += 1;
            let r = self.product()?;
            let unit = match (v.unit.as_str(), r.unit.as_str()) {
                (a, b) if a == b => v.unit.clone(),
                ("", _) if v.n == 0.0 => r.unit.clone(),
                (_, "") if r.n == 0.0 => v.unit.clone(),
                _ => return None,
            };
            v = Quantity {
                n: if op == '+' { v.n + r.n } else { v.n - r.n },
                unit,
            };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<Quantity> {
        let mut v = self.atom()?;
        while let Some(Tok::Op(op @ ('*' | '/'))) = self.t.get(self.i) {
            let op = *op;
            self.i += 1;
            let r = self.atom()?;
            v = match op {
                '*' if r.unit.is_empty() => Quantity {
                    n: v.n * r.n,
                    unit: v.unit,
                },
                '*' if v.unit.is_empty() => Quantity {
                    n: v.n * r.n,
                    unit: r.unit,
                },
                '/' if r.unit.is_empty() && r.n != 0.0 => Quantity {
                    n: v.n / r.n,
                    unit: v.unit,
                },
                _ => return None,
            };
        }
        Some(v)
    }

    fn atom(&mut self) -> Option<Quantity> {
        match self.t.get(self.i)? {
            Tok::Num(q) => {
                self.i += 1;
                Some(q.clone())
            }
            Tok::Open => {
                self.i += 1;
                let v = self.sum()?;
                (self.t.get(self.i) == Some(&Tok::Close)).then(|| {
                    self.i += 1;
                    v
                })
            }
            _ => None,
        }
    }
}

/// A length in logical pixels: `8px`, `8`, `0.5rem`, `0.5em` (16 px each).
pub(crate) fn length(v: &str) -> Option<f32> {
    let v = calc_all(v.trim())?;
    let v = v.trim();
    let px = if let Some(n) = v.strip_suffix("px") {
        n.trim().parse::<f64>().ok()?
    } else if let Some(n) = v.strip_suffix("rem").or_else(|| v.strip_suffix("em")) {
        n.trim().parse::<f64>().ok()? * 16.0
    } else {
        v.parse::<f64>().ok()?
    };
    px.is_finite().then_some(px as f32)
}

/// CSS's named colours.
#[expect(
    clippy::too_many_lines,
    reason = "the table of CSS's 148 named colours"
)]
fn named(name: &str) -> Option<u32> {
    Some(match name {
        "aliceblue" => 0xf0f8ff,
        "antiquewhite" => 0xfaebd7,
        "aqua" | "cyan" => 0x00ffff,
        "aquamarine" => 0x7fffd4,
        "azure" => 0xf0ffff,
        "beige" => 0xf5f5dc,
        "bisque" => 0xffe4c4,
        "black" => 0x000000,
        "blanchedalmond" => 0xffebcd,
        "blue" => 0x0000ff,
        "blueviolet" => 0x8a2be2,
        "brown" => 0xa52a2a,
        "burlywood" => 0xdeb887,
        "cadetblue" => 0x5f9ea0,
        "chartreuse" => 0x7fff00,
        "chocolate" => 0xd2691e,
        "coral" => 0xff7f50,
        "cornflowerblue" => 0x6495ed,
        "cornsilk" => 0xfff8dc,
        "crimson" => 0xdc143c,
        "darkblue" => 0x00008b,
        "darkcyan" => 0x008b8b,
        "darkgoldenrod" => 0xb8860b,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "darkgreen" => 0x006400,
        "darkkhaki" => 0xbdb76b,
        "darkmagenta" => 0x8b008b,
        "darkolivegreen" => 0x556b2f,
        "darkorange" => 0xff8c00,
        "darkorchid" => 0x9932cc,
        "darkred" => 0x8b0000,
        "darksalmon" => 0xe9967a,
        "darkseagreen" => 0x8fbc8f,
        "darkslateblue" => 0x483d8b,
        "darkslategray" | "darkslategrey" => 0x2f4f4f,
        "darkturquoise" => 0x00ced1,
        "darkviolet" => 0x9400d3,
        "deeppink" => 0xff1493,
        "deepskyblue" => 0x00bfff,
        "dimgray" | "dimgrey" => 0x696969,
        "dodgerblue" => 0x1e90ff,
        "firebrick" => 0xb22222,
        "floralwhite" => 0xfffaf0,
        "forestgreen" => 0x228b22,
        "fuchsia" | "magenta" => 0xff00ff,
        "gainsboro" => 0xdcdcdc,
        "ghostwhite" => 0xf8f8ff,
        "gold" => 0xffd700,
        "goldenrod" => 0xdaa520,
        "gray" | "grey" => 0x808080,
        "green" => 0x008000,
        "greenyellow" => 0xadff2f,
        "honeydew" => 0xf0fff0,
        "hotpink" => 0xff69b4,
        "indianred" => 0xcd5c5c,
        "indigo" => 0x4b0082,
        "ivory" => 0xfffff0,
        "khaki" => 0xf0e68c,
        "lavender" => 0xe6e6fa,
        "lavenderblush" => 0xfff0f5,
        "lawngreen" => 0x7cfc00,
        "lemonchiffon" => 0xfffacd,
        "lightblue" => 0xadd8e6,
        "lightcoral" => 0xf08080,
        "lightcyan" => 0xe0ffff,
        "lightgoldenrodyellow" => 0xfafad2,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "lightgreen" => 0x90ee90,
        "lightpink" => 0xffb6c1,
        "lightsalmon" => 0xffa07a,
        "lightseagreen" => 0x20b2aa,
        "lightskyblue" => 0x87cefa,
        "lightslategray" | "lightslategrey" => 0x778899,
        "lightsteelblue" => 0xb0c4de,
        "lightyellow" => 0xffffe0,
        "lime" => 0x00ff00,
        "limegreen" => 0x32cd32,
        "linen" => 0xfaf0e6,
        "maroon" => 0x800000,
        "mediumaquamarine" => 0x66cdaa,
        "mediumblue" => 0x0000cd,
        "mediumorchid" => 0xba55d3,
        "mediumpurple" => 0x9370db,
        "mediumseagreen" => 0x3cb371,
        "mediumslateblue" => 0x7b68ee,
        "mediumspringgreen" => 0x00fa9a,
        "mediumturquoise" => 0x48d1cc,
        "mediumvioletred" => 0xc71585,
        "midnightblue" => 0x191970,
        "mintcream" => 0xf5fffa,
        "mistyrose" => 0xffe4e1,
        "moccasin" => 0xffe4b5,
        "navajowhite" => 0xffdead,
        "navy" => 0x000080,
        "oldlace" => 0xfdf5e6,
        "olive" => 0x808000,
        "olivedrab" => 0x6b8e23,
        "orange" => 0xffa500,
        "orangered" => 0xff4500,
        "orchid" => 0xda70d6,
        "palegoldenrod" => 0xeee8aa,
        "palegreen" => 0x98fb98,
        "paleturquoise" => 0xafeeee,
        "palevioletred" => 0xdb7093,
        "papayawhip" => 0xffefd5,
        "peachpuff" => 0xffdab9,
        "peru" => 0xcd853f,
        "pink" => 0xffc0cb,
        "plum" => 0xdda0dd,
        "powderblue" => 0xb0e0e6,
        "purple" => 0x800080,
        "rebeccapurple" => 0x663399,
        "red" => 0xff0000,
        "rosybrown" => 0xbc8f8f,
        "royalblue" => 0x4169e1,
        "saddlebrown" => 0x8b4513,
        "salmon" => 0xfa8072,
        "sandybrown" => 0xf4a460,
        "seagreen" => 0x2e8b57,
        "seashell" => 0xfff5ee,
        "sienna" => 0xa0522d,
        "silver" => 0xc0c0c0,
        "skyblue" => 0x87ceeb,
        "slateblue" => 0x6a5acd,
        "slategray" | "slategrey" => 0x708090,
        "snow" => 0xfffafa,
        "springgreen" => 0x00ff7f,
        "steelblue" => 0x4682b4,
        "tan" => 0xd2b48c,
        "teal" => 0x008080,
        "thistle" => 0xd8bfd8,
        "tomato" => 0xff6347,
        "turquoise" => 0x40e0d0,
        "violet" => 0xee82ee,
        "wheat" => 0xf5deb3,
        "white" => 0xffffff,
        "whitesmoke" => 0xf5f5f5,
        "yellow" => 0xffff00,
        "yellowgreen" => 0x9acd32,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(v: &str) -> String {
        parse(v).unwrap().0.to_color().to_hex()
    }

    #[test]
    fn every_syntax_a_theme_writes() {
        assert_eq!(hex("#5865F2"), "#5865f2");
        assert_eq!(hex("#fff"), "#ffffff");
        assert_eq!(hex("#0008"), "#00000088");
        assert_eq!(hex("rgb(88, 101, 242)"), "#5865f2");
        assert_eq!(hex("rgba(0, 0, 0, 0.4)"), "#00000066");
        assert_eq!(hex("rgb(88 101 242 / 50%)"), "#5865f280");
        assert_eq!(hex("hsl(235, 85.6%, 64.7%)"), "#5865f2");
        assert_eq!(hex("hsla(220, 15%, 10%, 1)"), "#16181d");
        assert_eq!(hex("hsl(220 calc(1 * 7.7%) 22.9%)"), "#36393f");
        assert_eq!(hex("hsl(220, 0%, 100%, 0.1)"), "#ffffff1a");
        assert_eq!(hex("88, 101, 242"), "#5865f2");
        assert_eq!(hex("rebeccapurple"), "#663399");
        assert_eq!(hex("transparent"), "#00000000");
        assert_eq!(hex("hwb(0 0% 0%)"), "#ff0000");
        // oklch(70% 0.1 215) is a soft cyan.
        let c = parse("oklch(70% 0.1 215)").unwrap().0.to_color();
        assert!(c.b > c.r && c.g > c.r, "{c:?}");
        assert_eq!(hex("oklch(100% 0 0)"), "#ffffff");
        assert_eq!(hex("oklch(0% 0 0 / 0.5)"), "#00000080");
    }

    #[test]
    fn color_mix_with_transparent_keeps_the_colour() {
        assert_eq!(
            hex("color-mix(in hsl, #5865f2, transparent 90%)"),
            "#5865f21a"
        );
        assert_eq!(hex("color-mix(in srgb, #000000, #ffffff)"), "#808080");
        assert_eq!(hex("color-mix(in oklab, #ffffff 100%, #000000)"), "#ffffff");
    }

    #[test]
    fn a_gradient_is_its_first_stop() {
        let (c, approx) = parse(
            "linear-gradient(to right, color-mix(in hsl, #5865f2, transparent 90%) 40%, transparent)",
        )
        .unwrap();
        assert!(approx);
        assert_eq!(c.to_color().to_hex(), "#5865f21a");
    }

    #[test]
    fn calc_and_lengths() {
        assert!((eval("1*85.6%").unwrap().n - 85.6).abs() < 1e-9);
        assert_eq!(eval("(2px + 3px) * 2").unwrap().to_css(), "10px");
        assert_eq!(eval("8px - 0").unwrap().to_css(), "8px");
        assert!(eval("2px + 3%").is_none());
        assert_eq!(length("8px"), Some(8.0));
        assert_eq!(length("0.5rem"), Some(8.0));
        assert_eq!(length("calc(4px * 2)"), Some(8.0));
        assert!(parse("url(x.png)").is_none());
        assert!(parse("on").is_none());
        assert!(parse("12px").is_none());
    }
}
