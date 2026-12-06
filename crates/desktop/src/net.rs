//! The client's REST transport and its gateway, found by code shape.
//!
//! Every REST request the client makes goes through one function,
//! `ReqwestTransport::send(&self, request) -> Pin<Box<dyn Future>>`, a
//! function that loads `a host file body needs the host's transport`, and
//! of those the one that reads a request and boxes its future.
//! It takes the request by pointer and owns it: the headers (an
//! `http::HeaderMap`, `0x60` bytes) at its start, then the body, the URL and
//! the method. `send` copies the method `String` into a local and passes
//! its address as the third argument of the call that starts the `reqwest`
//! request. The URL is the other `String` it reads off the request
//! pointer. The body is the enum `send` dispatches on through a jump
//! table, a tag and then, for case 1, a `bytes::Bytes` `{vtable, ptr, len,
//! data}`. The tag is the case, except on build 2.0.100825, whose enum keeps
//! another variant's field in the tag's word: the case is the tag less 2,
//! and a tag below 2 is that variant's. A `Bytes` body is tag 3 there.
//!
//! `send` boxes its future in a small function that allocates it and forms
//! its vtable's address. The vtable's `poll(out, future, cx)` returns
//! a `Poll<Result<Response, Error>>` through `out`. A build whose `poll`
//! copies `0x80` bytes into `out` keeps the response's body in a `Vec<u8>`
//! after its `0x60`-byte headers, and its status, a `u16`, after that.
//! Pending is the tag `u64::MAX - 1` in the first word, and an error
//! `u64::MAX`.
//!
//! A build whose `poll` returns the response unbuffered (build 2498) stores
//! its body boxed, `{data, vtable}`, the vtable loaded with `lea` just
//! before the store. A second future reads that body into a `Vec<u8>`: its
//! `poll` starts by copying the whole response off the start of the future
//! (`mov ecx, size; rep movsb`), and its result has the `0x80`-byte layout
//! above. Its state is the byte its `poll` dispatches on, and 0 is
//! unresumed, with the response still at the future's start. The body
//! box's data pointer, the same in both, ties the two futures.
//!
//! The box's allocation goes through the client's `__rust_alloc(size,
//! align)`, and `__rust_dealloc(ptr, size, align)` hands the same allocator
//! static to its implementation, then counts the freed bytes down with
//! `lock sub`. Bodies rekindle replaces are allocated and freed with them.
//!
//! Gateway dispatches go through a table libdiscord builds once at start
//! from static slices of `{name: &str, handler}`, one slice per domain,
//! listed in descriptors `{domain: &str, id, slice: *const, len}` of 40
//! bytes. The table copies each handler pointer, so a handler swapped in
//! the slices after the table is built is never called. Each handler is
//! `handler(out, store, event, ctx) -> out`, with the dispatch's name and
//! its JSON as two `&str`s at the start of `event`. `Ok(())` is the tag
//! `u64::MAX - 1` in `out`'s first word.
//!
//! Frames the client sends go through its socket sink's `start_send(out,
//! sink, message) -> out`, the fifth slot of a `Sink` vtable. The function
//! that loads `gateway connect adopted the early socket` loads that vtable,
//! and its `start_send` alone loads `assertion failed: this.state.is_none()`.
//! A text frame is the message's tag 2 and a `String` after it.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};
use iced_x86::{
    Code, Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, Mnemonic,
    OpKind, Register,
};
use serde::Serialize;

use crate::flow::{Flow, Load, Value, ends, writes};
use crate::image::{Image, one_of};

const TRANSPORT_ANCHOR: &[u8] = b"a host file body needs the host's transport";
const ADOPT_ANCHOR: &[u8] = b"gateway connect adopted the early socket";
const START_SEND_PANIC: &[u8] = b"assertion failed: this.state.is_none()";
/// The event every build handles, which seeds the registry walk.
const SEED: &[u8] = b"MESSAGE_CREATE";
/// The dispatches the desktop crate handles itself, in a slice of its own
/// outside the registry: libdiscord's own table holds `READY`, but the
/// client never calls its handler, and `READY_SUPPLEMENTAL`, which follows
/// every `READY`, is the first dispatch of a new session that it does call.
const SESSION: [&[u8]; 2] = [b"READY_SUPPLEMENTAL", b"RESUMED"];

/// The size of `http::HeaderMap`, at the start of the request and of the
/// response.
pub const HEADER_MAP: usize = 0x60;
/// A `String`'s size, and a `Bytes`'.
const STRING: usize = 0x18;
const BYTES: usize = 0x20;
/// The size of `poll`'s result when the body is a `Vec`.
pub const BUFFERED_RESULT: usize = 0x80;
/// `Poll::Pending`, and `Ok(())` from a gateway handler or a sink.
pub const PENDING: u64 = u64::MAX - 1;
/// The size of a gateway registry entry and of a domain descriptor.
const ENTRY: u64 = 24;
const DESCRIPTOR: u64 = 40;
/// The slot of `start_send` in a `Sink` vtable.
const START_SEND_SLOT: u64 = 32;
/// The text frame's tag in the sink's message.
pub const TEXT_FRAME: u64 = 2;
/// The case of the body's jump table that reads a `Bytes`.
const BYTES_CASE: u64 = 1;

/// Where the request `send` takes keeps the fields rekindle reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RequestLayout {
    /// The body's tag; a `Bytes` follows it when the tag is `bytes_tag`.
    pub body: usize,
    /// The URL `String`, `{cap, ptr, len}`.
    pub url: usize,
    /// The `http::Method`.
    pub method: usize,
    /// The tag of a body that holds a `Bytes`: 1, and 3 on build 2.0.100825.
    pub bytes_tag: u64,
}

/// Where `poll`'s result keeps the response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ResponseLayout {
    /// The body `Vec<u8>`, `{cap, ptr, len}`.
    pub body: usize,
    /// The `u16` status.
    pub status: usize,
}

/// The future that reads an unbuffered response's body into a `Vec<u8>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ReadFuture {
    /// Its `poll`, called directly.
    pub poll: u64,
    /// The byte `poll` dispatches on; 0 holds the response at the start.
    pub state: usize,
    /// The body box's data pointer in the response.
    pub body_box: usize,
}

/// The REST transport.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Transport {
    /// `ReqwestTransport::send`.
    pub send: u64,
    pub request: RequestLayout,
    /// `SendFuture::poll`, and every vtable slot that holds it.
    pub poll: u64,
    pub poll_slots: Vec<u64>,
    /// The layout of the result with the body in a `Vec`: `poll`'s, or the
    /// read future's when there is one.
    pub response: ResponseLayout,
    /// The future that buffers the body, when `poll` doesn't.
    pub read: Option<ReadFuture>,
    /// `__rust_alloc(size, align)` and `__rust_dealloc(ptr, size, align)`.
    pub alloc: u64,
    pub dealloc: u64,
    /// `bytes`' `STATIC_VTABLE`, which `Bytes::from_static` gives a
    /// `Bytes`: its drop does nothing and its clone copies the pointer.
    pub static_bytes: u64,
    /// `bytes`' `PROMOTABLE_EVEN_VTABLE` and `PROMOTABLE_ODD_VTABLE`, for
    /// a `Bytes` that owns a buffer from the client's allocator.
    pub even_bytes: u64,
    pub odd_bytes: u64,
}

/// One gateway event's handler and the slices' slots that hold it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Handler {
    pub name: String,
    pub handler: u64,
    /// The handler fields, one per copy of the slices.
    pub slots: Vec<u64>,
}

/// The gateway: incoming dispatches' handlers and the outgoing sink.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gateway {
    pub handlers: Vec<Handler>,
    /// The sink's `start_send`, and every vtable slot that holds it.
    pub start_send: u64,
    pub start_send_slots: Vec<u64>,
}

fn decode(code: &[u8], ip: u64) -> Vec<Instruction> {
    decoded(code, ip).collect()
}

/// [`decode`], one instruction at a time, for a caller that stops early.
fn decoded(code: &[u8], ip: u64) -> impl Iterator<Item = Instruction> {
    Decoder::with_ip(64, code, ip, DecoderOptions::NONE)
        .into_iter()
        .take_while(|i| !i.is_invalid())
}

fn function_code(image: &Image<'_>, what: &str, va: u64) -> Result<(u64, u64, Vec<Instruction>)> {
    let (start, end) = image.function_named(what, va)?;
    let code = image
        .read(start, usize::try_from(end - start)?)
        .with_context(|| format!("{what} at {start:#x} is unmapped"))?;
    Ok((start, end, decode(code, start)))
}

fn is_start(image: &Image<'_>, va: u64) -> bool {
    image.function(va).is_some_and(|(s, _)| s == va)
}

