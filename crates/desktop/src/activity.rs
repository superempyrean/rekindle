//! The user's boolean settings, as the client's settings page reads and
//! writes them: "Share my activity" (`status.show_current_game`) and the
//! rest of the Activity Privacy page's switches.
//!
//! Each switch of that page is a row built with a kind byte, an index into
//! the client's own enum of boolean settings. Its click handler calls one
//! function with the kind and the new value, which logs the change under
//! the setting's analytics name (a `&str` table indexed by the kind,
//! `activity_privacy_setting` for "Share my activity") and then calls the
//! client's setter with its client `Arc`, the kind and the value. The
//! setter stores the change and sends it to Discord, as the switch does.
//!
//! [`resolve`] finds:
//!
//! - `set`, the setter: in the function that loads the names table, the
//!   call whose arguments are the kind and the value, `mov edx, r32; mov
//!   r8d, r32; call`.
//! - `kind`, the "Share my activity" switch's kind: the index of
//!   `activity_privacy_setting` in the table.
//! - `get`, the reader the page's rows call for their switch's state,
//!   `get(entity, &kind) -> bool`, where the client `Arc` is at
//!   `entity + 0x20`: the first call of the row builder that the page
//!   calls after loading the `ap-share` row's id.
//! - `lock`, the client's store guard the reader takes, `lock(out,
//!   &Arc<Client>, location)`: `mov rax, [rdx]; mov rdx, [rax + disp32];
//!   add rdx, 0x10; jmp`. The page calls it, and so do many renders, so a
//!   host that hooks its entry soon has the client `Arc` to call the
//!   setter with.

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
/// 0x10; jmp`.
fn is_lock(image: &Image<'_>, va: u64) -> bool {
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

/// The page builder's lock and the reader its rows call.
fn page(image: &Image<'_>) -> Result<(u64, u64)> {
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
        let get = row
            .and_then(|r| image.function(r))
            .and_then(|r| decode(image, r).ok())
            .and_then(|r| calls(&r).next().map(|(_, t)| t));
        if let (Some(lock), Some(get)) = (lock, get) {
            found.push((lock, get));
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("the Activity Privacy page's lock and reader", &found)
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
        if let Some(set) = setter_call(&after) {
            found.push((set, u8::try_from((slot - table) / 8)?));
        }
    }
    found.sort_unstable();
    found.dedup();
    let (set, kind) = one_of("the boolean settings' setter", &found)?;
    let (lock, get) = page(image)?;
    if !is_lock(image, lock) {
        bail!("the lock at {lock:#x} isn't the store's guard");
    }
    Ok(Activity {
        set,
        get,
        lock,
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
            (rva(a.set), rva(a.get), rva(a.lock), a.kind),
            (0x6ed8110, 0x19e2fc, 0x6e09090, 22)
        );
    }
}
