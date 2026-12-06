//! The client's own text field: `mana`'s `FieldState` entity and the hosted
//! `TextInput` element drawn from it.
//!
//! A `FieldState` holds the field's text and its focus handle. The client's
//! `TextInput` draws one, and gives it the keyboard, the caret, selection,
//! the clipboard and IME composition. What rekindle needs is found here:
//!
//! - `FieldState::new(out, window, cx)` and `new_multiline` are small
//!   functions that call one inner function, `(out, multiline, window,
//!   cx)`, with `multiline` 0 and 1. The inner function loads
//!   `RichTextState`'s type name.
//! - `cx.new(|cx| FieldState::new(window, cx))` is generic over its
//!   closure, and the client keeps many copies of it, `(out, app,
//!   window)`. Each passes `window` on to `FieldState::new`. The plain
//!   copy makes the fewest calls, and its second call is `Entity::clone`.
//!   `cx.new(|cx| FieldState::new_multiline(window, cx))` has copies of
//!   the same shape.
//! - `AnyEntity`'s drop is the function that loads `Detected over-release
//!   of a entity.` and takes one off the count with `lock xadd`.
//! - `FieldState::text(out, field, app)` loads `RichTextState`'s type
//!   name, and first calls the entity map's lookup, `(map, index,
//!   generation) -> data`, on `app + entities`, where `entities` is the
//!   `App`'s `EntityMap`. The index and the generation are the field's
//!   `Entity<RichTextState>`, the two dwords at `field + rich`. It writes a
//!   24-byte `SharedString` into `out` and returns `out`.
//! - `TextInput`'s conversion to an `AnyElement` loads its type name and
//!   copies the element, with its size the copy's third argument.
//!   `TextInput::new(out, entity)` first calls `Entity::clone(out + at,
//!   entity)`, and the last of its stores into `out` ends at that size.

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, Instruction, MemorySize, Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::flow::{Flow, Value};
use crate::image::{Image, one_of};

const OVER_RELEASE: &[u8] = b"Detected over-release of a entity.";
const RICH_TEXT_STATE: &[u8] = b"mana_gpui::components::rich_text::state::RichTextState";
/// `TextInput`'s type names: `mana_html` was renamed `leyline` in 2.0.3.
const TEXT_INPUT: &[&[u8]] = &[
    b"mana_html::hosted::text_input::TextInput",
    b"leyline::hosted::text_input::TextInput",
];
/// How far before its call of the inner function `FieldState::new`
/// starts.
const THUNK_REACH: u64 = 0x20;
/// The size of an `Entity`: its id, then the entity map's `Weak` and the
/// type.
pub const ENTITY: usize = 0x20;

/// The text field's functions and sizes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Field {
    /// `cx.new(|cx| FieldState::new(window, cx))`:
    /// `(out: *mut Entity, app, window) -> out`.
    pub cx_new: u64,
    /// `cx.new(|cx| FieldState::new_multiline(window, cx))`, with the same
    /// arguments.
    pub cx_new_multiline: u64,
    /// `<AnyEntity as Drop>::drop(&mut Entity)`.
    pub entity_drop: u64,
    /// `EntityMap`'s lookup: `(map, index: u32, generation: u32) -> data`.
    pub entity_get: u64,
    /// The `App`'s `EntityMap`.
    pub entities_at: u32,
    /// `FieldState::text(out: *mut SharedString, field, app) -> out`.
    pub text: u64,
    /// `FieldState`'s `Entity<RichTextState>`: 0 in build 2208, 0xb0 in
    /// build 2498.
    pub rich_at: u32,
    /// `TextInput::new(out, &Entity<FieldState>) -> out`.
    pub input_new: u64,
    /// `AnyElement::new::<TextInput>`: `(out, &mut TextInput) -> out`.
    pub input_into_any: u64,
    /// The size of a `TextInput`.
    pub input_size: usize,
    /// `FieldState::set_value(field, text: *mut SharedString, window, cx:
    /// &mut Context<FieldState>)`, which takes the text and doesn't read
    /// `window`.
    pub set_value: u64,
    /// `FieldState`'s two placeholders, each an `Option<SharedString>`.
    /// `None` in build 2498, whose `FieldState::new` clears no
    /// `Option<SharedString>` but the pending value: its two 64-byte
    /// options at 0 and 0x58 have a zero niche, and hold no `SharedString`
    /// rekindle could write.
    pub placeholders: Option<[u32; 2]>,
    /// `Window::focus(window, &FocusHandle, cx)`, which reads only the
    /// handle's id.
    pub window_focus: u64,
    /// `Window.focus`, an `Option<FocusId>`.
    pub focus_at: u32,
    /// `RichTextState`'s `FocusHandle`.
    pub state_focus: u32,
    /// The `RichTextState` method that checks its `FocusHandle`, called
    /// as each field is drawn: `(state, window, cx)` in build 2208. Build
    /// 2498's is a closure that takes the state second.
    pub state_check: u64,
    /// Which of `state_check`'s arguments is the state: 0 or 1.
    pub state_arg: u32,
}

