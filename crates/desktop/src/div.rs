//! The client's own `div()` constructor and its style accessor, found by
//! shape.
//!
//! `div()` is the function every UI component calls to open a `Div`:
//! it allocates the boxed `Interactivity` (`0x4E8`), initializes it through
//! a helper that allocates the `StyleRefinement` (`0x280`) and stores it at
//! `Interactivity + N`, then copies the `Interactivity` into its sret:
//!
//! ```text
//! [sret + 0]    = 0                  ; `Div` tag
//! [sret + 8]    = boxed Interactivity
//! [sret + 0x10] = 0                  ; prepaint listener
//! [sret + 0x20] = 0                  ; image cache
//! [sret + 0x30] = 0                  ; prepaint order
//! [sret + 0x80] = 0                  ; first child slot
//! ```
//!
//! The initializer's store of the `StyleRefinement` box gives `N`, the
//! pointer's offset. The accessor is the unique function that loads
//! `[[Div + 8] + N]` into `rax` and returns, which is what the client's own
//! components call before they refine a style.

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

use crate::flow::{Reg, Value};
use crate::image::Image;

/// The boxed `Interactivity`'s size and the `StyleRefinement`'s, as each
/// allocation passes them.
const INTERACTIVITY_ALLOC: u64 = 0x4E8;
const STYLE_ALLOC: u64 = 0x280;

/// The recovered `div()`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Div {
    pub new: u64,
    /// The function `div()` calls to initialize the `Interactivity`.
    pub initialize: u64,
    /// The client's `Div` size.
    pub size: usize,
    /// The boxed `Interactivity` pointer inside the `Div`.
    pub interactivity: usize,
    /// The `Drawable<Div>` element offset.
    pub drawable_element: usize,
    /// The `Interactivity`'s `StyleRefinement` pointer offset.
    pub style_at: usize,
    /// The accessor the client's own components call for a `Div`'s style.
    pub style_fn: u64,
    /// `Div::into_any_element`: the arena conversion that copies the `Div`
    /// into a `Drawable<Div>` and returns an owned `AnyElement`.
    pub into_any: u64,
    /// `Drawable<Div>::paint`: the vtable's `+0x30` entry
    /// (`ElementObject::paint`; `+0x38` is `layout_as_root`).
    pub paint: u64,
    /// The children `SmallVec` and its element.
    pub children: Children,
}

/// `Div`'s children: a `SmallVec<[AnyElement; 2]>`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Children {
    /// The `SmallVec`'s offset in the `Div`.
    pub at: usize,
    /// The `AnyElement` stride (the client's is four words).
    pub element: usize,
    /// Inline capacity; while the vector is inline the capacity word is
    /// also its length.
    pub inline: usize,
    /// The capacity/length word's offset in the `Div`.
    pub capacity_at: usize,
}

pub const SIZE: usize = 0x88;
pub const INTERACTIVITY: usize = 8;
pub const DRAWABLE_ELEMENT: usize = 0x80;
pub const STYLE_SIZE: usize = 640;

/// A small immediate operand, whatever width iced chose.
fn small_immediate(insn: &Instruction) -> Option<i64> {
    match insn.op1_kind() {
        OpKind::Immediate8 => Some(i64::from(insn.immediate8())),
        OpKind::Immediate8to32 => Some(i64::from(insn.immediate8to32())),
        OpKind::Immediate8to64 => Some(insn.immediate8to64()),
        OpKind::Immediate32 => Some(i64::from(insn.immediate32())),
        OpKind::Immediate32to64 => Some(insn.immediate32to64()),
        _ => None,
    }
}

fn decode(image: &Image<'_>, start: u64, end: u64) -> Result<Vec<Instruction>> {
    let len = usize::try_from(end - start)?;
    let code = image.read(start, len).context("function is unmapped")?;
    let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    let mut out = Vec::new();
    while decoder.can_decode() {
        let mut insn = Instruction::default();
        decoder.decode_out(&mut insn);
        out.push(insn);
    }
    Ok(out)
}

/// `mov r32, imm32` for `reg`.
fn mov_imm32(reg: Reg, imm: u32) -> Vec<u8> {
    let mut out = if reg.0 >= 8 {
        vec![0x41, 0xB8 + (reg.0 - 8)]
    } else {
        vec![0xB8 + reg.0]
    };
    out.extend_from_slice(&imm.to_le_bytes());
    out
}

/// Whether `call` allocates `size` bytes aligned to 8: `__rust_alloc`'s
/// arguments.
fn allocates(call: &crate::flow::Call, size: u64) -> bool {
    call.args[0] == Value::Imm(size) && call.args[1] == Value::Imm(8)
}

