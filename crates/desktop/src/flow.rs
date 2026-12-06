//! What a function's code does with its registers, read the same way on
//! every platform the client ships for.
//!
//! The resolvers find a target by shape: the constants a function passes to
//! the functions it calls, the fields of `self` it stores into, the strings
//! it loads. Those shapes are the source's, but the registers that carry
//! them are the platform's: `rcx` holds the first argument on Windows,
//! `rdi` on Linux and macOS x86-64, and `x0` on AArch64. [`Flow`] reads a
//! function once, in a linear pass, and names every value by where it came
//! from ([`Value`]) instead of by register, so a resolver written against it
//! reads the same shape on all three calling conventions ([`Abi`]).
//!
//! The pass follows the code in address order. A forward branch saves the
//! registers for its target: the code after an unconditional branch or a
//! return starts from the state of the branch that reaches it, and a target
//! the code also falls into keeps only the values both paths agree on. With
//! no branch to it, the code after a block's end keeps the callee-saved
//! registers, where compiled Rust keeps `self` and the values it reuses, and
//! forgets the scratch ones. A call clobbers the scratch registers and
//! leaves its result in the return register.

use std::collections::HashMap;

use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, Mnemonic, OpAccess,
    OpKind, Register,
};

use crate::a64;

/// A calling convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abi {
    /// Windows x64: `rcx`, `rdx`, `r8`, `r9`, then the stack above 32
    /// bytes of shadow space.
    Win64,
    /// System V x86-64 (Linux, macOS): `rdi`, `rsi`, `rdx`, `rcx`, `r8`,
    /// `r9`, then the stack.
    SysV,
    /// AAPCS64 (Linux, macOS): `x0` to `x7`, a returned struct's address in
    /// `x8`.
    Aapcs64,
}

/// A general register: on x86-64, 0 to 15 in encoding order (`rax`, `rcx`,
/// `rdx`, `rbx`, `rsp`, `rbp`, `rsi`, `rdi`, `r8` to `r15`); on AArch64, 0
/// to 30 for `x0` to `x30` and 31 for `sp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(pub u8);

const RAX: Reg = Reg(0);
const RCX: Reg = Reg(1);
const RDX: Reg = Reg(2);
const RSP: Reg = Reg(4);

/// How far below the entry's stack pointer the pass places a frame whose
/// size it doesn't know.
const UNSIZED_FRAME: i64 = 0x1000_0000;
const RSI: Reg = Reg(6);
const RDI: Reg = Reg(7);
const R8: Reg = Reg(8);
const R9: Reg = Reg(9);

impl Abi {
    /// The registers that carry the first arguments, in order.
    #[must_use]
    pub fn args(self) -> &'static [Reg] {
        match self {
            Self::Win64 => &[RCX, RDX, R8, R9],
            Self::SysV => &[RDI, RSI, RDX, RCX, R8, R9],
            Self::Aapcs64 => &[
                Reg(0),
                Reg(1),
                Reg(2),
                Reg(3),
                Reg(4),
                Reg(5),
                Reg(6),
                Reg(7),
            ],
        }
    }

    /// The register argument `n` arrives in, if it isn't on the stack.
    #[must_use]
    pub fn arg(self, n: usize) -> Option<Reg> {
        self.args().get(n).copied()
    }

    /// Where a function that returns a large value by memory receives the
    /// address to write it to. On x86-64 that is a hidden first argument,
    /// so the visible arguments move one register on.
    #[must_use]
    pub fn sret(self) -> Reg {
        match self {
            Self::Win64 => RCX,
            Self::SysV => RDI,
            Self::Aapcs64 => Reg(8),
        }
    }

    /// The register a call returns its value in.
    #[must_use]
    pub fn ret(self) -> Reg {
        match self {
            Self::Win64 | Self::SysV => RAX,
            Self::Aapcs64 => Reg(0),
        }
    }

    /// The stack pointer.
    #[must_use]
    pub fn sp(self) -> Reg {
        match self {
            Self::Win64 | Self::SysV => RSP,
            Self::Aapcs64 => Reg(31),
        }
    }

    /// Where the first argument passed on the stack sits, from the stack
    /// pointer at the call.
    fn stack_args_at(self) -> i64 {
        match self {
            Self::Win64 => 0x20,
            Self::SysV | Self::Aapcs64 => 0,
        }
    }

    /// Whether a call leaves `r` as it was.
    #[must_use]
    pub fn callee_saved(self, r: Reg) -> bool {
        match self {
            // rbx, rsp, rbp, rsi, rdi, r12 to r15, xmm6 to xmm15
            Self::Win64 => matches!(r.0, 3..=7 | 12..=15 | 22..=31),
            // rbx, rsp, rbp, r12 to r15
            Self::SysV => matches!(r.0, 3..=5 | 12..=15),
            // x19 to x29, sp
            Self::Aapcs64 => matches!(r.0, 19..=29 | 31),
        }
    }

    /// How many registers the pass tracks: on x86-64 the 16 general
    /// registers and then `xmm0` to `xmm15`, which carry 16-byte copies.
    fn registers(self) -> u8 {
        match self {
            Self::Win64 | Self::SysV | Self::Aapcs64 => 32,
        }
    }
}

/// Where a value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Unknown,
    Imm(u64),
    /// An address in the image the code formed: `lea r, [rip + d]`,
    /// `adrp` and `add`, `adr`.
    Addr(u64),
    /// What a register held at the function's entry, plus an offset: an
    /// argument, `self` or the address of one of its fields.
    Entry(Reg, i64),
    /// The stack pointer at entry plus an offset: a local's address.
    Stack(i64),
    /// What load `n` of [`Flow::loads`] read, plus an offset: a pointer
    /// the code read and the address of one of its fields.
    Load(u32, i64),
    /// What call `n` of [`Flow::calls`] returned, plus an offset.
    Ret(u32, i64),
}