/// The `lea r, [rip + x]` targets in `insns`.
fn rip_leas(insns: &[Instruction]) -> impl Iterator<Item = (Register, u64)> + '_ {
    insns
        .iter()
        .filter(|i| i.mnemonic() == Mnemonic::Lea && i.memory_base() == Register::RIP)
        .map(|i| (i.op0_register(), i.ip_rel_memory_address()))
}

/// The immediate operand `n` of `i`, sign-extended, if it is one.
fn imm(i: &Instruction, n: u32) -> Option<u64> {
    matches!(
        i.op_kind(n),
        OpKind::Immediate8
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate64
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32
            | OpKind::Immediate8to64
            | OpKind::Immediate32to64
    )
    .then(|| i.immediate(n))
}

/// A memory operand's displacement as an offset into its base.
fn disp(i: &Instruction) -> Option<usize> {
    usize::try_from(i.memory_displacement64() as i64).ok()
}

/// Whether load `b` reads `k` bytes past what load `a` reads, off the same
/// pointer.
fn past(a: &Load, b: &Load, k: i64) -> bool {
    if a.base == b.base {
        return b.disp == a.disp + k;
    }
    match (a.base.offset(a.disp), b.base.offset(b.disp)) {
        (Value::Unknown, _) | (_, Value::Unknown) => false,
        (x, y) => x.offset(k) == y,
    }
}

/// The `String`s `send` copies into a local whose address it passes as a
/// call's third argument, with no call or copy taking the local between the
/// copy and the call. The local's first 16 bytes are the last 16-byte
/// store into it, of the 16-byte load just before that, or two 8-byte
/// stores of two loads 8 bytes apart. Its third word is an 8-byte store of
/// the word 16 bytes past the first, and its fourth not the word after
/// that. As the first loads.
fn argument_copies(flow: &Flow) -> Vec<&Load> {
    let mut out: Vec<&Load> = Vec::new();
    for c in &flow.calls {
        let slot @ Value::Stack(_) = c.arg(2) else {
            continue;
        };
        let into = |at: Value| {
            flow.stores
                .iter()
                .rev()
                .find(|st| st.at < c.at && st.base.offset(st.disp) == at)
        };
        let word = |at: Value| {
            into(at)
                .filter(|st| st.width == 8)
                .and_then(|st| flow.load(st.value))
                .filter(|l| l.width == 8)
        };
        let Some(st) = into(slot) else { continue };
        let head = match st.width {
            16 => flow
                .loads
                .iter()
                .rev()
                .find(|l| l.at < st.at && l.width == 16),
            8 => word(slot).filter(|&h| word(slot.offset(8)).is_some_and(|l| past(h, l, 8))),
            _ => None,
        };
        let Some(head) = head else { continue };
        let first = st.at.min(into(slot.offset(0x10)).map_or(st.at, |w| w.at));
        let reused = flow
            .calls
            .iter()
            .any(|o| (first..c.at).contains(&o.at) && o.args.contains(&slot))
            || flow
                .copies
                .iter()
                .any(|o| (first..c.at).contains(&o.at) && o.dst == slot);
        // Three words, not the first three of a `Bytes`' four.
        let len = word(slot.offset(0x10)).is_some_and(|l| past(head, l, 0x10))
            && !word(slot.offset(0x18)).is_some_and(|l| past(head, l, 0x18));
        if len && !reused && !out.iter().any(|o| o.at == head.at) {
            out.push(head);
        }
    }
    out
}

/// A `String` field read straight off the request pointer: a `movups xmm,
/// [req+d]` or two words for the pointer and capacity, with a `mov r,
/// [req+d+0x10]` for the length. Returns the base register and `d` of each.
fn string_reads(insns: &[Instruction]) -> Vec<(Register, usize)> {
    let is_base = |r: Register| {
        !matches!(
            r,
            Register::RIP | Register::RBP | Register::RSP | Register::None
        )
    };
    let mut heads = Vec::new();
    let mut lens = BTreeSet::new();
    for insn in insns {
        if insn.op1_kind() == OpKind::Memory
            && is_base(insn.memory_base())
            && insn.memory_index() == Register::None
            && let Some(d) = disp(insn)
        {
            if insn.mnemonic() == Mnemonic::Movups && insn.op0_kind() == OpKind::Register {
                heads.push((insn.memory_base(), d));
            } else if insn.mnemonic() == Mnemonic::Mov
                && insn.op0_kind() == OpKind::Register
                && insn.memory_size().size() == 8
            {
                lens.insert((insn.memory_base(), d));
            }
        }
    }
    // A build may read the pointer and the capacity as two words.
    let pairs: Vec<(Register, usize)> = lens
        .iter()
        .filter(|&&(b, d)| lens.contains(&(b, d + 8)))
        .copied()
        .collect();
    heads
        .into_iter()
        .chain(pairs)
        .filter(|&(b, d)| lens.contains(&(b, d + 0x10)))
        .collect()
}

/// The method's and the URL's offsets. The method is the `String` copied
/// into a local for a call's third argument. The URL is the other `String`
/// read off the same register: the method and the URL are the request's
/// last two fields, so the URL is the highest `String` read that is not
/// the method (the body's `Bytes`, which reads the same way, sits below
/// both).
fn method_and_url(flow: &Flow, insns: &[Instruction]) -> Result<(usize, usize)> {
    let copies = argument_copies(flow);
    let mut methods: Vec<(Register, usize)> = copies
        .iter()
        .filter_map(|l| {
            let i = insns.iter().find(|i| i.ip() == l.at)?;
            Some((i.memory_base(), disp(i)?))
        })
        .collect();
    methods.sort_unstable();
    methods.dedup();
    let (base, method) = one_of("the request method copied for a call", &methods)?;
    let url = string_reads(insns)
        .into_iter()
        .filter(|&(b, d)| b == base && d != method)
        .map(|(_, d)| d)
        .max()
        .context("send copies no method and URL off the request pointer")?;
    Ok((method, url))
}

/// How the tag the body holds picks a case of `send`'s jump table: the
/// case is the tag less `start`, or `below` for a tag under `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Dispatch {
    start: u64,
    /// The variant whose own field is the tag's word, when the enum keeps
    /// one there.
    below: Option<u64>,
}

/// How the tag loaded from `[ptr]` (the pointer held in `ptr`) indexes a
/// jump table, if it does. The load is the first after `from` before `ptr`
/// stops holding the pointer ([`ends`](crate::flow::ends)), and the dispatch reads what the
/// load gave until no register holds it. The tag indexes it
/// itself, `mov t, [ptr]; movsxd r, [table + t*4]`, or as a niche-filled
/// enum's: `mov c, t; sub c, N` (or `add c, -N`, `lea c, [t - N]`), a case
/// set for the tags below `N` (`push D; pop i` or `mov i, D`), `cmovae i, c`
/// and `movsxd r, [table + i*4]`.
fn dispatches_on(insns: &[Instruction], from: usize, ptr: Register) -> Option<Dispatch> {
    /// What a register holds after the tag's load.
    #[derive(Clone, Copy)]
    enum Held {
        /// The tag less this.
        Tag(u64),
        Imm(u64),
        Case(Dispatch),
    }
    let mut info = InstructionInfoFactory::new();
    let load = |i: &Instruction| {
        i.mnemonic() == Mnemonic::Mov
            && i.op0_kind() == OpKind::Register
            && i.op1_kind() == OpKind::Memory
            && i.memory_base() == ptr
            && i.memory_displacement64() == 0
    };
    // The tag's load, before `ptr` changes or the code leaves for elsewhere.
    let at = from
        + insns[from..]
            .iter()
            .position(|i| load(i) || ends(&mut info, i, ptr))?;
    if !load(&insns[at]) {
        return None;
    }
    let mut held: BTreeMap<Register, Held> = BTreeMap::new();
    held.insert(insns[at].op0_register().full_register(), Held::Tag(0));
    let mut pushed = None;
    for i in &insns[at + 1..] {
        if !held.values().any(|h| !matches!(h, Held::Imm(_)))
            || !matches!(
                i.flow_control(),
                FlowControl::Next | FlowControl::ConditionalBranch
            )
        {
            break;
        }
        if i.mnemonic() == Mnemonic::Movsxd && i.memory_index_scale() == 4 {
            match held.get(&i.memory_index().full_register()) {
                Some(Held::Tag(0)) => {
                    return Some(Dispatch {
                        start: 0,
                        below: None,
                    });
                }
                Some(Held::Case(d)) => return Some(*d),
                _ => {}
            }
        }
        let dst = i.op0_register().full_register();
        let src = |n: u32| held.get(&i.op_register(n).full_register()).copied();
        let next = match (i.mnemonic(), i.op0_kind(), i.op1_kind()) {
            (Mnemonic::Mov, OpKind::Register, OpKind::Register) => src(1),
            (Mnemonic::Mov, OpKind::Register, _) => imm(i, 1).map(Held::Imm),
            (Mnemonic::Sub | Mnemonic::Add, OpKind::Register, _) => match (src(0), imm(i, 1)) {
                (Some(Held::Tag(n)), Some(by)) if i.mnemonic() == Mnemonic::Sub => {
                    Some(Held::Tag(n.wrapping_add(by)))
                }
                (Some(Held::Tag(n)), Some(by)) => Some(Held::Tag(n.wrapping_sub(by))),
                _ => None,
            },
            (Mnemonic::Lea, OpKind::Register, OpKind::Memory)
                if i.memory_index() == Register::None =>
            {
                match held.get(&i.memory_base().full_register()) {
                    Some(Held::Tag(n)) => {
                        Some(Held::Tag(n.wrapping_sub(i.memory_displacement64())))
                    }
                    _ => None,
                }
            }
            (Mnemonic::Pop, OpKind::Register, _) => pushed.take().map(Held::Imm),
            (Mnemonic::Cmovae, OpKind::Register, OpKind::Register) => match (src(0), src(1)) {
                (Some(Held::Imm(d)), Some(Held::Tag(n))) if n > 0 => Some(Held::Case(Dispatch {
                    start: n,
                    below: Some(d),
                })),
                _ => None,
            },
            _ => None,
        };
        pushed = (i.mnemonic() == Mnemonic::Push)
            .then(|| imm(i, 0))
            .flatten();
        held.retain(|&r, _| !writes(&mut info, i, r));
        if let Some(h) = next {
            held.insert(dst, h);
        }
    }
    None
}