/// The functions shaped like `div()`: they allocate the boxed
/// `Interactivity`, store it at `[sret + 8]` and clear the first child
/// slot at `[sret + 0x80]`.
fn constructors(image: &Image<'_>) -> Vec<u64> {
    let imm = u32::try_from(INTERACTIVITY_ALLOC)
        .unwrap_or(0)
        .to_le_bytes();
    let mut functions: Vec<u64> = image
        .find(&imm)
        .into_iter()
        .filter(|&at| image.is_code(at))
        .filter_map(|at| Some(image.function(at)?.0))
        .collect();
    functions.sort_unstable();
    functions.dedup();
    functions.retain(|&f| {
        let Some(flow) = image.flow(f) else {
            return false;
        };
        let Some(sret) = flow.abi.arg(0) else {
            return false;
        };
        let into_sret = |disp: i64| {
            flow.stores
                .iter()
                .filter(move |st| st.base == Value::Entry(sret, 0) && st.disp == disp)
        };
        flow.calls.iter().any(|c| allocates(c, INTERACTIVITY_ALLOC))
            && into_sret(8).next().is_some()
            && into_sret(0x80).any(|st| st.value == Value::Imm(0))
            && flow.calls.iter().filter_map(|c| c.target).any(|t| {
                image
                    .flow(t)
                    .is_some_and(|f| f.calls.iter().any(|c| allocates(c, STYLE_ALLOC)))
            })
    });
    functions
}

/// Resolve `div()` and validate its stores.
pub fn resolve(image: &Image<'_>) -> Result<Div> {
    let hits = constructors(image);
    let new = match hits.as_slice() {
        [one] => *one,
        [] => bail!("no div() allocates a 0x4E8 Interactivity into its sret"),
        many => bail!("{} div()-shaped functions: {many:x?}", many.len()),
    };
    let (start, end) = image.function_named("div()", new)?;
    let instructions = decode(image, start, end)?;
    let flow = image.flow(new).context("div() can't be read")?;

    // The initializer: the `div()` callee that allocates the 640-byte
    // `StyleRefinement`. Each place it stores the box is checked against
    // the accessor: the right `N` is the one whose `[[self + 8] + N]` load
    // names exactly one function.
    let mut initialize = None;
    for target in flow.calls.iter().filter_map(|c| c.target) {
        let Some(inner) = image.flow(target) else {
            continue;
        };
        let Some(boxed) = inner.calls.iter().position(|c| allocates(c, STYLE_ALLOC)) else {
            continue;
        };
        let boxed = u32::try_from(boxed)?;
        // The box, a reload of the stack slot it was spilled to, or what a
        // call that takes it first returns (`memcpy` returns its
        // destination): build 2208 spills the box around the copy.
        let mut holds_box = vec![Value::Ret(boxed, 0)];
        let slots: Vec<(Value, i64)> = inner
            .stores
            .iter()
            .filter(|st| st.width == 8 && st.value == Value::Ret(boxed, 0))
            .filter(|st| matches!(st.base, Value::Stack(_)))
            .map(|st| (st.base, st.disp))
            .collect();
        for (n, load) in inner.loads.iter().enumerate() {
            if load.width == 8 && slots.contains(&(load.base, load.disp)) {
                holds_box.push(Value::Load(u32::try_from(n)?, 0));
            }
        }
        for (n, c) in inner.calls.iter().enumerate() {
            if c.args.first().is_some_and(|a| holds_box.contains(a)) {
                holds_box.push(Value::Ret(u32::try_from(n)?, 0));
            }
        }
        let mut stores: Vec<i64> = inner
            .stores
            .iter()
            .filter(|st| st.width == 8 && holds_box.contains(&st.value))
            .filter(|st| !matches!(st.base, Value::Stack(_)))
            .map(|st| st.disp)
            .collect();
        stores.sort_unstable();
        stores.dedup();
        for at in stores {
            let Ok(at) = usize::try_from(at) else {
                continue;
            };
            if at == 0 || at % 8 != 0 {
                continue;
            }
            if let Some(style_fn) = accessor(image, at)? {
                initialize = Some((target, at, style_fn));
                break;
            }
        }
        if initialize.is_some() {
            break;
        }
    }
    let (initialize, style_at, style_fn) =
        initialize.context("div() no longer calls a StyleRefinement initializer")?;
    let children = children(image, &instructions)?;
    let vtable = id_vtable(image)?;
    let into_any = into_any_function(image, vtable)?;
    let paint = paint_entry(image, vtable)?;

    Ok(Div {
        new,
        initialize,
        size: SIZE,
        interactivity: INTERACTIVITY,
        drawable_element: DRAWABLE_ELEMENT,
        style_at,
        style_fn,
        into_any,
        paint,
        children,
    })
}

