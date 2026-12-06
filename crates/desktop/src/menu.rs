//! The client's native message context menu, resolved from the build.
//!
//! The menu is a `Vec<MenuItem>` returned by `MessageContextMenu`'s item
//! builder. Each `MenuItem` is an enum: tag 2 is an `Action`, tag 4 a
//! `Separator`. An `Action` carries a `MenuItemProps` at `props`; the visible
//! label is a `SharedString` at `props + label`, whose static form is
//! `(tag 0x8018, pointer, length)`.
//!
//! Everything is recovered by shape, read with [`Image::flow`] so that the
//! platform's registers and calls through the GOT read the same:
//! - `build_fn`, the one function that forms `MessageContextMenu` and
//!   reaches `Copy Message ID` and `Delete Message` itself or within two
//!   calls;
//! - a row's builder calls from the item they pass along, read along the
//!   row's path from where its label is chosen: the constructor writes the
//!   item, `with_id` writes a second one from it, `with_icon` (an icon
//!   constant in its third argument) writes the first again, options such
//!   as `with_color` (a constant in the third argument) write it on, and
//!   `Vec::push` takes it;
//! - `with_color` as the option Delete Message's row passes and Copy
//!   Message ID's doesn't;
//! - `item_size` from `Vec::push`'s `imul reg, reg, imm32` stride;
//! - `props` from the `rep movsb` in `MenuItem`'s core constructor, reached
//!   through the constructor's thin wrappers;
//! - `label` from `MenuItemProps::new`'s 16-byte store of the label.
//!
//! Up to build 2.0.100809 the builder forms both labels and pushes each
//! row. From 2.0.100825 a function the builder calls with the action builds
//! the row: it calls a function that switches on the action to form the
//! label, and copies the finished item out instead of pushing it. The
//! row's path then starts at that call, and `Vec::push` is the builder's
//! most-called push of items the size the row copies out.

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::flow::{Call, Flow, Path, Value};
use crate::image::{Image, one_of};

const MENU_STRING: &[u8] = b"MessageContextMenu";
const COPY_ID: &[u8] = b"Copy Message ID";
const DELETE: &[u8] = b"Delete Message";

/// A recovered `MenuItem` layout.
#[derive(Clone, Debug, Serialize)]
pub struct Menu {
    pub build_fn: u64,
    pub vec_push: u64,
    /// `MenuItemProps::new`, `with_id`, `with_icon`, `with_color`.
    pub props_new: u64,
    pub with_id: u64,
    pub with_icon: u64,
    pub with_color: u64,
    pub item_size: usize,
    /// `MenuItemProps` inside a `MenuItem`.
    pub props: usize,
    pub props_size: usize,
    /// The visible `SharedString` inside `MenuItemProps`.
    pub label: Label,
    pub action_tag: u64,
    /// The tag observed on separator entries in the builder's own list.
    pub separator_tag: u64,
    /// An action's click handler, `Rc<dyn Fn(&ClickEvent, &mut Window,
    /// &mut App)>`, and the word before it the core constructor zeroes.
    pub on_click: usize,
    pub on_click_tag: usize,
    /// The message's id and its channel's in the builder's input, the
    /// second argument.
    pub message_id: usize,
    pub channel_id: usize,
    /// The colour Delete Message passes `with_color`: the danger colour.
    pub danger: u8,
    /// The icons Copy Message ID and Delete Message pass `with_icon`.
    pub id_icon: u16,
    pub trash_icon: u16,
}

/// A `SharedString`'s fields, relative to the item.
#[derive(Clone, Debug, Serialize)]
pub struct Label {
    pub tag: usize,
    pub ptr: usize,
    pub len: usize,
}

