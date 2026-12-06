//! The width the client keeps for its channel sidebar, and the resize
//! handle that reaches it.
//!
//! The sidebar's width is a field of an entity the handle changes: a drag
//! and the arrow keys set it, and the client saves it as
//! `channel_sidebar_width`. The handle is `mana`'s `ResizeHandle`, whose
//! key listener is an `Rc<dyn Fn>` over the entity alone, so a host that
//! finds the handle among an element's children has the entity.
//!
//! - The listener is a function that calls one of those that name
//!   `channel_sidebar_width` (it saves the new width), and the `call` of a
//!   vtable whose closure is an `Entity`, `0x20` bytes. It reads the entity
//!   first, `call read; movss xmm, [rax + width]`: `read(entity, app)`.
//!
//! The width is the server list's and the channel list's together. The
//! function that gives the channel list's takes the server list's off it:
//! `call width`, then `call rail; subss; addss [rip + border]`, where
//! `rail()` depends on the client's density and takes no arguments.

use anyhow::{Context, Result};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

use crate::image::{Image, Machine, one_of};

const KEY: &[u8] = b"channel_sidebar_width";
/// An `Entity`'s size, the listener's closure.
const ENTITY: u64 = 0x20;

/// Where the sidebar's width is, from the handle's `Component`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sidebar {
    /// `read(entity: *const Entity, app) -> *const State`, which panics
    /// for an entity that is gone or leased.
    pub read: u64,
    /// The vtable of the handle's key listener.
    pub listener: u64,
    /// The width in the entity's state, an `f32`.
    pub width_at: usize,
    /// `rail() -> f32`, the server list's share of the width.
    pub rail: u64,
    /// The channel list is as wide as the width, less `rail()`, plus this.
    pub border: f32,
}