/// The first `Drawable<Div>` vtable whose `request_layout` reads the
/// element's id.
fn id_vtable(image: &Image<'_>) -> Result<u64> {
    crate::symbols::div_vtables(image)?
        .into_iter()
        .find(|&v| pushes_id(image, v))
        .context("no Drawable<Div> vtable whose request_layout reads an element id")
}

/// Whether the `request_layout` of the `Drawable` with `vtable` (its
/// `+0x20` entry, through a `jmp` thunk) reads the element's id: it tests an
/// `Option<ElementId>` for `None` with `cmp byte [..], 0xff`. Build 2208's
/// `Div` and `Stateful<Div>` share one that does. On build 2498 the plain
/// `Div`'s passes no id, so a `Div` built through it never reaches the
/// window's id stack, and only `Stateful<Div>`'s vtable reads one.
fn pushes_id(image: &Image<'_>, vtable: u64) -> bool {
    let Some(mut entry) = image.qword(vtable + 0x20) else {
        return false;
    };
    if let Ok(thunk) = decode(image, entry, entry + 6)
        && let Some(jmp) = thunk.first()
        && jmp.mnemonic() == Mnemonic::Jmp
        && (jmp.op0_kind() == OpKind::NearBranch64 || jmp.is_ip_rel_memory_operand())
    {
        if jmp.op0_kind() == OpKind::NearBranch64 {
            entry = jmp.near_branch64();
        } else if let Some(target) = image.got(jmp.ip_rel_memory_address()) {
            // `jmp [rip + slot]` through an ELF's GOT.
            entry = target;
        }
    }
    let Some((start, end)) = image.function(entry) else {
        return false;
    };
    decode(image, start, end).is_ok_and(|code| {
        code.iter().any(|insn| {
            insn.mnemonic() == Mnemonic::Cmp
                && insn.op0_kind() == OpKind::Memory
                && insn.memory_size() == iced_x86::MemorySize::UInt8
                && insn.op1_kind() == OpKind::Immediate8
                && insn.immediate8() == 0xFF
        })
    })
}

/// `Drawable<Div>::paint`: the vtable's `+0x30` entry
/// (`ElementObject::paint`). The `+0x38` entry is `layout_as_root`.
fn paint_entry(image: &Image<'_>, vtable: u64) -> Result<u64> {
    let entry = image
        .qword(vtable + 0x30)
        .context("the Drawable<Div> vtable has no +0x30 paint entry")?;
    if image.section(entry) != Some(".text") {
        bail!("paint entry {entry:#x} is not in .text");
    }
    Ok(entry)
}

/// `Div::into_any_element`: of the functions that reference the plain
/// `Drawable<Div>` vtable and copy a 0x88-byte `Div`, the one no other
/// candidate calls.
fn into_any_function(image: &Image<'_>, vtable: u64) -> Result<u64> {
    // The copy's length, `memcpy`'s third argument.
    let abi = image.abi();
    let copy = mov_imm32(abi.arg(2).context("no third argument register")?, 0x88);
    let mut functions = Vec::new();
    for hit in image.leas_to(vtable, vtable + 1) {
        if let Some((start, _)) = image.function(hit) {
            functions.push(start);
        }
    }
    functions.sort_unstable();
    functions.dedup();
    let mut live = Vec::new();
    for start in functions {
        let (_, end) = image
            .function(start)
            .context("into_any is outside .pdata")?;
        let len = usize::try_from(end - start)?;
        let code = image.read(start, len).context("into_any is unmapped")?;
        if code.windows(copy.len()).any(|w| w == copy.as_slice()) {
            let flow = image.flow(start).context("into_any can't be read")?;
            live.push((
                start,
                flow.calls
                    .iter()
                    .filter_map(|c| c.target)
                    .collect::<Vec<_>>(),
            ));
        }
    }
    // The arena conversion calls a fallback that copies the `Div` too
    // (build 2208's checks the arena with `xor ecx, ecx; call`, 2498's
    // calls a function for it).
    let called: Vec<u64> = live.iter().flat_map(|(_, c)| c.clone()).collect();
    let live: Vec<u64> = live
        .iter()
        .map(|(start, _)| *start)
        .filter(|start| !called.contains(start))
        .collect();
    match live.as_slice() {
        [one] => Ok(*one),
        [] => bail!("no arena into_any for the Drawable<Div> vtable {vtable:#x}"),
        many => bail!(
            "{} arena into_any functions for vtable {vtable:#x}: {many:x?}",
            many.len()
        ),
    }
}

