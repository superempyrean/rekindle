//! No Blocked Messages: messages from users the user blocked never reach
//! the client, so there is no "blocked message" row to click open and no
//! unread mark. With the setting on, users the user ignores are hidden the
//! same way.
//!
//! The messages are dropped as they arrive, before the client processes
//! them. Messages the client already has stay where they are.

use rekindle_sdk::events::Verdict;
use rekindle_sdk::prelude::*;
use rekindle_sdk::users::RelationshipKind;

struct NoBlocked;

fn hidden(author: u64) -> bool {
    match users::relationship(author) {
        Some(RelationshipKind::Blocked) => true,
        Some(RelationshipKind::Ignored) => settings::bool("ignored"),
        _ => false,
    }
}

impl Plugin for NoBlocked {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::intercept(EventKind::Message, |_: &mut Self, event| match event {
            Event::MessageCreated(m) if hidden(m.author.id) => Verdict::Drop,
            _ => Verdict::Pass,
        })
        .map_err(|e| format!("can't intercept messages: {e:?}"))?;
        Ok(NoBlocked)
    }
}

rekindle_sdk::plugin!(NoBlocked);
