//! When the phones' runtime ticks.
//!
//! A tick reads what the plugins make and hands it to the engine, so it
//! costs a millisecond or two whether or not anything changed. What changes
//! it is a request from the guest's thread, a turn or an event of the
//! guest's, a plugin's timer, or a file in one of the home's folders. The
//! first two wake the runtime, a timer says when it is due, and the folders
//! are read between ticks, so an idle client is ticked every [`IDLE`].

use std::time::{Duration, Instant};

/// The shortest wait between two ticks that no request caused.
pub(crate) const TICK: Duration = Duration::from_millis(50);
/// The longest wait between two ticks, for what finishes on another thread
/// without waking the runtime, as an update check.
pub(crate) const IDLE: Duration = Duration::from_secs(1);
/// The shortest wait for the home's folders.
const WATCH: Duration = Duration::from_millis(50);

/// When the next tick is due.
pub(crate) struct Pace {
    last: Instant,
    next: Instant,
}

impl Pace {
    /// The first tick is due `now`.
    pub(crate) fn new(now: Instant) -> Pace {
        Pace {
            last: now,
            next: now,
        }
    }

    /// How long to wait for a request: until the next tick, or until the
    /// home's folders are read, `watch` from now.
    pub(crate) fn wait(&self, now: Instant, watch: Duration) -> Duration {
        self.next
            .saturating_duration_since(now)
            .min(watch.max(WATCH))
    }

    /// Whether the next tick is due.
    pub(crate) fn due(&self, now: Instant) -> bool {
        self.next <= now
    }

    /// Something the next tick reads changed: it is due [`TICK`] after the
    /// last one.
    pub(crate) fn woken(&mut self) {
        self.next = self.next.min(self.last + TICK);
    }

    /// A tick ended `now`. The next is due [`TICK`] later when it may have
    /// left something for it (`more`), and otherwise when a plugin's
    /// `timer` is, between [`TICK`] and [`IDLE`] later.
    pub(crate) fn ticked(&mut self, now: Instant, more: bool, timer: Option<Duration>) {
        self.last = now;
        let idle = timer.map_or(IDLE, |t| t.clamp(TICK, IDLE));
        self.next = now + if more { TICK } else { idle };
    }
}

/// Something that is done once in a while, on a tick.
pub(crate) struct Every {
    period: Duration,
    last: Instant,
}

impl Every {
    pub(crate) fn new(period: Duration) -> Every {
        Every {
            period,
            last: Instant::now(),
        }
    }

    /// Whether the period has passed since this last returned true.
    pub(crate) fn due(&mut self) -> bool {
        let due = self.last.elapsed() >= self.period;
        if due {
            self.last = Instant::now();
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// When a pace ticks in the first `span`, with a wake at each
    /// of `wakes`, in milliseconds.
    fn run(wakes: &[u32], span: u32) -> Vec<u32> {
        let from = Instant::now();
        let mut pace = Pace::new(from);
        let mut ticks = Vec::new();
        for ms in 0..span {
            let now = from + ms * MS;
            if wakes.contains(&ms) {
                pace.woken();
            }
            if pace.due(now) {
                ticks.push(ms);
                pace.ticked(now, false, None);
            }
        }
        ticks
    }

    #[test]
    fn an_idle_client_is_ticked_once_a_second() {
        assert_eq!(run(&[], 10_000).len(), 10);
    }

    #[test]
    fn the_folders_are_read_between_ticks() {
        let now = Instant::now();
        let mut pace = Pace::new(now);
        assert_eq!(pace.wait(now, 250 * MS), Duration::ZERO);
        pace.ticked(now, false, None);
        assert_eq!(pace.wait(now, 250 * MS), 250 * MS);
        assert_eq!(pace.wait(now, Duration::ZERO), WATCH);
        assert_eq!(pace.wait(now + 900 * MS, 250 * MS), 100 * MS);
    }

    #[test]
    fn a_wake_ticks_at_once_after_a_pause() {
        assert_eq!(run(&[120], 200), [0, 120]);
    }

    #[test]
    fn wakes_tick_no_more_often_than_the_tick() {
        let wakes: Vec<u32> = (0..1000).step_by(8).collect();
        let ticks: Vec<u32> = (0..1000).step_by(50).collect();
        assert_eq!(run(&wakes, 1000), ticks);
    }

    #[test]
    fn a_wake_just_after_a_tick_waits_for_the_next() {
        assert_eq!(run(&[10], 100), [0, 50]);
    }

    #[test]
    fn every_is_due_once_a_period() {
        let mut every = Every::new(Duration::from_secs(60));
        assert!(!every.due());
        every.period = Duration::ZERO;
        assert!(every.due());
        every.period = Duration::from_secs(60);
        assert!(!every.due());
    }

    #[test]
    fn the_next_tick_is_when_a_timer_is_due() {
        let now = Instant::now();
        let mut pace = Pace::new(now);
        for (more, timer, wait) in [
            (false, Some(90 * MS), 90 * MS),
            (false, Some(10 * MS), TICK),
            (false, Some(Duration::MAX), IDLE),
            (false, None, IDLE),
            (true, Some(90 * MS), TICK),
        ] {
            pace.ticked(now, more, timer);
            assert_eq!(pace.wait(now, Duration::MAX), wait);
        }
    }
}
