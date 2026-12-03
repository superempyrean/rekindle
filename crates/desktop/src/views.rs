//! Where a view's size comes from: the fields of gpui's `AnyView`.
//!
//! A view the client caches, such as the server list, is an `AnyView`
//! element made with `cached(style)`: its parent lays it out with that
//! style, and the view's own elements are laid out inside the box it
//! gives, as a root. So the view's size is a field of the `AnyView`, not a
//! style of the elements inside it. A host that writes the style from the
//! parent's child loop, before the view lays out, resizes the view or takes
//! it out of the layout.
//!
//! [`resolve`] reads the offsets from `AnyView::request_layout`, the
//! function that names `gpui::view::AnyView` (the type's name it passes
//! for a debug frame):
//!
//! - `cmp dword [self + style], 2` and a `cmovne`, with a
//!   `lea rcx, [self + style]` next to them: the cached style, an
//!   `Option<StyleRefinement>` held inline, whose `None` is a 2 in its
//!   first word.
//! - `mov r32, dword [self + cached]`, tested for zero first: the view's
//!   own id while it is cached, `Option<EntityId>`.
//! - `add self, entity` (or `lea r, [self + entity]`) below `cached`: the
//!   view's `AnyEntity`, whose first word is the entity's id, the same
//!   eight bytes as the `View` id the view lays its elements out under.

use anyhow::{Context, Result, bail};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind};
use serde::{Deserialize, Serialize};

use crate::image::{Image, one_of};

const NAME: &[u8] = b"gpui::view::AnyView";

/// The offsets of an `AnyView`'s fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Views {
    /// `Option<StyleRefinement>`, `None` when its first `u32` is 2.
    pub style: usize,
    /// The `AnyEntity`, its entity id first.
    pub entity: usize,
    /// `Option<EntityId>`, set while the view is cached.
    pub cached: usize,
}

/// `Option<StyleRefinement>`'s `None`, in the first `u32` of the
/// refinement.
pub const STYLE_NONE: u32 = 2;

fn decode(image: &Image<'_>, start: u64, end: u64) -> Result<Vec<Instruction>> {
    let code = image
        .read(start, usize::try_from(end - start)?)
        .context("a function out of the image")?;
    Ok(Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .collect())
}

/// The offsets one function gives, if it is `AnyView::request_layout`.
fn offsets(insns: &[Instruction]) -> Option<Views> {
    // The `lea` comes between the `cmp` and the `cmovne`, or, in build
    // 2498, before the `cmp`.
    let style = insns.iter().enumerate().find_map(|(at, cmp)| {
        let near = |lo: usize, hi: usize| &insns[at.saturating_sub(lo)..(at + hi).min(insns.len())];
        (cmp.code() == Code::Cmp_rm32_imm8
            && cmp.op0_kind() == OpKind::Memory
            && cmp.immediate8() == STYLE_NONE as u8
            && near(0, 3).iter().any(|i| i.mnemonic() == Mnemonic::Cmovne)
            && near(3, 4).iter().any(|lea| {
                lea.mnemonic() == Mnemonic::Lea
                    && lea.memory_base() == cmp.memory_base()
                    && lea.memory_displacement64() == cmp.memory_displacement64()
            }))
        .then(|| cmp.memory_displacement64() as usize)
    })?;
    // The cached id is read first and tested for zero.
    let cached = insns.windows(2).find_map(|w| {
        (w[0].code() == Code::Mov_r32_rm32
            && w[0].op1_kind() == OpKind::Memory
            && w[0].memory_displacement64() >= 0x100
            && w[1].mnemonic() == Mnemonic::Test
            && w[1].op0_register() == w[0].op0_register())
        .then(|| w[0].memory_displacement64() as usize)
    })?;
    let mut entities: Vec<usize> = insns
        .iter()
        .filter_map(|i| {
            let imm = match i.code() {
                Code::Add_rm64_imm32 if i.op0_kind() == OpKind::Register => {
                    u64::from(i.immediate32())
                }
                Code::Lea_r64_m if i.memory_index() == iced_x86::Register::None => {
                    i.memory_displacement64()
                }
                _ => return None,
            } as usize;
            (style < imm && imm < cached && cached - imm <= 0x80).then_some(imm)
        })
        .collect();
    entities.sort_unstable();
    entities.dedup();
    match entities.as_slice() {
        [entity] => Some(Views {
            style,
            entity: *entity,
            cached,
        }),
        _ => None,
    }
}

/// Find the `AnyView`'s fields in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Views> {
    let users = image.str_users(NAME);
    if users.is_empty() {
        bail!("no function names gpui::view::AnyView");
    }
    let mut found = Vec::new();
    for f in &users {
        let Some((start, end)) = image.function(*f) else {
            continue;
        };
        if let Some(v) = offsets(&decode(image, start, end)?) {
            found.push(v);
        }
    }
    found.sort_unstable_by_key(|v| (v.style, v.entity, v.cached));
    found.dedup();
    one_of("AnyView's cached style", &found)
        .with_context(|| format!("in {} functions that name the type", users.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_views_fields_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        assert_eq!(
            resolve(&image).unwrap(),
            Views {
                style: 0x10,
                entity: 0x2a0,
                cached: 0x2d8,
            }
        );
    }
}
