//! Spoiler Mode: a chat-bar button that, while it is on, sends everything
//! behind a spoiler. Each file is sent as a spoiler the way the client's
//! own "Mark as spoiler" does it, by a `SPOILER_` filename, and the text
//! goes between `||`, unless the settings say to leave it.

use rekindle_sdk::events::{self, RequestVerdict};
use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::UiError;
use serde_json::Value;

const BUTTON: &str = "toggle";
const PREFIX: &str = "SPOILER_";

struct SpoilerMode {
    on: Persisted<bool>,
}

fn spoil(body: &str, text: bool) -> Option<String> {
    let mut v: Value = serde_json::from_str(body).ok()?;
    let mut changed = false;
    if text
        && let Some(c) = v.get("content").and_then(Value::as_str)
        && !c.trim().is_empty()
        && !(c.starts_with("||") && c.ends_with("||"))
    {
        v["content"] = Value::String(format!("||{c}||"));
        changed = true;
    }
    if let Some(files) = v.get_mut("attachments").and_then(Value::as_array_mut) {
        for f in files {
            if let Some(name) = f.get("filename").and_then(Value::as_str)
                && !name.starts_with(PREFIX)
            {
                f["filename"] = Value::String(format!("{PREFIX}{name}"));
                changed = true;
            }
        }
    }
    changed.then(|| v.to_string())
}

impl SpoilerMode {
    fn draw(&self) {
        let on = *self.on.get();
        let tip = if on {
            "Spoiler mode: on"
        } else {
            "Spoiler mode: off"
        };
        let b = IconButton::new(BUTTON, Icon::EyeOff, tip)
            .active(on)
            .on_click(|s: &mut Self, _| s.flip());
        match slots::add_button(slots::CHAT_BAR, b) {
            Ok(()) | Err(UiError::Unavailable) => {}
            Err(e) => warn!("chat-bar button: {e:?}"),
        }
    }

    fn flip(&mut self) {
        let on = !*self.on.get();
        if let Err(e) = self.on.set(on) {
            warn!("couldn't keep the toggle: {e:?}");
        }
        self.draw();
        ui::toast(if on {
            "Everything you send is a spoiler"
        } else {
            "Spoiler mode is off"
        });
    }
}

impl Plugin for SpoilerMode {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::on_request(
            "POST /channels/:channel/messages",
            |s: &mut Self, req, _| {
                if !*s.on.get() {
                    return RequestVerdict::Pass;
                }
                match req
                    .body
                    .as_deref()
                    .and_then(|b| spoil(b, settings::bool("text")))
                {
                    Some(b) => RequestVerdict::Replace(b),
                    None => RequestVerdict::Pass,
                }
            },
        )
        .map_err(|e| format!("can't see messages being sent: {e:?}"))?;
        let s = SpoilerMode {
            on: Persisted::with_default("on", false),
        };
        s.draw();
        Ok(s)
    }
}

rekindle_sdk::plugin!(SpoilerMode);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_files_are_spoilered_once() {
        let b = spoil(
            r#"{"content":"twist","attachments":[{"id":"0","filename":"a.png","uploaded_filename":"x/a.png"}]}"#,
            true,
        )
        .unwrap();
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["content"], "||twist||");
        assert_eq!(v["attachments"][0]["filename"], "SPOILER_a.png");
        assert_eq!(v["attachments"][0]["uploaded_filename"], "x/a.png");
        assert_eq!(spoil(&b, true), None);
        assert_eq!(spoil(r#"{"content":"keep"}"#, false), None);
    }
}
