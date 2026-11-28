//! In-Window Notifications: a banner inside the client's window for each
//! direct message and each message that mentions the user, unless it is in
//! the channel the user has open. The banner is the client's toast, so it
//! shows on every platform rekindle runs on, focused or not.
//!
//! Messages from the user and from bots are left out, and so are
//! `@everyone` and role mentions.

use rekindle_sdk::prelude::*;

/// How much of a message's text the banner shows.
const PREVIEW: usize = 120;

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
        Ok(InWindowNotifications)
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
