//! The client's slider, which rekindle builds its sliders with instead of
//! drawing a lookalike.
//!
//! A slider is two parts: `mana`'s `Slider` element, made each frame with
//! `Slider::new(out, id, id_len, &Entity<SliderState>)`, and the vendored
//! gpui-base `SliderState` entity it reads and moves as the user drags it.
//! The client makes most of its states inline, but one setting makes it
//! with a `cx.new(|cx| SliderState::new().max(1.0).value(v).step(0.1))` of
//! its own, `(out, app, &value)`, which [`slider`] finds:
//!
//! - The functions that load `gpui_base::slider::SliderState`, the type's
//!   name for an `update`, call one when they have no state yet: a call
//!   whose code stores the step `0.1` (`0x3dcccccd`). Build 2208 has three
//!   copies, which differ in the range they start with. The step's field is
//!   that store's offset from the state the range constructor builds.
//! - The state's value is written by the setter its range constructor calls
//!   last (`mov dword [rdx], 0; movss [rdx + 4], xmm2`), which then calls
//!   the method that works out the thumb's place from the value and the
//!   range. `min` and `max` are the fields the setters that panic with
//!   "`min` must be greater than 0" and "`max` must be greater than `min`"
//!   write.
//! - Build 2498 replaced the state with `mana_html`'s, which keeps no
//!   thumb. Its range constructor calls nothing: it stores `min` and `max`,
//!   checks them (`ucomiss max, min; jb` to a panic) and stores the value
//!   after the tag word's 0 (`mov dword [state], 0; movss [state + value],
//!   xmm`).
//! - The Stream Attenuation setting's row passes its slider's id,
//!   `stream-attenuation-strength`, and the id's length to `Slider::new`.
//!   It copies the slider whole (`rep movsb`, the slider's size) and passes
//!   the copy to `Div::child::<Slider>(out, div, slider)`.

use anyhow::{Context, Result, bail};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::flow::{self, Flow, Value};
use crate::image::{Image, one_of};

/// The state's type names, in the order they're tried. Build 2498 has the
/// second, and 2.0.3, which renamed `mana_html` to `leyline`, the third.
const STATE_NAMES: &[&[u8]] = &[
    b"gpui_base::slider::SliderState",
    b"mana_html::slider::value::SliderState",
    b"leyline::slider::value::SliderState",
];
const STEP: u32 = 0x3dcc_cccd;
const MIN_PANIC: &[u8] = b"`min` must be greater than 0";
const MAX_PANIC: &[u8] = b"`max` must be greater than `min`";
const SLIDER_ID: &[u8] = b"stream-attenuation-strength";

/// The client's slider and its state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Slider {
    /// `cx.new::<SliderState>(out, app, &value: f32) -> out`, a strong
    /// `Entity<SliderState>` whose range is 0 to 1.
    pub state_new: u64,
    /// The state's fields, all `f32`. `value` follows a tag word that is 0
    /// for a single value.
    pub value: usize,
    pub min: usize,
    pub max: usize,
    pub step: usize,
    /// `(state)`, which places the thumb from the value and the range.
    /// Build 2498's state has no thumb, and no such method.
    pub update: Option<u64>,
    /// `Slider::new(out, id: *const u8, id_len, state: *const Entity) ->
    /// out`. The id is a `&'static str`.
    pub new: u64,
    pub size: usize,
    /// `Div::child::<Slider>(out, div, slider) -> out`.
    pub child: u64,
}

fn decode(image: &Image<'_>, start: u64, end: u64) -> Result<Vec<Instruction>> {
    let code = image
        .read(start, usize::try_from(end - start)?)
        .context("a function out of the image")?;
    Ok(Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .collect())
}

fn function(image: &Image<'_>, va: u64) -> Result<Vec<Instruction>> {
    let (start, end) = image
        .function(va)
        .with_context(|| format!("no function at {va:#x}"))?;
    decode(image, start, end)
}

fn call_target(i: &Instruction) -> Option<u64> {
    (i.mnemonic() == Mnemonic::Call && i.op0_kind() == OpKind::NearBranch64)
        .then(|| i.near_branch_target())
}

