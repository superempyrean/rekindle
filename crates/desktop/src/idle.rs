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
//! without acting.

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

pub fn resolve(image: &Image<'_>) -> Result<CallIdle> {
    Ok(CallIdle {
        dm: poll_of(image, b"call_idle_disconnect")?,
        afk_move: poll_of(image, b"afk move")?,
        afk_disconnect: poll_of(image, b"afk disconnect")?,
    })
}