/// The body's tag and how it picks its case: `lea r, [base + d]` whose `[r]`
/// indexes a jump table. The displacement `d` is the body's offset in the
/// request.
///
/// Build 2208 dereferences the pointer straight away. Later builds spill it
/// to the stack and reload it before the dispatch, so the first store of
/// the pointer to the frame before its register is written, a call or a
/// return, and that slot's reload, are followed too. Build 2498 spills it
/// at the next instruction, 2.0.100825 32 instructions on.
fn body_tag(insns: &[Instruction]) -> Result<(usize, Dispatch)> {
    let mut info = InstructionInfoFactory::new();
    let mut found = BTreeSet::new();
    for (k, lea) in insns.iter().enumerate() {
        if lea.mnemonic() != Mnemonic::Lea
            || lea.memory_base() == Register::RIP
            || lea.memory_base() == Register::RBP
            || lea.memory_base() == Register::RSP
            || lea.memory_index() != Register::None
        {
            continue;
        }
        let r = lea.op0_register();
        let Some(d) = disp(lea) else { continue };
        if let Some(how) = dispatches_on(insns, k + 1, r) {
            found.insert((d, how));
            continue;
        }
        let spill = insns[k + 1..]
            .iter()
            .take_while(|i| {
                !matches!(i.mnemonic(), Mnemonic::Call | Mnemonic::Ret) && !writes(&mut info, i, r)
            })
            .find(|i| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op0_kind() == OpKind::Memory
                    && matches!(i.memory_base(), Register::RBP | Register::RSP)
                    && i.op1_kind() == OpKind::Register
                    && i.op1_register() == r
            });
        let Some(spill) = spill else { continue };
        let (slot_base, slot_disp) = (spill.memory_base(), spill.memory_displacement64());
        for (j, reload) in insns.iter().enumerate().skip(k + 1) {
            if reload.mnemonic() == Mnemonic::Mov
                && reload.op0_kind() == OpKind::Register
                && reload.op1_kind() == OpKind::Memory
                && reload.memory_base() == slot_base
                && reload.memory_displacement64() == slot_disp
                && let Some(how) = dispatches_on(insns, j + 1, reload.op0_register())
            {
                found.insert((d, how));
                break;
            }
        }
    }
    let found: Vec<(usize, Dispatch)> = found.into_iter().collect();
    one_of("the request body's tag", &found)
}

/// The tag of a body whose case is [`BYTES_CASE`]. A `Bytes` whose own field
/// is the tag's word has no tag of its own.
fn bytes_tag(how: Dispatch) -> Result<u64> {
    if how.below == Some(BYTES_CASE) {
        bail!("the body's `Bytes` keeps its enum's niche in the tag's word");
    }
    Ok(BYTES_CASE + how.start)
}

fn request_layout(flow: &Flow, insns: &[Instruction]) -> Result<RequestLayout> {
    let (method, url) = method_and_url(flow, insns)?;
    let (body, how) = body_tag(insns)?;
    let bytes_tag = bytes_tag(how)?;
    let mut fields = [
        (0, HEADER_MAP),
        (body, 8 + BYTES),
        (url, STRING),
        (method, STRING),
    ];
    fields.sort_unstable();
    if fields.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) || fields.iter().any(|f| f.0 % 8 != 0) {
        bail!("body {body:#x}, URL {url:#x} and method {method:#x} overlap");
    }
    Ok(RequestLayout {
        body,
        url,
        method,
        bytes_tag,
    })
}

/// `(boxer, poll vtable)`: the small callee of `send` that forms the
/// address of a future's vtable, a drop, a size, an alignment of 8 and a
/// `poll`.
fn future_vtable(image: &Image<'_>, send: &Flow) -> Result<(u64, u64)> {
    let mut found = BTreeSet::new();
    for callee in send.calls.iter().filter_map(|c| c.target) {
        let Some((start, _)) = image
            .function(callee)
            .filter(|&(s, e)| s == callee && e - s <= 0x80)
        else {
            continue;
        };
        let Some(flow) = image.flow(start) else {
            continue;
        };
        for &(_, vtable) in &flow.addrs {
            let words: Option<Vec<u64>> = (0..4).map(|k| image.qword(vtable + 8 * k)).collect();
            if let Some([drop, size, align, poll]) =
                words.as_deref().map(|w| [w[0], w[1], w[2], w[3]])
                && is_start(image, drop)
                && is_start(image, poll)
                && (0x100..=0x4000).contains(&size)
                && align == 8
            {
                found.insert((start, vtable));
            }
        }
    }
    let found: Vec<(u64, u64)> = found.into_iter().collect();
    one_of("the future send boxes", &found)
}

/// Where a `poll(out, future, cx)` keeps `out`: the registers it copies
/// the first argument's register into, and the stack slots it spills
/// either to, among its first instructions.
struct Out {
    regs: Vec<Register>,
    slots: Vec<(Register, u64)>,
}

impl Out {
    fn of(image: &Image<'_>, insns: &[Instruction]) -> Option<Self> {
        let arg = image.arg_register(0)?;
        let mut out = Self {
            regs: Vec::new(),
            slots: Vec::new(),
        };
        for i in insns.iter().take(24) {
            if i.mnemonic() != Mnemonic::Mov || i.op1_kind() != OpKind::Register {
                continue;
            }
            let from = i.op1_register();
            if from != arg && !out.regs.contains(&from) {
                continue;
            }
            match i.op0_kind() {
                OpKind::Register => out.regs.push(i.op0_register()),
                OpKind::Memory
                    if matches!(i.memory_base(), Register::RSP | Register::RBP)
                        && i.memory_index() == Register::None =>
                {
                    out.slots.push((i.memory_base(), i.memory_displacement64()));
                }
                _ => {}
            }
        }
        (!out.regs.is_empty() || !out.slots.is_empty()).then_some(out)
    }

    /// Whether `reg` holds `out` at instruction `k`: a register `out` was
    /// copied into, or one loaded from `out`'s copy, or from a slot it was
    /// spilled to, by the last instruction of the 64 before `k` that
    /// writes it, with no call in between.
    fn holds(&self, insns: &[Instruction], k: usize, reg: Register) -> bool {
        if self.regs.contains(&reg) {
            return true;
        }
        let last = insns[k.saturating_sub(64)..k].iter().rev().find(|i| {
            i.mnemonic() == Mnemonic::Call
                || (i.op0_kind() == OpKind::Register && i.op0_register().full_register() == reg)
        });
        last.is_some_and(|i| {
            i.mnemonic() == Mnemonic::Mov
                && match i.op1_kind() {
                    OpKind::Register => self.regs.contains(&i.op1_register()),
                    OpKind::Memory => self
                        .slots
                        .contains(&(i.memory_base(), i.memory_displacement64())),
                    _ => false,
                }
        })
    }

    /// Whether the memory operand of instruction `k` is `[out + d]`.
    fn base_of(&self, insns: &[Instruction], k: usize) -> bool {
        let i = &insns[k];
        i.memory_index() == Register::None && self.holds(insns, k, i.memory_base())
    }
}