/// The functions that `lea` a string starting with `needle`.
fn loaders(image: &Image<'_>, needle: &[u8]) -> Vec<u64> {
    let mut out: Vec<u64> = image
        .leas_into(&image.find(needle))
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The offset of the one `movss [r + at], xmm2` in the function that loads
/// `panic`.
fn stored_xmm2(image: &Image<'_>, panic: &[u8]) -> Result<usize> {
    let mut at = Vec::new();
    for f in loaders(image, panic) {
        for i in function(image, f)? {
            if i.code() == Code::Movss_xmmm32_xmm
                && i.op0_kind() == OpKind::Memory
                && i.op1_register() == Register::XMM2
            {
                at.push(i.memory_displacement64() as usize);
            }
        }
    }
    at.sort_unstable();
    at.dedup();
    one_of("the field the setter writes", &at)
}

/// The state's value, step, thumb update and, when the range constructor
/// stores them itself, its `min` and `max`.
type Layout = (usize, usize, Option<u64>, Option<(usize, usize)>);

/// The functions the functions that load the state's type name call:
/// each `cx.new::<SliderState>` they make one with, and its flow.
fn state(image: &Image<'_>) -> Result<(u64, Layout)> {
    let name = image
        .first_of(STATE_NAMES)
        .context("no SliderState type name")?;
    let mut callees: Vec<u64> = loaders(image, name)
        .into_iter()
        .filter_map(|f| image.flow(f))
        .flat_map(|flow| flow.calls.into_iter().filter_map(|c| c.target))
        .collect();
    callees.sort_unstable();
    callees.dedup();
    let mut each = Vec::new();
    for t in callees {
        let Some(flow) = image.flow(t) else { continue };
        let Some(step) = flow
            .stores
            .iter()
            .find(|s| s.width == 4 && s.value == Value::Imm(u64::from(STEP)))
        else {
            continue;
        };
        each.push((t, layout(image, &flow, step)?));
    }
    if each.is_empty() {
        bail!("no cx.new::<SliderState>");
    }
    // Each setting with a slider of this shape has a copy; they differ in
    // the range they start with, which rekindle writes over.
    let mut shapes: Vec<_> = each.iter().map(|e| e.1).collect();
    shapes.sort_unstable();
    shapes.dedup();
    let layout = one_of("the SliderState layout", &shapes)?;
    Ok((each[0].0, layout))
}

/// How far `value` is past `base`, when both are offsets from the same
/// place.
fn past(value: Value, base: Value) -> Option<i64> {
    match (value, base) {
        (Value::Stack(v), Value::Stack(b)) => Some(v - b),
        (Value::Entry(r, v), Value::Entry(q, b)) if r == q => Some(v - b),
        _ => None,
    }
}

/// The value's and the step's fields and the thumb update, from one
/// `cx.new::<SliderState>` whose step store is `step`.
fn layout(image: &Image<'_>, flow: &Flow, step: &flow::Store) -> Result<Layout> {
    // The range constructor: the last call before the step's store that
    // builds the state into the place the step is stored in.
    let stored = step.base.offset(step.disp);
    let (call, step_at) = flow
        .calls
        .iter()
        .rev()
        .filter(|c| c.at < step.at)
        .filter_map(|c| Some((c, past(stored, c.arg(0))?)))
        .find(|&(_, at)| (0..0x40).contains(&at))
        .context("no range constructor builds the state the step is stored in")?;
    let range = call
        .target
        .context("the range constructor is called indirectly")?;
    let step_at = usize::try_from(step_at)?;
    let r = image.flow(range).context("the range constructor's code")?;
    let ret = r
        .returns
        .first()
        .map(|r| r.0)
        .context("the range constructor doesn't return")?;
    // The setter the range constructor calls last, and the method it calls.
    let Some(setter) = r
        .calls
        .iter()
        .rev()
        .filter(|c| c.at < ret)
        .find_map(|c| c.target)
    else {
        let (value, range) = inline_range(image, range, &r, ret)?;
        return Ok((value, step_at, None, Some(range)));
    };
    let s = function(image, setter)?;
    let value = s
        .iter()
        .find(|i| i.code() == Code::Movss_xmmm32_xmm && i.op1_register() == Register::XMM2)
        .context("the setter stores no value")?
        .memory_displacement64() as usize;
    let update = s
        .iter()
        .find_map(call_target)
        .context("the setter calls nothing")?;
    Ok((value, step_at, Some(update), None))
}

/// A range constructor `r` at `start` that stores the state itself,
/// before its first `ret` at `ret`: the value, the field stored after the
/// tag word's 0, and `(min, max)`, the fields stored from the registers
/// `ucomiss max, min` compares.
fn inline_range(
    image: &Image<'_>,
    start: u64,
    r: &Flow,
    ret: u64,
) -> Result<(usize, (usize, usize))> {
    let state = r.entry_arg(0).context("no first argument")?;
    let own: Vec<&flow::Store> = r
        .stores
        .iter()
        .filter(|s| s.at < ret && s.base == state && s.width == 4)
        .collect();
    let tag = own
        .iter()
        .position(|s| s.disp == 0 && s.value == Value::Imm(0))
        .context("the range constructor stores no tag")?;
    let value = own
        .get(tag + 1)
        .context("the range constructor stores no value")?
        .disp;
    // Which xmm register each of the state's fields was stored from.
    let insns = decode(image, start, ret)?;
    let check = insns
        .iter()
        .position(|i| {
            i.mnemonic() == Mnemonic::Ucomiss
                && i.op0_kind() == OpKind::Register
                && i.op1_kind() == OpKind::Register
        })
        .context("the range constructor doesn't check its range")?;
    let field = |reg: Register| {
        insns[..check]
            .iter()
            .rev()
            .filter(|i| i.code() == Code::Movss_xmmm32_xmm && i.op1_register() == reg)
            .find_map(|i| own.iter().find(|s| s.at == i.ip()).map(|s| s.disp))
    };
    let max = field(insns[check].op0_register()).context("no max stored")?;
    let min = field(insns[check].op1_register()).context("no min stored")?;
    let field = |d: i64| usize::try_from(d).context("a field before the state");
    Ok((field(value)?, (field(min)?, field(max)?)))
}

/// The Stream Attenuation setting's row, which loads the slider's id:
/// `Slider::new`, the slider's size and `Div::child::<Slider>`.
///
/// `Slider::new` takes the id and its length side by side. The row builds
/// on the slider it returns, copies it whole (`rep movsb`, the slider's
/// size), and passes the copy to `Div::child` as its third argument.
fn slider_row(image: &Image<'_>, id: u64, f: u64) -> Result<(u64, u64, usize)> {
    let flow = image.flow(f).context("the row's code")?;
    let len = SLIDER_ID.len() as u64;
    let new = flow
        .calls
        .iter()
        .find(|c| {
            c.args
                .windows(2)
                .any(|w| w[0] == Value::Addr(id) && w[1] == Value::Imm(len))
        })
        .context("no call takes the slider's id")?;
    let slider = new.arg(0);
    let copy = flow
        .copies
        .iter()
        .find(|c| c.at > new.at && c.src == slider)
        .context("the row doesn't copy the slider")?;
    let size = copy.len.imm().context("a copy of unknown length")?;
    let child = flow
        .calls
        .iter()
        .find(|c| c.at > copy.at && c.arg(2) == copy.dst)
        .and_then(|c| c.target)
        .context("no Div::child takes the slider")?;
    Ok((
        new.target.context("Slider::new is called indirectly")?,
        child,
        usize::try_from(size)?,
    ))
}

/// Find the client's slider in `image`.
pub fn slider(image: &Image<'_>) -> Result<Slider> {
    let (state_new, (value, step, update, range)) = state(image)?;
    let (min, max) = match range {
        Some(range) => range,
        None => (
            stored_xmm2(image, MIN_PANIC)?,
            stored_xmm2(image, MAX_PANIC)?,
        ),
    };
    let mut rows = Vec::new();
    for (lea, id) in image.leas_into(&image.find(SLIDER_ID)) {
        let (start, _) = image.function(lea).context("the row's function")?;
        rows.push(slider_row(image, id, start)?);
    }
    rows.sort_unstable();
    rows.dedup();
    let (new, child, size) = one_of("Slider::new", &rows)?;
    Ok(Slider {
        state_new,
        value,
        min,
        max,
        step,
        update,
        new,
        size,
        child,
    })
}

const AVATAR_NAME: &[u8] = b"mana_gpui::components::avatar::Avatar";
const AVATAR_ROW: &[u8] = b"name-style-preview-avatar";

/// `mana`'s avatar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Avatar {
    /// `Avatar::new(out, user: u64, guild_tag: u64, guild: u64, alt: *const
    /// u8, alt_len, size: u8, flag: u8, flag: u8, session: u64, session_at:
    /// u64, app: usize) -> out`, the arguments after the fourth on the
    /// stack. `size` indexes the client's table of sizes, 16 to 152 px.
    pub new: u64,
    /// `AnyElement::new::<Avatar>(out, avatar: *const Avatar) -> out`.
    pub into_any: u64,
    pub size: usize,
}

