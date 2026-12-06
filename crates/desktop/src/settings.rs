//! The user settings view's pages and its sidebar: what lets rekindle add
//! a row of its own and draw its page in the view.
//!
//! The settings view's pages are a closed `u8` enum. The client draws a
//! page in the sidebar only when its visibility check passes, names it with
//! `Page::title`, and draws its content with the section render, which
//! switches on the page byte kept in the view's state. Pages 9 to 24 are
//! behind flags, and the last of them holds the alpha's own switches and
//! is shown only to the client's own team. It is titled `Phoenix`, and
//! `Phoenix Dev` from build 2.0.100805.
//!
//! - The section render is the one function that loads the sections'
//!   loading ids, `account-loading`, `privacy-loading` and the rest, and
//!   switches on its page byte through a jump table: `movzx eax, byte
//!   [state + page_at]`, where `state` is its second argument. Build
//!   2.0.100825 has no `account-loading`.
//! - Each visibility check is `lea r32, [page - 9]; cmp r32, 0x0f; ja`,
//!   then a jump table over the gated pages. A page above the range is
//!   shown, so lowering the `0x0f` to `0x0e` shows page 24 to everyone.
//!   rekindle takes that page over when it can't add a row.
//! - `Page::title(out, page)` opens with a jump table on `dl`. Its case for
//!   page 24 loads a text that starts with `Phoenix` and writes the text's
//!   length after it. Build 2.0.100805 added a `Phoenix` section to the
//!   System page, and the sections' title function has a `Phoenix` case
//!   too, for section 3.
//!
//! The sidebar ([`Sidebar`]) is built by one render, the function that
//! loads Log Out's id, `us-logout`, and calls the selected-page map with
//! the page byte. From build 2.0.100825 a small function that maps an entry
//! to its id loads `us-logout` too. The render builds every entry and moves
//! each into a `Vec` with one push, the call after the row that takes the
//! entry and moves an entry's size. Log Out's row has a constructor of its
//! own, which takes the id, the label, an icon, whether the row is
//! selected and whether it is drawn in the danger colour, and boxes Log
//! Out's click. A page's row is drawn selected when its page is the one a
//! small function maps the active page to (`Account` for its sub-pages),
//! which the render calls with the page byte. Every page setter stores the
//! page byte and then calls the view's page-changed handler, even when the
//! page stays the same.

use anyhow::{Context, Result, bail};
use iced_x86::{
    Decoder, DecoderOptions, Instruction, InstructionInfoFactory, Mnemonic, OpKind, Register,
};
use serde::Serialize;

use crate::flow::{Call, Flow, Value, ends};
use crate::image::Image;

/// Sections' loading ids. The section render loads every one the build
/// has.
const SECTION_IDS: &[&[u8]] = &[
    b"account-loading",
    b"privacy-loading",
    b"notifications-loading",
    b"voice-loading",
    b"billing-loading",
];
const LOGOUT_ID: &[u8] = b"us-logout";
/// The client's icon rekindle's row is drawn with.
pub const ROW_ICON: &str = "PuzzlePiece";
/// What the title of the page taken over starts with.
const TAKEN_TITLE: &[u8] = b"Phoenix";
/// The first page behind a flag.
const FIRST_GATED: i64 = 9;
/// The pages after the first that are behind a flag, the `0x0f` of
/// `cmp r32, 0x0f`.
const GATED_AFTER: u8 = 0x0f;
/// The last page behind a flag, the page taken over.
const LAST_GATED: u8 = FIRST_GATED as u8 + GATED_AFTER;

/// What the settings view's pages are drawn with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// The section render:
    /// `(sret: *mut AnyElement, state, data, vtable, window, cx) -> sret`.
    pub section: u64,
    /// The offset of the active page's byte in the section's state.
    pub page_at: u32,
    /// `Page::title(out: *mut SharedString, page: u8) -> out`.
    pub title: u64,
    /// The page rekindle takes over.
    pub page: u8,
    /// The `0x0f` immediate of each visibility check, by address.
    pub visibility: Vec<u64>,
    /// What rekindle's own row is built and placed with, and why not.
    pub sidebar: Result<Sidebar, String>,
}