/// Whether `insns` store `PENDING` to `[out]`, as an immediate or from a
/// register just loaded with it (`push -2; pop r`).
fn stores_pending(insns: &[Instruction], out: &Out) -> bool {
    insns.iter().enumerate().any(|(k, i)| {
        if i.op0_kind() != OpKind::Memory
            || i.memory_displacement64() != 0
            || !out.base_of(insns, k)
        {
            return false;
        }
        if imm(i, 1) == Some(PENDING) {
            return true;
        }
        let r = i.op1_register().full_register();
        let before = &insns[k.saturating_sub(3)..k];
        i.op1_kind() == OpKind::Register
            && before
                .iter()
                .any(|p| p.mnemonic() == Mnemonic::Push && imm(p, 0) == Some(PENDING))
            && before
                .iter()
                .any(|p| p.mnemonic() == Mnemonic::Pop && p.op0_register() == r)
    })
}

/// The response's layout, from the size `poll` copies into its result.
fn response_layout(image: &Image<'_>, insns: &[Instruction]) -> Result<ResponseLayout> {
    let out = Out::of(image, insns).context("poll keeps no copy of its result pointer")?;
    // `mov ecx, size` and `rep movsb` with `rdi` holding `out`.
    let copies: Vec<u64> = insns
        .iter()
        .enumerate()
        .filter(|(k, i)| {
            i.code() == Code::Movsb_m8_m8
                && i.has_rep_prefix()
                && out.holds(insns, *k, Register::RDI)
        })
        .filter_map(|(k, _)| {
            insns[k.saturating_sub(4)..k].iter().rev().find_map(|i| {
                (i.mnemonic() == Mnemonic::Mov && i.op0_register() == Register::ECX)
                    .then(|| imm(i, 1))
                    .flatten()
            })
        })
        .collect();
    let pending = stores_pending(insns, &out);
    match copies.as_slice() {
        [size, ..]
            if *size == BUFFERED_RESULT as u64 && copies.iter().all(|s| s == size) && pending =>
        {
            Ok(ResponseLayout {
                body: HEADER_MAP,
                status: HEADER_MAP + STRING,
            })
        }
        _ => bail!(
            "poll copies {copies:#x?} bytes into its result; only a {BUFFERED_RESULT:#x}-byte \
             result with the body in a Vec is read"
        ),
    }
}

/// `(size, body box)` of a response `poll` returns unbuffered: the body's
/// `{data, vtable}` is stored with the vtable just loaded by `lea`, and the
/// size is the end of the stores into the result around it, rounded up to
/// 8.
fn unbuffered_response(image: &Image<'_>, insns: &[Instruction]) -> Result<(usize, usize)> {
    let out = Out::of(image, insns).context("poll keeps no copy of its result pointer")?;
    let mut found = BTreeSet::new();
    for (k, lea) in insns.iter().enumerate() {
        if lea.mnemonic() != Mnemonic::Lea || lea.memory_base() != Register::RIP {
            continue;
        }
        let vtable = lea.ip_rel_memory_address();
        let words: Option<Vec<u64>> = (0..4).map(|n| image.qword(vtable + 8 * n)).collect();
        let Some([drop, size, align, method]) = words.as_deref().map(|w| [w[0], w[1], w[2], w[3]])
        else {
            continue;
        };
        if !(is_start(image, drop)
            && is_start(image, method)
            && (1..=0x1000).contains(&size)
            && [1, 2, 4, 8, 16].contains(&align))
        {
            continue;
        }
        let Some(store) = (k + 1..(k + 4).min(insns.len())).find(|&j| {
            let i = &insns[j];
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Memory
                && out.base_of(insns, j)
                && i.op1_kind() == OpKind::Register
                && i.op1_register() == lea.op0_register()
        }) else {
            continue;
        };
        let Some(at) = disp(&insns[store]).filter(|&d| d >= 8) else {
            continue;
        };
        let end = (k.saturating_sub(48)..(k + 16).min(insns.len()))
            .filter(|&j| insns[j].op0_kind() == OpKind::Memory && out.base_of(insns, j))
            .filter_map(|j| Some(disp(&insns[j])? + insns[j].memory_size().size()))
            .max()
            .unwrap_or(0);
        found.insert((end.next_multiple_of(8), at - 8));
    }
    let found: Vec<(usize, usize)> = found.into_iter().collect();
    one_of("the response's boxed body", &found)
}

/// The future that reads a `size`-byte response's body: the one `poll`
/// that first copies `size` bytes off its future's start (`mov ecx, size`
/// and `rep movsb` with `rsi` the future, the second argument), dispatches
/// on a byte of the future past them, and returns the buffered layout.
fn read_future(image: &Image<'_>, size: usize, body_box: usize) -> Result<ReadFuture> {
    let future = image
        .arg_register(1)
        .context("no register for the second argument")?;
    let mut mov = vec![0xb9];
    mov.extend_from_slice(&u32::try_from(size)?.to_le_bytes());
    let mut starts: Vec<u64> = image
        .find(&mov)
        .into_iter()
        .filter(|&at| image.is_code(at))
        .filter_map(|at| image.function(at).map(|f| f.0))
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let mut found = Vec::new();
    for start in starts {
        let Ok((_, _, insns)) = function_code(image, "a response reader", start) else {
            continue;
        };
        let Some(out) = Out::of(image, &insns) else {
            continue;
        };
        // The copy comes first: `rsi` still the future, or moved from its
        // register or a copy of it.
        let mut futures = vec![future];
        for i in insns.iter().take(24) {
            if i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Register
                && i.op1_kind() == OpKind::Register
                && i.op1_register() == future
            {
                futures.push(i.op0_register());
            }
        }
        let copies = insns.iter().take(32).enumerate().any(|(k, i)| {
            let before = &insns[..k];
            let rsi = before.iter().rev().find(|p| {
                p.op0_kind() == OpKind::Register
                    && p.op0_register().full_register() == Register::RSI
            });
            let from_future = match rsi {
                Some(p) => {
                    p.mnemonic() == Mnemonic::Mov
                        && p.op1_kind() == OpKind::Register
                        && futures.contains(&p.op1_register())
                }
                None => future == Register::RSI,
            };
            i.code() == Code::Movsb_m8_m8
                && i.has_rep_prefix()
                && from_future
                && before.iter().rev().take(4).any(|p| {
                    p.mnemonic() == Mnemonic::Mov
                        && p.op0_register() == Register::ECX
                        && imm(p, 1) == Some(size as u64)
                })
        });
        if !copies {
            continue;
        }
        let state = insns.iter().take(24).find_map(|i| {
            (i.mnemonic() == Mnemonic::Movzx
                && i.op1_kind() == OpKind::Memory
                && i.memory_base() == future
                && i.memory_size().size() == 1)
                .then(|| disp(i))
                .flatten()
        });
        let status = insns.iter().enumerate().any(|(k, i)| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Memory
                && disp(i) == Some(HEADER_MAP + STRING)
                && i.memory_size().size() == 2
                && out.base_of(&insns, k)
        });
        if let Some(state) = state
            && state >= size
            && status
            && stores_pending(&insns, &out)
        {
            found.push(ReadFuture {
                poll: start,
                state,
                body_box,
            });
        }
    }
    one_of("the future that reads the response's body", &found)
}

/// `__rust_alloc(size, align)`: a call under the box helper, one or two
/// levels down, whose alignment is 8 or its caller's argument, and whose
/// first call is followed by `test al, al`.
fn allocator(image: &Image<'_>, boxer: u64) -> Result<u64> {
    let flow = image.flow(boxer).context("the future's box")?;
    let mut frontier: Vec<u64> = flow.calls.iter().filter_map(|c| c.target).collect();
    for _ in 0..2 {
        let mut found = BTreeSet::new();
        let mut next = Vec::new();
        for f in frontier {
            let Some((start, end)) = image.function(f) else {
                continue;
            };
            if start != f || end - f > 0x100 {
                continue;
            }
            let Some(body) = image.flow(f) else { continue };
            for c in &body.calls {
                let Some(t) = c.target else { continue };
                // Build 2208 passes the alignment as 8; build 2498's helper
                // takes it from its caller.
                let aligned = matches!(c.arg(1), Value::Imm(8) | Value::Entry(_, 0));
                if aligned && checks_allocator(image, t) {
                    found.insert(t);
                }
                next.push(t);
            }
        }
        match found.len() {
            0 => frontier = next,
            1 => return Ok(found.into_iter().next().unwrap_or_default()),
            _ => bail!("{} candidates for __rust_alloc: {found:#x?}", found.len()),
        }
    }
    bail!("no __rust_alloc under the future's box")
}