/// The children `SmallVec`'s shape, from the function `Div::drop` calls on
/// `&children`: it compares the capacity word (`[self + cap]`) with the
/// inline capacity, then steps through the elements by their stride, in
/// its own body (Windows) or in the function it calls for the slice
/// (Linux).
fn children(image: &Image<'_>, div: &[Instruction]) -> Result<Children> {
    let mut shapes = Vec::new();
    for vtable in crate::symbols::div_vtables(image)? {
        let Some(drop) = image
            .qword(vtable)
            .and_then(|d| crate::symbols::div_drop(image, d))
        else {
            continue;
        };
        let Some(flow) = image.flow(drop) else {
            continue;
        };
        // The call passes `&children`, which Windows' frame spills and
        // reloads; the callee's shape is what tells it apart.
        for target in flow.calls.iter().filter_map(|c| c.target) {
            let Some(inner) = image.flow(target) else {
                continue;
            };
            let Some(this) = inner.abi.arg(0) else {
                continue;
            };
            let Some((cap_rel, inline)) = inner.cmps.iter().find_map(|c| {
                let load = inner.load(c.value)?;
                (load.base == Value::Entry(this, 0)
                    && load.disp > 0
                    && load.width == 8
                    && (1..=16).contains(&c.imm))
                .then(|| {
                    Some((
                        usize::try_from(load.disp).ok()?,
                        usize::try_from(c.imm).ok()?,
                    ))
                })
                .flatten()
            }) else {
                continue;
            };
            let callees = inner.calls.iter().filter_map(|c| c.target);
            let element = std::iter::once(target)
                .chain(callees)
                .find_map(|f| stride(image, f));
            if let Some(element) = element {
                shapes.push((target, cap_rel, inline, element));
            }
        }
    }
    // Without identical-code folding (Linux) a `Div`'s drop and a
    // `Stateful<Div>`'s each keep their own copy of the same function.
    shapes.sort_unstable_by_key(|s| (s.1, s.2, s.3, s.0));
    shapes.dedup_by_key(|s| (s.1, s.2, s.3));
    let (_, cap_rel, inline, element) = match shapes.as_slice() {
        [one] => *one,
        [] => bail!("no Div children drop found"),
        many => bail!("{} Div children drops: {many:x?}", many.len()),
    };
    if inline == 0 || element < 8 || !element.is_multiple_of(8) {
        bail!("implausible children: inline {inline}, element {element}");
    }
    // The capacity word is one of the words `div()` clears; the only one
    // that leaves an aligned `SmallVec` after the three option boxes is the
    // right one.
    let mut found = None;
    for insn in div {
        if insn.mnemonic() != Mnemonic::Mov
            || insn.op0_kind() != OpKind::Memory
            || small_immediate(insn) != Some(0)
        {
            continue;
        }
        let capacity_at = insn.memory_displacement64() as usize;
        let Some(at) = capacity_at.checked_sub(cap_rel) else {
            continue;
        };
        if at < 0x38
            || !at.is_multiple_of(8)
            || capacity_at + 8 > SIZE
            || at + element * inline > capacity_at
            || capacity_at - at != cap_rel
        {
            continue;
        }
        if found.replace((at, capacity_at)).is_some() {
            bail!("more than one children capacity word");
        }
    }
    let (at, capacity_at) = found.context("no children capacity word among div()'s clears")?;
    Ok(Children {
        at,
        element,
        inline,
        capacity_at,
    })
}

/// The stride a loop steps a pointer by: the first `add r64, imm8` in the
/// function that isn't the stack pointer's.
fn stride(image: &Image<'_>, function: u64) -> Option<usize> {
    let (start, end) = image.function(function)?;
    decode(image, start, end).ok()?.iter().find_map(|insn| {
        (insn.mnemonic() == Mnemonic::Add
            && insn.op0_kind() == OpKind::Register
            && insn.op0_register().is_gpr64()
            && insn.op0_register() != Register::RSP
            && matches!(
                insn.op1_kind(),
                OpKind::Immediate8to64 | OpKind::Immediate8to32
            ))
        .then(|| small_immediate(insn).and_then(|v| usize::try_from(v).ok()))
        .flatten()
        .filter(|v| *v >= 8 && v.is_multiple_of(8))
    })
}

/// The unique function whose body loads `[[self + 8] + style_at]` into `rax`.
fn accessor(image: &Image<'_>, style_at: usize) -> Result<Option<u64>> {
    let this = image.abi().arg(0).context("no first argument register")?;
    if this.0 >= 8 {
        bail!("the first argument is in r{}", this.0);
    }
    let mut needle = vec![0x48, 0x8B, 0x40 | this.0, 0x08, 0x48, 0x8B, 0x80];
    needle.extend_from_slice(&(style_at as u32).to_le_bytes());
    let mut functions = Vec::new();
    for hit in image.find(&needle) {
        if let Some((start, _)) = image.function(hit) {
            functions.push(start);
        }
    }
    functions.sort_unstable();
    functions.dedup();
    match functions.as_slice() {
        [one] => Ok(Some(*one)),
        [] => Ok(None),
        many => bail!(
            "{} Div style accessors for offset {style_at:#x}: {many:x?}",
            many.len()
        ),
    }
}