impl Menu {
    /// Resolve the menu for `image`.
    pub fn resolve(image: &Image<'_>) -> Result<Self> {
        let build_fn = build_fn(image)?;
        let flow = image
            .flow(build_fn)
            .context("MessageContextMenu has no extent")?;
        let copy = Row::find(image, build_fn, &flow, COPY_ID).context("the Copy Message ID row")?;
        let delete = Row::find(image, build_fn, &flow, DELETE).context("the Delete Message row")?;
        let vec_push = match (copy.end, delete.end) {
            (End::Push(a), End::Push(b)) if a == b => a,
            (End::Returned(a), End::Returned(b)) if a == b => most_called_push(image, build_fn, a)?,
            (a, b) => bail!("the rows end differently: {a:x?} and {b:x?}"),
        };
        let core = image.through_wrappers(
            last_call(image, copy.ctor).context("MenuItem's constructor has no inner call")?,
        );
        let (props, props_size, props_new) = props_layout(image, core)?;
        let (label_tag, label_ptr, label_len) = label_layout(image, props_new)?;
        let item_size = push_stride(image, vec_push)?;
        if item_size < props + props_size {
            bail!("MenuItem is {item_size:#x} but props ({props:#x}+{props_size:#x}) does not fit");
        }
        let label = Label {
            tag: props + label_tag,
            ptr: props + label_ptr,
            len: props + label_len,
        };
        for (name, at) in [
            ("label tag", label.tag),
            ("label ptr", label.ptr),
            ("label len", label.len),
        ] {
            if at + 8 > item_size {
                bail!("{name} at {at:#x} is outside the {item_size:#x}-byte item");
            }
        }
        let action_tag = action_tag(image, core)?;
        let (on_click_tag, on_click) = handler(image, core)?;
        let (message_id, channel_id) = ids(image, build_fn)?;
        let (with_color, danger) = colour(&copy, &delete)?;
        Ok(Self {
            build_fn,
            vec_push,
            props_new,
            with_id: copy.with_id,
            with_icon: copy.with_icon,
            with_color,
            item_size,
            props,
            props_size,
            label,
            action_tag,
            separator_tag: 4,
            on_click,
            on_click_tag,
            message_id,
            channel_id,
            danger: u8::try_from(danger).context("a colour over 255")?,
            id_icon: u16::try_from(copy.icon).context("an icon over 0xffff")?,
            trash_icon: u16::try_from(delete.icon).context("an icon over 0xffff")?,
        })
    }
}

/// One row's builder calls, after the code forms its label.
struct Row {
    ctor: u64,
    with_id: u64,
    with_icon: u64,
    icon: u64,
    /// The calls after `with_icon` that write the item on with a constant,
    /// and the constant.
    options: Vec<(u64, u64)>,
    end: End,
}

/// What a row does with its finished item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// Pushes it with this `Vec::push`.
    Push(u64),
    /// Copies this many bytes of it out to its first argument.
    Returned(usize),
}

impl Row {
    /// The row whose label is `label`, from where `build_fn` forms the label
    /// or, when it doesn't, from its call to the function that chooses it
    /// ([`label_call`]). The calls are read along the row's path and told
    /// apart by the item each takes and writes, not by their order or the
    /// registers they arrive in.
    fn find(image: &Image<'_>, build_fn: u64, flow: &Flow, label: &[u8]) -> Result<Self> {
        let places = image.find(label);
        let from = match flow
            .addrs
            .iter()
            .find(|(_, a)| places.binary_search(a).is_ok())
        {
            Some(&(at, _)) => at,
            None => label_call(image, build_fn, &places)?,
        };
        let path = image
            .flow_along(from)
            .with_context(|| format!("the row's path from {from:#x} doesn't read"))?;
        Self::along(&path, from)
    }

    /// The row in `path`, which starts where the row's label is formed or
    /// chosen, at `from`.
    fn along(path: &Path, from: u64) -> Result<Self> {
        let calls: Vec<&Call> = path.flow.calls[path.calls..]
            .iter()
            .filter(|c| c.at != from && c.target.is_some())
            .take(12)
            .collect();
        let stack = |v: Value| matches!(v, Value::Stack(_));
        let at = calls
            .iter()
            .position(|c| {
                stack(c.arg(0))
                    && stack(c.arg(1))
                    && c.arg(0) != c.arg(1)
                    && c.arg(2).imm().is_some_and(|i| i < 0x1_0000)
            })
            .context("no with_icon: a call from one item to another with an icon")?;
        let icon = calls[at];
        let id_at = (0..at)
            .rev()
            .find(|&k| calls[k].arg(0) == icon.arg(1))
            .context("no with_id writing the item with_icon takes")?;
        let ctor_at = (0..id_at)
            .rev()
            .find(|&k| calls[k].arg(0) == calls[id_at].arg(1))
            .context("no constructor writing the item with_id takes")?;
        let mut item = icon.arg(0);
        let mut options = Vec::new();
        let mut push = None;
        for c in &calls[at + 1..] {
            if c.arg(1) != item {
                continue;
            }
            match (c.target, c.arg(2).imm()) {
                (Some(t), Some(value)) if stack(c.arg(0)) && c.arg(0) != item => {
                    options.push((t, value));
                    item = c.arg(0);
                }
                (t, _) => {
                    push = t;
                    break;
                }
            }
        }
        let end = if let Some(push) = push {
            End::Push(push)
        } else {
            let out = path.flow.entry_arg(0);
            let sizes: Vec<u64> = path.flow.copies[path.copies..]
                .iter()
                .filter(|c| c.src == item && Some(c.dst) == out)
                .filter_map(|c| c.len.imm())
                .collect();
            let size = one_of("the finished item's push or copy out", &sizes)?;
            End::Returned(usize::try_from(size)?)
        };
        let target = |c: &Call| c.target.unwrap_or_default();
        Ok(Self {
            ctor: target(calls[ctor_at]),
            with_id: target(calls[id_at]),
            with_icon: target(icon),
            icon: icon.arg(2).imm().unwrap_or_default(),
            options,
            end,
        })
    }
}

