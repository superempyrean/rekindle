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
//!   that store's offset from the `lea rcx` the state is built into.
//! - The state's value is written by the setter its range constructor calls
//!   last (`mov dword [rdx], 0; movss [rdx + 4], xmm2`), which then calls
//!   the method that works out the thumb's place from the value and the
//!   range. `min` and `max` are the fields the setters that panic with
//!   "`min` must be greater than 0" and "`max` must be greater than `min`"
//!   write.
//! - The Stream Attenuation setting's row loads its slider's id,
//!   `stream-attenuation-strength`, and calls `Slider::new` next. The
//!   row's `rep movsb` copies give the slider's size, and its second to
//!   last call is `Div::child::<Slider>(out, div, slider)`.

use anyhow::{Context, Result, bail};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::image::{Image, one_of};

const STATE_NAME: &[u8] = b"gpui_base::slider::SliderState";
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
    pub update: u64,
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

fn state(image: &Image<'_>) -> Result<(u64, usize, usize, u64)> {
    let mut found = Vec::new();
    for f in loaders(image, STATE_NAME) {
        for t in function(image, f)?.iter().filter_map(call_target) {
            let Ok(body) = function(image, t) else {
                continue;
            };
            let step = body.iter().position(|i| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Memory
                    && i.op1_kind() == OpKind::Immediate32
                    && i.immediate32() == STEP
            });
            if let Some(step) = step {
                found.push((t, body, step));
            }
        }
    }
    found.sort_by_key(|f| f.0);
    found.dedup_by_key(|f| f.0);
    if found.is_empty() {
        bail!("no cx.new::<SliderState>");
    }
    // Each setting with a slider of this shape has a copy; they differ in
    // the range they start with, which rekindle writes over.
    let mut each = Vec::new();
    for (new, body, step) in &found {
        each.push((*new, layout(image, body, *step)?));
    }
    let shapes: Vec<_> = each.iter().map(|e| e.1).collect();
    let (value, step, update) = one_of("the SliderState layout", &{
        let mut s = shapes.clone();
        s.sort_unstable();
        s.dedup();
        s
    })?;
    Ok((each[0].0, value, step, update))
}

/// The value's and the step's fields and the thumb update, from one
/// `cx.new::<SliderState>` whose step store is `body[step]`.
fn layout(image: &Image<'_>, body: &[Instruction], step: usize) -> Result<(usize, usize, u64)> {
    // The range constructor: the last call before the step's store, whose
    // `rcx` is the state, set by the last `lea rcx` before it.
    let call = body[..step]
        .iter()
        .rposition(|i| call_target(i).is_some())
        .context("no range constructor")?;
    let range = call_target(&body[call]).expect("a call");
    let lea = body[..call]
        .iter()
        .rev()
        .find(|i| i.mnemonic() == Mnemonic::Lea && i.op0_register() == Register::RCX)
        .context("no lea rcx before the range constructor")?;
    let step_at = body[step]
        .memory_displacement64()
        .wrapping_sub(lea.memory_displacement64()) as usize;
    if step_at >= 0x40 {
        bail!("the step at +{step_at:#x}");
    }
    // The setter the range constructor calls last, and the method it calls.
    let r = function(image, range)?;
    let ret = r
        .iter()
        .position(|i| i.mnemonic() == Mnemonic::Ret)
        .context("the range constructor doesn't return")?;
    let setter = r[..ret]
        .iter()
        .rev()
        .find_map(call_target)
        .context("the range constructor calls nothing")?;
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
    Ok((value, step_at, update))
}