impl Value {
    /// The value plus `by`: the address of a field of what it points to.
    #[must_use]
    pub fn offset(self, by: i64) -> Self {
        match self {
            Self::Imm(v) => Self::Imm(v.wrapping_add_signed(by)),
            Self::Addr(a) => Self::Addr(a.wrapping_add_signed(by)),
            Self::Entry(r, o) => Self::Entry(r, o.wrapping_add(by)),
            Self::Stack(o) => Self::Stack(o.wrapping_add(by)),
            Self::Load(n, o) => Self::Load(n, o.wrapping_add(by)),
            Self::Ret(n, o) => Self::Ret(n, o.wrapping_add(by)),
            Self::Unknown => Self::Unknown,
        }
    }

    /// The immediate, if the value is one.
    #[must_use]
    pub fn imm(self) -> Option<u64> {
        match self {
            Self::Imm(v) => Some(v),
            _ => None,
        }
    }

    /// The image address, if the value is one.
    #[must_use]
    pub fn addr(self) -> Option<u64> {
        match self {
            Self::Addr(a) => Some(a),
            _ => None,
        }
    }
}

/// A call, with the arguments it passes.
#[derive(Clone, Debug)]
pub struct Call {
    pub at: u64,
    /// A direct call's target, or an indirect one through a register that
    /// held an image address.
    pub target: Option<u64>,
    /// An indirect call through a pointer at an image address: an import's
    /// slot or a vtable entry the code addressed directly.
    pub slot: Option<u64>,
    /// The value called: the target's address, or what the register or
    /// the memory an indirect call goes through held, such as a load from
    /// a vtable.
    pub callee: Value,
    /// On Windows, `rax` at an indirect call through an image slot. A
    /// virtual call compiled with Control Flow Guard calls the guard's
    /// dispatch that way, with the real target in `rax`.
    pub guard_target: Value,
    /// The first eight arguments, from registers and then the stack.
    pub args: [Value; 8],
    /// A jump to another function in place of a call and a return.
    pub tail: bool,
}

impl Call {
    /// Argument `n`, after the hidden return address when the callee
    /// returns by memory on x86-64.
    #[must_use]
    pub fn arg(&self, n: usize) -> Value {
        self.args.get(n).copied().unwrap_or(Value::Unknown)
    }
}

/// A load from memory.
#[derive(Clone, Copy, Debug)]
pub struct Load {
    pub at: u64,
    pub base: Value,
    pub disp: i64,
    pub width: u8,
}

impl Load {
    /// The image address it reads, when the code addressed one.
    #[must_use]
    pub fn address(&self) -> Option<u64> {
        self.base.offset(self.disp).addr()
    }
}

/// A store to memory.
#[derive(Clone, Copy, Debug)]
pub struct Store {
    pub at: u64,
    pub base: Value,
    pub disp: i64,
    pub value: Value,
    pub width: u8,
}

/// A comparison of a value with a constant: `cmp`, and the comparisons
/// with zero of `test r, r`, `cbz` and `cbnz`.
#[derive(Clone, Copy, Debug)]
pub struct Cmp {
    pub at: u64,
    pub value: Value,
    pub imm: u64,
}

/// One function's calls, loads, stores, returns and comparisons, in code
/// order.
#[derive(Clone, Debug)]
pub struct Flow {
    pub abi: Abi,
    pub calls: Vec<Call>,
    pub loads: Vec<Load>,
    pub stores: Vec<Store>,
    /// Each `ret` and the value in the return register.
    pub returns: Vec<(u64, Value)>,
    pub cmps: Vec<Cmp>,
    /// Every image address the code formed, and where.
    pub addrs: Vec<(u64, u64)>,
    /// The inline copies, `rep movsb` and `rep movsq`.
    pub copies: Vec<Copy>,
}

/// An inline copy of `len` bytes from `src` to `dst`.
#[derive(Clone, Copy, Debug)]
pub struct Copy {
    pub at: u64,
    pub dst: Value,
    pub src: Value,
    pub len: Value,
}

impl Flow {
    /// The load whose result `value` is, at any offset.
    #[must_use]
    pub fn load(&self, value: Value) -> Option<&Load> {
        match value {
            Value::Load(n, _) => self.loads.get(n as usize),
            _ => None,
        }
    }

    /// Where `value` points, relative to the function's argument `n`:
    /// `Some(off)` for the argument plus `off`, or for what the argument
    /// points to plus `off` (a `&&T` the code dereferences, as the `Debug`
    /// of a reference does before it reaches `T`'s).
    #[must_use]
    pub fn arg_offset(&self, value: Value, n: usize) -> Option<i64> {
        let arg = self.abi.arg(n)?;
        match value {
            Value::Entry(r, off) if r == arg => Some(off),
            Value::Load(_, off) => {
                let load = self.load(value)?;
                (load.base == Value::Entry(arg, 0) && load.disp == 0 && load.width == 8)
                    .then_some(off)
            }
            _ => None,
        }
    }

    /// The call whose result `value` is.
    #[must_use]
    pub fn call(&self, value: Value) -> Option<&Call> {
        match value {
            Value::Ret(n, _) => self.calls.get(n as usize),
            _ => None,
        }
    }

    /// The calls to `target`.
    pub fn calls_to(&self, target: u64) -> impl Iterator<Item = &Call> {
        self.calls.iter().filter(move |c| c.target == Some(target))
    }

    /// Argument `n` of the function itself.
    #[must_use]
    pub fn entry_arg(&self, n: usize) -> Option<Value> {
        Some(Value::Entry(self.abi.arg(n)?, 0))
    }

    /// The address a function returning by memory writes its result to.
    #[must_use]
    pub fn sret(&self) -> Value {
        Value::Entry(self.abi.sret(), 0)
    }
}

/// The register state of the pass.
struct State<'g> {
    abi: Abi,
    /// The pointer the loader writes to an image slot the code loads
    /// through, such as an ELF's GOT entry: a load from it is that address.
    got: &'g dyn Fn(u64) -> Option<u64>,
    regs: Vec<Value>,
    /// The values stored to `[sp + d]` since the stack pointer last moved:
    /// the stack arguments of the next call.
    outgoing: HashMap<i64, Value>,
    /// The registers at each forward branch, by target.
    pending: HashMap<u64, Vec<Value>>,
    /// Whether the last instruction ended a block, so the next one is
    /// reached only by a branch.
    ended: bool,
    flow: Flow,
}

