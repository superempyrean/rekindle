//! The client's call idle timers: the solo DM call that hangs up after a
//! few minutes alone, and the server AFK timeout that moves the user to the
//! AFK channel and later disconnects them.
//!
//! Each timer is an async block that sleeps and then acts. Its
//! `Future::poll` is found from the literal the action loads: the DM call's
//! hang-up passes `call_idle_disconnect` as its reason, and the AFK timer
//! logs `afk move` and `afk disconnect`. The function that loads it is the
//! poll when a vtable holds it, and otherwise its one caller is, since
//! Windows builds outline the body into a function the poll calls.
//!
//! A poll answered with `Poll::Ready(())` before it runs ends the block
//! without acting. [`check`] reads from each poll's code that it is the
//! timer's callback: the poll's first call polls the timer, and the poll
//! acts only after that call.

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::image::{Image, one_of};

/// Each timer's `Future::poll`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CallIdle {
    pub dm: u64,
    pub afk_move: u64,
    pub afk_disconnect: u64,
}

/// Whether a qword in the data sections holds `va`, as a vtable's slot
/// does, in the file or once the loader relocates it.
fn held_in_data(image: &Image<'_>, va: u64) -> bool {
    !image.pointers_into(&[va]).is_empty()
}

fn poll_of(image: &Image<'_>, marker: &[u8]) -> Result<u64> {
    let name = String::from_utf8_lossy(marker);
    let text = one_of(&format!("the literal {name:?}"), &image.find(marker))?;
    let leas: Vec<u64> = image.leas_into(&[text]).iter().map(|l| l.0).collect();
    if leas.is_empty() {
        bail!("nothing loads {name:?}");
    }
    // A function can load the literal more than once.
    let bodies: BTreeSet<u64> = leas
        .iter()
        .map(|&lea| image.function(lea).map(|f| f.0))
        .collect::<Option<_>>()
        .with_context(|| format!("{name:?} is loaded outside a function"))?;
    let body = one_of(
        &format!("the function that loads {name:?}"),
        &bodies.into_iter().collect::<Vec<_>>(),
    )?;
    if held_in_data(image, body) {
        return Ok(body);
    }
    let callers: BTreeSet<u64> = image
        .calls_into(&[body])
        .iter()
        .filter_map(|&(site, _)| image.function(site).map(|f| f.0))
        .collect();
    let callers: Vec<u64> = callers.into_iter().collect();
    let poll = one_of(&format!("the caller of {name:?}'s function"), &callers)?;
    if !held_in_data(image, poll) {
        bail!("neither {body:#x} nor its caller {poll:#x} is a Future::poll");
    }
    Ok(poll)
}

/// A timer's callback, read from its poll's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Awaits {
    /// The target of the poll's first call: the timer's own poll.
    pub timer: u64,
    /// Where the poll acts: it loads the literal, or calls the function
    /// that does.
    pub acts: u64,
}

/// Check that `poll` awaits a timer before it acts on `marker`.
pub fn awaits(image: &Image<'_>, poll: u64, marker: &[u8]) -> Result<Awaits> {
    let name = String::from_utf8_lossy(marker);
    let text = one_of(&format!("the literal {name:?}"), &image.find(marker))?;
    let flow = image
        .flow(poll)
        .with_context(|| format!("no function at {poll:#x}"))?;
    let first = flow
        .calls
        .first()
        .with_context(|| format!("{poll:#x} calls nothing"))?;
    let timer = first
        .target
        .with_context(|| format!("{poll:#x}'s first call is indirect"))?;
    let bodies: BTreeSet<u64> = image
        .leas_into(&[text])
        .iter()
        .filter_map(|&(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    let acts = flow
        .addrs
        .iter()
        .find(|&&(_, a)| a == text)
        .map(|&(at, _)| at)
        .or_else(|| {
            flow.calls
                .iter()
                .find(|c| c.target.is_some_and(|t| bodies.contains(&t)))
                .map(|c| c.at)
        })
        .with_context(|| format!("{poll:#x} doesn't act on {name:?}"))?;
    if acts <= first.at {
        bail!(
            "{poll:#x} acts on {name:?} at {acts:#x}, before its first call at {:#x}",
            first.at
        );
    }
    Ok(Awaits { timer, acts })
}

/// [`awaits`] for each timer. The three are the same kind of timer, so
/// each poll's first call goes to the same function.
pub fn check(image: &Image<'_>, c: &CallIdle) -> Result<[Awaits; 3]> {
    let a = [
        awaits(image, c.dm, b"call_idle_disconnect")?,
        awaits(image, c.afk_move, b"afk move")?,
        awaits(image, c.afk_disconnect, b"afk disconnect")?,
    ];
    if a.iter().any(|x| x.timer != a[0].timer) {
        bail!("the polls' first calls go to different functions: {a:x?}");
    }
    Ok(a)
}

pub fn resolve(image: &Image<'_>) -> Result<CallIdle> {
    Ok(CallIdle {
        dm: poll_of(image, b"call_idle_disconnect")?,
        afk_move: poll_of(image, b"afk move")?,
        afk_disconnect: poll_of(image, b"afk disconnect")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the build `REKINDLE_DESKTOP_EXE` names: each poll the detours
    /// replace polls the timer first and acts after it.
    #[test]
    fn each_poll_awaits_the_timer_before_it_acts() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let c = resolve(&image).unwrap();
        let a = check(&image, &c).unwrap();
        let rva = |va: u64| va - image.base();
        for (name, poll, a) in [
            ("dm", c.dm, a[0]),
            ("afk move", c.afk_move, a[1]),
            ("afk disconnect", c.afk_disconnect, a[2]),
        ] {
            eprintln!(
                "{name}: poll {:#x} awaits {:#x}, acts at {:#x}",
                rva(poll),
                rva(a.timer),
                rva(a.acts)
            );
        }
    }
}
