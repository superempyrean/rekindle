//! A forgiving reader for a theme's CSS: its `@import`s, and its rules with
//! their selectors and declarations, values left as written. Conditional
//! at-rules (`@media`, `@supports`, `@container`, `@layer`) are read
//! through; the rest (`@keyframes`, `@font-face`, `@property`) are counted
//! and skipped. Nothing in a theme's CSS is an error here: what can't be
//! read is skipped.

/// A parsed stylesheet.
#[derive(Debug, Default)]
pub(crate) struct Sheet {
    /// `@import` URLs, in order.
    pub imports: Vec<String>,
    pub rules: Vec<Rule>,
    /// At-rules skipped: `@keyframes`, `@font-face` and the like.
    pub skipped_at_rules: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Rule {
    /// The selector list, split at its top-level commas.
    pub selectors: Vec<String>,
    /// `(name, value)`, `!important` taken off.
    pub decls: Vec<(String, String)>,
    /// Rules nested in this one's block (CSS nesting), skipped.
    pub nested: usize,
}

/// Read `text`.
pub(crate) fn parse(text: &str) -> Sheet {
    let text = strip_comments(text);
    let mut sheet = Sheet::default();
    items(&text, &mut sheet, 0);
    sheet
}

/// The first comment, if the text starts with one.
pub(crate) fn first_comment(text: &str) -> Option<&str> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    let rest = t.strip_prefix("/*")?;
    let end = rest.find("*/")?;
    Some(&rest[..end])
}

/// `text` without comments, outside strings.
pub(crate) fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    let mut quote: Option<char> = None;
    while let Some((i, c)) = chars.next() {
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' {
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            out.push(c);
        } else if c == '/' && text[i..].starts_with("/*") {
            chars.next();
            match text[i + 2..].find("*/") {
                Some(end) => {
                    let stop = i + 2 + end + 2;
                    while chars.peek().is_some_and(|(j, _)| *j < stop) {
                        chars.next();
                    }
                    out.push(' ');
                }
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The byte index of the first of `stops` at depth 0 in `s` from `from`,
/// outside strings and parentheses, and which one it was.
fn find_top(s: &str, from: usize, stops: &[char]) -> Option<(usize, char)> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in s[from..].char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            c if depth <= 0 && stops.contains(&c) => return Some((from + i, c)),
            _ => {}
        }
    }
    None
}

/// The index of the `}` that closes the `{` at `open`.
fn block_end(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open;
    loop {
        let (at, c) = find_top(s, i, &['{', '}'])?;
        if c == '{' {
            depth += 1;
        } else {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
        i = at + 1;
    }
}

/// At-rules whose block holds rules the theme means to apply.
const CONDITIONAL: &[&str] = &[
    "media",
    "supports",
    "container",
    "layer",
    "document",
    "scope",
];

fn items(s: &str, sheet: &mut Sheet, depth: usize) {
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let skip = rest.len() - rest.trim_start().len();
        i += skip;
        if i >= s.len() {
            return;
        }
        if s[i..].starts_with('}') {
            i += 1;
            continue;
        }
        let Some((at, c)) = find_top(s, i, &['{', ';', '}']) else {
            return;
        };
        let prelude = s[i..at].trim();
        if c == ';' || c == '}' {
            if let Some(url) = import_url(prelude) {
                sheet.imports.push(url);
            }
            i = at + 1;
            continue;
        }
        let Some(end) = block_end(s, at) else {
            return;
        };
        let body = &s[at + 1..end];
        if let Some(at_rule) = prelude.strip_prefix('@') {
            let name = at_rule
                .split(|c: char| c.is_whitespace() || c == '(')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if CONDITIONAL.contains(&name.as_str()) && depth < 8 {
                items(body, sheet, depth + 1);
            } else {
                sheet.skipped_at_rules += 1;
            }
        } else if !prelude.is_empty() {
            sheet.rules.push(rule(prelude, body));
        }
        i = end + 1;
    }
}

/// The URL of `@import url("…") …;` or `@import "…";`.
fn import_url(prelude: &str) -> Option<String> {
    let rest = prelude.strip_prefix("@import")?.trim_start();
    let unquote = |s: &str| s.trim().trim_matches(['"', '\'']).trim().to_string();
    let url = if let Some(r) = rest.strip_prefix("url(") {
        unquote(&r[..r.find(')')?])
    } else {
        let q = rest.chars().next()?;
        if q != '"' && q != '\'' {
            return None;
        }
        let r = &rest[1..];
        r[..r.find(q)?].to_string()
    };
    (!url.is_empty()).then_some(url)
}

fn rule(prelude: &str, body: &str) -> Rule {
    let selectors = super::color::split_top(prelude, ',')
        .into_iter()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .collect();
    let mut decls = Vec::new();
    let mut nested = 0;
    let mut i = 0;
    while i < body.len() {
        let Some((at, c)) = find_top(body, i, &['{', ';']) else {
            decl(&body[i..], &mut decls);
            break;
        };
        if c == '{' {
            nested += 1;
            match block_end(body, at) {
                Some(end) => i = end + 1,
                None => break,
            }
            continue;
        }
        decl(&body[i..at], &mut decls);
        i = at + 1;
    }
    Rule {
        selectors,
        decls,
        nested,
    }
}

fn decl(text: &str, out: &mut Vec<(String, String)>) {
    let Some((k, v)) = text.split_once(':') else {
        return;
    };
    let k = k.trim();
    if k.is_empty() || k.contains(char::is_whitespace) {
        return;
    }
    let mut v = v.trim();
    if let Some(stripped) = v.strip_suffix("!important") {
        v = stripped.trim_end();
    }
    let name = if k.starts_with("--") {
        k.to_string()
    } else {
        k.to_ascii_lowercase()
    };
    out.push((name, v.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rules_at_rules_and_imports() {
        let s = parse(
            r#"/** @name X */
@import url('https://example.com/a.css');
@import "https://example.com/b.css" screen;
@charset "utf-8";
:root { --a: #fff; --b: url("x;y.png"); /* c */ --c: var(--a) !important }
@media (max-width: 10px) { .x_1, .y_2 { color: red } }
@container root style(--colors: on) { body, .theme-dark:not(.p) { --d: 1px } }
@keyframes spin { from { opacity: 0 } to { opacity: 1 } }
@font-face { font-family: x; src: url(a.woff) }
.nest { --e: 1; & .child { color: blue } }
"#,
        );
        assert_eq!(
            s.imports,
            ["https://example.com/a.css", "https://example.com/b.css"]
        );
        assert_eq!(s.skipped_at_rules, 2);
        let root = &s.rules[0];
        assert_eq!(root.selectors, [":root"]);
        assert_eq!(
            root.decls,
            [
                ("--a".into(), "#fff".into()),
                ("--b".into(), "url(\"x;y.png\")".into()),
                ("--c".into(), "var(--a)".into())
            ]
        );
        assert_eq!(s.rules[1].selectors, [".x_1", ".y_2"]);
        assert_eq!(s.rules[2].selectors, ["body", ".theme-dark:not(.p)"]);
        assert_eq!(s.rules[3].nested, 1);
        assert_eq!(s.rules.len(), 4);
    }

    #[test]
    fn a_broken_sheet_reads_up_to_the_break() {
        let s = parse(":root { --a: red; } .x { color: ");
        assert_eq!(s.rules.len(), 1);
        assert_eq!(first_comment("  /** @name y */ x"), Some("* @name y "));
    }
}