/// Find the client's slider in `image`.
pub fn slider(image: &Image<'_>) -> Result<Slider> {
    let (state_new, value, step, update) = state(image)?;
    let min = stored_xmm2(image, MIN_PANIC)?;
    let max = stored_xmm2(image, MAX_PANIC)?;
    let mut rows = Vec::new();
    for (lea, _) in image.leas_into(&image.find(SLIDER_ID)) {
        let (start, end) = image.function(lea).context("the row's function")?;
        let insns = decode(image, start, end)?;
        let new = insns
            .iter()
            .filter(|i| i.ip() > lea)
            .find_map(call_target)
            .context("no call after the slider's id")?;
        let calls: Vec<u64> = insns.iter().filter_map(call_target).collect();
        let child = *calls
            .len()
            .checked_sub(2)
            .and_then(|i| calls.get(i))
            .context("the row makes too few calls")?;
        let mut sizes: Vec<usize> = insns
            .windows(3)
            .filter(|w| {
                w[0].mnemonic() == Mnemonic::Mov
                    && w[0].op0_register() == Register::ECX
                    && matches!(w[0].op1_kind(), OpKind::Immediate32)
                    && w[2].mnemonic() == Mnemonic::Movsb
                    && w[2].has_rep_prefix()
            })
            .map(|w| w[0].immediate32() as usize)
            .collect();
        sizes.sort_unstable();
        sizes.dedup();
        let size = *sizes.last().context("the row copies no slider")?;
        rows.push((new, child, size));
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
/// `AnyElement::new::<Avatar>` loads the type's name and copies the avatar,
/// `mov r8d, size; call memcpy`. The member list's row loads
/// `name-style-preview-avatar`, and of its calls `Avatar::new` is the short
/// one that calls its inner constructor and copies the result out, `mov
/// ecx, size; rep movsb`.
pub fn avatar(image: &Image<'_>) -> Result<Avatar> {
    let mut conv = Vec::new();
    for f in loaders(image, AVATAR_NAME) {
        // The conversion is short; the element's own methods also name it.
        let insns = function(image, f)?;
        if insns.len() > 40 {
            continue;
        }
        let size = insns.windows(2).find_map(|w| {
            (w[0].code() == Code::Mov_r32_imm32
                && w[0].op0_register() == Register::R8D
                && call_target(&w[1]).is_some())
            .then(|| w[0].immediate32() as usize)
        });
        if let Some(size) = size {
            conv.push((f, size));
        }
    }
    let (into_any, size) = one_of("AnyElement::new::<Avatar>", &conv)?;
    let mut news = Vec::new();
    for f in loaders(image, AVATAR_ROW) {
        for t in function(image, f)?.iter().filter_map(call_target) {
            let Some((start, end)) = image.function(t) else {
                continue;
            };
            if end - start > 0x100 || start != t {
                continue;
            }
            let body = decode(image, start, end)?;
            let calls = body.iter().filter(|i| call_target(i).is_some()).count();
            let copies = body.windows(3).any(|w| {
                w[0].code() == Code::Mov_r32_imm32
                    && w[0].op0_register() == Register::ECX
                    && w[0].immediate32() as usize == size
                    && w[2].mnemonic() == Mnemonic::Movsb
            });
            if calls == 1 && copies {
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

const FLOATING_NAME: &[u8] = b"mana_gpui::components::floating::Floating";
/// `movss [r8 + 4], xmm2; movss [r8 + 8], xmm3; and word [r8], 0; call`:
/// a `Placement::Point { at, anchor: 0 }` made on the stack and passed to
/// the call after it.
const POINT: &[u8] = &[
    0xf3, 0x41, 0x0f, 0x11, 0x50, 0x04, 0xf3, 0x41, 0x0f, 0x11, 0x58, 0x08, 0x66, 0x41, 0x83, 0x20,
    0x00, 0xe8,
];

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
/// type's name and copies the element (`mov r8d, size; call memcpy`).
/// `Floating::new` is the call after a `Placement::Point` made on the stack
/// that turns `(ptr, len)` into a static `SharedString` (`mov byte [..],
/// 0x18`): another copy takes a whole `ElementId`. It sets the element's
/// four `Option<Rc<dyn Fn>>`s to `None` in a row, 0x10 apart: the first is
/// `on_dismiss`, the third the content. A popup the client builds with
/// them, the account switcher's, sets the first to a closure that only
/// updates its view, and the third to one that returns the menu.
pub fn floating(image: &Image<'_>) -> Result<Floating> {
    let mut conv = Vec::new();
    for f in loaders(image, FLOATING_NAME) {
        let insns = function(image, f)?;
        if insns.len() > 40 {
            continue;
        }
        let size = insns.windows(2).find_map(|w| {
            (w[0].code() == Code::Mov_r32_imm32
                && w[0].op0_register() == Register::R8D
                && call_target(&w[1]).is_some())
            .then(|| w[0].immediate32() as usize)
        });
        if let Some(size) = size {
            conv.push((f, size));
        }
    }
    let (into_any, size) = one_of("AnyElement::new::<Floating>", &conv)?;
    let mut news = Vec::new();
    for at in image.find(POINT) {
        let call = at + POINT.len() as u64 - 1;
        let Some(rel) = image.dword(call + 1) else {
            continue;
        };
        let target = (call + 5).wrapping_add_signed(i64::from(rel as i32));
        let Some((start, end)) = image.function(target) else {
            continue;
        };
        if start != target {
            continue;
        }
        let body = decode(image, start, end)?;
        let named = body.iter().any(|i| {
            i.code() == Code::Mov_rm8_imm8
                && i.op0_kind() == OpKind::Memory
                && i.immediate8() == 0x18
        });
        let nulls: Vec<usize> = body
            .iter()
            .filter(|i| {
                i.code() == Code::Mov_rm64_imm32
                    && i.op0_kind() == OpKind::Memory
                    && i.immediate32() == 0
            })
            .map(|i| i.memory_displacement64() as usize)
            .collect();
        let run = nulls.windows(4).find(|w| {
            w[1] == w[0] + 0x10 && w[2] == w[0] + 0x20 && w[3] == w[0] + 0x30 && w[3] < size
        });
        if let (true, Some(run)) = (named, run) {
            news.push((target, run[0], run[2]));
        }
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
            (s.state_new - b, s.update - b, s.new - b, s.child - b),
            (0x827f3f0, 0x96ecba0, 0x96f5a75, 0x8ceeb55)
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
    }
}
