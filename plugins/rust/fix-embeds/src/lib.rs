//! Fix Embeds: links in a message the user sends or edits are rewritten
//! to hosts that give Discord a working embed, before the client sends
//! it. X and Twitter go to the host picked in the settings, Instagram to
//! ddinstagram.com, TikTok to tnktok.com and Reddit to rxddit.com, each
//! with its own switch. The user's own rules replace one host with
//! another. A link inside `<...>`, which the user asked not to embed, is
//! left as it is.

use rekindle_sdk::events::{self, RequestVerdict};
use rekindle_sdk::prelude::*;
use serde_json::Value;

struct FixEmbeds;

/// (host, replacement) for every rule in force, from the settings.
fn rules() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let twitter = ["fxtwitter.com", "vxtwitter.com", "fixupx.com"];
    if let Some(to) = twitter.get(settings::selected("twitter") as usize) {
        for from in ["x.com", "twitter.com"] {
            out.push((from.to_string(), (*to).to_string()));
        }
    }
    for (key, from, to) in [
        ("instagram", "instagram.com", "ddinstagram.com"),
        ("tiktok", "tiktok.com", "tnktok.com"),
        ("reddit", "reddit.com", "rxddit.com"),
    ] {
        if settings::bool(key) {
            out.push((from.to_string(), to.to_string()));
        }
    }
    for row in settings::rows("rules") {
        if let [from, to] = row.as_slice()
            && !from.trim().is_empty()
            && !to.trim().is_empty()
        {
            out.push((from.trim().to_ascii_lowercase(), to.trim().to_string()));
        }
    }
    out
}

/// `url` on its rule's host, if one matches its host or `www.` and
/// `mobile.` forms of it.
fn fix_url(url: &str, rules: &[(String, String)]) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].to_ascii_lowercase();
    let bare = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("mobile."))
        .or_else(|| host.strip_prefix("vm."))
        .unwrap_or(&host);
    let (_, to) = rules.iter().find(|(from, _)| from == bare)?;
    // A short TikTok link keeps its subdomain on the new host.
    let to = match host.strip_suffix(bare) {
        Some("vm.") => format!("vm.{to}"),
        _ => to.clone(),
    };
    Some(format!("{scheme}://{to}{}", &rest[end..]))
}

/// `text` with every link that isn't in `<...>` fixed.
fn fix_text(text: &str, rules: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(n) = text[at..].find("http") {
        let start = at + n;
        let rest = &text[start..];
        let end = start
            + rest
                .find(|c: char| c.is_whitespace() || c == '>')
                .unwrap_or(rest.len());
        out.push_str(&text[at..start]);
        let link = &text[start..end];
        let suppressed = text[..start].ends_with('<');
        let is_link = link.starts_with("https://") || link.starts_with("http://");
        match fix_url(link, rules).filter(|_| is_link && !suppressed) {
            Some(fixed) => out.push_str(&fixed),
            None => out.push_str(link),
        }
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

fn rewrite(body: &str, rules: &[(String, String)]) -> Option<String> {
    let mut v: Value = serde_json::from_str(body).ok()?;
    let content = v.get("content")?.as_str()?;
    let fixed = fix_text(content, rules);
    if fixed == content {
        return None;
    }
    v["content"] = Value::String(fixed);
    Some(v.to_string())
}

impl Plugin for FixEmbeds {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        for route in [
            "POST /channels/:channel/messages",
            "PATCH /channels/:channel/messages/:message",
        ] {
            events::on_request(route, |_: &mut Self, req, _| {
                match req.body.as_deref().and_then(|b| rewrite(b, &rules())) {
                    Some(b) => RequestVerdict::Replace(b),
                    None => RequestVerdict::Pass,
                }
            })
            .map_err(|e| format!("can't see {route}: {e:?}"))?;
        }
        Ok(FixEmbeds)
    }
}

rekindle_sdk::plugin!(FixEmbeds);

#[cfg(test)]
mod tests {
    use super::*;

    fn r() -> Vec<(String, String)> {
        vec![
            ("x.com".into(), "fxtwitter.com".into()),
            ("tiktok.com".into(), "tnktok.com".into()),
        ]
    }

    #[test]
    fn links_move_to_their_rules_host() {
        assert_eq!(
            fix_text("look https://x.com/a/status/1?s=20 now", &r()),
            "look https://fxtwitter.com/a/status/1?s=20 now"
        );
        assert_eq!(
            fix_text(
                "https://www.tiktok.com/@a/video/1 https://vm.tiktok.com/ZM1/",
                &r()
            ),
            "https://tnktok.com/@a/video/1 https://vm.tnktok.com/ZM1/"
        );
        assert_eq!(fix_text("<https://x.com/a>", &r()), "<https://x.com/a>");
        assert_eq!(fix_text("https://box.com/a", &r()), "https://box.com/a");
    }

    #[test]
    fn only_a_changed_body_is_replaced() {
        assert_eq!(rewrite(r#"{"content":"hi"}"#, &r()), None);
        assert!(
            rewrite(r#"{"content":"https://x.com/a"}"#, &r())
                .unwrap()
                .contains("fxtwitter.com")
        );
    }
}