/// Whether the first call of the function at `f`, within its first 32
/// bytes, is followed by `test al, al`.
fn checks_allocator(image: &Image<'_>, f: u64) -> bool {
    let len = image
        .function(f)
        .map_or(0x20, |(s, e)| if s == f { (e - f).min(0x20) } else { 0x20 });
    let Some(code) = image.read(f, usize::try_from(len).unwrap_or(0)) else {
        return false;
    };
    let insns = decode(code, f);
    insns
        .iter()
        .position(|i| i.mnemonic() == Mnemonic::Call)
        .and_then(|k| insns.get(k + 1))
        .is_some_and(|t| {
            t.mnemonic() == Mnemonic::Test
                && t.op0_register() == Register::AL
                && t.op1_register() == Register::AL
        })
}

/// The allocator static a shim hands its implementation as the first
/// argument.
fn allocator_static(image: &Image<'_>, shim: u64) -> Option<u64> {
    let flow = image.flow_leaf(shim, 0x40)?;
    flow.calls.iter().find_map(|c| c.arg(0).addr())
}

/// `__rust_dealloc`: the other shim within 64 KiB of `alloc` that hands `alloc`'s
/// static to its implementation and counts down with `lock sub`.
fn deallocator(image: &Image<'_>, alloc: u64) -> Result<u64> {
    let global = allocator_static(image, alloc).context("__rust_alloc loads no allocator")?;
    let mut found = BTreeSet::new();
    for (at, _) in image.leas_into(&[global]) {
        if at.abs_diff(alloc) > 0x10000 {
            continue;
        }
        let Some((start, end)) = image.function(at) else {
            continue;
        };
        if start == alloc
            || allocator_static(image, start) != Some(global)
            || checks_allocator(image, start)
        {
            continue;
        }
        let Some(body) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        let counts_down = decode(body, start)
            .iter()
            .any(|i| i.has_lock_prefix() && i.mnemonic() == Mnemonic::Sub);
        if counts_down {
            found.insert(start);
        }
    }
    let found: Vec<u64> = found.into_iter().collect();
    one_of("__rust_dealloc", &found)
}

/// Every aligned word in the data sections that holds one of `targets`, as
/// `(slot, target)`.
fn pointers_into(image: &Image<'_>, targets: &[u64]) -> Vec<(u64, u64)> {
    image.pointers_into(targets)
}

/// The slots, among `slots`, that are a vtable's first method: a drop, a
/// size within `sizes` and an alignment before them.
fn method_slots(
    image: &Image<'_>,
    slots: &[u64],
    offset: u64,
    sizes: std::ops::RangeInclusive<u64>,
) -> Vec<u64> {
    slots
        .iter()
        .copied()
        .filter(|&slot| {
            let vtable = slot - offset;
            matches!(
                (image.qword(vtable), image.qword(vtable + 8), image.qword(vtable + 16)),
                (Some(drop), Some(size), Some(align))
                    if is_start(image, drop) && sizes.contains(&size) && align.is_power_of_two() && align <= 64
            )
        })
        .collect()
}

/// True if `path` is `Ã¢â‚¬Â¦/channels/{id}/typing`, with or without a query.
#[must_use]
pub fn is_typing_path(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut seg = path.trim_end_matches('/').rsplit('/');
    seg.next() == Some("typing")
        && seg
            .next()
            .is_some_and(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit()))
        && seg.next() == Some("channels")
}

/// Find the REST transport.
pub fn transport(image: &Image<'_>) -> Result<Transport> {
    // Build 2.0.3 has a copy of the string in each of 21 functions, most
    // of them futures that build a request inline. `send` is the one that
    // reads a request and boxes its future.
    let anchors = image.find(TRANSPORT_ANCHOR);
    if anchors.is_empty() {
        bail!("the transport's string: nothing found");
    }
    let mut loaders: Vec<u64> = image
        .leas_into(&anchors)
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    loaders.sort_unstable();
    loaders.dedup();
    let mut sends = Vec::new();
    let mut errors = Vec::new();
    for start in loaders {
        let shaped = (|| -> Result<_> {
            let (_, _, insns) = function_code(image, "send", start)?;
            let flow = image.flow(start).context("send's code")?;
            let request = request_layout(&flow, &insns)?;
            let (boxer, vtable) = future_vtable(image, &flow)?;
            Ok((start, request, boxer, vtable))
        })();
        match shaped {
            Ok(send) => sends.push(send),
            Err(e) => errors.push(format!("{start:#x}: {e:#}")),
        }
    }
    let (send, request, boxer, vtable) = match sends.as_slice() {
        [one] => *one,
        [] => bail!(
            "ReqwestTransport::send: no function that loads the transport's string reads a request: {}",
            errors.join("; ")
        ),
        many => bail!(
            "ReqwestTransport::send: {} candidates {:x?}",
            many.len(),
            many.iter().map(|s| s.0).collect::<Vec<_>>()
        ),
    };
    let poll = image
        .qword(vtable + 24)
        .context("the future's vtable is unmapped")?;
    let (_, _, poll_insns) = function_code(image, "poll", poll)?;
    let buffered = ResponseLayout {
        body: HEADER_MAP,
        status: HEADER_MAP + STRING,
    };
    let (response, read) = match response_layout(image, &poll_insns) {
        Ok(r) => (r, None),
        Err(e) => {
            let read = unbuffered_response(image, &poll_insns)
                .and_then(|(size, body_box)| read_future(image, size, body_box))
                .map_err(|u| e.context(format!("{u:#}")))?;
            (buffered, Some(read))
        }
    };
    let slots: Vec<u64> = pointers_into(image, &[poll])
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    let mut poll_slots = method_slots(image, &slots, 24, 0x100..=0x4000);
    if !poll_slots.contains(&(vtable + 24)) {
        poll_slots.push(vtable + 24);
    }
    poll_slots.sort_unstable();
    let alloc = allocator(image, boxer)?;
    let dealloc = deallocator(image, alloc)?;
    let static_bytes = static_bytes(image)?;
    let (even_bytes, odd_bytes) = promotable_bytes(image, dealloc)?;
    Ok(Transport {
        send,
        request,
        poll,
        poll_slots,
        response,
        read,
        alloc,
        dealloc,
        static_bytes,
        even_bytes,
        odd_bytes,
    })
}

/// `bytes`' `STATIC_VTABLE`: five methods whose `is_unique` is `xor eax,
/// eax; ret`, whose `drop` is a bare `ret`, each maybe in a frame (see
/// [`body`]), and whose `clone`, a leaf
/// without unwind data, writes a vtable with the same five methods into
/// the `Bytes` it returns. The vtable is a `const`, so the image holds
/// several copies; the one `clone` writes is returned, the lowest if there
/// is more than one such `clone`.
fn static_bytes(image: &Image<'_>) -> Result<u64> {
    let methods =
        |at: u64| -> Option<Vec<u64>> { (0..5).map(|k| image.qword(at + 8 * k)).collect() };
    let starts = |va: u64, first: &[u8]| {
        image.is_code(va) && image.read(va, 1).is_some_and(|b| first.contains(&b[0]))
    };
    let code: Vec<(u64, u64)> = image.text().iter().map(|&(s, e)| (s, e - 1)).collect();
    let mut found = BTreeSet::new();
    for at in image.slots_holding(&code, 24, 40) {
        if let Some(w) = methods(at)
            && starts(w[3], &[0x31, 0x55])
            && starts(w[4], &[0xc3, 0x55])
            && returns_zero(image, w[3])
            && body(image, w[4], 4).len() == 1
        {
            for (_, t) in rip_leas(&straight(image, w[0], 24)) {
                if methods(t).as_ref() == Some(&w) {
                    found.insert(t);
                }
            }
        }
    }
    // A build that copies the methods into more than one codegen unit
    // (macOS) has a working table for each copy.
    found
        .first()
        .copied()
        .context("bytes' STATIC_VTABLE: nothing found")
}

/// Five code pointers at `at`, as a `bytes` vtable holds.
fn bytes_vtable(image: &Image<'_>, text: &[(u64, u64)], at: u64) -> Option<[u64; 5]> {
    let mut w = [0u64; 5];
    for (k, slot) in w.iter_mut().enumerate() {
        let p = image.qword(at + 8 * k as u64)?;
        if !text.iter().any(|&(s, e)| (s..e).contains(&p)) {
            return None;
        }
        *slot = p;
    }
    Some(w)
}

/// The instructions at `va` up to the first `ret`, `int3` or unconditional
/// `jmp`, at most `max`.
fn straight(image: &Image<'_>, va: u64, max: usize) -> Vec<Instruction> {
    let mut out = Vec::new();
    for i in decoded(image.read(va, 16 * max).unwrap_or(&[]), va) {
        let end = matches!(i.mnemonic(), Mnemonic::Ret | Mnemonic::Int3 | Mnemonic::Jmp);
        if i.mnemonic() != Mnemonic::Int3 {
            out.push(i);
        }
        if end || out.len() >= max {
            break;
        }
    }
    out
}