/// Find the client's avatar in `image`.
///
/// `AnyElement::new::<Avatar>` loads the type's name and copies the avatar
/// whole into a local, a `memcpy` of the avatar's size. Build 2.0.3 has a
/// second short function that loads the name and copies the avatar into
/// its first argument instead. The member list's row loads
/// `name-style-preview-avatar`, and of the functions it calls
/// `Avatar::new` is the short one that copies an avatar into its first
/// argument. Build 2208's calls one inner constructor; build 2498's has it
/// inlined, with three calls. Another of the row's calls copies an avatar
/// in, from its second argument.
pub fn avatar(image: &Image<'_>) -> Result<Avatar> {
    let mut conv = Vec::new();
    for f in loaders(image, AVATAR_NAME) {
        // The conversion is short; the element's own methods also name it.
        let Some((start, end)) = image.function(f) else {
            continue;
        };
        if end - start > 0x100 {
            continue;
        }
        let Some(flow) = image.flow(f) else { continue };
        if let Some(size) = copied(&flow, |dst, _| matches!(dst, Value::Stack(_))) {
            conv.push((f, size));
        }
    }
    let (into_any, size) = one_of("AnyElement::new::<Avatar>", &conv)?;
    let mut news = Vec::new();
    for f in loaders(image, AVATAR_ROW) {
        let Some(row) = image.flow(f) else { continue };
        for t in row.calls.iter().filter_map(|c| c.target) {
            let Some((start, end)) = image.function(t) else {
                continue;
            };
            if end - start > 0x200 || start != t {
                continue;
            }
            let Some(body) = image.flow(t) else { continue };
            // The avatar it builds on its stack, not one it was given.
            let out = body.entry_arg(0);
            let built = |dst, src| Some(dst) == out && matches!(src, Value::Stack(_));
            if copied(&body, built) == Some(size) {
                news.push(t);
            }
        }
    }
    news.sort_unstable();
    news.dedup();
    let new = one_of("Avatar::new", &news)?;
    Ok(Avatar {
        new,
        into_any,
        size,
    })
}

