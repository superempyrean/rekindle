//! The client's own text field: `mana`'s `FieldState` entity and the hosted
//! `TextInput` element drawn from it.
//!
//! A `FieldState` holds the field's text and its focus handle. The client's
//! `TextInput` draws one, and gives it the keyboard, the caret, selection,
//! the clipboard and IME composition. What rekindle needs is found here:
//!
//! - `FieldState::new(out, window, cx)` is a thunk,
//!   `mov r9, r8; mov r8, rdx; mov rsi, rcx; xor edx, edx; call inner`,
//!   and `new_multiline` the same one with `mov dl, 1`. Both call the same
//!   inner function.
//! - `cx.new(|cx| FieldState::new_multiline(window, cx))` has copies of the
//!   same shape, with the multi-line thunk as the fifth call.
//! - `cx.new(|cx| FieldState::new(window, cx))` is generic over its
//!   closure, and the client keeps many copies of it. Each one bumps the
//!   `App`'s pending updates (`inc qword [rdx + disp32]`), keeps `window`
//!   and makes ten calls, the fifth of them the thunk. The second call is
//!   `Entity::clone`.
//! - `AnyEntity`'s drop is the function that loads `Detected over-release
//!   of a entity.` and takes one off the count with `lock xadd`.
//! - `FieldState::text(out, field, app)` loads `RichTextState`'s type
//!   name, keeps `out` in `rsi`, reads the field's `Entity<RichTextState>`
//!   with `mov r32, [rdx + rich]; mov r8d, [rdx + rich + 4]` and its
//!   entity with `lea rcx, [r8 + entities]`, where `entities` is the
//!   `App`'s `EntityMap`, and writes a 24-byte `SharedString` into `out`.
//!   Its first call is the map's lookup, `(map, index, generation) ->
//!   data`.
//! - `TextInput`'s conversion to an `AnyElement` loads its type name and
//!   copies the element, `mov r8d, size`. `TextInput::new(out, entity)`
//!   opens with `add rcx, at; call Entity::clone`, and the last of its
//!   stores ends at that size.

use anyhow::{Context, Result, bail};
use iced_x86::{
    Code, Decoder, DecoderOptions, Instruction, MemorySize, Mnemonic, OpKind, Register,
};
use serde::Serialize;

use crate::image::{Image, one_of};

const OVER_RELEASE: &[u8] = b"Detected over-release of a entity.";
const RICH_TEXT_STATE: &[u8] = b"mana_gpui::components::rich_text::state::RichTextState";
const TEXT_INPUT: &[u8] = b"mana_html::hosted::text_input::TextInput";
/// `mov r9, r8; mov r8, rdx; mov rsi, rcx`, then `xor edx, edx` or
/// `mov dl, 1`, then the call.
const THUNK: &[u8] = &[0x4d, 0x89, 0xc1, 0x49, 0x89, 0xd0, 0x48, 0x89, 0xce];
const SINGLE: &[u8] = &[0x31, 0xd2, 0xe8];
const MULTILINE: &[u8] = &[0xb2, 0x01, 0xe8];
/// The size of an `Entity`: its id, then the entity map's `Weak` and the
/// type.
pub const ENTITY: usize = 0x20;
/// The longest `cx.new` copy taken.
const CX_NEW_MAX: u64 = 0x300;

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

fn direct_calls(insns: &[Instruction]) -> Vec<u64> {
    insns
        .iter()
        .filter(|i| i.mnemonic() == Mnemonic::Call && i.op0_kind() == OpKind::NearBranch64)
        .map(Instruction::near_branch_target)
        .collect()
}

/// The `call rel32` target at `at`.
fn call_target(image: &Image<'_>, at: u64) -> Option<u64> {
    let rel = image.dword(at)? as i32;
    Some((at + 4).wrapping_add_signed(i64::from(rel)))
}

/// `FieldState::new` and `new_multiline`: the two thunks that call one
/// inner function, and that function.
fn field_state_new(image: &Image<'_>) -> Result<(u64, u64, u64)> {
    let mut single = Vec::new();
    let mut multi = Vec::new();
    for at in image.find(THUNK) {
        let tail = at + THUNK.len() as u64;
        let Some(next) = image.read(tail, 3) else {
            continue;
        };
        let Some(inner) = call_target(image, tail + 3) else {
            continue;
        };
        // The thunk starts with `push rsi; sub rsp, 0x20`, five bytes before.
        let start = at - 5;
        if next == SINGLE {
            single.push((start, inner));
        } else if next == MULTILINE {
            multi.push((start, inner));
        }
    }
    let found: Vec<(u64, u64, u64)> = single
        .iter()
        .flat_map(|&(s, inner)| {
            multi
                .iter()
                .filter(move |m| m.1 == inner)
                .map(move |&(m, _)| (s, m, inner))
        })
        .collect();
    one_of("FieldState::new", &found)
}