/// `with_color` and the colour: the option Delete Message's row passes and
/// Copy Message ID's doesn't. From build 2.0.100825 every row passes an
/// option of its own after `with_icon` too.
fn colour(copy: &Row, delete: &Row) -> Result<(u64, u64)> {
    let colours: Vec<(u64, u64)> = delete
        .options
        .iter()
        .filter(|(t, _)| !copy.options.iter().any(|(c, _)| c == t))
        .copied()
        .collect();
    one_of("Delete Message's colour", &colours)
}

/// Where a row's label is chosen when the builder doesn't form it: the one
/// call `label(_, case)`, in `build_fn` or a function it calls, to the
/// function within two calls of `build_fn` that switches on its second
/// argument's byte and forms the label (one of `places`) in `case`.
fn label_call(image: &Image<'_>, build_fn: u64, places: &[u64]) -> Result<u64> {
    let arg = image
        .arg_register(1)
        .context("no second argument register")?;
    let near = reached(image, build_fn, 2);
    let mut labels = Vec::new();
    for (lea, _) in image.leas_into(places) {
        let Ok((start, insns)) = crate::settings::function_code(image, "a label", lea) else {
            continue;
        };
        if !near.contains(&start) {
            continue;
        }
        let Some(table) = crate::settings::byte_switch(&insns, arg) else {
            continue;
        };
        for case in 0..=u64::from(u8::MAX) {
            if crate::settings::case(image, table, case) == Some(lea) {
                labels.push((start, case));
            }
        }
    }
    labels.sort_unstable();
    labels.dedup();
    let (label_fn, case) = one_of("the function that chooses the row's label", &labels)?;
    let mut sites = Vec::new();
    for f in std::iter::once(build_fn).chain(reached(image, build_fn, 1)) {
        let Some(flow) = image.flow(f) else { continue };
        sites.extend(
            flow.calls
                .iter()
                .filter(|c| {
                    c.target.map(|t| image.through_thunks(t)) == Some(label_fn)
                        && c.arg(1) == Value::Imm(case)
                })
                .map(|c| c.at),
        );
    }
    sites.sort_unstable();
    sites.dedup();
    one_of("the call that chooses the row's label", &sites)
}

/// The function that builds `MessageContextMenu`'s rows: it forms
/// `MessageContextMenu` and reaches both labels itself or within two calls.
fn build_fn(image: &Image<'_>) -> Result<u64> {
    let menus = loaders(image, &[MENU_STRING]).pop().unwrap_or_default();
    let found: Vec<u64> = functions_reaching(image, &[MENU_STRING, COPY_ID, DELETE], 2)
        .into_iter()
        .filter(|f| menus.contains(f))
        .collect();
    match found[..] {
        [one] => Ok(one),
        [] => bail!(
            "no function forms MessageContextMenu and reaches Copy Message ID and Delete Message"
        ),
        ref many => bail!(
            "{} candidate MessageContextMenu functions: {many:x?}",
            many.len()
        ),
    }
}

/// For each of `strings`, the functions that form its address.
fn loaders(image: &Image<'_>, strings: &[&[u8]]) -> Vec<BTreeSet<u64>> {
    let mut string_of = std::collections::BTreeMap::new();
    for (i, s) in strings.iter().enumerate() {
        for at in image.find(s) {
            string_of.insert(at, i);
        }
    }
    let targets: Vec<u64> = string_of.keys().copied().collect();
    let mut sets = vec![BTreeSet::new(); strings.len()];
    for (lea, to) in image.leas_into(&targets) {
        if let Some((start, _)) = image.function(lea) {
            sets[string_of[&to]].insert(start);
        }
    }
    sets
}

/// The functions the function at `f` calls, through thunks, up to `depth`
/// calls deep.
fn reached(image: &Image<'_>, f: u64, depth: usize) -> BTreeSet<u64> {
    let mut found = BTreeSet::new();
    let mut level = vec![f];
    for _ in 0..depth {
        let mut next = Vec::new();
        for g in level {
            let Some(flow) = image.flow(g) else { continue };
            for t in flow.calls.iter().filter_map(|c| c.target) {
                let t = image.through_thunks(t);
                if found.insert(t) {
                    next.push(t);
                }
            }
        }
        level = next;
    }
    found
}