/// The length of the first whole copy in `flow` whose destination and
/// source `keep` keeps: a `rep movs` or a `memcpy(dst, src, len)` of at
/// least 0x40 bytes.
fn copied(flow: &Flow, keep: impl Fn(Value, Value) -> bool) -> Option<usize> {
    let inline = flow
        .copies
        .iter()
        .filter(|c| keep(c.dst, c.src))
        .find_map(|c| c.len.imm());
    let call = flow
        .calls
        .iter()
        .filter(|c| keep(c.arg(0), c.arg(1)))
        .find_map(|c| c.arg(2).imm());
    inline
        .into_iter()
        .chain(call)
        .find(|&n| (0x40..0x1_0000).contains(&n))
        .and_then(|n| usize::try_from(n).ok())
}

const FLOATING_NAME: &[u8] = b"mana_gpui::components::floating::Floating";
/// `mana`'s floating element, which the client's popouts are: laid out
/// each frame in the view that opens it, drawn by the window's floating
/// host over everything else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Floating {
    /// `Floating::new(out, id: *const (ptr, len, n), placement: *const
    /// Placement) -> out`. The id is an `ElementId::NamedInteger` of a
    /// `&'static str` and `n`. `Placement` is 24 bytes: a tag byte, 0 for
    /// `Point { anchor: u8 at +1, at: Point<Pixels> at +4 }`, 1 for
    /// `Beside { side: u8 at +1, align: u8 at +2, rect: Bounds at +4, gap:
    /// f32 at +0x14 }`.
    pub new: u64,
    /// `AnyElement::new::<Floating>(out, floating: *const Floating) -> out`.
    pub into_any: u64,
    pub size: usize,
    /// `Option<Rc<dyn Fn(&mut Window, &mut App)>>`, called when the host
    /// dismisses it.
    pub on_dismiss: usize,
    /// `Option<Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>>`, which
    /// draws what it holds.
    pub content: usize,
}

