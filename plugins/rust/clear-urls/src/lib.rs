//! Clear URLs: the links in a message the user sends or edits lose their
//! tracking parameters before the client sends it. `utm_*`, `fbclid`,
//! `gclid`, YouTube's and Spotify's `si`, and the rest of [`TRACKING`], plus
//! any the user adds in the settings. A link's other parameters stay, in
//! their order.

use rekindle_sdk::events::{self, RequestVerdict};
use rekindle_sdk::prelude::*;
use serde_json::Value;

/// Parameters removed from every link. A name ending in `*` is a prefix.
const TRACKING: &[&str] = &[
    "utm_*",
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "mc_cid",
    "mc_eid",
    "igshid",
    "igsh",
    "si",
    "ref_src",
    "ref_url",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "yclid",
    "twclid",
    "ttclid",
    "s_cid",
    "spm",
    "pp",
    "feature",
    "trk",
    "trackingId",
];

struct ClearUrls;

fn tracked(name: &str, extra: &[String]) -> bool {
    let lower = name.to_ascii_lowercase();
    TRACKING
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str))
        .any(|t| match t.strip_suffix('*') {
            Some(prefix) => lower.starts_with(&prefix.to_ascii_lowercase()),
            None => lower == t.to_ascii_lowercase(),
        })
}

/// `url` without its tracking parameters.
fn clean_url(url: &str, extra: &[String]) -> String {
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let Some((path, query)) = base.split_once('?') else {
        return url.to_string();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .filter(|p| !tracked(p.split('=').next().unwrap_or(p), extra))
        .collect();
    let mut out = path.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Where a link that starts at `from` in `text` ends: at whitespace, or
/// at the `>` of a `<link>` that suppresses its embed.
fn link_end(text: &str, from: usize) -> usize {
    text[from..]
        .find(|c: char| c.is_whitespace() || c == '>')
        .map_or(text.len(), |n| from + n)
}

/// `text` with every link's tracking parameters removed.
fn clean_text(text: &str, extra: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(n) = text[at..].find("http") {
        let start = at + n;
        let rest = &text[start..];
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            out.push_str(&text[at..start + 4]);
            at = start + 4;
            continue;
        }
        let end = link_end(text, start);
        out.push_str(&text[at..start]);
        out.push_str(&clean_url(&text[start..end], extra));
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// The request's body with its `content` cleaned, if that changed it.
fn rewrite(body: &str, extra: &[String]) -> Option<String> {
    let mut v: Value = serde_json::from_str(body).ok()?;
    let content = v.get("content")?.as_str()?;
    let cleaned = clean_text(content, extra);
    if cleaned == content {
        return None;
    }
    v["content"] = Value::String(cleaned);
    Some(v.to_string())
}

fn verdict(body: Option<&str>) -> RequestVerdict {
    let extra = settings::items("extra");
    match body.and_then(|b| rewrite(b, &extra)) {
        Some(b) => RequestVerdict::Replace(b),
        None => RequestVerdict::Pass,
    }
}

impl Plugin for ClearUrls {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        for route in [
            "POST /channels/:channel/messages",
            "PATCH /channels/:channel/messages/:message",
        ] {
            events::on_request(route, |_: &mut Self, req, _| verdict(req.body.as_deref()))
                .map_err(|e| format!("can't see {route}: {e:?}"))?;
        }
        Ok(ClearUrls)
    }
}

rekindle_sdk::plugin!(ClearUrls);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_parameters_go_and_the_rest_stay() {
        let none: Vec<String> = Vec::new();
        assert_eq!(
            clean_url("https://youtu.be/abc?si=XYZ&t=42", &none),
            "https://youtu.be/abc?t=42"
        );
        assert_eq!(
            clean_url("https://ex.com/a?utm_source=x&utm_medium=y#top", &none),
            "https://ex.com/a#top"
        );
        assert_eq!(
            clean_text(
                "see <https://ex.com/?fbclid=1&id=2> and http://b.c/?gclid=3 ok",
                &none
            ),
            "see <https://ex.com/?id=2> and http://b.c/ ok"
        );
        assert_eq!(clean_text("no links, httpd", &none), "no links, httpd");
        assert_eq!(
            clean_url("https://ex.com/?ref=1&keep=2", &["ref".to_string()]),
            "https://ex.com/?keep=2"
        );
    }

    #[test]
    fn only_a_changed_body_is_replaced() {
        let none: Vec<String> = Vec::new();
        assert_eq!(rewrite(r#"{"content":"hi"}"#, &none), None);
        let b = rewrite(
            r#"{"content":"https://x.com/a?s=20","nonce":"1"}"#,
            &["s".into()],
        )
        .unwrap();
        assert!(b.contains(r#""content":"https://x.com/a""#), "{b}");
        assert!(b.contains(r#""nonce":"1""#));
    }
}