/// The functions that form the address of each of `strings`, themselves
/// or in a function they reach within `depth` calls, and form at least one
/// themselves. A menu that calls another menu's builder reaches that
/// menu's strings too, as the Favorites channel menu does the channel
/// menu's, and isn't counted.
fn functions_reaching(image: &Image<'_>, strings: &[&[u8]], depth: usize) -> Vec<u64> {
    let sets = loaders(image, strings);
    let candidates: BTreeSet<u64> = sets.iter().flatten().copied().collect();
    let reaching: Vec<(u64, BTreeSet<u64>)> = candidates
        .into_iter()
        .filter_map(|f| {
            let called = reached(image, f, depth);
            sets.iter()
                .all(|set| set.contains(&f) || !set.is_disjoint(&called))
                .then_some((f, called))
        })
        .collect();
    reaching
        .iter()
        .filter(|(f, called)| !reaching.iter().any(|(g, _)| g != f && called.contains(g)))
        .map(|&(f, _)| f)
        .collect()
}

/// The last call the function at `start` makes before it returns. Code
/// after the return, such as an ELF's landing pads, doesn't count.
fn last_call(image: &Image<'_>, start: u64) -> Option<u64> {
    let flow = image.flow_leaf(start, 0x100)?;
    let ret = flow.returns.first().map_or(u64::MAX, |r| r.0);
    flow.calls
        .iter()
        .filter(|c| c.at < ret)
        .filter_map(|c| c.target)
        .next_back()
}

fn props_layout(image: &Image<'_>, core: u64) -> Result<(usize, usize, u64)> {
    let (start, end) = image.function_named("MenuItem core ctor", core)?;
    let len = usize::try_from(end - start)?;
    let code = image
        .read(start, len)
        .context("MenuItem core ctor is unmapped")?;
    let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    let mut insn = Instruction::default();
    let mut props = None;
    let mut props_size = None;
    while decoder.can_decode() {
        decoder.decode_out(&mut insn);
        if insn.mnemonic() == Mnemonic::Ret {
            break;
        }
        if insn.mnemonic() == Mnemonic::Lea
            && insn.op0_kind() == OpKind::Register
            && insn.op1_kind() == OpKind::Memory
            && insn.memory_displacement64() >= 0x20
            && insn.memory_displacement64() < 0x80
        {
            props = Some(insn.memory_displacement64() as usize);
        }
        if insn.mnemonic() == Mnemonic::Mov
            && insn.op0_kind() == OpKind::Register
            && insn.op0_register().full_register() == Register::RCX
            && matches!(
                insn.op1_kind(),
                OpKind::Immediate32 | OpKind::Immediate32to64
            )
        {
            props_size = Some(insn.immediate(1) as usize);
        }
    }
    let props_new = image
        .flow(core)
        .and_then(|f| f.calls.iter().find_map(|c| c.target))
        .context("MenuItem core ctor has no props_new call")?;
    match (props, props_size) {
        (Some(props), Some(size)) if size > 0 => Ok((props, size, props_new)),
        _ => bail!("MenuItem props layout not found"),
    }
}

/// The label's place in `MenuItemProps`: the first of the stores that
/// copy the label `MenuItemProps::new` takes, as one 16-byte store or as
/// words loaded from it.
fn label_layout(image: &Image<'_>, props_new: u64) -> Result<(usize, usize, usize)> {
    let flow = image
        .flow_at(props_new, 0x200)
        .context("MenuItemProps::new is unmapped")?;
    let label = flow.entry_arg(1);
    let tag = flow
        .stores
        .iter()
        .filter(|s| (0x80..0x100).contains(&s.disp))
        .find(|s| {
            s.width == 16
                || matches!(s.value, Value::Load(_, 0))
                    && flow
                        .load(s.value)
                        .is_some_and(|l| Some(l.base) == label && l.disp == 0 && l.width == 8)
        })
        .map(|s| s.disp as usize)
        .context("MenuItemProps label store not found")?;
    Ok((tag, tag + 8, tag + 16))
}

fn push_stride(image: &Image<'_>, vec_push: u64) -> Result<usize> {
    let (start, end) = image.function_named("Vec<MenuItem>::push", vec_push)?;
    let len = usize::try_from(end - start)?;
    let code = image.read(start, len).context("Vec push is unmapped")?;
    let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    let mut insn = Instruction::default();
    while decoder.can_decode() {
        decoder.decode_out(&mut insn);
        if insn.mnemonic() == Mnemonic::Imul {
            for i in 0..insn.op_count() {
                match insn.op_kind(i) {
                    OpKind::Immediate32 => return Ok(insn.immediate32() as usize),
                    OpKind::Immediate32to64 => return Ok(insn.immediate32to64() as usize),
                    OpKind::Immediate8to32 => return Ok(insn.immediate8to32() as usize),
                    _ => {}
                }
            }
        }
    }
    bail!("Vec<MenuItem>::push has no stride")
}