/// Find the client's floating element in `image`.
///
/// `AnyElement::new::<Floating>` is the short function that loads the
/// type's name and copies the element whole. `Floating::new` is one of
/// the functions its callers reach, up to three calls down: the one that
/// turns `(ptr, len)` into a
/// static `SharedString` (a tag byte of 0x18) and sets the element's four
/// `Option<Rc<dyn Fn>>`s to `None`, 0x10 apart. The first is `on_dismiss`,
/// the third the content. A popup the client builds with them, the account
/// switcher's, sets the first to a closure that only updates its view, and
/// the third to one that returns the menu.
pub fn floating(image: &Image<'_>) -> Result<Floating> {
    let mut conv = Vec::new();
    for f in loaders(image, FLOATING_NAME) {
        let Some((start, end)) = image.function(f) else {
            continue;
        };
        if end - start > 0x100 {
            continue;
        }
        let Some(flow) = image.flow(f) else { continue };
        if let Some(size) = copied(&flow, |_, _| true) {
            conv.push((f, size));
        }
    }
    let (into_any, size) = one_of("AnyElement::new::<Floating>", &conv)?;
    // The functions that call the conversion, and three levels of what
    // they call: a popout is built a few calls below the view that
    // converts it.
    let mut seen: std::collections::BTreeSet<u64> = image
        .calls_into(&[into_any])
        .into_iter()
        .filter_map(|(site, _)| image.function(site).map(|f| f.0))
        .collect();
    let mut level: Vec<u64> = seen.iter().copied().collect();
    let mut news = Vec::new();
    for _ in 0..3 {
        let mut next = Vec::new();
        for f in level {
            let Some(flow) = image.flow(f) else { continue };
            for t in flow.calls.iter().filter_map(|c| c.target) {
                let Some((start, end)) = image.function(t) else {
                    continue;
                };
                if start != t || end - start > 0x800 || t == into_any || !seen.insert(t) {
                    continue;
                }
                next.push(t);
                if let Some(found) = floating_new(image, t, size) {
                    news.push(found);
                }
            }
        }
        level = next;
    }
    news.sort_unstable();
    news.dedup();
    let (new, on_dismiss, content) = one_of("Floating::new", &news)?;
    Ok(Floating {
        new,
        into_any,
        size,
        on_dismiss,
        content,
    })
}

/// `(t, on_dismiss, content)` if `t` is `Floating::new` for an element of
/// `size` bytes: it stores a `SharedString`'s static tag (0x18) and four
/// `None`s 0x10 apart, inside the element, each a zero pointer word with
/// its vtable word left unwritten.
fn floating_new(image: &Image<'_>, t: u64, size: usize) -> Option<(u64, usize, usize)> {
    let body = image.flow(t)?;
    let named = body
        .stores
        .iter()
        .any(|s| s.width == 1 && s.value == Value::Imm(0x18));
    if !named {
        return None;
    }
    let nones: Vec<(Value, i64)> = body
        .stores
        .iter()
        .filter(|s| s.width == 8 && s.value == Value::Imm(0))
        .map(|s| (s.base, s.disp))
        .collect();
    let has = |base: Value, d: i64| nones.contains(&(base, d));
    // A `None` writes only the pointer word of its `Rc<dyn Fn>`.
    let vtable_set = |base: Value, d: i64| {
        body.stores
            .iter()
            .any(|s| s.base == base && s.disp <= d + 8 && d + 8 < s.disp + i64::from(s.width))
    };
    let (_, d) = nones.iter().copied().find(|&(base, d)| {
        (1..4).all(|k| has(base, d + 0x10 * k))
            && (0..4).all(|k| !vtable_set(base, d + 0x10 * k))
            && usize::try_from(d + 0x30).is_ok_and(|end| end < size)
    })?;
    let d = usize::try_from(d).ok()?;
    Some((t, d, d + 0x20))
}

/// The select's type names: `mana_html` was renamed `leyline` in 2.0.3.
const SELECT_NAMES: &[&[u8]] = &[
    b"mana_html::hosted::select::Select",
    b"leyline::hosted::select::Select",
];
/// The id of the select a settings page of the client's builds: the
/// developer settings' premium type override.
const SELECT_ROW: &[u8] = b"premium-type-override";