fn body(image: &Image<'_>, at: u64) -> Result<Vec<Instruction>> {
    let (start, end) = image.function_named("a function of the sidebar's", at)?;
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

fn functions(image: &Image<'_>, sites: Vec<(u64, u64)>) -> Vec<u64> {
    let mut out: Vec<u64> = sites
        .into_iter()
        .filter_map(|(site, _)| Some(image.function(site)?.0))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The functions that pass `KEY` as a `&&str`, or copy the `&str` out of
/// read-only data with a `movups xmm, [rip + slice]` (build 2498) or
/// a `mov r64, [rip + slice]` (macOS).
fn key_users(image: &Image<'_>) -> Vec<u64> {
    let texts = image.find(KEY);
    let held: Vec<(u64, u64)> = texts.iter().map(|&t| (t, t)).collect();
    let slices: Vec<u64> = image
        .slots_holding(&held, 0, 16)
        .into_iter()
        .filter(|&at| image.qword(at + 8) == Some(KEY.len() as u64))
        .collect();
    let mut sites = image.leas_into(&slices);
    if image.machine() == Machine::X86_64 {
        sites.extend(loads_into(image, &slices));
    }
    functions(image, sites)
}

/// Every `movups xmm, [rip + disp]` or `mov r64, [rip + disp]` that loads
/// one of `targets`, as `(site, target)`.
fn loads_into(image: &Image<'_>, targets: &[u64]) -> Vec<(u64, u64)> {
    if let Some(sites) = image.rip_instructions(targets, 2, 5) {
        return sites
            .into_iter()
            .filter(|&(at, _)| {
                image.read(at, 2).is_some_and(|op| {
                    (op[0] == 0x0f && op[1] == 0x10) || (op[0] & 0xfb == 0x48 && op[1] == 0x8b)
                })
            })
            .collect();
    }
    let mut out = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = usize::try_from(end - start)
            .ok()
            .and_then(|len| image.read(start, len))
        else {
            continue;
        };
        for at in 0..code.len().saturating_sub(6) {
            let movups = code[at] == 0x0f && code[at + 1] == 0x10;
            let mov = code[at] & 0xfb == 0x48 && code[at + 1] == 0x8b;
            if (movups || mov) && code[at + 2] & 0xc7 == 0x05 {
                let disp =
                    i32::from_le_bytes([code[at + 3], code[at + 4], code[at + 5], code[at + 6]]);
                let target = (start + at as u64 + 7).wrapping_add_signed(i64::from(disp));
                if targets.contains(&target) {
                    out.push((start + at as u64, target));
                }
            }
        }
    }
    out
}

/// The vtables of closures over an `Entity` whose `call` is one of `calls`.
fn listeners(image: &Image<'_>, calls: &[u64]) -> Vec<(u64, u64)> {
    let held: Vec<(u64, u64)> = calls.iter().map(|&c| (c, c)).collect();
    image
        .slots_holding(&held, 0x28, 0x30)
        .into_iter()
        .filter(|&at| image.qword(at + 8) == Some(ENTITY) && image.qword(at + 0x10) == Some(8))
        .filter_map(|at| Some((at, image.qword(at + 0x28)?)))
        .collect()
}

/// `call read; movss xmm, [rax + width]`, first in the listener.
fn read_of(insns: &[Instruction]) -> Option<(u64, usize)> {
    insns.windows(2).find_map(|w| {
        let read = call_target(&w[0])?;
        (w[1].code() == Code::Movss_xmm_xmmm32
            && w[1].op1_kind() == OpKind::Memory
            && w[1].memory_base() == Register::RAX)
            .then(|| (read, w[1].memory_displacement64() as usize))
    })
}

/// How many instructions after `call width` the rest of [`rail_of`]'s
/// sequence may take.
const RAIL_WINDOW: usize = 10;

/// `call width`, then the next call, `rail`, then `subss xmm, xmm0` and
/// `addss xmm, [rip + border]` on the same register, for a `width` in
/// `widths`. The width is kept in a register (`movaps`) or spilled to the
/// stack between the calls, and `rail` is called directly or through a
/// GOT.
fn rail_of(image: &Image<'_>, insns: &[Instruction], widths: &[u64]) -> Option<(u64, u32)> {
    insns.iter().enumerate().find_map(|(k, i)| {
        if !call_target(i).is_some_and(|t| widths.contains(&t)) {
            return None;
        }
        let window = &insns[k + 1..insns.len().min(k + 1 + RAIL_WINDOW)];
        let at = window.iter().position(|i| i.mnemonic() == Mnemonic::Call)?;
        let rail = image.callee(&window[at])?;
        let rest = &window[at + 1..];
        let sub = rest.iter().position(|i| {
            i.mnemonic() == Mnemonic::Subss
                && i.op1_kind() == OpKind::Register
                && i.op1_register() == Register::XMM0
        })?;
        let add = rest[sub + 1..].iter().find(|i| {
            i.mnemonic() == Mnemonic::Addss
                && i.op0_register() == rest[sub].op0_register()
                && i.is_ip_rel_memory_operand()
        })?;
        Some((rail, image.dword(add.ip_rel_memory_address())?))
    })
}

/// Find the sidebar's width in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Sidebar> {
    let users = key_users(image);
    let calls = functions(image, image.calls_into(&users));
    let (listener, call) = one_of("the resize handle's listener", &listeners(image, &calls))
        .with_context(|| format!("{} users of the key, {} callers", users.len(), calls.len()))?;
    let (read, width_at) = read_of(&body(image, call)?).context("the listener reads no width")?;
    // The functions that only read the width, and the one that takes the
    // server list's off it.
    let mut widths = Vec::new();
    for f in functions(image, image.calls_into(&[read])) {
        let insns = body(image, f)?;
        if insns.len() < 10 && read_of(&insns) == Some((read, width_at)) {
            widths.push(f);
        }
    }
    let mut rails = Vec::new();
    for f in functions(image, image.calls_into(&widths)) {
        rails.extend(rail_of(image, &body(image, f)?, &widths));
    }
    let (rail, border) = one_of("the channel list's width", &rails)
        .with_context(|| format!("read {read:#x}, width functions {widths:x?}"))?;
    Ok(Sidebar {
        read,
        listener,
        width_at,
        rail,
        border: f32::from_bits(border),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_sidebars_width_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let s = resolve(&image).unwrap();
        assert_eq!(s.read - image.base(), 0x505_6620);
        assert_eq!(s.listener - image.base(), 0x149d_7d18);
        assert_eq!(s.width_at, 0x30);
        assert_eq!(s.rail - image.base(), 0x5c6_bee9);
        assert_eq!(s.border.to_bits(), (-1.0f32).to_bits());
    }
}