/// The `cx.new` copies that make `FieldState::new` their fifth call, and
/// the `Entity::clone` they call second.
fn cx_new_copy(image: &Image<'_>, thunk: u64) -> Result<(u64, u64)> {
    let mut found = Vec::new();
    for (site, _) in image.calls_into(&[thunk]) {
        let Some((start, _)) = image.function(site) else {
            continue;
        };
        let Some((end, insns)) = function_code(image, start) else {
            continue;
        };
        if end - start > CX_NEW_MAX {
            continue;
        }
        let head = &insns[..insns.len().min(16)];
        let bumps = head.iter().any(|i| {
            i.mnemonic() == Mnemonic::Inc
                && i.op0_kind() == OpKind::Memory
                && i.memory_base() == Register::RDX
        });
        let keeps_window = head.iter().any(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Register
                && i.op1_kind() == OpKind::Register
                && i.op1_register() == Register::R8
        });
        let calls = direct_calls(&insns);
        if bumps && keeps_window && calls.len() == 10 && calls[4] == thunk {
            found.push((start, calls[1]));
        }
    }
    found.sort_unstable();
    let clones: std::collections::BTreeSet<u64> = found.iter().map(|f| f.1).collect();
    if clones.len() > 1 {
        bail!("the cx.new copies call different clones: {clones:#x?}");
    }
    found.first().copied().context("no cx.new(FieldState::new)")
}

/// `AnyEntity`'s drop.
fn entity_drop(image: &Image<'_>) -> Result<u64> {
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&image.find(OVER_RELEASE)) {
        let Some((start, _)) = image.function(lea) else {
            continue;
        };
        let Some((_, insns)) = function_code(image, start) else {
            continue;
        };
        let takes_one_off = insns.windows(2).any(|w| {
            w[0].mnemonic() == Mnemonic::Mov
                && w[0].op1_kind() == OpKind::Immediate32to64
                && w[0].immediate32to64() == -1
                && w[1].mnemonic() == Mnemonic::Xadd
                && w[1].has_lock_prefix()
                && w[1].op1_register() == w[0].op0_register()
        });
        if takes_one_off {
            found.push(start);
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("AnyEntity's drop", &found)
}

/// `FieldState::text`, the entity map's lookup, the `App`'s map and the
/// field's `Entity<RichTextState>`.
fn text(image: &Image<'_>) -> Result<(u64, u64, u32, u32)> {
    let names: Vec<u64> = image.find(RICH_TEXT_STATE);
    let mut found = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (lea, _) in image.leas_into(&names) {
        let Some((start, end)) = image.function(lea) else {
            continue;
        };
        if end - start > 0x200 || !seen.insert(start) {
            continue;
        }
        let Some((_, insns)) = function_code(image, start) else {
            continue;
        };
        let head = &insns[..insns.len().min(16)];
        let keeps_out = head.iter().any(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_register() == Register::RSI
                && i.op1_kind() == OpKind::Register
                && i.op1_register() == Register::RCX
        });
        let entities = head.iter().find_map(|i| {
            (i.mnemonic() == Mnemonic::Lea
                && i.op0_register() == Register::RCX
                && i.memory_base() == Register::R8
                && i.memory_index() == Register::None)
                .then(|| u32::try_from(i.memory_displacement64()).ok())
                .flatten()
        });
        // The entity's index and generation, `[rdx + rich]` and the dword
        // after it.
        let reads = |d: u64| {
            head.iter().any(|i| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op1_kind() == OpKind::Memory
                    && i.memory_base() == Register::RDX
                    && i.memory_index() == Register::None
                    && i.memory_size() == MemorySize::UInt32
                    && i.memory_displacement64() == d
            })
        };
        let mut rich: Vec<u32> = head
            .iter()
            .filter(|i| i.op1_kind() == OpKind::Memory && i.memory_base() == Register::RDX)
            .map(Instruction::memory_displacement64)
            .filter(|&d| reads(d) && reads(d + 4))
            .filter_map(|d| u32::try_from(d).ok())
            .collect();
        rich.sort_unstable();
        rich.dedup();
        let returns_out = insns.windows(2).any(|w| {
            w[0].mnemonic() == Mnemonic::Mov
                && w[0].op0_register() == Register::RAX
                && w[0].op1_kind() == OpKind::Register
                && w[0].op1_register() == Register::RSI
        });
        // It writes the 24-byte `SharedString` into `out` itself: a store
        // at `[rsi + 0x10]`, none at `[rsi + 0x18]`. A neighbour with the
        // same head returns a 32-byte handle from a callee.
        let stores = |disp: u64| {
            insns.iter().any(|i| {
                i.op0_kind() == OpKind::Memory
                    && i.memory_base() == Register::RSI
                    && i.memory_displacement64() == disp
            })
        };
        let returns_out = returns_out && stores(0x10) && !stores(0x18);
        if let (true, Some(entities), [rich], true) = (keeps_out, entities, &rich[..], returns_out)
            && let Some(&get) = direct_calls(&insns).first()
        {
            found.push((start, get, entities, *rich));
        }
    }
    one_of("FieldState::text", &found)
}