/// `mana_html`'s select, which the client's settings pages build with
/// `Select::new(id)`, its options, its value and its `on_change`, and which
/// draws its own menu of options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Select {
    /// `Select::new(out, id: *const u8, id_len) -> out`. The id is a
    /// `&'static str`.
    pub new: u64,
    /// `Select::value(out, select, value: *const u8, len) -> out`, null for
    /// no value. The option with that value shows as chosen.
    pub value: u64,
    /// `SelectOption::new(out, value: *const u8, value_len, label: *const
    /// u8, label_len) -> out`, the label's length on the stack.
    pub option_new: u64,
    /// `AnyElement::new::<Select>(out, select) -> out`.
    pub into_any: u64,
    pub size: usize,
    pub option_size: usize,
    /// The options, a `Vec<SelectOption>` as `(capacity, pointer, length)`.
    pub options: usize,
    /// `Option<Rc<dyn Fn(SharedString, &mut Window, &mut App)>>`, called
    /// with the value of the option the user picks.
    pub on_change: usize,
}

/// Whether `body` copies a builder of `size` bytes whole.
fn copies(body: &Flow, size: usize) -> bool {
    copied(body, |_, _| true) == Some(size)
}

/// A loop that builds options: a call whose result it copies whole into
/// the vector, `(call, size)`.
fn option_loop(body: &Flow) -> Option<(u64, usize)> {
    body.calls.iter().find_map(|c| {
        let made = c.arg(0);
        if !matches!(made, Value::Stack(_)) {
            return None;
        }
        let size = copied(body, |_, src| src == made)?;
        (size < 0x1000).then_some((c.target?, size))
    })
}

/// A method that puts an `Rc<dyn Fn>` into the builder: the field and the
/// vtable, from a store of the vtable's address at `field + 8`.
fn rc_setter(image: &Image<'_>, body: &Flow) -> Option<(usize, u64)> {
    body.stores.iter().find_map(|s| {
        let vtable = s.value.addr()?;
        if image.is_code(vtable) || !image.qword(vtable + 0x28).is_some_and(|c| image.is_code(c)) {
            return None;
        }
        Some((usize::try_from(s.disp - 8).ok()?, vtable))
    })
}

/// A row's select: its `new`, its `value`, its options' field,
/// constructor and size, and its `on_change`'s field.
type SelectRow = (u64, u64, (usize, u64, usize), usize);

/// The select a row of the client's builds, from the row's function and
/// the select's id.
fn select_row(image: &Image<'_>, row: u64, id: u64, size: usize) -> Result<SelectRow> {
    let flow = image.flow(row).context("the row's code")?;
    let len = SELECT_ROW.len() as u64;
    let made = flow
        .calls
        .iter()
        .position(|c| {
            c.args
                .windows(2)
                .any(|w| w[0] == Value::Addr(id) && w[1] == Value::Imm(len))
        })
        .context("no call takes the select's id")?;
    let new = flow.calls[made]
        .target
        .context("Select::new is called indirectly")?;
    let (mut value, mut options, mut setters) = (Vec::new(), Vec::new(), Vec::new());
    for m in flow.calls[made + 1..].iter().filter_map(|c| c.target) {
        let Some((start, end)) = image.function(m) else {
            continue;
        };
        if start != m || end - start > 0x200 {
            continue;
        }
        let Some(body) = image.flow(m) else { continue };
        if !copies(&body, size) {
            continue;
        }
        // `value(out, select, ptr, len)` checks the pointer for null.
        let tests = body
            .entry_arg(2)
            .is_some_and(|ptr| body.cmps.iter().any(|c| c.value == ptr && c.imm == 0));
        if tests {
            value.push(m);
        }
        if let Some(setter) = rc_setter(image, &body) {
            setters.push(setter);
        }
        // The options' method hands a field of the builder to an extend,
        // whose loop is the extend or a function it calls.
        let select = body.entry_arg(1);
        for c in &body.calls {
            let (Some(field), Some(e)) = (select.and_then(|s| past(c.arg(0), s)), c.target) else {
                continue;
            };
            let Ok(field) = usize::try_from(field) else {
                continue;
            };
            let mut reach = vec![e];
            if let Some(extend) = image.flow(e) {
                reach.extend(extend.calls.iter().filter_map(|c| c.target));
            }
            for l in reach {
                if let Some((option_new, option_size)) =
                    image.flow(l).as_ref().and_then(option_loop)
                {
                    options.push((field, option_new, option_size));
                }
            }
        }
    }
    // `on_change`'s closure hands the value it is called with, its second
    // argument, to its first call.
    let on_change: Vec<usize> = setters
        .iter()
        .filter(|(_, vtable)| {
            let Some(call) = image.qword(vtable + 0x28) else {
                return false;
            };
            let Some(body) = image.flow(call) else {
                return false;
            };
            body.calls
                .first()
                .is_some_and(|c| Some(c.arg(0)) == body.entry_arg(1))
        })
        .map(|s| s.0)
        .collect();
    options.sort_unstable();
    options.dedup();
    Ok((
        new,
        one_of("Select::value", &value)?,
        one_of("the select's options", &options)?,
        one_of("the select's on_change", &on_change)?,
    ))
}

