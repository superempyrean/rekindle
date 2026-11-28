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
//! sees every profile opened once, with its user at `[rcx + user]`. The
//! render reaches the call from two branches, a card whose profile was
//! cached and one fetched, and both call the same function.

use anyhow::{Context, Result, bail};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

use crate::image::{Image, one_of};

const LOADING: &[u8] = b"profile-loading";

/// Where the profile card's first frame is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// `(view, window, cx)`, called once per view, on its first frame.
    pub first_shown: u64,
    /// The view's user id, a `u64`.
    pub user_at: u32,
}

fn decode(image: &Image<'_>, start: u64, end: u64) -> Option<Vec<Instruction>> {
    let code = image.read(start, usize::try_from(end - start).ok()?)?;
    Some(
        Decoder::with_ip(64, code, start, DecoderOptions::NONE)
            .into_iter()
            .take_while(|i| !i.is_invalid())
            .collect(),
    )
}

/// The calls `call t` in `insns` preceded by `mov byte [view + d], 1` and
/// `mov rcx, view`, with the arguments in between: each target and `view`.
fn first_shown_calls(insns: &[Instruction]) -> Vec<(u64, Register)> {
    let mut out = Vec::new();
    for (k, i) in insns.iter().enumerate() {
        if i.mnemonic() != Mnemonic::Call || i.op0_kind() != OpKind::NearBranch64 || k < 4 {
            continue;
        }
        let before = &insns[k.saturating_sub(5)..k];
        let Some(view) = before.iter().find_map(|b| {
            (b.mnemonic() == Mnemonic::Mov
                && b.op0_kind() == OpKind::Register
                && b.op0_register() == Register::RCX
                && b.op1_kind() == OpKind::Register
                && b.op1_register().is_gpr64())
            .then(|| b.op1_register())
        }) else {
            continue;
        };
        let flagged = before.iter().any(|b| {
            matches!(b.code(), Code::Mov_rm8_imm8 | Code::Mov_rm8_r8)
                && b.op0_kind() == OpKind::Memory
                && b.memory_base() == view
                && (b.code() != Code::Mov_rm8_imm8 || b.immediate8() == 1)
        });
        if flagged {
            out.push((i.near_branch_target(), view));
        }
    }
    out
}

/// Find the profile card's first frame in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Profile> {
    let names = image.find(LOADING);
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&names) {
        let (start, end) = image
            .function(lea)
            .context("the profile render has no function")?;
        let insns = decode(image, start, end).context("the profile render unreadable")?;
        let Some(k) = insns.iter().position(|i| i.ip() == lea) else {
            continue;
        };
        // `mov rax, [view + user]` just before the name.
        let Some(load) = k.checked_sub(1).map(|p| &insns[p]) else {
            continue;
        };
        if load.code() != Code::Mov_r64_rm64
            || load.op1_kind() != OpKind::Memory
            || load.memory_index() != Register::None
        {
            continue;
        }
        let view = load.memory_base();
        let user_at = u32::try_from(load.memory_displacement64()).context("a negative offset")?;
        let mut targets: Vec<u64> = first_shown_calls(&insns)
            .into_iter()
            .filter(|(_, v)| *v == view)
            .map(|(t, _)| t)
            .collect();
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