/// Whether a frame push or pop: `push rbp`, `mov rbp, rsp`, `pop rbp`,
/// which a macOS build puts around even a leaf.
fn is_frame(i: &Instruction) -> bool {
    match i.mnemonic() {
        Mnemonic::Push | Mnemonic::Pop => i.op0_register() == Register::RBP,
        Mnemonic::Mov => {
            i.op0_kind() == OpKind::Register
                && i.op1_kind() == OpKind::Register
                && i.op0_register() == Register::RBP
                && i.op1_register() == Register::RSP
        }
        _ => false,
    }
}

/// [`straight`] without the frame.
fn body(image: &Image<'_>, va: u64, max: usize) -> Vec<Instruction> {
    let mut code = straight(image, va, max + 3);
    code.retain(|i| !is_frame(i));
    code
}

/// Whether the code at `va` is `xor eax, eax; ret`, maybe in a frame.
fn returns_zero(image: &Image<'_>, va: u64) -> bool {
    let code = body(image, va, 4);
    matches!(code.as_slice(), [x, r] if x.mnemonic() == Mnemonic::Xor
        && x.op0_register() == Register::EAX
        && x.op1_register() == Register::EAX
        && r.mnemonic() == Mnemonic::Ret)
}

/// The target of a direct branch, or of one through a GOT slot.
fn branch_target(image: &Image<'_>, i: &Instruction) -> Option<u64> {
    match i.op0_kind() {
        OpKind::NearBranch64 => Some(i.near_branch64()),
        OpKind::Memory if i.is_ip_rel_memory_operand() => image.got(i.ip_rel_memory_address()),
        _ => None,
    }
}

/// `promotable_is_unique(data: &AtomicPtr)`: it loads the data word, gives
/// true when its bit 0 is set (`KIND_VEC`), and otherwise compares the
/// `Shared`'s reference count with 1.
fn is_promotable_is_unique(image: &Image<'_>, va: u64) -> bool {
    let Some(data) = image.arg_register(0) else {
        return false;
    };
    let code = body(image, va, 12);
    let loads_data = code.first().is_some_and(|i| {
        i.mnemonic() == Mnemonic::Mov
            && i.op1_kind() == OpKind::Memory
            && i.memory_base() == data
            && i.memory_displacement64() == 0
    });
    let tests_bit_0 = code.iter().any(|i| {
        i.mnemonic() == Mnemonic::Test && i.op1_kind() == OpKind::Immediate8 && i.immediate8() == 1
    });
    loads_data
        && tests_bit_0
        && code.iter().any(|i| i.mnemonic() == Mnemonic::Sete)
        && code.last().is_some_and(|i| i.mnemonic() == Mnemonic::Ret)
}

/// Whether some branch of the drop at `drop` reaches `free_boxed_slice`, a
/// function that passes alignment 1, the third argument, to `dealloc`.
fn frees_with(image: &Image<'_>, drop: u64, dealloc: u64) -> bool {
    let Some(align) = image.arg_register(2) else {
        return false;
    };
    let mut code = Vec::new();
    for i in decoded(image.read(drop, 0x40).unwrap_or(&[]), drop) {
        if i.mnemonic() == Mnemonic::Int3 {
            break;
        }
        code.push(i);
    }
    code.iter()
        .filter(|i| i.op0_kind() == OpKind::NearBranch64)
        .any(|b| {
            let free = body(image, b.near_branch64(), 12);
            let align_1 = free.iter().any(|i| {
                i.op0_kind() == OpKind::Register
                    && i.op0_register().full_register() == align
                    && (imm(i, 1) == Some(1) || imm(i, 0) == Some(1))
            }) || free.windows(2).any(|w| {
                w[0].mnemonic() == Mnemonic::Push
                    && imm(&w[0], 0) == Some(1)
                    && w[1].mnemonic() == Mnemonic::Pop
                    && w[1].op0_register().full_register() == align
            });
            align_1
                && free.iter().any(|i| {
                    matches!(i.mnemonic(), Mnemonic::Jmp | Mnemonic::Call)
                        && branch_target(image, i) == Some(dealloc)
                })
        })
}

/// `bytes`' `PROMOTABLE_EVEN_VTABLE` and `PROMOTABLE_ODD_VTABLE`, which
/// `Bytes::from(Vec<u8>)` gives a `Bytes` that owns its buffer: the even
/// one for a buffer at an even address, with the data word the address
/// with bit 0 set, the odd one for an odd address, with the data word the
/// address. Their `drop` frees the buffer with `dealloc`, or drops a
/// reference once a clone shared it.
///
/// They are the two vtables of five code pointers that share their
/// `is_unique` ([`is_promotable_is_unique`]) and differ in every other
/// method, and whose `drop` reaches `free_boxed_slice` ([`frees_with`]).
/// The even one's `drop` clears bit 0 (`and r, -2`) before it frees. In
/// this build each `drop` takes the data word itself, not a reference to
/// it. Each vtable is a `const`, so the image may hold copies; the lowest
/// one the code loads with `lea`, or through a GOT slot, is returned.
fn promotable_bytes(image: &Image<'_>, dealloc: u64) -> Result<(u64, u64)> {
    let text = image.text();
    let mut unique: BTreeMap<u64, bool> = BTreeMap::new();
    let mut copies: BTreeMap<[u64; 5], Vec<u64>> = BTreeMap::new();
    let code: Vec<(u64, u64)> = text.iter().map(|&(s, e)| (s, e - 1)).collect();
    for at in image.slots_holding(&code, 0, 40) {
        if let Some(w) = bytes_vtable(image, &text, at)
            && *unique
                .entry(w[3])
                .or_insert_with(|| is_promotable_is_unique(image, w[3]))
            && frees_with(image, w[4], dealloc)
        {
            copies.entry(w).or_default().push(at);
        }
    }
    let tables: Vec<[u64; 5]> = copies.keys().copied().collect();
    let pair: Vec<([u64; 5], [u64; 5])> = tables
        .iter()
        .enumerate()
        .flat_map(|(k, a)| tables[k + 1..].iter().map(move |b| (*a, *b)))
        .filter(|(a, b)| a[3] == b[3] && [0, 1, 2, 4].iter().all(|&s| a[s] != b[s]))
        .collect();
    let (a, b) = one_of("bytes' two promotable vtables", &pair)?;
    let clears_bit_0 = |w: &[u64; 5]| {
        decode(image.read(w[4], 0x20).unwrap_or(&[]), w[4])
            .iter()
            .take_while(|i| i.mnemonic() != Mnemonic::Int3)
            .any(|i| i.mnemonic() == Mnemonic::And && imm(i, 1) == Some(u64::MAX - 1))
    };
    let (even, odd) = match (clears_bit_0(&a), clears_bit_0(&b)) {
        (true, false) => (a, b),
        (false, true) => (b, a),
        _ => bail!("can't tell bytes' even promotable vtable from its odd one"),
    };
    let loaded = |w: &[u64; 5]| -> Result<u64> {
        let at = &copies[w];
        let mut used: Vec<u64> = image.leas_into(at).into_iter().map(|(_, t)| t).collect();
        if used.is_empty() {
            used = got_loads(image, at);
        }
        used.sort_unstable();
        used.first()
            .copied()
            .with_context(|| format!("no code loads the vtable at {:#x}", at[0]))
    };
    Ok((loaded(&even)?, loaded(&odd)?))
}

/// The addresses among `targets` the code loads from a GOT slot, `mov r64,
/// [rip + slot]`, as a Linux build reaches a `const` in another crate.
fn got_loads(image: &Image<'_>, targets: &[u64]) -> Vec<u64> {
    let slots: BTreeMap<u64, u64> = image
        .pointers_into(targets)
        .into_iter()
        .filter(|&(slot, _)| image.got(slot).is_some())
        .collect();
    let mut out = Vec::new();
    if slots.is_empty() {
        return out;
    }
    let keys: Vec<u64> = slots.keys().copied().collect();
    if let Some(sites) = image.rip_instructions(&keys, 2, 6) {
        return sites
            .into_iter()
            .filter(|&(at, _)| {
                image
                    .read(at, 2)
                    .is_some_and(|op| matches!(op[0], 0x48 | 0x4c) && op[1] == 0x8b)
            })
            .filter_map(|(_, slot)| slots.get(&slot).copied())
            .collect();
    }
    for (start, end) in image.text() {
        let Some(code) = image.read(start, usize::try_from(end - start).unwrap_or(0)) else {
            continue;
        };
        for at in 0..code.len().saturating_sub(7) {
            if matches!(code[at], 0x48 | 0x4c)
                && code[at + 1] == 0x8b
                && code[at + 2] & 0xc7 == 0x05
            {
                let disp = i32::from_le_bytes(code[at + 3..at + 7].try_into().unwrap_or_default());
                let slot = (start + at as u64 + 7).wrapping_add_signed(i64::from(disp));
                if let Some(&t) = slots.get(&slot) {
                    out.push(t);
                }
            }
        }
    }
    out
}