fn action_tag(image: &Image<'_>, core: u64) -> Result<u64> {
    let (start, end) = image.function_named("MenuItem core ctor", core)?;
    let len = usize::try_from(end - start)?;
    let code = image.read(start, len).context("core ctor is unmapped")?;
    let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    let mut insn = Instruction::default();
    while decoder.can_decode() {
        decoder.decode_out(&mut insn);
        if insn.mnemonic() == Mnemonic::Mov
            && insn.op0_kind() == OpKind::Memory
            && insn.memory_displacement64() == 0
        {
            let tag = match insn.op1_kind() {
                OpKind::Immediate32 => u64::from(insn.immediate32()),
                OpKind::Immediate32to64 => insn.immediate32to64() as u64,
                OpKind::Immediate8to32 => insn.immediate8to32() as u64,
                _ => continue,
            };
            if tag < 16 {
                return Ok(tag);
            }
        }
    }
    bail!("MenuItem action tag not found")
}

/// The core constructor's handler fields: it clears the word before the
/// handler (`and qword [r + tag], 0`) and stores the `Rc` and its vtable.
fn handler(image: &Image<'_>, core: u64) -> Result<(usize, usize)> {
    let (start, end) = image.function_named("MenuItem core ctor", core)?;
    let code = image
        .read(start, usize::try_from(end - start)?)
        .context("core ctor is unmapped")?;
    let insns: Vec<Instruction> = Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .collect();
    let rc = crate::components::rc_field(&insns).context("no handler store in the core ctor")?;
    let tag = insns
        .iter()
        .find(|i| {
            i.mnemonic() == Mnemonic::And
                && i.op0_kind() == OpKind::Memory
                && i.memory_size().size() == 8
                && matches!(
                    i.op1_kind(),
                    OpKind::Immediate8to64 | OpKind::Immediate32to64
                )
                && i.immediate(1) == 0
        })
        .map(|i| i.memory_displacement64() as usize)
        .context("no cleared word before the handler")?;
    if tag + 8 != rc {
        bail!("the cleared word +{tag:#x} isn't before the handler +{rc:#x}");
    }
    Ok((tag, rc))
}

/// The message's id and its channel's in the builder's input: the first
/// two loads side by side from one pointer, `mov r, [p + at]`, in the
/// builder's head. The copy-id row passes the first to its action.
fn ids(image: &Image<'_>, build_fn: u64) -> Result<(usize, usize)> {
    let code = image
        .read(build_fn, 0x100)
        .context("MessageContextMenu's head is unmapped")?;
    let loads: Vec<(Register, usize)> = Decoder::with_ip(64, code, build_fn, DecoderOptions::NONE)
        .into_iter()
        .filter(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Register
                && i.op0_register().size() == 8
                && i.op1_kind() == OpKind::Memory
                && i.memory_index() == Register::None
                && !matches!(
                    i.memory_base(),
                    Register::RSP | Register::RBP | Register::RIP
                )
                && (0x20..0x200).contains(&i.memory_displacement64())
        })
        .map(|i| (i.memory_base(), i.memory_displacement64() as usize))
        .collect();
    loads
        .windows(2)
        .find(|w| w[0].0 == w[1].0 && w[0].1.abs_diff(w[1].1) == 8)
        .map(|w| (w[0].1, w[1].1))
        .with_context(|| {
            format!("MessageContextMenu's input loads {loads:x?}, not two ids side by side")
        })
}

/// What a context menu is opened on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Target {
    User,
    Channel,
    Guild,
}

impl Target {
    /// Strings only that menu's builder loads, itself or within two calls:
    /// type names for the user menu, which every user menu variant shares,
    /// and i18n keys of its rows for the others. From build 2.0.100805, the
    /// channel menu's Copy Channel ID row is built in a function of its
    /// own, and from 2.0.100825 the message menu's rows are two calls
    /// away.
    fn strings(self) -> &'static [&'static [u8]] {
        match self {
            Target::User => &[b"ThreadUserContextMenu", b"GroupDMUserContextMenu"],
            Target::Channel => &[b"COLLAPSE_CATEGORY", b"COPY_ID_CHANNEL", b"MARK_AS_READ"],
            Target::Guild => &[b"LEAVE_SERVER", b"INVITE_TO_SERVER", b"CREATE_CATEGORY"],
        }
    }
}

/// The builder of the user, channel or server menu. Like
/// `MessageContextMenu`'s, it returns the rows as a `Vec<MenuItem>` in its
/// first argument. Unlike it, it takes the id of what the menu is opened on
/// by value in its second.
#[derive(Clone, Debug, Serialize)]
pub struct Builder {
    pub target: Target,
    pub build_fn: u64,
    /// The `Vec<MenuItem>::push` it calls most.
    pub vec_push: u64,
}