/// What rekindle's own row in the settings sidebar is built, placed and
/// drawn selected with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sidebar {
    /// The sidebar render, shaped as the section render:
    /// `(sret, state, data, vtable, window, cx) -> sret`.
    pub render: u64,
    /// `fn(page: u8) -> u8`: the page whose row is drawn selected, which
    /// the render calls with the active page.
    pub selected: u64,
    /// `Vec<Entry>::push(&mut Vec<Entry>, &mut Entry)`, which moves an
    /// entry into the sidebar's list.
    pub push: u64,
    /// An entry's size.
    pub entry_size: usize,
    /// Log Out's row: `(out, id, id_len, &label, icon: u16, selected,
    /// danger, &capture) -> out`, which boxes the capture with Log Out's
    /// click.
    pub row: u64,
    /// Where a row keeps its click's vtable. The box is the word before.
    pub click_at: u32,
    /// Log Out's click vtable: drop, size, align, then the calls.
    pub click_vtable: u64,
    /// Log Out's icon, an index of the client's icon table.
    pub logout_icon: u16,
    /// [`ROW_ICON`]'s index.
    pub icon: u16,
    /// The view's page-changed handler, `(state, cx)`, which every page
    /// setter calls after storing the page byte.
    pub page_changed: u64,
}

fn decode(code: &[u8], ip: u64) -> Vec<Instruction> {
    Decoder::with_ip(64, code, ip, DecoderOptions::NONE)
        .into_iter()
        .take_while(|i| !i.is_invalid())
        .collect()
}

pub(crate) fn function_code(
    image: &Image<'_>,
    what: &str,
    va: u64,
) -> Result<(u64, Vec<Instruction>)> {
    let (start, end) = image.function_named(what, va)?;
    let code = image
        .read(start, usize::try_from(end - start)?)
        .with_context(|| format!("{what} at {start:#x} is unmapped"))?;
    Ok((start, decode(code, start)))
}

/// The jump table `insns[at..]` dispatches through, if it is
/// `lea r, [rip + table]; movsxd r, dword [r + idx*4]`.
fn jump_table(insns: &[Instruction]) -> Option<u64> {
    let [lea, load, ..] = insns else { return None };
    (lea.mnemonic() == Mnemonic::Lea
        && lea.memory_base() == Register::RIP
        && load.mnemonic() == Mnemonic::Movsxd
        && load.memory_base() == lea.op0_register()
        && load.memory_index_scale() == 4)
        .then(|| lea.ip_rel_memory_address())
}

/// Whether one of the next instructions is a jump table indexed by `reg`.
fn indexes_a_table(insns: &[Instruction], reg: Register) -> bool {
    (0..insns.len().min(8)).any(|k| {
        jump_table(&insns[k..]).is_some()
            && insns[k + 1].memory_index().full_register() == reg.full_register()
    })
}

/// The jump table a function switches through on the low byte of `arg`,
/// its second argument: `movzx r, <arg8>` among its first instructions,
/// then the table. `Page::title` and the message menu's action labels
/// switch this way.
pub(crate) fn byte_switch(insns: &[Instruction], arg: Register) -> Option<u64> {
    let k = insns.iter().take(8).position(|i| {
        i.mnemonic() == Mnemonic::Movzx
            && i.op1_kind() == OpKind::Register
            && i.op1_register().size() == 1
            && i.op1_register().full_register() == arg
    })?;
    jump_table(&insns[k + 1..])
}

/// The case `index` of the jump table at `table`.
pub(crate) fn case(image: &Image<'_>, table: u64, index: u64) -> Option<u64> {
    let rel = image.dword(table + 4 * index)? as i32;
    Some(table.wrapping_add_signed(i64::from(rel)))
}

/// The register the function copies its second argument into, from
/// `mov reg, arg` among its first instructions (`rdx` on Windows, `rsi` on
/// Linux).
fn second_argument(insns: &[Instruction], arg: Register) -> Option<Register> {
    insns.iter().take(24).find_map(|i| {
        (i.mnemonic() == Mnemonic::Mov
            && i.op_count() == 2
            && i.op0_kind() == OpKind::Register
            && i.op1_kind() == OpKind::Register
            && i.op1_register() == arg)
            .then(|| i.op0_register())
    })
}

