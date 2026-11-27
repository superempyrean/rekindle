//! Where the client's sliders read their thumb's colour.
//!
//! The sliders are the vendored gpui-base slider. Its render reads the
//! thumb's fill from the theme's `white` token, a word of the theme's
//! colours, and passes it on as a background:
//!
//! ```text
//! mov esi, [rax + 4 * white]   ; the theme's colours
//! ```
//!
//! `white` also draws text such as badge numbers, so a host that gives the
//! thumb a colour of its own rewrites this one load, not the token.
//! [`thumb_colour`] finds it: the loads of `white`'s word in the function
//! that calls the helpers loading `gpui-base`'s `slider.rs` panic
//! locations. The render reaches it from two branches, each with a copy.

use anyhow::{Context, Result};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};

use crate::image::{Image, one_of};

const FILE: &[u8] = b"slider.rs";
const DIR: &[u8] = b"gpui-base";

/// The panic locations whose file is `gpui-base/src/slider.rs`, with
/// either separator.
fn locations(image: &Image<'_>) -> Vec<u64> {
    let ends: Vec<u64> = image
        .find(FILE)
        .into_iter()
        .filter(|&at| {
            // `gpui-base` `/` `src` `\` `slider.rs`
            let before = DIR.len() as u64 + 5;
            image.read(at - before, before as usize).is_some_and(|b| {
                b.starts_with(DIR)
                    && matches!(b[DIR.len()], b'/' | b'\\')
                    && &b[DIR.len() + 1..DIR.len() + 4] == b"src"
                    && matches!(b[DIR.len() + 4], b'/' | b'\\')
            })
        })
        .map(|at| at + FILE.len() as u64)
        .collect();
    let mut out = Vec::new();
    for (start, end) in image.data() {
        let mut at = start;
        while at + 24 <= end {
            if let (Some(ptr), Some(len)) = (image.qword(at), image.qword(at + 8))
                && len < 0x200
                && ends.contains(&ptr.wrapping_add(len))
            {
                out.push(at);
            }
            at += 8;
        }
    }
    out
}

/// The thumb's loads of `white`, whose word is at `white` bytes into a
/// theme's colours: each one's address and bytes.
pub fn thumb_colour(image: &Image<'_>, white: u32) -> Result<Vec<(u64, Vec<u8>)>> {
    let locs = locations(image);
    let mut helpers: Vec<u64> = image
        .leas_into(&locs)
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    helpers.sort_unstable();
    helpers.dedup();
    let mut renders: Vec<(u64, u64)> = image
        .calls_into(&helpers)
        .into_iter()
        .filter_map(|(site, _)| image.function(site))
        .collect();
    renders.sort_unstable();
    renders.dedup();
    let mut found = Vec::new();
    for (start, end) in renders {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        for insn in Decoder::with_ip(64, code, start, DecoderOptions::NONE) {
            if insn.mnemonic() == Mnemonic::Mov
                && insn.op0_kind() == OpKind::Register
                && insn.op0_register().is_gpr32()
                && insn.op1_kind() == OpKind::Memory
                && !insn.is_ip_rel_memory_operand()
                && insn.memory_index() == iced_x86::Register::None
                && insn.memory_displacement64() == u64::from(white)
            {
                let at = insn.ip();
                let bytes = image
                    .read(at, insn.len())
                    .context("the load's bytes")?
                    .to_vec();
                found.push((at, bytes));
            }
        }
    }
    found.sort();
    found.dedup();
    // The render reaches the load from more than one branch, and the
    // compiler may copy it into each; every copy is in one function.
    let funcs: Vec<u64> = found
        .iter()
        .filter_map(|(at, _)| image.function(*at).map(|f| f.0))
        .collect();
    let func = one_of("the slider thumb's render", &{
        let mut f = funcs.clone();
        f.dedup();
        f
    })?;
    if funcs.len() != found.len() || found.is_empty() {
        anyhow::bail!("the slider thumb's loads aren't all in {func:#x}");
    }
    Ok(found)
}

/// `mov r32, imm32` in place of the load `original`, padded with `nop`s to
/// its length, or `None` for a load this can't rewrite.
#[must_use]
pub fn fixed_load(original: &[u8], colour: u32) -> Option<Vec<u8>> {
    let insn = Decoder::with_ip(64, original, 0, DecoderOptions::NONE).decode();
    if insn.len() != original.len() || !insn.op0_register().is_gpr32() {
        return None;
    }
    let n = insn.op0_register().number() as u8;
    let mut out = Vec::new();
    if n >= 8 {
        out.push(0x41);
    }
    out.push(0xb8 + (n & 7));
    out.extend_from_slice(&colour.to_le_bytes());
    if out.len() > original.len() {
        return None;
    }
    out.resize(original.len(), 0x90);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_load_becomes_an_immediate_of_its_length() {
        // mov esi, [rax+0xbb0]
        let load = [0x8b, 0xb0, 0xb0, 0x0b, 0x00, 0x00];
        assert_eq!(
            fixed_load(&load, 0xff00_ffff).unwrap(),
            [0xbe, 0xff, 0xff, 0x00, 0xff, 0x90]
        );
        // mov r9d, [rax+0xbb0]
        let load = [0x44, 0x8b, 0x88, 0xb0, 0x0b, 0x00, 0x00];
        assert_eq!(
            fixed_load(&load, 0x1122_3344).unwrap(),
            [0x41, 0xb9, 0x44, 0x33, 0x22, 0x11, 0x90]
        );
    }

    #[test]
    fn finds_the_thumb_load_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let loads = thumb_colour(&image, 0xbb0).unwrap();
        let at: Vec<u64> = loads.iter().map(|(a, _)| a - image.base()).collect();
        assert_eq!(at, [0x8cc2267, 0x8cc2353]);
        assert!(loads.iter().all(|(_, b)| fixed_load(b, 0).is_some()));
    }
}
