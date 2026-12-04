//! In-Window Notifications: a banner inside the client's window for each
//! direct message and each message that mentions the user, unless it is in
//! the channel the user has open. The banner is the client's toast, so it
//! shows on every platform rekindle runs on, focused or not.
//!
//! Messages from the user and from bots are left out, and so are
//! `@everyone` and role mentions.
//!
//! The `hide-os-notifications` setting, off by default, turns on the host's
//! tweak of the same name, which keeps the client's own notifications from
//! showing outside its window. The plugin resets it when it stops.

use rekindle_sdk::prelude::*;

/// How much of a message's text the banner shows.
const PREVIEW: usize = 120;
/// The setting and the host's tweak it turns on.
const HIDE: &str = "hide-os-notifications";

/// Set the tweak from the setting.
fn hide_os_notifications() {
    if !settings::bool(HIDE) {
        tweaks::reset(HIDE);
        return;
    }
    if let Err(e) = tweaks::set(HIDE, "true") {
        warn!("the client's notifications can't be hidden on this client build: {e:?}");
    }
}

struct InWindowNotifications;

fn preview(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(PREVIEW) {
        Some((at, _)) => format!("{}…", &flat[..at]),
        None => flat,
    }
}

/// The banner for `m`, or `None` when the user isn't notified of it.
fn banner(m: &Message, me: u64, open: Option<u64>) -> Option<String> {
    if m.author.id == me || m.bot || open == Some(m.channel) {
        return None;
    }
    let text = if m.content.is_empty() {
        "sent an attachment".to_string()
    } else {
        preview(&m.content)
    };
    match m.guild {
        None => Some(format!("{}: {text}", m.author.name)),
        Some(_) if m.mentions.contains(&me) => {
            let channel = state::channel(m.channel)
                .map(|c| c.name)
                .unwrap_or_default();
            if channel.is_empty() {
                Some(format!("{}: {text}", m.author.name))
            } else {
                Some(format!("{} in #{channel}: {text}", m.author.name))
            }
        }
        Some(_) => None,
    }
}

impl Plugin for InWindowNotifications {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::subscribe(&[EventKind::Message]);
        hide_os_notifications();
        Ok(InWindowNotifications)
    }

    fn deactivate(&mut self) {
        tweaks::reset(HIDE);
    }

    fn on_settings_changed(&mut self, _key: &str) {
        hide_os_notifications();
    }

    fn on_event(&mut self, event: Event) {
        if let Event::MessageCreated(m) = event
            && let Some(text) = banner(&m, state::me().id, state::selection().channel)
        {
            ui::toast(&text);
        }
    }
}

rekindle_sdk::plugin!(InWindowNotifications);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_is_cut() {
        assert_eq!(preview("a  b\nc"), "a b c");
        let long = "x".repeat(200);
        assert_eq!(preview(&long).chars().count(), PREVIEW + 1);
    }
}