/// `TextInput`'s conversion and its size.
fn input_into_any(image: &Image<'_>) -> Result<(u64, usize)> {
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&image.find(TEXT_INPUT)) {
        let Some((start, end)) = image.function(lea) else {
            continue;
        };
        if end - start >= 0x100 {
            continue;
        }
        let Some((_, insns)) = function_code(image, start) else {
            continue;
        };
        let sizes: Vec<usize> = insns
            .iter()
            .filter(|i| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Register
                    && i.op0_register() == Register::R8D
                    && i.op1_kind() == OpKind::Immediate32
            })
            .map(|i| i.immediate32() as usize)
            .collect();
        if let [size] = sizes[..] {
            found.push((start, size));
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("AnyElement::new::<TextInput>", &found)
}

/// `TextInput::new`: of the functions that open with `add rcx, at; call
/// clone`, the one whose stores end at `size`.
fn input_new(image: &Image<'_>, clone: u64, size: usize) -> Result<u64> {
    let mut found = Vec::new();
    for (site, _) in image.calls_into(&[clone]) {
        let Some((start, _)) = image.function(site) else {
            continue;
        };
        if site - start > 0x10 {
            continue;
        }
        let Some((_, insns)) = function_code(image, start) else {
            continue;
        };
        let Some(k) = insns.iter().position(|i| i.ip() == site) else {
            continue;
        };
        let Some(add) = k.checked_sub(1).map(|p| &insns[p]) else {
            continue;
        };
        if add.mnemonic() != Mnemonic::Add || add.op0_register() != Register::RCX {
            continue;
        }
        let entity = add.immediate32to64() as usize;
        let extent = insns
            .iter()
            .filter(|i| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Memory
                    && i.memory_base() == Register::RSI
            })
            .map(|i| i.memory_displacement64() as usize + i.memory_size().size())
            .max()
            .unwrap_or(0);
        if entity + ENTITY <= size && extent <= size && size - extent < 8 {
            found.push(start);
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of("TextInput::new", &found)
}

/// `FieldState::set_value` and the pending value it clears: of the callers
/// of `text`, the one that calls `text` first, sets one
/// `Option<SharedString>` to `None` (`mov byte [r + d], 0xff`) and leases
/// the `RichTextState` by its name's length. It takes a `SharedString`.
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
        let Some((_, insns)) = function_code(image, start) else {
            continue;
        };
        let calls = direct_calls(&insns);
        if calls.len() < 4 || calls[0] != text {
            continue;
        }
        let cleared: Vec<u32> = insns
            .iter()
            .filter(|i| {
                i.code() == Code::Mov_rm8_imm8
                    && i.op0_kind() == OpKind::Memory
                    && i.immediate8() == 0xff
                    && i.memory_index() == Register::None
                    && i.memory_displacement64() != 0
            })
            .filter_map(|i| u32::try_from(i.memory_displacement64()).ok())
            .collect();
        let leases = insns.iter().any(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Register
                && i.op0_register() == Register::R9D
                && i.op1_kind() == OpKind::Immediate32
                && u64::from(i.immediate32()) == name_len
        });
        if let ([pending], true) = (&cleared[..], leases) {
            found.push((start, *pending));
        }
    }
    one_of("FieldState::set_value", &found)
}