fn decode(code: &[u8], ip: u64) -> Vec<Instruction> {
    Decoder::with_ip(64, code, ip, DecoderOptions::NONE)
        .into_iter()
        .take_while(|i| !i.is_invalid())
        .collect()
}

fn function_code(image: &Image<'_>, start: u64) -> Option<(u64, Vec<Instruction>)> {
    let (start, end) = image.function(start)?;
    let code = image.read(start, usize::try_from(end - start).ok()?)?;
    Some((end, decode(code, start)))
}

/// The calls' targets in `f`, in code order.
fn targets(f: &Flow) -> impl Iterator<Item = u64> + '_ {
    f.calls.iter().filter_map(|c| c.target)
}

/// The functions that form the address of `text`.
fn users(image: &Image<'_>, text: &[u8]) -> Vec<u64> {
    let mut out: Vec<u64> = image
        .leas_into(&image.find(text))
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The offset from the function's argument `n` that `v` is.
fn from_arg(f: &Flow, v: Value, n: usize) -> Option<i64> {
    match v {
        Value::Entry(r, off) if Some(r) == f.abi.arg(n) => Some(off),
        _ => None,
    }
}

/// `FieldState::new` and `new_multiline`, and the inner function both
/// call. Each one's start is found as a target of the calls to it, since a
/// Mach-O's function starts leave such small functions out.
fn field_state_new(image: &Image<'_>) -> Result<(u64, u64, u64)> {
    let sites = image.calls_into(&users(image, RICH_TEXT_STATE));
    let near: Vec<u64> = sites
        .iter()
        .flat_map(|&(site, _)| site.saturating_sub(THUNK_REACH)..site)
        .collect();
    let mut starts: Vec<u64> = image
        .calls_into(&near)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let mut single = Vec::new();
    let mut multi = Vec::new();
    for (site, inner) in sites {
        let from = starts.partition_point(|&t| t < site.saturating_sub(THUNK_REACH));
        let to = starts.partition_point(|&t| t < site);
        // The last start that reads as the thunk: an earlier one may run
        // into it from the padding before it.
        for &start in starts[from..to].iter().rev() {
            let Some(f) = image.flow_leaf(start, (site - start) as usize + 8) else {
                continue;
            };
            let Some(call) = f.calls.first().filter(|c| c.at == site) else {
                continue;
            };
            let passes = |to: usize, from: usize| from_arg(&f, call.arg(to), from) == Some(0);
            if !(passes(0, 0) && passes(2, 1) && passes(3, 2)) {
                continue;
            }
            match call.arg(1) {
                Value::Imm(0) => single.push((start, inner)),
                Value::Imm(1) => multi.push((start, inner)),
                _ => {}
            }
            break;
        }
    }
    let mut found: Vec<(u64, u64, u64)> = single
        .iter()
        .flat_map(|&(s, inner)| {
            multi
                .iter()
                .filter(move |m| m.1 == inner)
                .map(move |&(m, _)| (s, m, inner))
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    one_of("FieldState::new", &found)
}

/// The plain `cx.new` copy that calls `thunk`, and the `Entity::clone` it
/// calls second. The copies pass their window, their third argument, as
/// `thunk`'s second, and make the same four calls before it, the most
/// common first four calls of the functions that pass it. The plain copy
/// is the one with the fewest calls, and the first of those.
fn cx_new_copy(image: &Image<'_>, thunk: u64) -> Result<(u64, u64)> {
    let mut found = Vec::new();
    for (site, _) in image.calls_into(&[thunk]) {
        let Some((start, _)) = image.function(site) else {
            continue;
        };
        let Some(f) = image.flow(start) else {
            continue;
        };
        let keeps_window = f
            .calls
            .iter()
            .find(|c| c.at == site)
            .is_some_and(|c| from_arg(&f, c.arg(1), 2) == Some(0));
        let head: Vec<u64> = targets(&f).take(5).collect();
        if let (true, &[a, b, c, d, t]) = (keeps_window, &head[..])
            && t == thunk
        {
            found.push(([a, b, c, d], f.calls.len(), start));
        }
    }
    let mut heads: std::collections::BTreeMap<[u64; 4], usize> = std::collections::BTreeMap::new();
    for (head, _, _) in &found {
        *heads.entry(*head).or_default() += 1;
    }
    let head = heads
        .into_iter()
        .max_by_key(|&(_, n)| n)
        .map(|(head, _)| head)
        .context("no cx.new(FieldState::new)")?;
    let (_, _, start) = found
        .into_iter()
        .filter(|f| f.0 == head)
        .min_by_key(|&(_, calls, start)| (calls, start))
        .context("no cx.new(FieldState::new)")?;
    Ok((start, head[1]))
}

/// `AnyEntity`'s drop: a function that loads the over-release message and
/// adds -1 to the count with `lock xadd`.
fn entity_drop(image: &Image<'_>) -> Result<u64> {
    let mut found = Vec::new();
    for start in users(image, OVER_RELEASE) {
        let Some((_, insns)) = function_code(image, start) else {
            continue;
        };
        let takes_one_off = insns.iter().enumerate().any(|(k, i)| {
            i.mnemonic() == Mnemonic::Xadd
                && i.has_lock_prefix()
                && i.op1_kind() == OpKind::Register
                && insns[..k]
                    .iter()
                    .rev()
                    .find(|w| {
                        w.op0_kind() == OpKind::Register && w.op0_register() == i.op1_register()
                    })
                    .is_some_and(|w| {
                        w.mnemonic() == Mnemonic::Mov
                            && w.op1_kind() == OpKind::Immediate32to64
                            && w.immediate32to64() == -1
                    })
        });
        if takes_one_off {
            found.push(start);
        }
    }
    one_of("AnyEntity's drop", &found)
}

/// `FieldState::text`, the entity map's lookup, the `App`'s map and the
/// field's `Entity<RichTextState>`. The lookup's generation is the dword
/// it loads from `field + rich + 4`. A neighbour that loads the same name
/// returns a 32-byte handle from a callee: `text` writes the 24-byte
/// `SharedString` into `out` itself, at `out + 0x10` and not at `out +
/// 0x18`.
fn text(image: &Image<'_>) -> Result<(u64, u64, u32, u32)> {
    let mut found = Vec::new();
    for start in users(image, RICH_TEXT_STATE) {
        let Some(f) = image.flow(start) else {
            continue;
        };
        let (Some(out), Some(field)) = (f.entry_arg(0), f.entry_arg(1)) else {
            continue;
        };
        let Some(get) = f.calls.first() else {
            continue;
        };
        let Some(entities) = from_arg(&f, get.arg(0), 2) else {
            continue;
        };
        let dword = |l: &crate::flow::Load| l.base == field && l.width == 4;
        let Some(rich) = f
            .load(get.arg(2))
            .filter(|l| dword(l))
            .map(|l| l.disp - 4)
            .filter(|&rich| f.loads.iter().any(|l| dword(l) && l.disp == rich))
        else {
            continue;
        };
        let returns_out = f.returns.iter().any(|&(_, v)| v == out);
        let stores = |disp: i64| f.stores.iter().any(|s| s.base == out && s.disp == disp);
        if let (true, true, false, Some(get)) =
            (returns_out, stores(0x10), stores(0x18), get.target)
        {
            found.push((start, get, u32::try_from(entities)?, u32::try_from(rich)?));
        }
    }
    one_of("FieldState::text", &found)
}

/// `TextInput`'s conversion and its size: a small function that loads
/// `TextInput`'s name and copies the element.
fn input_into_any(image: &Image<'_>) -> Result<(u64, usize)> {
    let mut found = Vec::new();
    let name = image
        .first_of(TEXT_INPUT)
        .context("no TextInput type name")?;
    for start in users(image, name) {
        if image.function(start).is_none_or(|(s, e)| e - s >= 0x100) {
            continue;
        }
        let Some(f) = image.flow(start) else {
            continue;
        };
        let mut sizes: Vec<u64> = f
            .calls
            .iter()
            .filter_map(|c| c.arg(2).imm())
            .filter(|&n| (0x100..0x10000).contains(&n))
            .collect();
        sizes.sort_unstable();
        sizes.dedup();
        if let [size] = sizes[..] {
            found.push((start, usize::try_from(size)?));
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("AnyElement::new::<TextInput>", &found)
}

/// `TextInput::new`: of the functions whose first call is `clone(out +
/// at, entity)`, the one whose stores into `out` end at `size`.
fn input_new(image: &Image<'_>, clone: u64, size: usize) -> Result<u64> {
    // Only a function's first call can qualify, so each function is read
    // once, for whichever of its calls is first.
    let mut sites: std::collections::BTreeMap<u64, Vec<u64>> = std::collections::BTreeMap::new();
    for (site, _) in image.calls_into(&[clone]) {
        if let Some((start, _)) = image.function(site) {
            sites.entry(start).or_default().push(site);
        }
    }
    let mut found = Vec::new();
    for (start, sites) in sites {
        let Some(f) = image.flow(start) else {
            continue;
        };
        let Some(first) = f.calls.first().filter(|c| sites.contains(&c.at)) else {
            continue;
        };
        let (Some(at), Some(0)) = (from_arg(&f, first.arg(0), 0), from_arg(&f, first.arg(1), 1))
        else {
            continue;
        };
        let extent = f
            .stores
            .iter()
            .filter_map(|s| Some(from_arg(&f, s.base, 0)? + s.disp + i64::from(s.width)))
            .max()
            .unwrap_or(0);
        let (Ok(at), Ok(extent)) = (usize::try_from(at), usize::try_from(extent)) else {
            continue;
        };
        if at + ENTITY <= size && extent <= size && size - extent < 8 {
            found.push(start);
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("TextInput::new", &found)
}

/// `FieldState::set_value` and the pending value it clears: of the callers
/// of `text`, the one that calls `text` first, sets one
/// `Option<SharedString>` to `None` (a byte store of 0xff) and leases the
/// `RichTextState` by its name's length. It takes a `SharedString`.
/// Build 2208 also has a copy that takes a `&str` and makes the
/// `SharedString` first; build 2498 has none.
fn set_value(image: &Image<'_>, text: u64) -> Result<(u64, u32)> {
    let name_len = RICH_TEXT_STATE.len() as u64;
    let mut found = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (site, _) in image.calls_into(&[text]) {
        let Some((start, _)) = image.function(site) else {
            continue;
        };
        if !seen.insert(start) {
            continue;
        }
        let Some(f) = image.flow(start) else {
            continue;
        };
        if f.calls.len() < 4 || targets(&f).next() != Some(text) {
            continue;
        }
        let mut cleared: Vec<i64> = f
            .stores
            .iter()
            .filter(|s| s.value == Value::Imm(0xff) && s.width == 1 && s.disp != 0)
            .map(|s| s.disp)
            .collect();
        cleared.sort_unstable();
        cleared.dedup();
        let leases = f
            .calls
            .iter()
            .any(|c| c.args.contains(&Value::Imm(name_len)));
        if let ([pending], true) = (&cleared[..], leases) {
            found.push((start, u32::try_from(*pending)?));
        }
    }
    one_of("FieldState::set_value", &found)
}

/// The `Option<SharedString>`s `FieldState::new`'s inner function sets to
/// `None` in `out`, a byte store of 0xff each.
fn cleared_slots(image: &Image<'_>, inner: u64) -> Result<Vec<u32>> {
    let f = image.flow(inner).context("FieldState::new unreadable")?;
    let mut slots: Vec<u32> = f
        .stores
        .iter()
        .filter(|s| s.value == Value::Imm(0xff) && s.width == 1)
        .filter_map(|s| from_arg(&f, s.base, 0).map(|o| o + s.disp))
        .filter_map(|d| u32::try_from(d).ok())
        .collect();
    slots.sort_unstable();
    slots.dedup();
    Ok(slots)
}

/// `Window::focus` and `Window.focus`. It is the one function that stores
/// a `FocusId`'s two halves into the window and counts the change in the
/// word after them:
///
/// ```text
/// mov [w + focus], r32
/// mov [w + focus + 4], r32
/// inc qword [w + focus + 8]
/// ```
///
/// It compares a byte of the window, its first argument, with 1
/// (`focus_enabled`) and reads the handle's id, the two dwords its second
/// argument points to.
fn window_focus(image: &Image<'_>) -> Result<(u64, u32)> {
    let mut found = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        // `inc qword [r + disp32]`: REX.W, `ff /0`, mod 10, no SIB.
        let incs = [[0x48, 0xff], [0x49, 0xff]]
            .into_iter()
            .flat_map(|op| memchr::memmem::find_iter(code, &op).collect::<Vec<_>>());
        for at in incs {
            if !(32..code.len().saturating_sub(7)).contains(&at)
                || code[at + 2] & 0xf8 != 0x80
                || code[at + 2] & 7 == 4
            {
                continue;
            }
            let count = u32::from_le_bytes(code[at + 3..at + 7].try_into().unwrap());
            if !(0x100..0x10000).contains(&count) {
                continue;
            }
            let before = &code[at - 32..at];
            let has = |d: u32| before.windows(4).any(|w| w == d.to_le_bytes());
            if !has(count - 8) || !has(count - 4) {
                continue;
            }
            let Some((f, _)) = image.function(start + at as u64) else {
                continue;
            };
            let Some(flow) = image.flow(f) else {
                continue;
            };
            let (Some(window), Some(handle)) = (flow.entry_arg(0), flow.entry_arg(1)) else {
                continue;
            };
            let stores = |d: u32| {
                flow.stores
                    .iter()
                    .any(|s| s.base == window && s.disp == i64::from(d) && s.width == 4)
            };
            let enabled = flow
                .cmps
                .iter()
                .any(|c| c.imm == 1 && flow.load(c.value).is_some_and(|l| l.base == window));
            let reads = |d: i64| {
                flow.loads
                    .iter()
                    .any(|l| l.base == handle && l.disp == d && l.width == 4)
            };
            if stores(count - 8) && stores(count - 4) && enabled && reads(0) && reads(4) {
                found.push((f, count - 8));
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("Window::focus", &found)
}

/// The panic locations whose file ends in `rich_text/state.rs`, with
/// either separator.
fn state_locations(image: &Image<'_>) -> Vec<u64> {
    const DIR: &[u8] = b"rich_text";
    const FILE: &[u8] = b"state.rs";
    let ends: Vec<u64> = image
        .find(FILE)
        .into_iter()
        .filter(|&at| {
            let before = DIR.len() as u64 + 1;
            image
                .read(at - before, before as usize)
                .is_some_and(|b| b.starts_with(DIR) && matches!(b[DIR.len()], b'/' | b'\\'))
        })
        .map(|at| at + FILE.len() as u64)
        .collect();
    image.locations_ending(&ends)
}

/// `FocusHandle::is_focused(&self, window)`: a small function that reads
/// the handle's id, the two dwords its first argument points to, compares
/// it with both halves of `Window.focus` and returns a `sete`.
fn is_focused(image: &Image<'_>, focus_at: u32) -> Result<u64> {
    let needle = focus_at.to_le_bytes();
    let this = image.arg_register(0).context("no argument registers")?;
    let mut found = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        let finder = memchr::memmem::Finder::new(&needle);
        let mut at = 0;
        while let Some(p) = finder.find(&code[at..]) {
            let site = start + (at + p) as u64;
            at += p + 1;
            let Some((f, e)) = image.function(site) else {
                continue;
            };
            if e - f > 0x80 || found.contains(&f) {
                continue;
            }
            let Some((_, insns)) = function_code(image, f) else {
                continue;
            };
            let dword = |base: Option<Register>, d: u64| {
                insns.iter().any(|i| {
                    (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory)
                        && base.is_none_or(|b| i.memory_base() == b)
                        && i.memory_index() == Register::None
                        && i.memory_displacement64() == d
                        && i.memory_size() == MemorySize::UInt32
                })
            };
            let sete = insns.iter().any(|i| i.mnemonic() == Mnemonic::Sete);
            if sete
                && dword(Some(this), 0)
                && dword(Some(this), 4)
                && dword(None, u64::from(focus_at))
                && dword(None, u64::from(focus_at) + 4)
            {
                found.push(f);
            }
        }
    }
    one_of("FocusHandle::is_focused", &found)
}

/// `RichTextState`'s `FocusHandle`, the method that checks it and which of
/// its arguments is the state: the one call of `FocusHandle::is_focused`
/// in the code that loads `rich_text/state.rs`'s panic locations, whose
/// handle is an argument of the function the call is in plus the
/// handle's offset.
fn state_focus(image: &Image<'_>, focus_at: u32) -> Result<(u32, u64, u32)> {
    let is_focused = is_focused(image, focus_at)?;
    let mut users: Vec<u64> = image
        .leas_into(&state_locations(image))
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    users.sort_unstable();
    users.dedup();
    let mut found = Vec::new();
    for (site, _) in image.calls_into(&[is_focused]) {
        let Some((f, _)) = image.function(site) else {
            continue;
        };
        if users.binary_search(&f).is_err() {
            continue;
        }
        let Some(flow) = image.flow(f) else {
            continue;
        };
        let Some(Value::Entry(r, at)) = flow.calls.iter().find(|c| c.at == site).map(|c| c.arg(0))
        else {
            continue;
        };
        let (Some(arg), Ok(at)) = (
            flow.abi.args().iter().position(|&a| a == r),
            u32::try_from(at),
        ) else {
            continue;
        };
        if at > 0 {
            found.push((at, f, u32::try_from(arg)?));
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("RichTextState's FocusHandle", &found)
}

/// Find the text field's functions in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Field> {
    let (thunk, multiline, inner) = field_state_new(image)?;
    let (cx_new, clone) = cx_new_copy(image, thunk)?;
    let (cx_new_multiline, clone_multiline) = cx_new_copy(image, multiline)?;
    if clone_multiline != clone {
        bail!("the two cx.new copies call different clones");
    }
    let entity_drop = entity_drop(image)?;
    let (text, entity_get, entities_at, rich_at) = text(image)?;
    let (input_into_any, input_size) = input_into_any(image)?;
    let input_new = input_new(image, clone, input_size)?;
    let (set_value, pending) = set_value(image, text)?;
    let slots = cleared_slots(image, inner)?;
    let placeholders: Vec<u32> = slots.iter().copied().filter(|&s| s != pending).collect();
    let placeholders = match placeholders[..] {
        [first, second] => Some([first, second]),
        [] => None,
        _ => bail!("FieldState::new clears {slots:#x?}, and set_value {pending:#x}"),
    };
    let (window_focus, focus_at) = window_focus(image)?;
    let (state_focus, state_check, state_arg) = state_focus(image, focus_at)?;
    Ok(Field {
        cx_new,
        cx_new_multiline,
        entity_drop,
        entity_get,
        entities_at,
        text,
        rich_at,
        input_new,
        input_into_any,
        input_size,
        set_value,
        placeholders,
        window_focus,
        focus_at,
        state_focus,
        state_check,
        state_arg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the client on disk, when it is there.
    #[test]
    fn resolves_a_build_on_disk() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let f = resolve(&image).unwrap();
        eprintln!("{f:#x?}");
        let rva = |va: u64| va - image.base();
        assert_eq!(rva(f.cx_new), 0x1905030);
        assert_eq!(rva(f.cx_new_multiline), 0x19066b0);
        assert_eq!(rva(f.entity_drop), 0x878cdd0);
        assert_eq!(rva(f.entity_get), 0x876ffb0);
        assert_eq!(f.entities_at, 0x28);
        assert_eq!(rva(f.text), 0x9007610);
        assert_eq!(f.rich_at, 0);
        assert_eq!(rva(f.input_new), 0x88c1850);
        assert_eq!(rva(f.input_into_any), 0x88febd0);
        assert_eq!(f.input_size, 0x2d8);
        assert_eq!(rva(f.set_value), 0x8fa9ee0);
        assert_eq!(f.placeholders, Some([0x30, 0x60]));
        assert_eq!(rva(f.window_focus), 0x8b2ce30);
        assert_eq!(f.focus_at, 0x3888);
        assert_eq!(f.state_focus, 0x208);
        assert_eq!(rva(f.state_check), 0x62fc5b0);
        assert_eq!(f.state_arg, 0);
    }
}
