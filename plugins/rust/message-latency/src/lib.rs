//! Message Latency: a line under a message that reached Discord late, and
//! how late.
//!
//! The sender's client stamps a message's nonce with a snowflake when the
//! user presses Enter, and Discord gives the message its id when it
//! arrives, so the two times differ by how long the message took to
//! reach Discord. A message without a nonce (bots, webhooks, the API) has
//! nothing to compare and is left alone. The threshold is in the
//! settings.

use rekindle_sdk::components::{column, text};
use rekindle_sdk::decorations;
use rekindle_sdk::prelude::*;

struct Latency;

/// How long `id` took after `nonce`, in milliseconds, if the nonce is a
/// snowflake from before it.
fn delay(id: u64, nonce: Option<&str>) -> Option<u64> {
    let nonce: u64 = nonce?.parse().ok()?;
    // A snowflake's top 42 bits are milliseconds since Discord's epoch.
    let (sent, arrived) = (nonce >> 22, id >> 22);
    // A nonce more than a day off isn't a timestamp.
    (sent > 0 && arrived >= sent && arrived - sent < 86_400_000).then(|| arrived - sent)
}

fn seconds(ms: u64) -> String {
    if ms < 10_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        time::duration(ms)
    }
}

impl Plugin for Latency {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::subscribe(&[EventKind::Message]);
        Ok(Latency)
    }

    fn on_event(&mut self, event: Event) {
        let Event::MessageCreated(m) = event else {
            return;
        };
        if m.bot && settings::bool("ignore-bots") {
            return;
        }
        let threshold = (settings::number("threshold").unwrap_or(3.0) * 1000.0) as u64;
        debug!(
            "message {} with nonce {:?}: {:?} ms late",
            m.id,
            m.nonce,
            delay(m.id, m.nonce.as_deref())
        );
        let Some(ms) = delay(m.id, m.nonce.as_deref()).filter(|&ms| ms >= threshold) else {
            return;
        };
        let node = column::<Self>().child(text().muted().content(&format!(
            "Reached Discord {} after it was sent",
            seconds(ms)
        )));
        if let Err(e) = decorations::set_accessory(&messages::reference(&m), Some(node.into())) {
            debug!("couldn't flag a late message: {e:?}");
        }
    }
}

rekindle_sdk::plugin!(Latency);

#[cfg(test)]
mod tests {
    use super::*;

    /// A snowflake for `ms` after Discord's epoch.
    fn at(ms: u64) -> u64 {
        ms << 22
    }

    #[test]
    fn a_nonce_gives_the_delay() {
        assert_eq!(
            delay(at(1_000_000 + 4200), Some(&at(1_000_000).to_string())),
            Some(4200)
        );
        assert_eq!(delay(at(10), Some("not a number")), None);
        assert_eq!(delay(at(10), None), None);
        assert_eq!(delay(at(10), Some(&at(20).to_string())), None);
    }
}