impl Builder {
    /// The builder for `target` in `image`, whose `MenuItem` is `item_size`
    /// bytes, as [`Menu::resolve`] found it.
    ///
    /// It is the one function that loads each of [`Target::strings`],
    /// itself or within two calls, keeps its second argument from
    /// its first instructions, and pushes items of `item_size` bytes.
    pub fn resolve(image: &Image<'_>, target: Target, item_size: usize) -> Result<Self> {
        let found: Vec<(u64, Result<u64>)> = functions_reaching(image, target.strings(), 2)
            .into_iter()
            .map(|f| {
                let push = if keeps_arg(image, f, 1) {
                    most_called_push(image, f, item_size)
                } else {
                    Err(anyhow::anyhow!("{f:#x} doesn't keep its second argument"))
                };
                (f, push)
            })
            .collect();
        let builders: Vec<(u64, u64)> = found
            .iter()
            .filter_map(|(f, p)| Some((*f, *p.as_ref().ok()?)))
            .collect();
        let (build_fn, vec_push) = match builders[..] {
            [one] => one,
            [] => match &found[..] {
                [] => bail!("no {target:?} menu builder loads {:?}", strings(target)),
                [(_, Err(e)), ..] => bail!("no {target:?} menu builder: {e:#}"),
                _ => bail!("no {target:?} menu builder"),
            },
            ref many => bail!("{} {target:?} menu builders: {many:x?}", many.len()),
        };
        Ok(Self {
            target,
            build_fn,
            vec_push,
        })
    }
}

/// The client's icon for each icon of the plugin contract, by the names in
/// the client's icon table. The contract's `note` has no notepad in the
/// client's set, so it is a file.
pub const CONTRACT_ICONS: &[(&str, &str)] = &[
    ("star", "Star"),
    ("bookmark", "Bookmark"),
    ("note", "File"),
    ("palette", "PaintPalette"),
    ("bolt", "Flash"),
    ("heart", "Heart"),
    ("bell", "Bell"),
    ("gear", "Settings"),
    ("link", "Link"),
    ("search", "MagnifyingGlass"),
    ("sparkle", "Sparkles"),
    ("eye", "Eye"),
    ("eye-off", "EyeSlash"),
    ("clock", "Clock"),
    ("pin", "Pin"),
    ("puzzle", "PuzzlePiece"),
    ("translate", "Language"),
    ("microphone", "Microphone"),
    ("headphones", "Headphones"),
    ("camera", "Camera"),
    ("shield", "Shield"),
    ("lock", "Lock"),
    ("user", "User"),
    ("users", "Group"),
    ("chat", "Chat"),
    ("reply", "ArrowAngleLeftUp"),
    ("copy", "Copy"),
    ("trash", "Trash"),
    ("edit", "Pencil"),
    ("check", "CheckmarkLarge"),
    ("cross", "XSmall"),
    ("info", "CircleInformation"),
    ("warning", "Warning"),
    ("download", "Download"),
    ("upload", "Upload"),
    ("globe", "GlobeEarth"),
    ("code", "AngleBrackets"),
    ("hash", "Hashmark"),
    ("at", "At"),
    ("smile", "Reaction"),
    ("image", "Image"),
    ("music", "Music"),
    ("play", "Play"),
    ("pause", "Pause"),
    ("screen", "Screen"),
    ("mobile", "MobilePhone"),
    ("browser", "Browser"),
    ("controller", "GameController"),
];

/// The icon a menu row passes `with_icon`, for each contract icon name.
///
/// The client's icons are the indices of its icon table, an array of
/// records sorted by name, each holding the name as a `&str`. The table is
/// found from the records of `CircleInformation`, and checked against the
/// client's own rows: Copy Message ID's icon is `Id` and Delete Message's
/// is `Trash`.
pub fn icons(image: &Image<'_>, menu: &Menu) -> Result<std::collections::BTreeMap<String, u16>> {
    let names = icon_names(image)?;
    let index = |name: &str| names.iter().position(|n| n == name);
    for (name, used) in [("Id", menu.id_icon), ("Trash", menu.trash_icon)] {
        if index(name) != Some(usize::from(used)) {
            bail!(
                "the client's rows use icon {used:#x} for {name}, the table has it at {:?}",
                index(name)
            );
        }
    }
    let mut out = std::collections::BTreeMap::new();
    for (contract, client) in CONTRACT_ICONS {
        let i = index(client).with_context(|| format!("no {client} icon for {contract}"))?;
        out.insert((*contract).to_string(), u16::try_from(i)?);
    }
    Ok(out)
}