/// The `Option<SharedString>`s `FieldState::new`'s inner function sets to
/// `None` (`mov byte [out + d], 0xff`), `out` being the register it keeps
/// its first argument in.
fn cleared_slots(image: &Image<'_>, inner: u64) -> Result<Vec<u32>> {
    let (_, insns) = function_code(image, inner).context("FieldState::new unreadable")?;
    let out = insns
        .iter()
        .take(24)
        .find(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Register
                && i.op1_kind() == OpKind::Register
                && i.op1_register() == Register::RCX
        })
        .map(Instruction::op0_register)
        .context("FieldState::new doesn't keep its first argument")?;
    let mut slots: Vec<u32> = insns
        .iter()
        .filter(|i| {
            i.code() == Code::Mov_rm8_imm8
                && i.immediate8() == 0xff
                && i.memory_base() == out
                && i.memory_index() == Register::None
        })
        .filter_map(|i| u32::try_from(i.memory_displacement64()).ok())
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
/// It opens by testing a byte of the window against 1 (`focus_enabled`)
/// and reading the handle's id, `[rdx]` and `[rdx + 4]`.
fn window_focus(image: &Image<'_>) -> Result<(u64, u32)> {
    let mut found = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        for at in 16..code.len().saturating_sub(7) {
            // `inc qword [r + disp32]`: REX.W, `ff /0`, mod 10, no SIB.
            if !matches!(code[at], 0x48 | 0x49)
                || code[at + 1] != 0xff
                || code[at + 2] & 0xf8 != 0x80
                || code[at + 2] & 7 == 4
            {
                continue;
            }
            let count = u32::from_le_bytes(code[at + 3..at + 7].try_into().unwrap());
            if !(0x100..0x10000).contains(&count) {
                continue;
            }
            let before = &code[at - 16..at];
            let has = |d: u32| before.windows(4).any(|w| w == d.to_le_bytes());
            if !has(count - 8) || !has(count - 4) {
                continue;
            }
            let site = start + at as u64;
            let Some((f, _)) = image.function(site) else {
                continue;
            };
            let Some((_, insns)) = function_code(image, f) else {
                continue;
            };
            let Some(k) = insns.iter().position(|i| i.ip() == site) else {
                continue;
            };
            let store = |i: &Instruction, d: u32| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Memory
                    && i.memory_size() == MemorySize::UInt32
                    && i.memory_displacement64() == u64::from(d)
            };
            if k < 2 || !store(&insns[k - 2], count - 8) || !store(&insns[k - 1], count - 4) {
                continue;
            }
            let head = &insns[..insns.len().min(16)];
            let enabled = head.iter().any(|i| {
                i.mnemonic() == Mnemonic::Cmp
                    && i.op0_kind() == OpKind::Memory
                    && i.memory_base() == Register::RCX
                    && i.op1_kind() == OpKind::Immediate8
                    && i.immediate8() == 1
            });
            let reads = |d: u64| {
                head.iter().any(|i| {
                    i.op1_kind() == OpKind::Memory
                        && i.memory_base() == Register::RDX
                        && i.memory_index() == Register::None
                        && i.memory_displacement64() == d
                })
            };
            if enabled && reads(0) && reads(4) {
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

/// `FocusHandle::is_focused(&self, window)`: a small function that reads
/// the handle's id, `[rcx]` and `[rcx + 4]`, compares it with both halves
/// of `Window.focus` and returns a `sete`.
fn is_focused(image: &Image<'_>, focus_at: u32) -> Result<u64> {
    let needle = focus_at.to_le_bytes();
    let mut found = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        let mut at = 0;
        while let Some(p) = code[at..].windows(4).position(|w| w == needle) {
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
                && dword(Some(Register::RCX), 0)
                && dword(Some(Register::RCX), 4)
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
/// in the code that loads `rich_text/state.rs`'s panic locations, and the
/// function that call is in. The handle's `rcx` is `add rcx, at` on the
/// method's first argument, or `lea rcx, [r + at]` where `r` keeps an
/// argument (build 2498: `mov r15, rdx`).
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
        let Some((_, insns)) = function_code(image, f) else {
            continue;
        };
        let Some(k) = insns.iter().position(|i| i.ip() == site) else {
            continue;
        };
        // The last of the few instructions before the call that sets `rcx`.
        let Some(set) = insns[k.saturating_sub(3)..k]
            .iter()
            .rev()
            .find(|i| i.op0_kind() == OpKind::Register && i.op0_register() == Register::RCX)
        else {
            continue;
        };
        if set.mnemonic() == Mnemonic::Add
            && matches!(
                set.op1_kind(),
                OpKind::Immediate32to64 | OpKind::Immediate8to64
            )
        {
            found.push((
                u32::try_from(set.immediate32to64()).context("a negative offset")?,
                f,
                0,
            ));
        } else if set.mnemonic() == Mnemonic::Lea
            && !matches!(
                set.memory_base(),
                Register::RIP | Register::RSP | Register::RBP | Register::None
            )
            && set.memory_index() == Register::None
        {
            const ARGS: [Register; 4] = [Register::RCX, Register::RDX, Register::R8, Register::R9];
            let kept = insns.iter().take(24).find_map(|i| {
                (i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Register
                    && i.op0_register() == set.memory_base()
                    && i.op1_kind() == OpKind::Register)
                    .then(|| ARGS.iter().position(|&a| a == i.op1_register()))
                    .flatten()
            });
            if let Some(arg) = kept {
                found.push((
                    u32::try_from(set.memory_displacement64()).context("a large offset")?,
                    f,
                    u32::try_from(arg)?,
                ));
            }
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