/// A registry entry at `slot`: an upper-case name of 1 to 64 bytes and a
/// handler that starts a function.
fn entry(image: &Image<'_>, slot: u64) -> Option<(String, u64)> {
    let (ptr, len, handler) = (
        image.qword(slot)?,
        image.qword(slot + 8)?,
        image.qword(slot + 16)?,
    );
    if !(1..=64).contains(&len) || !is_start(image, handler) {
        return None;
    }
    let name = image.read(ptr, usize::try_from(len).ok()?)?;
    name.iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
        .then(|| (String::from_utf8_lossy(name).into_owned(), handler))
}

/// A domain descriptor at `at`: a lower-case name, an id, and a slice of
/// entries, or an empty one (a dangling pointer, 8, and 0).
fn descriptor(image: &Image<'_>, at: u64) -> Option<(u64, u64)> {
    let w: Vec<u64> = (0..5)
        .map(|k| image.qword(at + 8 * k))
        .collect::<Option<_>>()?;
    let (name, len, id, slice, count) = (w[0], w[1], w[2], w[3], w[4]);
    if !(1..=64).contains(&len) || id > 0x1000 || count > 0x400 {
        return None;
    }
    let text = image.read(name, usize::try_from(len).ok()?)?;
    if !text
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
    {
        return None;
    }
    match count {
        0 => (slice == 8).then_some((slice, 0)),
        n => (0..n)
            .all(|k| entry(image, slice + ENTRY * k).is_some())
            .then_some((slice, n)),
    }
}

/// Every entry of the registry whose `messages` domain holds the entry at
/// `seed`.
fn registry(image: &Image<'_>, seed: u64) -> Result<Vec<(u64, String, u64)>> {
    let mut first = seed;
    while entry(image, first - ENTRY).is_some() {
        first -= ENTRY;
    }
    let holders: Vec<u64> = pointers_into(image, &[first])
        .into_iter()
        .map(|(s, _)| s - 24)
        .filter(|&d| descriptor(image, d).is_some())
        .collect();
    let holder = one_of("the descriptor of the seed's slice", &holders)?;
    let mut at = holder;
    while descriptor(image, at - DESCRIPTOR).is_some() {
        at -= DESCRIPTOR;
    }
    let mut out = Vec::new();
    while let Some((slice, count)) = descriptor(image, at) {
        for k in 0..count {
            let slot = slice + ENTRY * k;
            let (name, handler) = entry(image, slot).context("an entry the walk read went away")?;
            out.push((slot + 16, name, handler));
        }
        at += DESCRIPTOR;
    }
    Ok(out)
}

/// `start_send` of the sink the adopting connect loads. Each function that
/// loads the adopt message is read, and the sink is the one vtable among
/// their loads whose `start_send` asserts `this.state.is_none()`.
fn sink(image: &Image<'_>) -> Result<(u64, Vec<u64>)> {
    let panics = image.find(START_SEND_PANIC);
    if panics.is_empty() {
        bail!("no `this.state.is_none()` assertion");
    }
    let mut opens: Vec<u64> = image
        .leas_into(&image.find(ADOPT_ANCHOR))
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    opens.sort_unstable();
    opens.dedup();
    if opens.is_empty() {
        bail!("no function loads the adopt message");
    }
    let mut found = BTreeSet::new();
    for open in opens {
        let Ok((_, _, insns)) = function_code(image, "the adopting connect", open) else {
            continue;
        };
        for (_, vtable) in rip_leas(&insns) {
            let w: Option<Vec<u64>> = (0..7).map(|k| image.qword(vtable + 8 * k)).collect();
            let Some(w) = w else { continue };
            let methods = [w[0], w[3], w[4], w[5], w[6]];
            if !(0x20..=0x2000).contains(&w[1])
                || !w[2].is_power_of_two()
                || !methods.iter().all(|&m| is_start(image, m))
            {
                continue;
            }
            let start_send = w[4];
            let Ok((_, _, code)) = function_code(image, "start_send", start_send) else {
                continue;
            };
            if rip_leas(&code).any(|(_, t)| panics.contains(&t)) {
                found.insert((start_send, vtable));
            }
        }
    }
    let found: Vec<(u64, u64)> = found.into_iter().collect();
    let (start_send, vtable) = one_of("the socket sink", &found)?;
    let slots: Vec<u64> = pointers_into(image, &[start_send])
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    let mut slots = method_slots(image, &slots, START_SEND_SLOT, 0x20..=0x2000);
    if !slots.contains(&(vtable + START_SEND_SLOT)) {
        slots.push(vtable + START_SEND_SLOT);
    }
    slots.sort_unstable();
    Ok((start_send, slots))
}