/// Find the client's select in `image`.
///
/// `AnyElement::new::<Select>` is the short function that loads the type's
/// name and copies the select whole. The premium type override's row
/// passes its id to `Select::new`, then calls the select's methods, each of
/// which copies the builder out whole:
///
/// - `value` checks its pointer for null.
/// - The options' method passes the address of a field of the select to an
///   extend, whose loop calls `SelectOption::new` and copies each option
///   whole.
/// - Two methods put an `Rc<dyn Fn>` into the builder. `on_change` is the
///   one whose closure hands its second argument, the picked option's
///   value, to its first call.
pub fn select(image: &Image<'_>) -> Result<Select> {
    let mut conv = Vec::new();
    let name = image
        .first_of(SELECT_NAMES)
        .context("no Select type name")?;
    for f in loaders(image, name) {
        let Some((start, end)) = image.function(f) else {
            continue;
        };
        if end - start > 0x100 {
            continue;
        }
        let Some(flow) = image.flow(f) else { continue };
        if let Some(size) = copied(&flow, |_, _| true) {
            conv.push((f, size));
        }
    }
    let (into_any, size) = one_of("AnyElement::new::<Select>", &conv)?;
    let mut rows = Vec::new();
    for (lea, id) in image.leas_into(&image.find(SELECT_ROW)) {
        let (row, _) = image.function(lea).context("the row's function")?;
        rows.push(select_row(image, row, id, size)?);
    }
    rows.sort_unstable();
    rows.dedup();
    let (new, value, (options, option_new, option_size), on_change) = one_of("Select::new", &rows)?;
    if options + 0x18 > size || on_change + 0x10 > size {
        bail!("the select's fields +{options:#x}, +{on_change:#x} past its {size:#x} bytes");
    }
    Ok(Select {
        new,
        value,
        option_new,
        into_any,
        size,
        option_size,
        options,
        on_change,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_slider_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let s = slider(&image).unwrap();
        let b = image.base();
        assert_eq!(
            (
                s.state_new - b,
                s.update.map(|u| u - b),
                s.new - b,
                s.child - b
            ),
            (0x827f3f0, Some(0x96ecba0), 0x96f5a75, 0x8ceeb55)
        );
        assert_eq!((s.value, s.min, s.max, s.step), (4, 0x18, 0x1c, 0x20));
        assert_eq!(s.size, 0x2b0);
        let a = avatar(&image).unwrap();
        assert_eq!(
            (a.new - b, a.into_any - b, a.size),
            (0x4c00d9b, 0x9d753a0, 0x178)
        );
        let f = floating(&image).unwrap();
        assert_eq!(
            (f.new - b, f.into_any - b, f.size),
            (0x9479d60, 0x8374760, 0x190)
        );
        assert_eq!((f.on_dismiss, f.content), (0xf8, 0x118));
        let s = select(&image).unwrap();
        assert_eq!(
            (s.new - b, s.value - b, s.option_new - b, s.into_any - b),
            (0x911403a, 0x9114ad2, 0x9112694, 0x954fdb0)
        );
        assert_eq!(
            (s.size, s.option_size, s.options, s.on_change),
            (0x458, 0x138, 0x1e8, 0x380)
        );
    }
}
