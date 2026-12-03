//! The user's boolean settings, as the client's settings page reads and
//! writes them: "Share my activity" (`status.show_current_game`) and the
//! rest of the Activity Privacy page's switches.
//!
//! Each switch of that page is a row built with a kind byte, an index into
//! the client's own enum of boolean settings, and a weak handle to the
//! entity that holds the user's settings. Its click handler calls the
//! client's `set_toggle(kind, value, weak, cx)`, which logs the change
//! under the setting's analytics name (a `&str` table indexed by the kind,
//! `activity_privacy_setting` for "Share my activity"), then stores the
//! change and sends it to Discord.
//!
//! [`resolve`] finds:
//!
//! - `set`, `set_toggle`: the function that loads the names table and
//!   calls the analytics builder with the kind and the value, `mov edx,
//!   r32; mov r8d, r32; call`.
//! - `kind`, the "Share my activity" switch's kind: the index of
//!   `activity_privacy_setting` in the table.
//! - `get`, the reader the page's rows call for their switch's state,
//!   `get(view, &kind) -> bool`, where the view holds the settings entity
//!   at `+0x20`: the first call of the row builder that the page calls
//!   after loading the `ap-share` row's id.
//! - `downgrade`, the row builder's call that makes the weak handle from
//!   the view: `mov rax, [rcx + 0x28]; lea rdx, [rcx + 0x20]; mov rcx,
//!   rax; jmp`.
//! - `lock`, the read of the settings entity the reader takes, `lock(out,
//!   &Entity, location)`: `mov rax, [rdx]; mov rdx, [rax + disp32]; add
//!   rdx, 0x10; jmp`. The page calls it, and so do many renders, so a host
//!   that hooks its entry soon has the entity's two words.

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

use crate::image::{Image, one_of};

const NAME: &[u8] = b"activity_privacy_setting";
const NEXT: &[u8] = b"activity_privacy_notify_friends_online_setting";
const ROW_ID: &[u8] = b"ap-share";
/// The enum's size, an upper bound for the names table.
const KINDS: u64 = 64;

/// What [`resolve`] finds, as VAs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    pub set: u64,
    pub get: u64,
    pub lock: u64,
    pub downgrade: u64,
    /// `set_toggle`'s first call, the upgrade of its weak handle,
    /// `upgrade(id, weak, cx) -> Option<&View>`.
    pub upgrade: u64,
    /// The "Share my activity" switch's kind.
    pub kind: u8,
}

fn decode(image: &Image<'_>, (start, end): (u64, u64)) -> Result<Vec<Instruction>> {
    let code = image
        .read(start, usize::try_from(end - start)?)
        .context("function not mapped")?;
    Ok(Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .collect())
}

/// Every qword slot in a data section that points at one of `targets`.
fn slots_to(image: &Image<'_>, targets: &[u64]) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for (start, end) in image.data() {
        let mut at = start;
        while at + 8 <= end {
            if let Some(v) = image.qword(at)
                && targets.contains(&v)
            {
                out.push((at, v));
            }
            at += 8;
        }
    }
    out
}

/// The names table's slot for [`NAME`]: one whose next slot points at
/// [`NEXT`].
fn name_slot(image: &Image<'_>) -> Result<u64> {
    let names = image.find(NAME);
    let next = image.find(NEXT);
    let slots: Vec<u64> = slots_to(image, &names)
        .into_iter()
        .filter(|&(slot, _)| image.qword(slot + 8).is_some_and(|v| next.contains(&v)))
        .map(|(slot, _)| slot)
        .collect();
    one_of("the activity_privacy_setting name's slot", &slots)
}

fn reg32(insn: &Instruction, op: u32) -> bool {
    insn.op_kind(op) == OpKind::Register && insn.op_register(op).is_gpr32()
}

/// The setter's call in `f`: `mov edx, r32; mov r8d, r32; call rel32`.
fn setter_call(f: &[Instruction]) -> Option<u64> {
    f.windows(3).find_map(|w| {
        let ok = w[0].mnemonic() == Mnemonic::Mov
            && w[0].op0_register() == Register::EDX
            && reg32(&w[0], 1)
            && w[1].mnemonic() == Mnemonic::Mov
            && w[1].op0_register() == Register::R8D
            && reg32(&w[1], 1)
            && w[2].mnemonic() == Mnemonic::Call
            && w[2].op0_kind() == OpKind::NearBranch64;
        ok.then(|| w[2].near_branch_target())
    })
}