/// The section render and its page offset.
fn section(image: &Image<'_>) -> Result<(u64, u32)> {
    let ids: Vec<u64> = SECTION_IDS.iter().flat_map(|id| image.find(id)).collect();
    let mut functions: Vec<u64> = image
        .leas_into(&ids)
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    functions.sort_unstable();
    functions.dedup();
    let arg = image
        .arg_register(1)
        .context("no second argument register")?;
    let renders: Vec<(u64, u32)> = functions
        .into_iter()
        .filter_map(|f| {
            let (_, insns) = function_code(image, "a section id's loader", f).ok()?;
            Some((f, page_byte(&insns, arg)?))
        })
        .collect();
    crate::image::one_of(
        "the section render (`*-loading`) and its page byte",
        &renders,
    )
}

/// The byte a section render switches on: `movzx r, byte [state + at]`,
/// where `state` is the copy of its second argument `arg`, followed by a
/// jump table. `None` unless one offset is read that way.
fn page_byte(insns: &[Instruction], arg: Register) -> Option<u32> {
    let state = second_argument(insns, arg)?;
    let mut offsets: Vec<u32> = insns
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            i.mnemonic() == Mnemonic::Movzx
                && i.op1_kind() == OpKind::Memory
                && i.memory_base() == state
                && i.memory_index() == Register::None
                && i.memory_size() == iced_x86::MemorySize::UInt8
        })
        .filter(|(k, _)| jump_table(&insns[k + 1..]).is_some())
        .filter_map(|(_, i)| u32::try_from(i.memory_displacement64()).ok())
        .collect();
    offsets.sort_unstable();
    offsets.dedup();
    match offsets[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// `Page::title`: the function whose case for `page` loads a text that
/// starts with [`TAKEN_TITLE`].
fn title(image: &Image<'_>, page: u8) -> Result<u64> {
    let arg = image
        .arg_register(1)
        .context("no second argument register")?;
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&image.find(TAKEN_TITLE)) {
        let Some(code) = image.read(lea, 0x30) else {
            continue;
        };
        // `mov qword [r + 8], len`: the text's length, 7 for `Phoenix`
        // and 11 for `Phoenix Dev`.
        let length = decode(code, lea).iter().take(5).any(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Memory
                && i.memory_displacement64() == 8
                && i.op1_kind() == OpKind::Immediate32to64
                && i.immediate32to64() >= TAKEN_TITLE.len() as i64
        });
        if !length {
            continue;
        }
        let Ok((start, insns)) = function_code(image, "Page::title", lea) else {
            continue;
        };
        let Some(table) = byte_switch(&insns, arg) else {
            continue;
        };
        if case(image, table, u64::from(page)) == Some(lea) {
            found.push(start);
        }
    }
    found.sort_unstable();
    found.dedup();
    crate::image::one_of("Page::title's `Phoenix` case", &found)
}

