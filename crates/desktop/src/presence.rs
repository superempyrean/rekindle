//! The colours of the presence dots on avatars.
//!
//! The client draws a presence dot with a fixed colour per status, not a
//! palette token: online, idle, do not disturb, offline and streaming, five
//! `0xRRGGBBAA` words in a row in read-only data, followed by a zero word.
//! The renders that cut the dot out of the avatar, which panic with
//! `blob_mask.rs` as their location, index that table by the status.
//!
//! [`status_colours`] finds it: the target of a `lea` in those functions
//! that holds five opaque words and then a zero word. A host writes other
//! colours into it.

use anyhow::{Context, Result};
use iced_x86::{Decoder, DecoderOptions, Mnemonic};

use crate::image::{Image, one_of};

const FILE: &[u8] = b"blob_mask.rs";
const DIR: &[u8] = b"components";

/// How many statuses the table has.
pub const STATUSES: usize = 5;

/// The panic locations whose file is `components/blob_mask.rs`, with
/// either separator: a `&str` of the path, then the line and column.
fn locations(image: &Image<'_>) -> Vec<u64> {
    let ends: Vec<u64> = image
        .find(FILE)
        .into_iter()
        .filter(|&at| {
            image
                .read(at - DIR.len() as u64 - 1, DIR.len() + 1)
                .is_some_and(|b| b.starts_with(DIR) && matches!(b[DIR.len()], b'/' | b'\\'))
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

/// Five opaque `0xRRGGBBAA` words and a zero word at `va`.
fn table_at(image: &Image<'_>, va: u64) -> Option<[u32; STATUSES]> {
    let mut words = [0u32; STATUSES];
    for (i, w) in words.iter_mut().enumerate() {
        *w = image.dword(va + 4 * i as u64)?;
        if *w & 0xff != 0xff {
            return None;
        }
    }
    (image.dword(va + 4 * STATUSES as u64)? == 0).then_some(words)
}

/// The status colours' table and what it holds.
pub fn status_colours(image: &Image<'_>) -> Result<(u64, [u32; STATUSES])> {
    let locs = locations(image);
    let mut funcs: Vec<(u64, u64)> = image
        .leas_into(&locs)
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea))
        .collect();
    funcs.sort_unstable();
    funcs.dedup();
    let mut found = Vec::new();
    for (start, end) in funcs {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        for insn in Decoder::with_ip(64, code, start, DecoderOptions::NONE) {
            if insn.mnemonic() == Mnemonic::Lea && insn.is_ip_rel_memory_operand() {
                let target = insn.ip_rel_memory_address();
                if image.section(target) == Some(".rdata")
                    && let Some(words) = table_at(image, target)
                {
                    found.push((target, words));
                }
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("the status colours", &found).with_context(|| {
        format!(
            "in the functions that load {} blob_mask locations",
            locs.len()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_status_colours_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let (at, words) = status_colours(&image).unwrap();
        assert_eq!(at - image.base(), 0x16706a9c);
        assert_eq!(
            words,
            [
                0x45a3_66ff,
                0xffc0_4eff,
                0xda3e_44ff,
                0x8485_8dff,
                0x9147_ffff
            ]
        );
    }
}