impl<'g> State<'g> {
    fn new(abi: Abi, got: &'g dyn Fn(u64) -> Option<u64>) -> Self {
        let regs = (0..abi.registers())
            .map(|r| {
                if Reg(r) == abi.sp() {
                    Value::Stack(0)
                } else if abi != Abi::Aapcs64 && r >= 16 {
                    Value::Unknown
                } else {
                    Value::Entry(Reg(r), 0)
                }
            })
            .collect();
        Self {
            abi,
            got,
            regs,
            outgoing: HashMap::new(),
            pending: HashMap::new(),
            ended: false,
            flow: Flow {
                abi,
                calls: Vec::new(),
                loads: Vec::new(),
                stores: Vec::new(),
                returns: Vec::new(),
                cmps: Vec::new(),
                addrs: Vec::new(),
                copies: Vec::new(),
            },
        }
    }

    fn get(&self, r: Reg) -> Value {
        self.regs
            .get(usize::from(r.0))
            .copied()
            .unwrap_or(Value::Unknown)
    }

    fn set(&mut self, r: Reg, v: Value) {
        if let Some(slot) = self.regs.get_mut(usize::from(r.0)) {
            *slot = v;
        }
        if r == self.abi.sp() {
            self.outgoing.clear();
        }
    }

    fn addr(&mut self, at: u64, v: Value) -> Value {
        if let Value::Addr(a) = v {
            self.flow.addrs.push((at, a));
        }
        v
    }

    fn load(&mut self, at: u64, base: Value, disp: i64, width: u8) -> Value {
        let n = u32::try_from(self.flow.loads.len()).unwrap_or(u32::MAX);
        if let Some(a) = base.offset(disp).addr() {
            self.flow.addrs.push((at, a));
        }
        self.flow.loads.push(Load {
            at,
            base,
            disp,
            width,
        });
        if width == 8
            && let Some(target) = base.offset(disp).addr().and_then(self.got)
        {
            return Value::Addr(target);
        }
        Value::Load(n, 0)
    }

    fn store(
        &mut self,
        at: u64,
        base_reg: Option<Reg>,
        base: Value,
        disp: i64,
        value: Value,
        width: u8,
    ) {
        if base_reg == Some(self.abi.sp()) {
            self.outgoing.insert(disp, value);
        }
        self.flow.stores.push(Store {
            at,
            base,
            disp,
            value,
            width,
        });
    }

    fn call(&mut self, at: u64, callee: Value, slot: Option<u64>, tail: bool) {
        let target = callee.addr();
        let guard_target = if self.abi == Abi::Win64 && slot.is_some() {
            self.get(RAX)
        } else {
            Value::Unknown
        };
        let mut args = [Value::Unknown; 8];
        let regs = self.abi.args();
        let stack = self.abi.stack_args_at();
        for (n, arg) in args.iter_mut().enumerate() {
            *arg = if let Some(&r) = regs.get(n) {
                self.get(r)
            } else {
                let k = i64::try_from(n - regs.len()).unwrap_or(0);
                self.outgoing
                    .get(&(stack + 8 * k))
                    .copied()
                    .unwrap_or(Value::Unknown)
            };
        }
        let n = u32::try_from(self.flow.calls.len()).unwrap_or(u32::MAX);
        self.flow.calls.push(Call {
            at,
            target,
            slot,
            callee,
            guard_target,
            args,
            tail,
        });
        for r in 0..self.abi.registers() {
            if !self.abi.callee_saved(Reg(r)) {
                self.regs[usize::from(r)] = Value::Unknown;
            }
        }
        self.outgoing.clear();
        self.set(self.abi.ret(), Value::Ret(n, 0));
    }

    /// An unconditional branch or a return ends the block.
    fn end_block(&mut self) {
        for r in 0..self.abi.registers() {
            if !self.abi.callee_saved(Reg(r)) {
                self.regs[usize::from(r)] = Value::Unknown;
            }
        }
        self.outgoing.clear();
        self.ended = true;
    }

    /// A branch to `target`: the registers it carries there.
    fn branch(&mut self, at: u64, target: u64) {
        if target <= at {
            return;
        }
        match self.pending.get_mut(&target) {
            Some(saved) => merge(saved, &self.regs),
            None => {
                self.pending.insert(target, self.regs.clone());
            }
        }
    }

    /// The pass reaches the instruction at `at`.
    fn arrive(&mut self, at: u64) {
        if let Some(saved) = self.pending.remove(&at) {
            if self.ended {
                self.regs = saved;
            } else {
                merge(&mut self.regs, &saved);
            }
            self.outgoing.clear();
        }
        self.ended = false;
    }
}

/// Keep the values `into` and `from` agree on.
fn merge(into: &mut [Value], from: &[Value]) {
    for (a, b) in into.iter_mut().zip(from) {
        if a != b {
            *a = Value::Unknown;
        }
    }
}

/// Read the function `code` at `start`, which ends at `start + code.len()`.
#[must_use]
pub fn read(abi: Abi, code: &[u8], start: u64) -> Flow {
    read_with(abi, code, start, &|_| None)
}

/// [`read`], with `got` naming the pointer the loader writes to a slot
/// the code loads through (an ELF's GOT, a Mach-O's `__got`). A load from
/// such a slot is the address, and a call through it a direct one.
pub fn read_with(abi: Abi, code: &[u8], start: u64, got: &dyn Fn(u64) -> Option<u64>) -> Flow {
    match abi {
        Abi::Aapcs64 => read_a64(code, start, got),
        Abi::Win64 | Abi::SysV => read_x64(abi, code, start, got),
    }
}

/// `xmm0` to `xmm15`, as registers 16 to 31 of the pass.
fn xmm_reg(r: Register) -> Option<Reg> {
    let n = r as u32;
    (Register::XMM0 as u32..=Register::XMM15 as u32)
        .contains(&n)
        .then(|| Reg((16 + n - Register::XMM0 as u32) as u8))
}

fn x64_reg(r: Register) -> Option<Reg> {
    let full = r.full_register();
    if full.is_gpr64() {
        Some(Reg((full as u32 - Register::RAX as u32) as u8))
    } else {
        None
    }
}