/// Where each visibility check `lea r32, [page - 9]; cmp r32, 0x0f; ja`
/// keeps its `0x0f`, for a check whose next instructions are its jump
/// table.
fn visibility(image: &Image<'_>) -> Result<Vec<u64>> {
    let mut out = Vec::new();
    for at in image.find(&[0x0f, 0x77]) {
        // `[41] 83 /7 0f`: the cmp starts two or three bytes before.
        for cmp_at in [at - 2, at - 3] {
            let Some(code) = image.read(cmp_at - 4, 4 + 0x30) else {
                continue;
            };
            for lea_len in [3u64, 4] {
                let from = 4 - lea_len as usize;
                let insns = decode(&code[from..], cmp_at - lea_len);
                let [lea, cmp, ja, rest @ ..] = insns.as_slice() else {
                    continue;
                };
                let reg = lea.op0_register();
                if lea.mnemonic() == Mnemonic::Lea
                    && lea.len() == lea_len as usize
                    && lea.memory_displacement64() as i64 == -FIRST_GATED
                    && cmp.mnemonic() == Mnemonic::Cmp
                    && cmp.ip() == cmp_at
                    && cmp.op0_kind() == OpKind::Register
                    && cmp.op0_register() == reg
                    && cmp.immediate8() == GATED_AFTER
                    && ja.mnemonic() == Mnemonic::Ja
                    && indexes_a_table(rest, reg)
                {
                    out.push(cmp.ip() + cmp.len() as u64 - 1);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() {
        bail!("no visibility check of the gated pages");
    }
    Ok(out)
}

/// Find the settings view's section render, `Page::title`, the page taken
/// over and its visibility checks.
pub fn resolve(image: &Image<'_>) -> Result<Settings> {
    let (section, page_at) = section(image)?;
    let visibility = visibility(image)?;
    let page = LAST_GATED;
    let title = title(image, page)?;
    let sidebar = sidebar(image, page_at).map_err(|e| format!("{e:#}"));
    Ok(Settings {
        section,
        page_at,
        title,
        page,
        visibility,
        sidebar,
    })
}

/// The sidebar render, Log Out's row and its push, the selected-page map
/// and the page-changed handler.
fn sidebar(image: &Image<'_>, page_at: u32) -> Result<Sidebar> {
    let ids = image.find(LOGOUT_ID);
    let mut renders: Vec<u64> = image
        .leas_into(&ids)
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    renders.sort_unstable();
    renders.dedup();
    let tried: Vec<(u64, Result<u64>)> = renders
        .into_iter()
        .map(|f| (f, selected(image, f, page_at)))
        .collect();
    let found: Vec<(u64, u64)> = tried
        .iter()
        .filter_map(|(f, s)| Some((*f, *s.as_ref().ok()?)))
        .collect();
    if let ([], [(f, Err(e)), ..]) = (&found[..], &tried[..]) {
        bail!("the sidebar render (`us-logout`): {f:#x} reads no selected page: {e:#}");
    }
    let (render, selected) = crate::image::one_of("the sidebar render (`us-logout`)", &found)?;
    let flow = image
        .flow(render)
        .context("the sidebar render isn't in the function table")?;
    let is_id = |v: Value| v.addr().is_some_and(|a| ids.contains(&a));
    let rows: Vec<_> = flow.calls.iter().filter(|c| is_id(c.arg(1))).collect();
    let [logout] = rows.as_slice() else {
        bail!("{} calls build Log Out's row", rows.len());
    };
    let row = logout.target.context("Log Out's row is an indirect call")?;
    let logout_icon = stack_word(image, render, logout.at, 0x20)
        .context("Log Out's row takes no constant icon")?;
    let pushes = pushes(&flow, logout, |t| entry_size(image, t).is_ok());
    let push = crate::image::one_of("the push of Log Out's row", &pushes)?;
    let entry_size = entry_size(image, push)?;
    let (click_at, click_vtable) = click(image, row, entry_size)?;
    let names = crate::menu::icon_names(image)?;
    if usize::from(logout_icon) >= names.len() {
        bail!("Log Out's icon {logout_icon:#x} is past the icon table");
    }
    let icon = names
        .iter()
        .position(|n| n == ROW_ICON)
        .and_then(|i| u16::try_from(i).ok())
        .with_context(|| format!("no {ROW_ICON} icon"))?;
    Ok(Sidebar {
        render,
        selected,
        push,
        entry_size,
        row,
        click_at,
        click_vtable,
        logout_icon,
        icon,
        page_changed: page_changed(image, page_at)?,
    })
}

/// The functions called after `row` with the entry it builds, its first
/// argument, as their second, that `is_push` takes for a push of an entry:
/// the push that moves the entry into the list. Other calls may take the
/// entry before it is pushed.
fn pushes(flow: &Flow, row: &Call, is_push: impl Fn(u64) -> bool) -> Vec<u64> {
    let entry = row.arg(0);
    let mut found: Vec<u64> = flow
        .calls
        .iter()
        .filter(|c| c.at > row.at && c.arg(1) == entry)
        .filter_map(|c| c.target)
        .filter(|&t| is_push(t))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The constant a call at `call` passes in a 16-bit stack argument, `mov
/// word [rsp + disp], imm16` among the instructions before it.
fn stack_word(image: &Image<'_>, function: u64, call: u64, disp: u64) -> Option<u16> {
    let (_, insns) = function_code(image, "a caller", function).ok()?;
    let at = insns.iter().position(|i| i.ip() == call)?;
    insns[at.saturating_sub(16)..at]
        .iter()
        .rev()
        .find(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Memory
                && i.memory_base() == Register::RSP
                && i.memory_displacement64() == disp
                && i.op1_kind() == OpKind::Immediate16
        })
        .map(Instruction::immediate16)
}

/// The entry size the push moves: its `imul r, r, size` and the `mov ecx,
/// size` of its `rep movsb`.
fn entry_size(image: &Image<'_>, push: u64) -> Result<usize> {
    let (_, insns) = function_code(image, "the sidebar's push", push)?;
    let scaled: Vec<u64> = insns
        .iter()
        .filter(|i| i.mnemonic() == Mnemonic::Imul && i.op_count() == 3)
        .map(|i| i.immediate(2))
        .collect();
    let moved = insns.iter().any(|i| {
        i.mnemonic() == Mnemonic::Mov
            && i.op0_register() == Register::ECX
            && i.op1_kind() == OpKind::Immediate32
            && scaled.contains(&i.immediate(1))
    });
    match scaled.as_slice() {
        [size] if moved => Ok(usize::try_from(*size)?),
        _ => bail!("the sidebar's push moves no entry of one size: {scaled:x?}"),
    }
}

/// Where Log Out's row keeps its click's vtable, and the vtable: the one
/// image address the constructor stores into the entry it builds, a
/// `dyn Fn` vtable whose size and alignment are a capture's.
fn click(image: &Image<'_>, row: u64, entry_size: usize) -> Result<(u32, u64)> {
    let flow = image
        .flow(row)
        .context("Log Out's row isn't in the function table")?;
    let out = flow.entry_arg(0).context("no first argument")?;
    let found: Vec<(u32, u64)> = flow
        .stores
        .iter()
        .filter(|s| s.base == out && s.width == 8)
        .filter_map(|s| Some((u32::try_from(s.disp).ok()?, s.value.addr()?)))
        .filter(|&(at, vt)| {
            let word = |n: u64| image.qword(vt + 8 * n);
            (at as usize) < entry_size
                && word(1).is_some_and(|size| (1..=0x100).contains(&size))
                && word(2).is_some_and(|align| align.is_power_of_two() && align <= 16)
                && [0, 3, 4, 5]
                    .iter()
                    .all(|&n| word(n).is_some_and(|f| image.is_code(f)))
        })
        .collect();
    crate::image::one_of("Log Out's click vtable", &found)
}

/// The selected-page map: the function the sidebar render calls with the
/// page byte as its first argument.
fn selected(image: &Image<'_>, render: u64, page_at: u32) -> Result<u64> {
    let (_, insns) = function_code(image, "the sidebar render", render)?;
    let arg = image
        .arg_register(0)
        .context("no first argument register")?;
    let found = page_byte_calls(&insns, arg, page_at);
    let map = crate::image::one_of("the sidebar's selected-page map", &found)?;
    // A mapping is a few instructions.
    let code = image
        .read(map, 0x20)
        .context("the selected-page map is unmapped")?;
    if !decode(code, map)
        .iter()
        .any(|i| i.mnemonic() == Mnemonic::Ret)
    {
        bail!("the selected-page map at {map:#x} is longer than a mapping");
    }
    Ok(map)
}

/// The functions `insns` call with the page byte as their first argument
/// `arg`: a byte loaded from `+page_at` into `arg`, then the next call
/// before `arg` is written again or the code jumps.
fn page_byte_calls(insns: &[Instruction], arg: Register, page_at: u32) -> Vec<u64> {
    let mut info = InstructionInfoFactory::new();
    let mut found: Vec<u64> = insns
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            matches!(i.mnemonic(), Mnemonic::Mov | Mnemonic::Movzx)
                && i.op_count() == 2
                && i.op0_kind() == OpKind::Register
                && i.op0_register().full_register() == arg
                && i.op1_kind() == OpKind::Memory
                && i.memory_size() == iced_x86::MemorySize::UInt8
                && i.memory_displacement64() == u64::from(page_at)
        })
        .filter_map(|(k, _)| {
            insns[k + 1..]
                .iter()
                .find(|i| i.mnemonic() == Mnemonic::Call || ends(&mut info, i, arg))
                .filter(|c| c.mnemonic() == Mnemonic::Call)
                .filter(|c| c.op0_kind() == OpKind::NearBranch64)
                .map(Instruction::near_branch64)
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The page-changed handler: the function called with the view's state by
/// the most functions that store the page byte through a pointer.
fn page_changed(image: &Image<'_>, page_at: u32) -> Result<u64> {
    let disp = page_at.to_le_bytes();
    let mut setters: Vec<(u64, u64)> = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, (end - start) as usize) else {
            continue;
        };
        let finder = memchr::memmem::Finder::new(&disp);
        let mut from = 4;
        while let Some(p) = code.get(from..).and_then(|rest| finder.find(rest)) {
            let at = from + p;
            from = at + 1;
            if at + 4 >= code.len() {
                break;
            }
            for back in 2..=4 {
                let ip = start + (at - back) as u64;
                let Some(i) = decode(&code[at - back..at + 4], ip).into_iter().next() else {
                    continue;
                };
                if i.len() == back + 4
                    && i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Memory
                    && i.memory_size() == iced_x86::MemorySize::UInt8
                    && !matches!(i.memory_base(), Register::RBP | Register::RSP)
                    && let Some((f, _)) = image.function(ip)
                {
                    setters.push((f, ip));
                }
            }
        }
    }
    setters.sort_unstable();
    setters.dedup_by_key(|s| s.0);
    let mut by: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
    for &(f, ip) in &setters {
        let Some(flow) = image.flow(f) else { continue };
        let Some(store) = flow.stores.iter().find(|s| s.at == ip) else {
            continue;
        };
        let mut targets: Vec<u64> = flow
            .calls
            .iter()
            .filter(|c| c.at > ip && c.arg(0) == store.base)
            .filter_map(|c| c.target)
            .collect();
        targets.sort_unstable();
        targets.dedup();
        for t in targets {
            *by.entry(t).or_default() += 1;
        }
    }
    let most = by.values().copied().max().unwrap_or(0);
    if most < 2 {
        bail!(
            "no function is called by two of the page byte's {} setters",
            setters.len()
        );
    }
    let top: Vec<u64> = by
        .iter()
        .filter(|(_, n)| **n == most)
        .map(|(t, _)| *t)
        .collect();
    crate::image::one_of("the page-changed handler", &top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Abi, read};

    /// The section render's switch is found from its second argument's
    /// copy; a loader of the same ids that doesn't switch has no page byte.
    #[test]
    fn the_section_render_switches_on_its_page_byte() {
        let render = [
            0x49, 0x89, 0xd7, // mov r15, rdx
            0x41, 0x0f, 0xb6, 0x87, 0x3d, 0x06, 0, 0, // movzx eax, byte [r15 + 0x63d]
            0x48, 0x8d, 0x0d, 0, 1, 0, 0, // lea rcx, [rip + table]
            0x48, 0x63, 0x04, 0x81, // movsxd rax, [rcx + rax*4]
        ];
        assert_eq!(
            page_byte(&decode(&render, 0x1000), Register::RDX),
            Some(0x63d)
        );
        // The same byte read without a table.
        assert_eq!(
            page_byte(&decode(&render[..11], 0x1000), Register::RDX),
            None
        );
    }

    /// The selected-page map takes the page byte in its first argument,
    /// whichever register the platform passes it in.
    #[test]
    fn the_selected_page_map_takes_the_page_byte() {
        // movzx ecx, byte [rax + 0x63d]; mov r8d, 7 (four times); call +0
        let mut win = vec![0x0f, 0xb6, 0x88, 0x3d, 0x06, 0, 0];
        for _ in 0..4 {
            win.extend([0x41, 0xb8, 7, 0, 0, 0]);
        }
        win.extend([0xe8, 0, 0, 0, 0]);
        let at = 0x1000 + win.len() as u64;
        assert_eq!(
            page_byte_calls(&decode(&win, 0x1000), Register::RCX, 0x63d),
            [at]
        );
        // The same with `mov ecx, 1` before the call passes something else.
        let mut other = win.clone();
        other.splice(7..13, [0xb9, 1, 0, 0, 0, 0x90]);
        assert!(page_byte_calls(&decode(&other, 0x1000), Register::RCX, 0x63d).is_empty());
        // movzx edi, byte [rax + 0x63d]; call +0
        let sysv = [0x0f, 0xb6, 0xb8, 0x3d, 0x06, 0, 0, 0xe8, 0, 0, 0, 0];
        assert_eq!(
            page_byte_calls(&decode(&sysv, 0x1000), Register::RDI, 0x63d),
            [0x100c]
        );
    }

    /// The push is the call that takes the row's entry and moves an entry,
    /// not the first call that takes the entry.
    #[test]
    fn the_push_is_told_by_what_it_does() {
        // lea rcx, [rsp + 0x40]; call row (+0x100); lea rdx, [rsp + 0x40];
        // call option (+0x200); lea rdx, [rsp + 0x40]; call push (+0x300)
        let code = [
            0x48, 0x8d, 0x4c, 0x24, 0x40, 0xe8, 0, 1, 0, 0, 0x48, 0x8d, 0x54, 0x24, 0x40, 0xe8, 0,
            2, 0, 0, 0x48, 0x8d, 0x54, 0x24, 0x40, 0xe8, 0, 3, 0, 0,
        ];
        let f = read(Abi::Win64, &code, 0x1000);
        let row = &f.calls[0];
        let push = 0x1000 + 30 + 0x300;
        assert_eq!(pushes(&f, row, |t| t == push), [push]);
        assert_eq!(pushes(&f, row, |_| true), [0x1000 + 20 + 0x200, push]);
    }

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Build 2208's two visibility checks: the table right after the `ja`,
    /// and after the flags are loaded.
    #[test]
    fn a_visibility_check_is_a_gated_range_before_its_table() {
        let checks = [
            (
                "0fb6c9 b001 448d41f7 4183f80f 771d 488d0d21141e13 4e630481 4901c8",
                2,
            ),
            (
                "440fb602 b001 418d50f7 83fa0f 7730 488b09 488b09 448b01 0fb74904
                 48c1e120 4c09c1 4c8d05d92b2013 49631490 4c01c2",
                2,
            ),
        ];
        for (code, lea) in checks {
            let insns = decode(&hex(code), 0x1000);
            assert_eq!(insns[lea].mnemonic(), Mnemonic::Lea);
            assert_eq!(insns[lea].memory_displacement64() as i64, -FIRST_GATED);
            assert_eq!(insns[lea + 1].immediate8(), 0x0f);
            assert_eq!(insns[lea + 2].mnemonic(), Mnemonic::Ja);
            assert!(indexes_a_table(
                &insns[lea + 3..],
                insns[lea].op0_register()
            ));
            assert!(!indexes_a_table(&insns[lea + 3..], Register::EAX));
        }
    }

    /// Against the client on disk, when it is there.
    #[test]
    fn resolves_a_build_on_disk() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let s = resolve(&image).unwrap();
        eprintln!("{s:#x?}");
        let rva = |va: u64| va - image.base();
        assert_eq!(rva(s.section), 0x10e06a);
        assert_eq!(s.page_at, 0x61f);
        assert_eq!(rva(s.title), 0x8b77abe);
        assert_eq!(s.page, 24);
        assert_eq!(
            s.visibility.iter().map(|&v| rva(v)).collect::<Vec<_>>(),
            [0xdd66d, 0x107bbd]
        );
        let b = s.sidebar.unwrap();
        assert_eq!(
            (rva(b.render), rva(b.selected), rva(b.push), b.entry_size),
            (0x1125cf, 0x8b77a96, 0x11ac14, 0xa8)
        );
        assert_eq!(
            (rva(b.row), b.click_at, rva(b.click_vtable), b.logout_icon),
            (0x4ea92, 0x58, 0x132ceca0, 0xa2)
        );
        assert_eq!(rva(b.page_changed), 0x10a711);
        let names = crate::menu::icon_names(&image).unwrap();
        assert_eq!(names[usize::from(b.icon)], ROW_ICON);
    }
}