/// The names in the client's icon table, in order.
pub(crate) fn icon_names(image: &Image<'_>) -> Result<Vec<String>> {
    const ANCHOR: &str = "CircleInformation";
    let name_at = |field: u64| -> Option<String> {
        let ptr = image.qword(field)?;
        let len = usize::try_from(image.qword(field + 8)?).ok()?;
        if !(1..64).contains(&len) {
            return None;
        }
        let bytes = image.read(ptr, len)?;
        bytes
            .iter()
            .all(u8::is_ascii_alphanumeric)
            .then(|| String::from_utf8_lossy(bytes).into_owned())
    };
    let mut tables = Vec::new();
    for at in image.find(ANCHOR.as_bytes()) {
        for field in image.find(&at.to_le_bytes()) {
            if name_at(field).as_deref() != Some(ANCHOR) {
                continue;
            }
            // The stride: the nearest record after it whose name sorts after.
            let Some(stride) = (0x10..0x100).step_by(8).find(|&s| {
                matches!((name_at(field + s), name_at(field + 2 * s)),
                    (Some(a), Some(b)) if a.as_str() > ANCHOR && b > a)
            }) else {
                continue;
            };
            let mut first = field;
            while name_at(first - stride).is_some() {
                first -= stride;
            }
            let mut names = Vec::new();
            let mut f = first;
            while let Some(n) = name_at(f) {
                names.push(n);
                f += stride;
            }
            if names.len() > 100 && names.windows(2).all(|w| w[0] < w[1]) {
                tables.push(names);
            }
        }
    }
    tables.dedup();
    match tables.len() {
        1 => Ok(tables.pop().unwrap_or_default()),
        0 => bail!("no sorted icon table holds {ANCHOR}"),
        n => bail!("{n} icon tables hold {ANCHOR}"),
    }
}