fn read_x64(abi: Abi, code: &[u8], start: u64, got: &dyn Fn(u64) -> Option<u64>) -> Flow {
    let end = start + code.len() as u64;
    let mut s = State::new(abi, got);
    let mut info = InstructionInfoFactory::new();
    for insn in Decoder::with_ip(64, code, start, DecoderOptions::NONE) {
        s.arrive(insn.ip());
        step_x64(&mut s, &mut info, &insn, start..end);
    }
    s.flow
}

/// A [`Flow`] read along one path, and where the path's records start in
/// it.
#[derive(Clone, Debug)]
pub struct Path {
    pub flow: Flow,
    /// The first of `flow.calls` on the path.
    pub calls: usize,
    /// The first of `flow.copies` on the path.
    pub copies: usize,
}

/// [`read_with`] up to `from`, then along one path: from `from` on, a jump
/// within the function is followed and a conditional one falls through,
/// until the code returns, traps or leaves the function. What other paths
/// carry to an instruction isn't merged in, so a tail several paths share
/// reads with the registers of the one that reached it. `None` on AArch64,
/// and for a `from` outside the code.
pub fn read_along(
    abi: Abi,
    code: &[u8],
    start: u64,
    from: u64,
    got: &dyn Fn(u64) -> Option<u64>,
) -> Option<Path> {
    let end = start + code.len() as u64;
    if abi == Abi::Aapcs64 || !(start..end).contains(&from) {
        return None;
    }
    let before = usize::try_from(from - start).ok()?;
    let mut s = State::new(abi, got);
    let mut info = InstructionInfoFactory::new();
    for insn in Decoder::with_ip(64, &code[..before], start, DecoderOptions::NONE) {
        s.arrive(insn.ip());
        step_x64(&mut s, &mut info, &insn, start..end);
    }
    s.arrive(from);
    let (calls, copies) = (s.flow.calls.len(), s.flow.copies.len());
    let mut seen = std::collections::HashSet::new();
    let mut at = from;
    while (start..end).contains(&at) && seen.insert(at) {
        let rest = code.get(usize::try_from(at - start).ok()?..)?;
        let insn = Decoder::with_ip(64, rest, at, DecoderOptions::NONE).decode();
        if insn.is_invalid() || matches!(insn.mnemonic(), Mnemonic::Int3 | Mnemonic::Ud2) {
            break;
        }
        if insn.is_jcc_short_or_near() {
            at = insn.next_ip();
            continue;
        }
        if insn.mnemonic() == Mnemonic::Jmp
            && insn.op0_kind() == OpKind::NearBranch64
            && (start..end).contains(&insn.near_branch64())
        {
            at = insn.near_branch64();
            continue;
        }
        step_x64(&mut s, &mut info, &insn, start..end);
        if matches!(insn.mnemonic(), Mnemonic::Ret | Mnemonic::Jmp) {
            break;
        }
        at = insn.next_ip();
    }
    Some(Path {
        flow: s.flow,
        calls,
        copies,
    })
}