/// The lock's shape: `mov rax, [rdx]; mov rdx, [rax + disp32]; add rdx,
/// 0x10; jmp`. It is a leaf with no unwind entry, so the function table
/// doesn't list it.
pub fn is_lock(image: &Image<'_>, va: u64) -> bool {
    image.read(va, 15).is_some_and(|b| {
        b.starts_with(&[0x48, 0x8b, 0x02, 0x48, 0x8b, 0x90])
            && b[10..14] == [0x48, 0x83, 0xc2, 0x10]
            && b[14] == 0xe9
    })
}

fn calls(f: &[Instruction]) -> impl Iterator<Item = (u64, u64)> + '_ {
    f.iter()
        .filter(|i| i.mnemonic() == Mnemonic::Call && i.op0_kind() == OpKind::NearBranch64)
        .map(|i| (i.ip(), i.near_branch_target()))
}

/// The downgrade's shape: `mov rax, [rcx + disp8]; lea rdx, [rcx + 0x20];
/// mov rcx, rax; jmp`. A leaf too. The entity handle sits at view offset
/// `0x28` on build 2208 and `0x30` on build 2498, so the first load's
/// displacement is read loosely; the weak-source `lea` stays at `0x20`.
pub fn is_downgrade(image: &Image<'_>, va: u64) -> bool {
    image.read(va, 12).is_some_and(|b| {
        b[..3] == [0x48, 0x8b, 0x41] && b[4..] == [0x48, 0x8d, 0x51, 0x20, 0x48, 0x89, 0xc1, 0xe9]
    })
}

/// The page builder's lock, and the reader and downgrade its rows call.
fn page(image: &Image<'_>) -> Result<(u64, u64, u64)> {
    // "ap-share" exactly: the id is a `&str` of 8 bytes, so only a lea of
    // its start counts.
    let ids = image.find(ROW_ID);
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&ids) {
        let Some(range) = image.function(lea) else {
            continue;
        };
        let f = decode(image, range)?;
        let lock = calls(&f).map(|(_, t)| t).find(|&t| is_lock(image, t));
        // The row builder is the first call after the id's lea; its first
        // call reads the switch's state.
        let row = calls(&f).find(|&(at, _)| at > lea).map(|(_, t)| t);
        let row = row
            .and_then(|r| image.function(r))
            .and_then(|r| decode(image, r).ok())
            .unwrap_or_default();
        let get = calls(&row).next().map(|(_, t)| t);
        let downgrade = calls(&row)
            .map(|(_, t)| t)
            .find(|&t| is_downgrade(image, t));
        if let (Some(lock), Some(get), Some(downgrade)) = (lock, get, downgrade) {
            found.push((lock, get, downgrade));
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of(
        "the Activity Privacy page's lock, reader and downgrade",
        &found,
    )
}

pub fn resolve(image: &Image<'_>) -> Result<Activity> {
    let slot = name_slot(image)?;
    let mut found = Vec::new();
    for lea in image.leas_to(slot - 8 * (KINDS - 1), slot + 1) {
        let Some(insn) = Decoder::with_ip(
            64,
            image.read(lea, 7).context("lea not mapped")?,
            lea,
            DecoderOptions::NONE,
        )
        .into_iter()
        .next() else {
            continue;
        };
        let table = insn.ip_rel_memory_address();
        if (slot - table) % 8 != 0 {
            continue;
        }
        let Some(range) = image.function(lea) else {
            continue;
        };
        let f = decode(image, range)?;
        let after: Vec<Instruction> = f.into_iter().filter(|i| i.ip() > lea).collect();
        if setter_call(&after).is_some()
            && let Some((_, upgrade)) = calls(&decode(image, range)?).next()
        {
            found.push((range.0, upgrade, u8::try_from((slot - table) / 8)?));
        }
    }
    found.sort_unstable();
    found.dedup();
    let (set, upgrade, kind) = one_of("set_toggle", &found)?;
    let (lock, get, downgrade) = page(image)?;
    if !is_lock(image, lock) {
        bail!("the lock at {lock:#x} isn't the store's guard");
    }
    Ok(Activity {
        set,
        get,
        lock,
        downgrade,
        upgrade,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_activity_setting_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let a = resolve(&image).unwrap();
        let rva = |va: u64| va - image.base();
        assert_eq!(
            (
                rva(a.set),
                rva(a.get),
                rva(a.lock),
                rva(a.downgrade),
                rva(a.upgrade),
                a.kind
            ),
            (0x5c29ac3, 0x19e2fc, 0x6e09090, 0x8de698f, 0x8de7c77, 22)
        );
    }
}
