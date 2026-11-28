//! The profile card's first frame.
//!
//! The client's profile view draws its card with a render that names the
//! card's loading element `profile-loading` with the user's id, read from
//! the view: `mov rax, [view + user]` right before the `lea` of the name.
//! The first time a view draws its card, the render sets a flag of the view
//! and calls one function with the view, the window and the `App`, after
//! logging `discord_desktop::perf::profile_popout`'s first-visible time:
//!
//! ```text
//! mov byte [view + shown], 1
//! mov rcx, view
//! mov rdx, window
//! mov r8, cx
//! call first_shown
//! ```
//!
//! Each profile the user opens is a new view, so a hook on `first_shown`
//! sees every profile opened once, with its user at `[view + user]`, the
//! view its first argument (`rcx` on Windows, `rdi` or `x0` elsewhere,
//! read with [`crate::flow`]). The
//! render reaches the call from two branches, a card whose profile was
//! cached and one fetched, and both call the same function.

use anyhow::{Context, Result, bail};

use crate::flow::{Flow, Value};
use crate::image::{Image, one_of};

const LOADING: &[u8] = b"profile-loading";

/// How close before its call the first frame's flag is set.
const FLAG_REACH: u64 = 0x40;

/// Where the profile card's first frame is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// `(view, window, cx)`, called once per view, on its first frame.
    pub first_shown: u64,
    /// The view's user id, a `u64`.
    pub user_at: u32,
}

/// The calls whose first argument is `view`, made right after a byte of
/// `view` is set to 1: each target.
fn first_shown_calls(flow: &Flow, view: Value) -> Vec<u64> {
    flow.calls
        .iter()
        .filter(|c| c.arg(0) == view)
        .filter(|c| {
            flow.stores.iter().any(|s| {
                s.base == view
                    && s.width == 1
                    && s.value == Value::Imm(1)
                    && s.at < c.at
                    && c.at - s.at <= FLAG_REACH
            })
        })
        .filter_map(|c| c.target)
        .collect()
}

/// Find the profile card's first frame in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Profile> {
    let names = image.find(LOADING);
    let mut found = Vec::new();
    for (site, _) in image.leas_into(&names) {
        let (start, _) = image
            .function(site)
            .context("the profile render has no function")?;
        let flow = image.flow(start).context("the profile render unreadable")?;
        // `mov rax, [view + user]` just before the name.
        let Some(load) = flow
            .loads
            .iter()
            .filter(|l| l.at < site && site - l.at <= 0x10 && l.width == 8)
            .max_by_key(|l| l.at)
        else {
            continue;
        };
        let view = load.base;
        if matches!(view, Value::Unknown | Value::Addr(_)) {
            continue;
        }
        let Ok(user_at) = u32::try_from(load.disp) else {
            continue;
        };
        let mut targets = first_shown_calls(&flow, view);
        targets.sort_unstable();
        targets.dedup();
        if let [first_shown] = targets[..] {
            found.push(Profile {
                first_shown,
                user_at,
            });
        } else if !targets.is_empty() {
            bail!(
                "the profile render calls {} first-frame functions: {targets:#x?}",
                targets.len()
            );
        }
    }
    one_of("the profile card's first frame", &found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_first_frame_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let p = resolve(&image).unwrap();
        assert_eq!(p.first_shown - image.base(), 0xb848fe2);
        assert_eq!(p.user_at, 0x2360);
    }
}