/// One instruction of the x86-64 pass, in a function at `code`.
#[expect(
    clippy::too_many_lines,
    reason = "one match over the instructions the pass reads"
)]
fn step_x64(
    s: &mut State<'_>,
    info: &mut InstructionInfoFactory,
    insn: &iced_x86::Instruction,
    code: std::ops::Range<u64>,
) {
    let (start, end) = (code.start, code.end);
    let at = insn.ip();
    {
        // The address of the memory operand, as a value.
        let mem = |s: &State| -> Option<(Option<Reg>, Value, i64)> {
            if insn.memory_index() != Register::None {
                return None;
            }
            if insn.memory_base() == Register::RIP {
                return Some((None, Value::Addr(insn.ip_rel_memory_address()), 0));
            }
            let base = x64_reg(insn.memory_base())?;
            Some((Some(base), s.get(base), insn.memory_displacement64() as i64))
        };
        let op_reg = |n: u32| -> Option<Reg> {
            (insn.op_kind(n) == OpKind::Register)
                .then(|| x64_reg(insn.op_register(n)))
                .flatten()
        };
        let imm = || -> Option<u64> {
            match insn.op1_kind() {
                OpKind::Immediate8
                | OpKind::Immediate16
                | OpKind::Immediate32
                | OpKind::Immediate64
                | OpKind::Immediate8to16
                | OpKind::Immediate8to32
                | OpKind::Immediate8to64
                | OpKind::Immediate32to64 => Some(insn.immediate(1)),
                _ => None,
            }
        };
        let width = u8::try_from(insn.memory_size().size()).unwrap_or(0);
        let wide = |n: u32| insn.op_register(n).size() == 8;
        let handled = match insn.mnemonic() {
            Mnemonic::Lea if insn.op1_kind() == OpKind::Memory => {
                if let (Some(dst), Some((_, base, disp))) = (op_reg(0), mem(s)) {
                    let v = s.addr(at, base.offset(disp));
                    s.set(dst, if wide(0) { v } else { Value::Unknown });
                    true
                } else {
                    false
                }
            }
            Mnemonic::Mov => match (insn.op0_kind(), insn.op1_kind()) {
                (OpKind::Register, OpKind::Register) => match (op_reg(0), op_reg(1)) {
                    (Some(dst), Some(src)) => {
                        let v = s.get(src);
                        let v = match v {
                            _ if wide(0) => v,
                            Value::Imm(i) => Value::Imm(i & 0xffff_ffff),
                            _ => Value::Unknown,
                        };
                        s.set(dst, v);
                        true
                    }
                    _ => false,
                },
                (OpKind::Register, OpKind::Memory) => match (op_reg(0), mem(s)) {
                    (Some(dst), Some((_, base, disp))) => {
                        let v = s.load(at, base, disp, width);
                        s.set(dst, v);
                        true
                    }
                    _ => false,
                },
                (OpKind::Memory, OpKind::Register) => {
                    if let Some((reg, base, disp)) = mem(s) {
                        let v = op_reg(1).map_or(Value::Unknown, |r| s.get(r));
                        s.store(at, reg, base, disp, v, width);
                    }
                    true
                }
                (OpKind::Memory, _) => {
                    if let Some((reg, base, disp)) = mem(s) {
                        let v = imm().map_or(Value::Unknown, Value::Imm);
                        s.store(at, reg, base, disp, v, width);
                    }
                    true
                }
                (OpKind::Register, _) => match (op_reg(0), imm()) {
                    (Some(dst), Some(v)) => {
                        let v = if wide(0) { v } else { v & 0xffff_ffff };
                        s.set(dst, Value::Imm(v));
                        true
                    }
                    _ => false,
                },
                _ => false,
            },
            // A 16-byte copy through an xmm register: `movups xmm, [m]`,
            // then `movups [m], xmm`. After `xorps xmm, xmm` the store is a
            // clear.
            Mnemonic::Movups | Mnemonic::Movaps | Mnemonic::Movdqu | Mnemonic::Movdqa
                if insn.op0_kind() == OpKind::Memory =>
            {
                if let Some((reg, base, disp)) = mem(s) {
                    let v = xmm_reg(insn.op1_register()).map_or(Value::Unknown, |x| s.get(x));
                    s.store(at, reg, base, disp, v, width);
                }
                true
            }
            Mnemonic::Movups
            | Mnemonic::Movaps
            | Mnemonic::Movdqu
            | Mnemonic::Movdqa
            | Mnemonic::Movsd
            | Mnemonic::Movss
            | Mnemonic::Movq
            | Mnemonic::Movd
                if insn.op0_kind() == OpKind::Register
                    && xmm_reg(insn.op0_register()).is_some() =>
            {
                let x = xmm_reg(insn.op0_register()).unwrap_or(Reg(16));
                let v = match insn.op1_kind() {
                    OpKind::Memory => match mem(s) {
                        Some((_, base, disp)) => s.load(at, base, disp, width),
                        None => Value::Unknown,
                    },
                    OpKind::Register => {
                        let r = insn.op1_register();
                        xmm_reg(r)
                            .or_else(|| x64_reg(r))
                            .map_or(Value::Unknown, |r| s.get(r))
                    }
                    _ => Value::Unknown,
                };
                s.set(x, v);
                true
            }
            Mnemonic::Xorps | Mnemonic::Pxor | Mnemonic::Xorpd
                if insn.op0_kind() == OpKind::Register
                    && insn.op1_kind() == OpKind::Register
                    && insn.op0_register() == insn.op1_register()
                    && xmm_reg(insn.op0_register()).is_some() =>
            {
                if let Some(x) = xmm_reg(insn.op0_register()) {
                    s.set(x, Value::Imm(0));
                }
                true
            }
            // `test r, r` compares `r` with zero.
            Mnemonic::Test
                if insn.op0_kind() == OpKind::Register
                    && insn.op1_kind() == OpKind::Register
                    && insn.op0_register() == insn.op1_register() =>
            {
                if let Some(r) = op_reg(0) {
                    let value = s.get(r);
                    s.flow.cmps.push(Cmp { at, value, imm: 0 });
                }
                true
            }
            Mnemonic::Xor
                if insn.op0_kind() == OpKind::Register
                    && insn.op1_kind() == OpKind::Register
                    && insn.op0_register() == insn.op1_register() =>
            {
                if let Some(dst) = op_reg(0) {
                    s.set(dst, Value::Imm(0));
                }
                true
            }
            // `sub rsp, rax` after a stack probe (`__chkstk`) makes a frame
            // of a size the pass doesn't know. The addresses in it keep
            // their places relative to each other.
            Mnemonic::Sub
                if op_reg(0) == Some(RSP) && wide(0) && insn.op1_kind() == OpKind::Register =>
            {
                let next = match s.get(RSP) {
                    Value::Stack(o) => Value::Stack(o - UNSIZED_FRAME),
                    _ => Value::Unknown,
                };
                s.set(RSP, next);
                true
            }
            Mnemonic::Add | Mnemonic::Sub => match (op_reg(0), imm()) {
                (Some(dst), Some(v)) if insn.op0_kind() == OpKind::Register => {
                    let by = v as i64;
                    let by = if insn.mnemonic() == Mnemonic::Sub {
                        -by
                    } else {
                        by
                    };
                    let next = if wide(0) {
                        s.get(dst).offset(by)
                    } else {
                        Value::Unknown
                    };
                    s.set(dst, next);
                    true
                }
                _ => false,
            },
            Mnemonic::Push => {
                let sp = s.get(RSP).offset(-8);
                // `push imm` and `pop r` load a small constant in three bytes.
                let v = match op_reg(0) {
                    Some(r) => s.get(r),
                    None => match insn.op0_kind() {
                        OpKind::Immediate8to64 | OpKind::Immediate32to64 => {
                            Value::Imm(insn.immediate(0))
                        }
                        _ => Value::Unknown,
                    },
                };
                s.set(RSP, sp);
                s.flow.stores.push(Store {
                    at,
                    base: sp,
                    disp: 0,
                    value: v,
                    width: 8,
                });
                true
            }
            Mnemonic::Pop => {
                if let Some(dst) = op_reg(0) {
                    // The value the last store to the top of the stack left.
                    let top = s.get(RSP);
                    let v = s
                        .flow
                        .stores
                        .iter()
                        .rev()
                        .find(|st| st.base == top && st.disp == 0 && st.width == 8)
                        .filter(|_| top != Value::Unknown)
                        .map_or(Value::Unknown, |st| st.value);
                    s.set(dst, v);
                }
                let sp = s.get(RSP).offset(8);
                s.set(RSP, sp);
                true
            }
            Mnemonic::Cmp => {
                if let (Some(r), Some(v)) = (op_reg(0), imm()) {
                    let value = s.get(r);
                    s.flow.cmps.push(Cmp { at, value, imm: v });
                } else if insn.op0_kind() == OpKind::Memory
                    && let (Some((_, base, disp)), Some(v)) = (mem(s), imm())
                {
                    let value = s.load(at, base, disp, width);
                    s.flow.cmps.push(Cmp { at, value, imm: v });
                }
                true
            }
            Mnemonic::Call => {
                match insn.op0_kind() {
                    OpKind::NearBranch64 => {
                        s.call(at, Value::Addr(insn.near_branch64()), None, false);
                    }
                    OpKind::Register => {
                        let v = op_reg(0).map_or(Value::Unknown, |r| s.get(r));
                        s.call(at, v, None, false);
                    }
                    OpKind::Memory => match mem(s) {
                        Some((_, base, disp)) => {
                            let slot = base.offset(disp).addr();
                            let v = s.load(at, base, disp, 8);
                            s.call(at, v, slot, false);
                        }
                        None => s.call(at, Value::Unknown, None, false),
                    },
                    _ => s.call(at, Value::Unknown, None, false),
                }
                true
            }
            Mnemonic::Jmp => {
                if insn.op0_kind() == OpKind::NearBranch64 {
                    let t = insn.near_branch64();
                    if (start..end).contains(&t) {
                        s.branch(at, t);
                    } else {
                        s.call(at, Value::Addr(t), None, true);
                    }
                } else if insn.op0_kind() == OpKind::Memory
                    && let Some((_, base, disp)) = mem(s)
                    && let Some(slot) = base.offset(disp).addr()
                {
                    let v = s.load(at, base, disp, 8);
                    s.call(at, v, Some(slot), true);
                }
                s.end_block();
                true
            }
            _ if insn.is_jcc_short_or_near() => {
                s.branch(at, insn.near_branch_target());
                true
            }
            Mnemonic::Movsb | Mnemonic::Movsq if insn.has_rep_prefix() => {
                let unit = if insn.mnemonic() == Mnemonic::Movsq {
                    8
                } else {
                    1
                };
                let len = match s.get(RCX) {
                    Value::Imm(n) => Value::Imm(n.wrapping_mul(unit)),
                    _ => Value::Unknown,
                };
                s.flow.copies.push(Copy {
                    at,
                    dst: s.get(RDI),
                    src: s.get(RSI),
                    len,
                });
                for r in [RCX, RSI, RDI] {
                    s.set(r, Value::Unknown);
                }
                true
            }
            Mnemonic::Ret => {
                let v = s.get(RAX);
                s.flow.returns.push((at, v));
                s.end_block();
                true
            }
            _ => false,
        };
        if handled {
            return;
        }
        // Anything else: record a read of memory, and forget what it
        // writes.
        if insn.op0_kind() != OpKind::Memory
            && (1..insn.op_count()).any(|i| insn.op_kind(i) == OpKind::Memory)
            && let Some((_, base, disp)) = mem(s)
        {
            s.load(at, base, disp, width);
        }
        let used = info.info(insn);
        for r in used.used_registers() {
            if matches!(
                r.access(),
                OpAccess::Write
                    | OpAccess::CondWrite
                    | OpAccess::ReadWrite
                    | OpAccess::ReadCondWrite
            ) && let Some(g) = x64_reg(r.register()).or_else(|| xmm_reg(r.register()))
            {
                s.set(g, Value::Unknown);
            }
        }
        if insn.op0_kind() == OpKind::Memory
            && matches!(
                insn.mnemonic(),
                Mnemonic::Movsd
                    | Mnemonic::Movss
                    | Mnemonic::Movq
                    | Mnemonic::Movd
                    | Mnemonic::Movntdq
            )
            && let Some((reg, base, disp)) = mem(s)
        {
            let v = xmm_reg(insn.op1_register()).map_or(Value::Unknown, |x| s.get(x));
            s.store(at, reg, base, disp, v, width);
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one match over the instructions the pass reads"
)]
fn read_a64(code: &[u8], start: u64, got: &dyn Fn(u64) -> Option<u64>) -> Flow {
    use a64::Insn;
    let end = start + code.len() as u64;
    let abi = Abi::Aapcs64;
    let mut s = State::new(abi, got);
    let src = |s: &State, r: u8| {
        if r == a64::ZR {
            Value::Imm(0)
        } else {
            s.get(Reg(r))
        }
    };
    for (at, insn) in a64::instructions(code, start) {
        s.arrive(at);
        match insn {
            Insn::Adrp { rd, page } => s.set(Reg(rd), Value::Addr(page)),
            Insn::Adr { rd, target } => {
                let v = s.addr(at, Value::Addr(target));
                s.set(Reg(rd), v);
            }
            Insn::AddImm { rd, rn, imm } => {
                let v = s.get(Reg(rn)).offset(imm);
                let v = s.addr(at, v);
                if rd != 31 || rn == 31 {
                    s.set(Reg(rd), v);
                }
            }
            Insn::MovImm { rd, imm } => s.set(Reg(rd), Value::Imm(imm)),
            Insn::MovK { rd, imm16, shift } => {
                let v = match s.get(Reg(rd)) {
                    Value::Imm(v) => {
                        Value::Imm((v & !(0xffff << shift)) | (u64::from(imm16) << shift))
                    }
                    _ => Value::Unknown,
                };
                s.set(Reg(rd), v);
            }
            Insn::MovReg { rd, rm } => {
                let v = src(&s, rm);
                s.set(Reg(rd), v);
            }
            Insn::Load {
                rt,
                rn,
                imm,
                width,
                writeback,
            } => {
                let base = s.get(Reg(rn));
                let v = s.load(at, base, imm, width);
                if let Some(wb) = writeback {
                    s.set(Reg(rn), base.offset(wb));
                }
                s.set(Reg(rt), v);
            }
            Insn::LoadPair {
                rt,
                rt2,
                rn,
                imm,
                width,
                writeback,
            } => {
                let base = s.get(Reg(rn));
                let a = s.load(at, base, imm, width);
                let b = s.load(at, base, imm + i64::from(width), width);
                if let Some(wb) = writeback {
                    s.set(Reg(rn), base.offset(wb));
                }
                s.set(Reg(rt), a);
                s.set(Reg(rt2), b);
            }
            Insn::Store {
                rt,
                rn,
                imm,
                width,
                writeback,
            } => {
                let base = s.get(Reg(rn));
                let v = src(&s, rt);
                if let Some(wb) = writeback {
                    s.set(Reg(rn), base.offset(wb));
                }
                s.store(at, Some(Reg(rn)), base, imm, v, width);
            }
            Insn::StorePair {
                rt,
                rt2,
                rn,
                imm,
                width,
                writeback,
            } => {
                let base = s.get(Reg(rn));
                let (a, b) = (src(&s, rt), src(&s, rt2));
                if let Some(wb) = writeback {
                    s.set(Reg(rn), base.offset(wb));
                }
                s.store(at, Some(Reg(rn)), base, imm, a, width);
                s.store(at, Some(Reg(rn)), base, imm + i64::from(width), b, width);
            }
            Insn::LoadLiteral { rt, target, width } => {
                let v = s.load(at, Value::Addr(target), 0, width);
                s.set(Reg(rt), v);
            }
            Insn::Bl { target } => s.call(at, Value::Addr(target), None, false),
            Insn::Blr { rn } => {
                let v = s.get(Reg(rn));
                let slot = s.flow.load(v).and_then(Load::address);
                s.call(at, v, slot, false);
            }
            Insn::B { target } => {
                if (start..end).contains(&target) {
                    s.branch(at, target);
                } else {
                    s.call(at, Value::Addr(target), None, true);
                }
                s.end_block();
            }
            Insn::Br { rn } => {
                let v = s.get(Reg(rn));
                let slot = s.flow.load(v).and_then(Load::address);
                if v.addr().is_some() || slot.is_some() {
                    s.call(at, v, slot, true);
                }
                s.end_block();
            }
            Insn::LoadSimd {
                rn,
                imm,
                width,
                writeback,
            } => {
                let base = s.get(Reg(rn));
                s.load(at, base, imm, width);
                if let Some(wb) = writeback {
                    s.set(Reg(rn), base.offset(wb));
                }
            }
            Insn::StoreSimd {
                rn,
                imm,
                width,
                writeback,
            } => {
                let base = s.get(Reg(rn));
                if let Some(wb) = writeback {
                    s.set(Reg(rn), base.offset(wb));
                }
                s.store(at, Some(Reg(rn)), base, imm, Value::Unknown, width);
            }
            Insn::Ret => {
                let v = s.get(Reg(0));
                s.flow.returns.push((at, v));
                s.end_block();
            }
            Insn::CmpImm { rn, imm } => {
                let value = s.get(Reg(rn));
                s.flow.cmps.push(Cmp { at, value, imm });
            }
            Insn::CondBranch { target, zero } => {
                if let Some(r) = zero {
                    let value = s.get(Reg(r));
                    s.flow.cmps.push(Cmp { at, value, imm: 0 });
                }
                s.branch(at, target);
            }
            Insn::Other { writes } => {
                for r in writes.into_iter().flatten() {
                    s.set(Reg(r), Value::Unknown);
                }
            }
        }
    }
    s.flow
}

/// Whether `i` writes any part of `reg`.
pub(crate) fn writes(info: &mut InstructionInfoFactory, i: &Instruction, reg: Register) -> bool {
    info.info(i).used_registers().iter().any(|u| {
        u.register().full_register() == reg.full_register()
            && matches!(
                u.access(),
                OpAccess::Write
                    | OpAccess::CondWrite
                    | OpAccess::ReadWrite
                    | OpAccess::ReadCondWrite
            )
    })
}

/// Whether the value `reg` holds is gone after `i`: `i` writes `reg`,
/// returns or jumps, or calls with `reg` one a call may change in either
/// calling convention.
pub(crate) fn ends(info: &mut InstructionInfoFactory, i: &Instruction, reg: Register) -> bool {
    let volatile = matches!(
        reg.full_register(),
        Register::RAX
            | Register::RCX
            | Register::RDX
            | Register::RSI
            | Register::RDI
            | Register::R8
            | Register::R9
            | Register::R10
            | Register::R11
    );
    match i.flow_control() {
        FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch => {
            true
        }
        FlowControl::Call | FlowControl::IndirectCall => volatile,
        _ => writes(info, i, reg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(ws: &[u32]) -> Vec<u8> {
        ws.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn win64_and_sysv_name_the_same_call() {
        // Win64: mov rsi, rcx; lea r9, [rsi+0x150]; lea rdx, [rip+0x100];
        //        mov r8d, 10; call +0
        let win = [
            0x48, 0x89, 0xce, 0x4c, 0x8d, 0x8e, 0x50, 0x01, 0, 0, 0x48, 0x8d, 0x15, 0, 1, 0, 0,
            0x41, 0xb8, 10, 0, 0, 0, 0xe8, 0, 0, 0, 0,
        ];
        let f = read(Abi::Win64, &win, 0x1000);
        let c = &f.calls[0];
        assert_eq!(c.arg(1), Value::Addr(0x1000 + 17 + 0x100));
        assert_eq!(c.arg(2), Value::Imm(10));
        assert_eq!(c.arg(3), Value::Entry(RCX, 0x150));
        // SysV: mov rbx, rdi; lea rcx, [rbx+0x150]; lea rsi, [rip+0x100];
        //       mov edx, 10; call +0
        let sysv = [
            0x48, 0x89, 0xfb, 0x48, 0x8d, 0x8b, 0x50, 0x01, 0, 0, 0x48, 0x8d, 0x35, 0, 1, 0, 0,
            0xba, 10, 0, 0, 0, 0xe8, 0, 0, 0, 0,
        ];
        let f = read(Abi::SysV, &sysv, 0x1000);
        let c = &f.calls[0];
        assert_eq!(c.arg(1), Value::Addr(0x1000 + 17 + 0x100));
        assert_eq!(c.arg(2), Value::Imm(10));
        assert_eq!(c.arg(3), Value::Entry(RDI, 0x150));
    }

    /// Two paths into one tail: read linearly, the tail's call takes what
    /// either path carries. Read along the second, it takes the second's.
    #[test]
    fn a_path_keeps_its_own_registers_into_a_shared_tail() {
        // mov dl, 1; jmp tail; mov dl, 2; jmp tail; tail: call +0; ret
        let code = [0xb2, 1, 0xeb, 4, 0xb2, 2, 0xeb, 0, 0xe8, 0, 0, 0, 0, 0xc3];
        let f = read(Abi::Win64, &code, 0x1000);
        assert_eq!(f.calls[0].arg(1), Value::Unknown);
        let path = read_along(Abi::Win64, &code, 0x1000, 0x1004, &|_| None).unwrap();
        assert_eq!(path.calls, 0);
        assert_eq!(path.flow.calls.len(), 1);
        assert_eq!(path.flow.calls[0].arg(1), Value::Imm(2));
        // A conditional jump falls through: jne ret; call +0; ret
        let code = [0x75, 5, 0xe8, 0, 0, 0, 0, 0xc3];
        let path = read_along(Abi::Win64, &code, 0x1000, 0x1000, &|_| None).unwrap();
        assert_eq!(path.flow.calls.len(), 1);
    }

    #[test]
    fn push_and_pop_carry_a_constant() {
        // push 7; pop rcx; push 2; pop rdx; call +0
        let code = [0x6a, 7, 0x59, 0x6a, 2, 0x5a, 0xe8, 0, 0, 0, 0];
        let f = read(Abi::SysV, &code, 0x1000);
        assert_eq!(f.calls[0].arg(2), Value::Imm(2));
        assert_eq!(f.calls[0].arg(3), Value::Imm(7));
    }

    #[test]
    fn win64_stack_arguments_come_from_the_shadow_space() {
        // sub rsp, 0x40; lea rax, [rip+0x10]; mov [rsp+0x20], rax; call +0
        let code = [
            0x48, 0x83, 0xec, 0x40, 0x48, 0x8d, 0x05, 0x10, 0, 0, 0, 0x48, 0x89, 0x44, 0x24, 0x20,
            0xe8, 0, 0, 0, 0,
        ];
        let f = read(Abi::Win64, &code, 0x1000);
        assert_eq!(f.calls[0].arg(4), Value::Addr(0x1000 + 11 + 0x10));
    }

    #[test]
    fn aapcs64_follows_adrp_add_and_self() {
        let code = words(&[
            0xaa00_03f3, // mov x19, x0
            0x9000_0001, // adrp x1, #0 (page of 0x1000)
            0x9104_0021, // add x1, x1, #0x100
            0x5280_0142, // mov w2, #10
            0x9105_4263, // add x3, x19, #0x150
            0x9400_0000, // bl +0
            0xf900_067f, // str xzr, [x19, #8]
            0xd65f_03c0, // ret
        ]);
        let f = read(Abi::Aapcs64, &code, 0x1000);
        let c = &f.calls[0];
        assert_eq!(c.arg(1), Value::Addr(0x1100));
        assert_eq!(c.arg(2), Value::Imm(10));
        assert_eq!(c.arg(3), Value::Entry(Reg(0), 0x150));
        let st = f.stores.last().unwrap();
        assert_eq!(
            (st.base, st.disp, st.value),
            (Value::Entry(Reg(0), 0), 8, Value::Imm(0))
        );
        assert_eq!(f.returns[0].1, Value::Ret(0, 0));
    }

    #[test]
    fn a_call_clobbers_scratch_registers_and_keeps_saved_ones() {
        let code = words(&[
            0xaa00_03f3, // mov x19, x0
            0xaa00_03e9, // mov x9, x0
            0x9400_0000, // bl
            0xaa13_03e1, // mov x1, x19
            0xaa09_03e2, // mov x2, x9
            0x9400_0000, // bl
        ]);
        let f = read(Abi::Aapcs64, &code, 0);
        assert_eq!(f.calls[1].arg(1), Value::Entry(Reg(0), 0));
        assert_eq!(f.calls[1].arg(2), Value::Unknown);
        assert_eq!(f.calls[1].arg(0), Value::Ret(0, 0));
    }

    #[test]
    fn virtual_calls_name_what_they_call_through() {
        // mov rax, [rcx+0x10]; mov rax, [rax+0x20]; call rax
        let x64 = [0x48, 0x8b, 0x41, 0x10, 0x48, 0x8b, 0x40, 0x20, 0xff, 0xd0];
        let f = read(Abi::SysV, &x64, 0x1000);
        let vtable = f.load(f.calls[0].callee).unwrap();
        assert_eq!(vtable.disp, 0x20);
        assert_eq!(f.load(vtable.base).unwrap().disp, 0x10);
        // ldr x8, [x0, #0x10]; ldr x8, [x8, #0x20]; blr x8
        let a64 = words(&[0xf940_0808, 0xf940_1108, 0xd63f_0100]);
        let f = read(Abi::Aapcs64, &a64, 0x1000);
        let vtable = f.load(f.calls[0].callee).unwrap();
        assert_eq!(vtable.disp, 0x20);
        // Windows' Control Flow Guard: mov rax, [rax+0x20]; call [rip+guard]
        let win = [0x48, 0x8b, 0x40, 0x20, 0xff, 0x15, 0, 0, 0, 0];
        let f = read(Abi::Win64, &win, 0x1000);
        assert_eq!(f.calls[0].slot, Some(0x100a));
        assert!(f.load(f.calls[0].guard_target).is_some());
    }

    #[test]
    fn zero_tests_and_simd_loads() {
        // ldrb w8, [x0, #0x10]; cbz w8, +8; ldp q0, q1, [x1]
        let a64 = words(&[0x3940_4008, 0x3400_0048, 0xad40_0420]);
        let f = read(Abi::Aapcs64, &a64, 0x1000);
        assert_eq!(f.cmps[0].imm, 0);
        assert_eq!(f.load(f.cmps[0].value).unwrap().disp, 0x10);
        let pair = f.loads.last().unwrap();
        assert_eq!((pair.base, pair.width), (Value::Entry(Reg(1), 0), 32));
        // movzx eax, byte [rcx+0x10]; test eax, eax; movups xmm0, [rdx]
        let x64 = [0x0f, 0xb6, 0x41, 0x10, 0x85, 0xc0, 0x0f, 0x10, 0x02];
        let f = read(Abi::Win64, &x64, 0x1000);
        assert_eq!(f.cmps.len(), 1);
        let copy = f.loads.last().unwrap();
        assert_eq!((copy.base, copy.width), (Value::Entry(RDX, 0), 16));
    }
}
