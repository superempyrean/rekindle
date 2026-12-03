//! The client's icon of a server: its picture, or its initials, in the
//! client's `BlobMask` squircle, as the client's HTML host draws one.
//!
//! - `GuildIcon::new(out, id: &String, size: f32, icon: &Option<SharedString>,
//!   name: *const u8, name_len)` fills the icon's props: the element id, the
//!   size in pixels, the picture's URL and the initials, which it draws at
//!   16 px. It is the one function that stores that size, `0x41800000`, at
//!   `+0xc` of its output and reads its `f32` argument, `xmm2`.
//! - `render(out, props, background: u32, text: u32, cx)` builds the
//!   `BlobMask` from the props and converts it to an `AnyElement`: the
//!   function whose panic locations are `mana-html`'s `guild_icon.rs` and
//!   that calls the `BlobMask`'s conversion, which names
//!   `mana_gpui::components::blob_mask::BlobMask`. With a URL it draws the
//!   picture the client's media loader fetches; without one, the initials
//!   in the two colours.
//!
//! Build 2498 has neither. Its icon is `discord_desktop_base`'s
//! `GuildIcon`, 0x80 bytes of props the callers build inline, and
//! `render(out, props: &GuildIcon, window, cx)` returns an `AnyElement`: the one
//! function with `discord-desktop-base`'s `features_ui/guild_icon.rs` panic
//! locations that calls the other one, the initials' font size. The props
//! are in `rekindle-phoenix-native`'s `guild_icon`.

use anyhow::{Context, Result};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

use crate::image::{Image, one_of};

const FILE: &[u8] = b"guild_icon.rs";
const CRATE: &[u8] = b"mana-html";
const DESKTOP_BASE: &[u8] = b"discord-desktop-base";
const BLOB_MASK: &[u8] = b"mana_gpui::components::blob_mask::BlobMask";
/// `mov dword [reg + 0xc], 16.0` for `reg` in `rax` to `rdi`.
const TEXT_SIZE: u32 = 0x4180_0000;

/// The client's guild icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildIcon {
    /// `GuildIcon::new`, or `None` on a build whose render takes props
    /// built inline.
    pub new: Option<u64>,
    /// `render(out, props, background, text, cx) -> out`, an `AnyElement`,
    /// or with no `new`, `render(out, props, window, cx) -> out`.
    pub render: u64,
}

fn decode(image: &Image<'_>, start: u64, end: u64) -> Result<Vec<Instruction>> {
    let code = image
        .read(start, usize::try_from(end - start)?)
        .context("a function out of the image")?;
    Ok(Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .collect())
}

fn call_target(i: &Instruction) -> Option<u64> {
    (i.mnemonic() == Mnemonic::Call && i.op0_kind() == OpKind::NearBranch64)
        .then(|| i.near_branch_target())
}

/// The panic locations in `krate`'s `guild_icon.rs`: a `&str` of the
/// path, then the line and column.
fn locations(image: &Image<'_>, krate: &[u8]) -> Vec<u64> {
    let ends: Vec<u64> = image
        .find(FILE)
        .into_iter()
        .filter(|&at| {
            image
                .read(at.saturating_sub(64), 64)
                .is_some_and(|b| b.windows(krate.len()).any(|w| w == krate))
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

/// `GuildIcon::new`: stores 16.0 at `+0xc` of its output and reads its
/// `f32` argument, `xmm2`.
fn constructor(image: &Image<'_>) -> Result<u64> {
    let mut found = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        for at in code
            .windows(7)
            .enumerate()
            .filter(|(_, w)| {
                w[0] == 0xc7
                    && (0x40..=0x47).contains(&w[1])
                    && w[2] == 0x0c
                    && u32::from_le_bytes([w[3], w[4], w[5], w[6]]) == TEXT_SIZE
            })
            .map(|(i, _)| start + i as u64)
        {
            let Some((f, e)) = image.function(at) else {
                continue;
            };
            let reads_size = decode(image, f, e)?.iter().any(|i| {
                i.op_count() == 2
                    && i.op1_kind() == OpKind::Register
                    && i.op1_register() == Register::XMM2
            });
            if reads_size {
                found.push(f);
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("GuildIcon::new", &found)
}

/// Find the client's guild icon in `image`.
pub fn resolve(image: &Image<'_>) -> Result<GuildIcon> {
    let locs = locations(image, CRATE);
    if locs.is_empty() {
        return features_ui(image).context("no panic location in mana-html's guild_icon.rs");
    }
    let converts = image.str_users(BLOB_MASK);
    let mut renders: Vec<u64> = image
        .leas_into(&locs)
        .into_iter()
        .filter_map(|(lea, _)| Some(image.function(lea)?.0))
        .collect();
    renders.sort_unstable();
    renders.dedup();
    let mut found = Vec::new();
    for f in renders {
        let Some((start, end)) = image.function(f) else {
            continue;
        };
        if decode(image, start, end)?
            .iter()
            .filter_map(call_target)
            .any(|t| converts.contains(&t))
        {
            found.push(start);
        }
    }
    let render = one_of("the guild icon's render", &found).with_context(|| {
        format!(
            "{} locations, {} BlobMask conversions",
            locs.len(),
            converts.len()
        )
    })?;
    Ok(GuildIcon {
        new: Some(constructor(image)?),
        render,
    })
}

/// Build 2498's render: of the functions with `discord-desktop-base`'s
/// `guild_icon.rs` panic locations, the one that calls another.
fn features_ui(image: &Image<'_>) -> Result<GuildIcon> {
    let locs = locations(image, DESKTOP_BASE);
    let mut users: Vec<u64> = image
        .leas_into(&locs)
        .into_iter()
        .filter_map(|(lea, _)| Some(image.function(lea)?.0))
        .collect();
    users.sort_unstable();
    users.dedup();
    let mut found = Vec::new();
    for &f in &users {
        let Some((start, end)) = image.function(f) else {
            continue;
        };
        if decode(image, start, end)?
            .iter()
            .filter_map(call_target)
            .any(|t| t != f && users.contains(&t))
        {
            found.push(f);
        }
    }
    let render = one_of("discord-desktop-base's guild icon render", &found)
        .with_context(|| format!("{} locations, {} users", locs.len(), users.len()))?;
    Ok(GuildIcon { new: None, render })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_guild_icon_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let g = resolve(&image).unwrap();
        assert_eq!(g.new.unwrap() - image.base(), 0x87e_6910);
        assert_eq!(g.render - image.base(), 0x880_3f20);
    }

    #[test]
    fn finds_the_guild_icon_on_build_2498() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE_2498") else {
            eprintln!("REKINDLE_DESKTOP_EXE_2498 not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let g = resolve(&image).unwrap();
        assert_eq!(g.new, None);
        assert_eq!(g.render - image.base(), 0x92d_86d2);
    }
}