/// Find the gateway's handlers and sink.
pub fn gateway(image: &Image<'_>) -> Result<Gateway> {
    let strings = image.find(SEED);
    let seeds: Vec<u64> = pointers_into(image, &strings)
        .into_iter()
        .map(|(s, _)| s)
        .filter(|&s| image.qword(s + 8) == Some(SEED.len() as u64) && entry(image, s).is_some())
        .collect();
    if seeds.is_empty() {
        bail!("no registry entry names MESSAGE_CREATE");
    }
    let mut by_name: BTreeMap<String, Handler> = BTreeMap::new();
    for seed in seeds {
        for (slot, name, handler) in registry(image, seed)? {
            let h = by_name.entry(name.clone()).or_insert_with(|| Handler {
                name: name.clone(),
                handler,
                slots: Vec::new(),
            });
            if h.handler != handler {
                bail!("{name} has the handlers {:#x} and {handler:#x}", h.handler);
            }
            if !h.slots.contains(&slot) {
                h.slots.push(slot);
            }
        }
    }
    for name in SESSION {
        let strings = image.find(name);
        for slot in pointers_into(image, &strings)
            .into_iter()
            .map(|(s, _)| s)
            .filter(|&s| image.qword(s + 8) == Some(name.len() as u64))
        {
            let Some((name, handler)) = entry(image, slot) else {
                continue;
            };
            let h = by_name.entry(name.clone()).or_insert_with(|| Handler {
                name: name.clone(),
                handler,
                slots: Vec::new(),
            });
            if h.handler != handler {
                bail!("{name} has the handlers {:#x} and {handler:#x}", h.handler);
            }
            if !h.slots.contains(&(slot + 16)) {
                h.slots.push(slot + 16);
            }
        }
    }
    let (start_send, start_send_slots) = sink(image)?;
    Ok(Gateway {
        handlers: by_name.into_values().collect(),
        start_send,
        start_send_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_2208() -> Option<Vec<u8>> {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return None;
        };
        Some(std::fs::read(path).unwrap())
    }

    #[test]
    fn finds_the_transport_on_build_2208() {
        let Some(bytes) = build_2208() else { return };
        let image = Image::parse(&bytes).unwrap();
        let t = transport(&image).unwrap();
        eprintln!("{t:#x?}");
        let rva = |va: u64| va - image.base();
        assert_eq!(rva(t.send), 0x7923400);
        assert_eq!(
            t.request,
            RequestLayout {
                body: 0x60,
                url: 0x98,
                method: 0xc0,
                bytes_tag: 1,
            }
        );
        assert_eq!(rva(t.poll), 0xff32050);
        assert_eq!(
            t.poll_slots.iter().map(|&s| rva(s)).collect::<Vec<_>>(),
            [0x17397a98]
        );
        assert_eq!(
            t.response,
            ResponseLayout {
                body: 0x60,
                status: 0x78
            }
        );
        assert_eq!(t.read, None);
        assert_eq!((rva(t.alloc), rva(t.dealloc)), (0x456d100, 0x456d150));
        assert_eq!(rva(t.static_bytes), 0x16cbd6d0);
        assert_eq!(
            (rva(t.even_bytes), rva(t.odd_bytes)),
            (0x16cbd888, 0x16cbd860)
        );
    }

    #[test]
    fn finds_the_gateway_on_build_2208() {
        let Some(bytes) = build_2208() else { return };
        let image = Image::parse(&bytes).unwrap();
        let g = gateway(&image).unwrap();
        let rva = |va: u64| va - image.base();
        assert_eq!(g.handlers.len(), 91);
        for (name, want) in [
            ("READY_SUPPLEMENTAL", (0xf33ffa0, vec![0x15f57e78])),
            ("RESUMED", (0xf342ec0, vec![0x15f57e90])),
        ] {
            let h = g.handlers.iter().find(|h| h.name == name).unwrap();
            let at: Vec<u64> = h.slots.iter().map(|&s| rva(s)).collect();
            assert_eq!((rva(h.handler), at), want);
        }
        let create = g
            .handlers
            .iter()
            .find(|h| h.name == "MESSAGE_CREATE")
            .unwrap();
        assert_eq!(rva(create.handler), 0x7b4a590);
        assert_eq!(
            create.slots.iter().map(|&s| rva(s)).collect::<Vec<_>>(),
            [0x163451c8, 0x1688b618]
        );
        assert!(g.handlers.iter().all(|h| !h.slots.is_empty()));
        assert_eq!(rva(g.start_send), 0xe6981d0);
        assert_eq!(
            g.start_send_slots
                .iter()
                .map(|&s| rva(s))
                .collect::<Vec<_>>(),
            [0x17381510]
        );
    }

    #[test]
    fn typing_paths() {
        assert!(is_typing_path("/channels/123456789012345678/typing"));
        assert!(is_typing_path(
            "https://discord.com/api/v9/channels/1/typing?x=1"
        ));
        assert!(!is_typing_path("/channels/1/messages"));
        assert!(!is_typing_path("/channels/abc/typing"));
        assert!(!is_typing_path("/users/1/typing"));
        assert!(!is_typing_path("/channels//typing"));
    }

    #[test]
    fn the_layout_reads_off_the_copies_before_the_headers_move() {
        // `send` on build 2208, from the copies to the headers' move, after
        // a frame.
        let code = [
            0x55, // push rbp
            0x48, 0x89, 0xe5, // mov rbp, rsp
            0x48, 0x8b, 0x4d, 0x30, // mov rcx, [rbp+0x30]
            0x48, 0x8b, 0x81, 0xd0, 0x00, 0x00, 0x00, // mov rax, [rcx+0xd0]
            0x4c, 0x8d, 0x45, 0x00, // lea r8, [rbp]
            0x49, 0x89, 0x40, 0x10, // mov [r8+0x10], rax
            0x0f, 0x10, 0x81, 0xc0, 0x00, 0x00, 0x00, // movups xmm0, [rcx+0xc0]
            0x41, 0x0f, 0x29, 0x00, // movaps [r8], xmm0
            0x48, 0x8b, 0x81, 0xa8, 0x00, 0x00, 0x00, // mov rax, [rcx+0xa8]
            0x4c, 0x8d, 0x4d, 0x20, // lea r9, [rbp+0x20]
            0x49, 0x89, 0x41, 0x10, // mov [r9+0x10], rax
            0x0f, 0x10, 0x81, 0x98, 0x00, 0x00, 0x00, // movups xmm0, [rcx+0x98]
            0x41, 0x0f, 0x29, 0x01, // movaps [r9], xmm0
            0xe8, 0x00, 0x00, 0x00, 0x00, // call
            0x6a, 0x60, // push 0x60
            0x59, // pop rcx
            0xf3, 0xa4, // rep movsb
            0x48, 0x8d, 0x5a, 0x60, // lea rbx, [rdx+0x60]
            0x48, 0x8b, 0x03, // mov rax, [rbx]
            0x48, 0x8d, 0x0d, 0x00, 0x00, 0x00, 0x00, // lea rcx, [rip]
            0x48, 0x63, 0x04, 0x81, // movsxd rax, [rcx+rax*4]
        ];
        let insns = decode(&code, 0x1000);
        let flow = crate::flow::read(crate::flow::Abi::Win64, &code, 0x1000);
        assert_eq!(
            request_layout(&flow, &insns).unwrap(),
            RequestLayout {
                body: 0x60,
                url: 0x98,
                method: 0xc0,
                bytes_tag: 1,
            }
        );
    }

    fn hex(lines: &[&str]) -> Vec<u8> {
        let s: String = lines.concat();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// `send` on build 2.0.100825, from the body's `lea` to its dispatch:
    /// the pointer is spilled 32 instructions on, past a jump, and the tag
    /// is a niche-filled enum's, the case `tag - 2` or 3 below 2.
    #[test]
    fn a_niche_filled_tag_is_read_through_a_late_spill() {
        let code = hex(&[
            "498d4d78",         // lea rcx, [r13 + 0x78]
            "4c89b5480f0000",   // mov [rbp + 0xf48], r14
            "458bbde0000000",   // mov r15d, [r13 + 0xe0]
            "4183ffff",         // cmp r15d, -1
            "750b",             // jne
            "458b7c2470",       // mov r15d, [r12 + 0x70]
            "4983c468",         // add r12, 0x68
            "eb07",             // jmp
            "4d8da5d8000000",   // lea r12, [r13 + 0xd8]
            "4d8b2424",         // mov r12, [r12]
            "498b8510010000",   // mov rax, [r13 + 0x110]
            "488985c00f0000",   // mov [rbp + 0xfc0], rax
            "498b8518010000",   // mov rax, [r13 + 0x118]
            "488985c80f0000",   // mov [rbp + 0xfc8], rax
            "418b8520010000",   // mov eax, [r13 + 0x120]
            "8985a80f0000",     // mov [rbp + 0xfa8], eax
            "498b4570",         // mov rax, [r13 + 0x70]
            "488985f00e0000",   // mov [rbp + 0xef0], rax
            "410f104560",       // movups xmm0, [r13 + 0x60]
            "0f2985e00e0000",   // movaps [rbp + 0xee0], xmm0
            "418a8563010000",   // mov al, [r13 + 0x163]
            "88851f100000",     // mov [rbp + 0x101f], al
            "418a8564010000",   // mov al, [r13 + 0x164]
            "888512100000",     // mov [rbp + 0x1012], al
            "498bb528010000",   // mov rsi, [r13 + 0x128]
            "498bbd30010000",   // mov rdi, [r13 + 0x130]
            "488975a0",         // mov [rbp - 0x60], rsi
            "48897da8",         // mov [rbp - 0x58], rdi
            "498b8558010000",   // mov rax, [r13 + 0x158]
            "488985a0030000",   // mov [rbp + 0x3a0], rax
            "410f108548010000", // movups xmm0, [r13 + 0x148]
            "0f298590030000",   // movaps [rbp + 0x390], xmm0
            "48898de00f0000",   // mov [rbp + 0xfe0], rcx
            "e8ad190800",       // call
            "488b85e00f0000",   // mov rax, [rbp + 0xfe0]
            "488b00",           // mov rax, [rax]
            "4889c1",           // mov rcx, rax
            "4883e902",         // sub rcx, 2
            "6a03",             // push 3
            "5a",               // pop rdx
            "480f43d1",         // cmovae rdx, rcx
            "488d0da9a35f0a",   // lea rcx, [rip + table]
            "48631491",         // movsxd rdx, [rcx + rdx*4]
        ]);
        let insns = decode(&code, 0x1000);
        let (body, how) = body_tag(&insns).unwrap();
        assert_eq!(
            (body, how),
            (
                0x78,
                Dispatch {
                    start: 2,
                    below: Some(3)
                }
            )
        );
        assert_eq!(bytes_tag(how).unwrap(), 3);
        // A call between the `lea` and the spill ends the search.
        let mut called = insns.clone();
        called[16] = decode(&hex(&["e8ad190800"]), called[16].ip())[0];
        assert!(body_tag(&called).is_err());
    }

    /// The tag's load and its dispatch are found however far apart they
    /// are, while the register still holds the pointer and then the tag.
    #[test]
    fn the_dispatch_is_read_while_the_registers_hold_it() {
        let other = "41b807000000"; // mov r8d, 7
        let far = |between: &str| {
            let mut lines = vec!["498d4d78"]; // lea rcx, [r13 + 0x78]
            lines.extend([other; 30]);
            lines.push(between);
            lines.push("488b01"); // mov rax, [rcx]
            lines.extend([other; 10]);
            lines.push("488d1500010000"); // lea rdx, [rip + table]
            lines.push("48630482"); // movsxd rax, [rdx + rax*4]
            decode(&hex(&lines), 0x1000)
        };
        let direct = Dispatch {
            start: 0,
            below: None,
        };
        assert_eq!(body_tag(&far(other)).unwrap(), (0x78, direct));
        // A call may change rcx, so the load after it isn't the pointer's.
        assert!(body_tag(&far("e800000000")).is_err());
    }

    #[test]
    fn a_bytes_case_that_holds_the_niche_has_no_tag() {
        let direct = Dispatch {
            start: 0,
            below: None,
        };
        assert_eq!(bytes_tag(direct).unwrap(), 1);
        let niche = Dispatch {
            start: 2,
            below: Some(BYTES_CASE),
        };
        assert!(bytes_tag(niche).is_err());
    }
}
