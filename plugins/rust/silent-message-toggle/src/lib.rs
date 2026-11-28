//! Silent Message Toggle: a chat-bar button that, while it is on, sends
//! the user's messages with Discord's "suppress notifications" flag, as
//! `@silent` at the start of a message does. Nobody is notified and the
//! message still arrives. "Turn off again after one message" makes it a
//! one-shot. A message that starts with the prefix in the settings is sent
//! silently too, without the prefix.

use rekindle_sdk::events::{self, RequestVerdict};
use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::UiError;
use serde_json::Value;

const BUTTON: &str = "toggle";
/// Discord's `SUPPRESS_NOTIFICATIONS` message flag.
const SILENT: u64 = 1 << 12;

struct Silent {
    on: Persisted<bool>,
}

/// The body with the flag set, and the prefix taken off when `prefix`
/// matched; `None` when the message stays as it is.
fn silence(body: &str, on: bool, prefix: &str) -> Option<String> {
    let mut v: Value = serde_json::from_str(body).ok()?;
    let content = v
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let prefixed = !prefix.is_empty() && content.starts_with(prefix);
    if !on && !prefixed {
        return None;
    }
    if prefixed {
        v["content"] = Value::String(content[prefix.len()..].trim_start().to_string());
    }
    let flags = v.get("flags").and_then(Value::as_u64).unwrap_or(0);
    v["flags"] = Value::from(flags | SILENT);
    Some(v.to_string())
}

impl Silent {
    fn draw(&self) {
        let on = *self.on.get();
        let tip = if on {
            "Silent messages: on"
        } else {
            "Silent messages: off"
        };
        let b = IconButton::new(BUTTON, Icon::Bell, tip)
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
            "Your messages are sent silently"
        } else {
            "Your messages notify people again"
        });
    }
}

impl Plugin for Silent {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::on_request(
            "POST /channels/:channel/messages",
            |s: &mut Self, req, _| {
                let on = *s.on.get();
                match req
                    .body
                    .as_deref()
                    .and_then(|b| silence(b, on, &settings::text("prefix")))
                {
                    Some(b) => {
                        if on && settings::bool("once") {
                            let _ = s.on.set(false);
                            s.draw();
                        }
                        RequestVerdict::Replace(b)
                    }
                    None => RequestVerdict::Pass,
                }
            },
        )
        .map_err(|e| format!("can't see messages being sent: {e:?}"))?;
        let s = Silent {
            on: Persisted::with_default("on", false),
        };
        s.draw();
        Ok(s)
    }
}

rekindle_sdk::plugin!(Silent);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_is_added_to_what_is_there() {
        let b = silence(r#"{"content":"hi","flags":4}"#, true, "").unwrap();
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["flags"], 4 | SILENT);
        assert_eq!(silence(r#"{"content":"hi"}"#, false, ""), None);
    }

    #[test]
    fn a_prefix_sends_silently_without_it() {
        let b = silence(r#"{"content":"!s hello"}"#, false, "!s").unwrap();
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["content"], "hello");
        assert_eq!(v["flags"], SILENT);
    }
}
