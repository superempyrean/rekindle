//! Where the expression picker decides which of its tabs is selected.
//!
//! The picker draws each of its tabs with a closure that compares the tab
//! with the picker's selected tab, keeps the answer, and names the tab's
//! element `expression-picker-tab`:
//!
//! ```text
//! call eq              ; (&tab, &selected) -> bool, a small leaf
//! mov r12b, al         ; or mov r12d, eax
//! mov [rbp + d], al
//! lea rax, [expression-picker-tab]
//! ```
//!
//! The answer draws the tab's highlight. A host that shows a tab of its own
//! in the picker writes `xor eax, eax` over the call while its tab is
//! picked, so none of the client's tabs is drawn selected, and the call
//! back afterwards. The comparison is shared with other enums, so only this
//! call is rewritten.

use anyhow::{Context, Result};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

use crate::image::{Image, one_of};

const TAB: &[u8] = b"expression-picker-tab";

/// The `call` whose answer selects a tab, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    pub call: u64,
    pub bytes: Vec<u8>,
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

/// Whether `f` opens as an enum's `eq`, past a frame pointer's setup:
/// `mov r, [a]; cmp r, [b]`, with `a` and `b` its first two arguments.
fn is_eq(image: &Image<'_>, f: u64) -> bool {
    let (Some(a), Some(b)) = (image.arg_register(0), image.arg_register(1)) else {
        return false;
    };
    let Some(insns) = decode(image, f, f + 16) else {
        return false;
    };
    let body: Vec<&Instruction> = insns
        .iter()
        .skip_while(|i| {
            (i.mnemonic() == Mnemonic::Push && i.op0_register() == Register::RBP)
                || (i.code() == Code::Mov_r64_rm64 || i.code() == Code::Mov_rm64_r64)
                    && i.op0_register() == Register::RBP
                    && i.op1_register() == Register::RSP
        })
        .collect();
    matches!(
        &body[..],
        [load, cmp, ..]
            if load.code() == Code::Mov_r64_rm64
                && load.memory_base() == a
                && load.memory_displacement64() == 0
                && cmp.mnemonic() == Mnemonic::Cmp
                && cmp.op0_register() == load.op0_register()
                && cmp.memory_base() == b
                && cmp.memory_displacement64() == 0
    )
}

/// Whether `i` keeps the answer a call left in `al`: `mov r8, al`,
/// `mov r32, eax` or a store of `al`.
fn keeps_answer(i: &Instruction) -> bool {
    i.mnemonic() == Mnemonic::Mov
        && i.op1_kind() == OpKind::Register
        && matches!(i.op1_register(), Register::AL | Register::EAX)
}

/// Find the tab's selection call in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Selected> {
    let names = image.find(TAB);
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&names) {
        let Some((start, end)) = image.function(lea) else {
            continue;
        };
        let Some(insns) = decode(image, start, end) else {
            continue;
        };
        let Some(k) = insns.iter().position(|i| i.ip() == lea) else {
            continue;
        };
        // The call within the four instructions before the name, whose
        // answer is kept right after it.
        for j in k.saturating_sub(4)..k {
            let (call, keep) = (&insns[j], insns.get(j + 1));
            if call.mnemonic() == Mnemonic::Call
                && call.op0_kind() == OpKind::NearBranch64
                && call.len() == 5
                && keep.is_some_and(keeps_answer)
                && is_eq(image, call.near_branch_target())
            {
                found.push(call.ip());
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    let call = one_of("the picker tab's selection", &found)?;
    let bytes = image.read(call, 5).context("the call's bytes")?.to_vec();
    Ok(Selected { call, bytes })
}

/// What goes over the call while none of the client's tabs is selected:
/// `xor eax, eax` and three `nop`s.
pub const UNSELECTED: [u8; 5] = [0x31, 0xc0, 0x0f, 0x1f, 0x00];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_selection_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let s = resolve(&image).unwrap();
        assert_eq!(s.call - image.base(), 0x201cec0);
        assert_eq!(s.bytes[0], 0xe8);
    }

    #[test]
    fn the_replacement_is_one_xor_and_one_nop() {
        let insns: Vec<_> = Decoder::with_ip(64, &UNSELECTED, 0, DecoderOptions::NONE)
            .into_iter()
            .collect();
        assert_eq!(insns.len(), 2);
        assert_eq!(insns[0].code(), Code::Xor_rm32_r32);
        assert_eq!(insns[1].mnemonic(), Mnemonic::Nop);
    }
}