fn strings(target: Target) -> Vec<String> {
    target
        .strings()
        .iter()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// Whether the first 24 instructions at `start` keep argument `n` before
/// anything else writes its register: `mov reg, arg`, or a spill to the
/// frame, `mov [rbp|rsp + d], arg`. Build 2498's user menu builder only
/// spills it.
fn keeps_arg(image: &Image<'_>, start: u64, n: usize) -> bool {
    let Some(arg) = image.arg_register(n) else {
        return true;
    };
    let Some(code) = image.read(start, 0x80) else {
        return false;
    };
    for insn in Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .take(24)
    {
        let kept_in = match insn.op0_kind() {
            OpKind::Register => true,
            OpKind::Memory => matches!(insn.memory_base(), Register::RBP | Register::RSP),
            _ => false,
        };
        if insn.mnemonic() == Mnemonic::Mov
            && kept_in
            && insn.op1_kind() == OpKind::Register
            && insn.op1_register() == arg
        {
            return true;
        }
        if insn.op0_kind() == OpKind::Register && insn.op0_register().full_register() == arg {
            return false;
        }
    }
    false
}

/// The callee of the function at `start` called most often whose stride is
/// `item_size`: its `Vec<MenuItem>::push`.
fn most_called_push(image: &Image<'_>, start: u64, item_size: usize) -> Result<u64> {
    let flow = image
        .flow(start)
        .with_context(|| format!("the menu builder {start:#x} has no extent"))?;
    let mut counts: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
    for target in flow.calls.iter().filter_map(|c| c.target) {
        *counts.entry(target).or_default() += 1;
    }
    let mut by_count: Vec<(u64, usize)> = counts.into_iter().collect();
    by_count.sort_by_key(|&(t, n)| (std::cmp::Reverse(n), t));
    by_count
        .into_iter()
        .map(|(t, _)| t)
        .find(|&t| {
            image
                .function(t)
                .is_some_and(|(s, e)| e - s < 0x100 && s == t)
                && push_stride(image, t).is_ok_and(|s| s == item_size)
        })
        .with_context(|| format!("no push of {item_size:#x}-byte items in {start:#x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(lines: &[&str]) -> Vec<u8> {
        let s: String = lines.concat();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Delete Message's and Copy Message ID's rows on build 2.0.100825, in
    /// the function that builds a row for an action, with its calls aimed
    /// at stubs. Each row starts at the call that chooses its label. Delete
    /// Message's jumps to a tail it shares with other rows, then back to the
    /// copy out Copy Message ID's falls into.
    #[test]
    fn rows_are_read_along_their_paths() {
        let code = hex(&[
            "4889cb",           // mov rbx, rcx
            "488dac2480000000", // lea rbp, [rsp + 0x80]
            "b218",             // mov dl, 0x18
            "e8f0000000",       // call label
            "488db590080000",   // lea rsi, [rbp + 0x890]
            "4889f1",           // mov rcx, rsi
            "4c89f2",           // mov rdx, r14
            "4d89f8",           // mov r8, r15
            "4989f9",           // mov r9, rdi
            "e8d9000000",       // call ctor
            "4c8d05dcd9910d",   // lea r8, [rip + text]
            "488dbd40060000",   // lea rdi, [rbp + 0x640]
            "6a06",             // push 6
            "4159",             // pop r9
            "4889f9",           // mov rcx, rdi
            "4889f2",           // mov rdx, rsi
            "e8bd000000",       // call with_id
            "488db520020000",   // lea rsi, [rbp + 0x220]
            "4889f1",           // mov rcx, rsi
            "4889fa",           // mov rdx, rdi
            "6641b88102",       // mov r8w, 0x281
            "e973000000",       // jmp delete_tail
            "b21c",             // mov dl, 0x1c
            "e89d000000",       // call label
            "488db590080000",   // lea rsi, [rbp + 0x890]
            "4889f1",           // mov rcx, rsi
            "4c89f2",           // mov rdx, r14
            "4d89f8",           // mov r8, r15
            "4989f9",           // mov r9, rdi
            "e886000000",       // call ctor
            "4c8d059715920d",   // lea r8, [rip + text]
            "488dbd40060000",   // lea rdi, [rbp + 0x640]
            "6a07",             // push 7
            "4159",             // pop r9
            "4889f9",           // mov rcx, rdi
            "4889f2",           // mov rdx, rsi
            "e86a000000",       // call with_id
            "4889f1",           // mov rcx, rsi
            "4889fa",           // mov rdx, rdi
            "6641b85b01",       // mov r8w, 0x15b
            "e85b000000",       // call with_icon
            "488d8d30040000",   // lea rcx, [rbp + 0x430]
            "4889f2",           // mov rdx, rsi
            "41b001",           // mov r8b, 1
            "e84a000000",       // call option
            "488db530040000",   // lea rsi, [rbp + 0x430]
            "b910020000",       // mov ecx, 0x210
            "4889df",           // mov rdi, rbx
            "f3a4",             // rep movsb
            "4889d8",           // mov rax, rbx
            "c3",               // ret
            "e82f000000",       // call with_icon
            "488dbd90080000",   // lea rdi, [rbp + 0x890]
            "4889f9",           // mov rcx, rdi
            "4889f2",           // mov rdx, rsi
            "41b001",           // mov r8b, 1
            "e81b000000",       // call option
            "488d8d30040000",   // lea rcx, [rbp + 0x430]
            "4889fa",           // mov rdx, rdi
            "41b002",           // mov r8b, 2
            "e80a000000",       // call with_color
            "e9baffffff",       // jmp copy_tail
            "c3",               // ret: label
            "c3",               // ret: ctor
            "c3",               // ret: with_id
            "c3",               // ret: with_icon
            "c3",               // ret: option
            "c3",               // ret: with_color
        ]);
        let row = |from| {
            let path =
                crate::flow::read_along(crate::Abi::Win64, &code, 0x1000, from, &|_| None).unwrap();
            Row::along(&path, from).unwrap()
        };
        let (delete, copy) = (row(0x100d), row(0x1060));
        assert_eq!(
            (delete.ctor, delete.with_id, delete.with_icon, delete.icon),
            (0x1103, 0x1104, 0x1105, 0x281)
        );
        assert_eq!(delete.options, [(0x1106, 1), (0x1107, 2)]);
        assert_eq!((copy.icon, &copy.options[..]), (0x15b, &[(0x1106, 1)][..]));
        assert_eq!(delete.end, End::Returned(0x210));
        assert_eq!(copy.end, End::Returned(0x210));
        // Every row passes the option at 0x1106. Only Delete Message's
        // passes a colour.
        assert_eq!(colour(&copy, &delete).unwrap(), (0x1107, 2));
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
        let m = Menu::resolve(&image).unwrap();
        assert_eq!(m.build_fn - image.base(), 0x2816d4c);
        assert_eq!((m.item_size, m.props, m.action_tag), (0x1f8, 0x20, 2));
        assert_eq!((m.on_click_tag, m.on_click), (0x8, 0x10));
        assert_eq!((m.message_id, m.channel_id), (0x88, 0x80));
        let rva = |t| {
            let b = Builder::resolve(&image, t, m.item_size).unwrap();
            (b.build_fn - image.base(), b.vec_push - image.base())
        };
        assert_eq!(rva(Target::User), (0x4a16cc9, 0x49c2fc1));
        assert_eq!(rva(Target::Channel), (0x50c0910, 0x5021990));
        assert_eq!(rva(Target::Guild), (0x458fe71, 0x4571269));
        assert_eq!((m.danger, m.id_icon, m.trash_icon), (2, 0x15b, 0x280));
        let icons = icons(&image, &m).unwrap();
        assert_eq!(icons.len(), CONTRACT_ICONS.len());
        // The client's own Reply, Copy Text and Delete Message rows.
        assert_eq!(
            (icons["reply"], icons["copy"], icons["trash"]),
            (0x16, 0x99, 0x280)
        );
    }
}
