//! Show Timeout Duration: a clock and the time left beside each timed-out
//! member in the member list, counting down.
//!
//! The end of a timeout is the member's `timed-out-until-ms`, from the
//! members the client has loaded and from `member-updated`. The host turns
//! that epoch time into "in 5 minutes" with [`time::format`]: the plugin has
//! no wall clock of its own (`now-millis` is monotonic, not epoch), so it
//! can't compute the remainder itself. The decorations are drawn again every
//! 15 s, so the text keeps counting down.

use std::collections::BTreeMap;

use rekindle_sdk::Member;
use rekindle_sdk::decorations::{self, Decoration, MEMBER_LIST_TRAILING};
use rekindle_sdk::prelude::*;
use rekindle_sdk::time::{self, TimeStyle};

const TICK: &str = "tick";

struct ShowTimeout {
    /// Each timed-out user's timeout end, epoch ms.
    until: BTreeMap<u64, u64>,
}

impl ShowTimeout {
    fn note(&mut self, m: &Member) {
        match m.timed_out_until_ms {
            Some(t) => {
                self.until.insert(m.user, t);
            }
            None => {
                self.until.remove(&m.user);
            }
        }
    }

    fn draw(&mut self) {
        let items = self
            .until
            .iter()
            .map(|(&user, &t)| {
                let d = Decoration::icon(Icon::Clock)
                    .with_text(&time::format(t, TimeStyle::Relative))
                    .tooltip(&format!(
                        "Timed out until {}",
                        time::format(t, TimeStyle::ShortDateTime)
                    ))
                    .color(Color::rgb(0xf2, 0x3f, 0x43));
                (user, d)
            })
            .collect();
        if let Err(e) = decorations::set_all(MEMBER_LIST_TRAILING, items) {
            debug!("couldn't show timeouts: {e:?}");
        }
    }
}

impl Plugin for ShowTimeout {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::subscribe(&[EventKind::Member]);
        let mut s = ShowTimeout {
            until: BTreeMap::new(),
        };
        for g in state::guild_ids() {
            for m in users::loaded_members(g, 1000).0 {
                s.note(&m);
            }
        }
        s.draw();
        if let Err(e) = timer::repeat(TICK, 15_000) {
            warn!("no timer, the times won't count down: {e:?}");
        }
        Ok(s)
    }

    fn on_event(&mut self, event: Event) {
        if let Event::MemberJoined(m) | Event::MemberUpdated(m) = event {
            debug!(
                "member {} timed out until {:?}",
                m.user, m.timed_out_until_ms
            );
            self.note(&m);
            self.draw();
        }
    }

    fn on_timer(&mut self, id: &str) {
        if id == TICK && !self.until.is_empty() {
            self.draw();
        }
    }
}

rekindle_sdk::plugin!(ShowTimeout);

#[cfg(test)]
mod tests {
    use super::*;

    fn member(user: u64, timed_out_until_ms: Option<u64>) -> Member {
        Member {
            guild: 1,
            user,
            nick: None,
            roles: Vec::new(),
            joined_ms: None,
            boosting_since_ms: None,
            timed_out_until_ms,
            pending: false,
            avatar: None,
            banner: None,
            bio: None,
            avatar_decoration: None,
            flag_bits: 0,
            mute: false,
            deaf: false,
            unusual_dm_activity_until_ms: None,
        }
    }

    #[test]
    fn note_tracks_the_epoch_end_and_drops_a_cleared_timeout() {
        let mut s = ShowTimeout {
            until: BTreeMap::new(),
        };
        // An epoch-ms end (not a monotonic value) is stored as given.
        s.note(&member(7, Some(1_900_000_000_000)));
        assert_eq!(s.until.get(&7), Some(&1_900_000_000_000));
        // A later update clearing the timeout removes the member.
        s.note(&member(7, None));
        assert!(s.until.is_empty());
    }
}
