//! Show Timeout Duration: a clock and the time left beside each timed-out
//! member in the member list, counting down.
//!
//! The end of a timeout is the member's `timed-out-until-ms`, from the
//! members the client has loaded and from `member-updated`. The host turns
//! that epoch time into "in 5 minutes" with [`time::format`]: the plugin has
//! no wall clock of its own (`now-millis` is monotonic, not epoch), so it
//! can't compute the remainder itself. The decorations are drawn again every
//! 15 s, so the text keeps counting down. A timeout the client holds goes
//! once the client's member has none, as the host gives none for an ended
//! one. The client may not write an event's timeout into what it holds, and
//! one it never held stays. Only the open server's are drawn, since the
//! member list's rows are named by user alone.

use std::collections::BTreeMap;

use rekindle_sdk::Member;
use rekindle_sdk::decorations::{self, Decoration, MEMBER_LIST_TRAILING};
use rekindle_sdk::prelude::*;
use rekindle_sdk::time::{self, TimeStyle};

const TICK: &str = "tick";

struct Timeout {
    /// Epoch ms.
    until: u64,
    /// Whether the client held it when its member was last read.
    held: bool,
}

struct ShowTimeout {
    /// Each timed-out member, by server and user.
    out: BTreeMap<(u64, u64), Timeout>,
}

impl ShowTimeout {
    fn note(&mut self, m: &Member) {
        match m.timed_out_until_ms {
            Some(until) => {
                let t = Timeout { until, held: false };
                self.out.insert((m.guild, m.user), t);
            }
            None => {
                self.out.remove(&(m.guild, m.user));
            }
        }
    }

    /// Read each member again, and drop the timeouts that the client held
    /// and no longer does.
    fn settle(&mut self, member: impl Fn(u64, u64) -> Option<Member>) {
        self.out.retain(|&(guild, user), t| {
            let Some(m) = member(guild, user) else {
                return true;
            };
            let had = t.held;
            t.held = m.timed_out_until_ms == Some(t.until);
            t.held || !had
        });
    }

    fn draw(&self) {
        let open = state::selection().guild;
        let items = self
            .out
            .iter()
            .filter(|((guild, _), _)| open.is_none_or(|g| g == *guild))
            .map(|(&(_, user), t)| {
                let t = t.until;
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
        events::subscribe(&[EventKind::Member, EventKind::SelectionChanged]);
        let mut s = ShowTimeout {
            out: BTreeMap::new(),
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
        match event {
            Event::MemberJoined(m) | Event::MemberUpdated(m) => {
                debug!(
                    "member {} timed out until {:?}",
                    m.user, m.timed_out_until_ms
                );
                self.note(&m);
                self.draw();
            }
            Event::SelectionChanged(_) => self.draw(),
            _ => {}
        }
    }

    fn on_timer(&mut self, id: &str) {
        if id == TICK && !self.out.is_empty() {
            self.settle(users::member);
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
            out: BTreeMap::new(),
        };
        // An epoch-ms end (not a monotonic value) is stored as given.
        s.note(&member(7, Some(1_900_000_000_000)));
        assert_eq!(s.out[&(1, 7)].until, 1_900_000_000_000);
        // A later update clearing the timeout removes the member.
        s.note(&member(7, None));
        assert!(s.out.is_empty());
    }

    #[test]
    fn a_timeout_the_client_held_goes_when_it_ends() {
        let end = Some(1_900_000_000_000);
        let mut s = ShowTimeout {
            out: BTreeMap::new(),
        };
        s.note(&member(7, end));
        // The client holds the member from before the timeout, or none.
        s.settle(|_, u| Some(member(u, None)));
        s.settle(|_, u| Some(member(u, Some(5))));
        s.settle(|_, _| None);
        assert_eq!(s.out.len(), 1);
        s.settle(|_, u| Some(member(u, end)));
        assert_eq!(s.out.len(), 1);
        s.settle(|_, u| Some(member(u, None)));
        assert!(s.out.is_empty());
    }
}
