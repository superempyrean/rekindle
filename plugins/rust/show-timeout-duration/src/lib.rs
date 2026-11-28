//! Show Timeout Duration: a clock and the time left beside each timed-out
//! member in the member list, counting down.
//!
//! The end of a timeout is the member's `timed-out-until-ms`, from the
//! members the client has loaded and from `member-updated`. Every 15 s the
//! decorations are worked out again, so they count down and go away when
//! the timeout ends.

use std::collections::BTreeMap;

use rekindle_sdk::Member;
use rekindle_sdk::decorations::{self, Decoration, MEMBER_LIST_TRAILING};
use rekindle_sdk::prelude::*;

const TICK: &str = "tick";

struct ShowTimeout {
    /// Each timed-out user's timeout end, epoch ms.
    until: BTreeMap<u64, u64>,
}

/// "4m 10s", "2h 5m", "3d 1h": the two largest units of what's left.
fn left(ms: u64) -> String {
    let s = ms / 1000;
    let (d, h, m, sec) = (s / 86_400, s / 3600 % 24, s / 60 % 60, s % 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{sec}s"),
        (0, 0, _) => format!("{m}m {sec}s"),
        (0, _, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h"),
    }
}

impl ShowTimeout {
    fn note(&mut self, m: &Member) {
        match m.timed_out_until_ms {
            Some(t) if t > now_millis() => {
                self.until.insert(m.user, t);
            }
            _ => {
                self.until.remove(&m.user);
            }
        }
    }

    fn draw(&mut self) {
        let now = now_millis();
        self.until.retain(|_, t| *t > now);
        let items = self
            .until
            .iter()
            .map(|(&user, &t)| {
                let d = Decoration::icon(Icon::Clock)
                    .with_text(&left(t - now))
                    .tooltip(&format!(
                        "Timed out until {}",
                        rekindle_sdk::time::format(t, rekindle_sdk::time::TimeStyle::Relative)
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
    use super::left;

    #[test]
    fn the_time_left_reads_in_two_units() {
        assert_eq!(left(42_000), "42s");
        assert_eq!(left(250_000), "4m 10s");
        assert_eq!(left(7_500_000), "2h 5m");
        assert_eq!(left(266_400_000), "3d 2h");
    }
}
