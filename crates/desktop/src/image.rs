//! A read-only view of the client image, by virtual address.
//!
//! Everything the resolver does is reading the image the client's loader
//! mapped: section bytes, function extents (`.pdata`, `.eh_frame` or
//! `LC_FUNCTION_STARTS`), and the addresses code forms. The image is a PE
//! on Windows, an ELF on Linux and a Mach-O on macOS, with x86-64 or AArch64
//! code; [`Image::abi`] says which calling convention its code follows.
//! Nothing here calls into the client.

use anyhow::{Context, Result, bail};
use rekindle_sigmatch::short::PeImage;
pub use rekindle_sigmatch::short::{Format, Machine};

use crate::a64;
use crate::flow::{self, Abi, Flow};

/// The image as a file: sections plus the function table.
pub struct Image<'a> {
    pe: PeImage<'a>,
    bytes: &'a [u8],
    /// The address of RVA 0 in this view: the file's own base, or the live
    /// module's for [`Image::mapped`] and [`Image::loaded`].
    base: u64,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let pe = PeImage::parse(bytes).context("parse the client image")?;
        let base = pe.image_base;
        Ok(Self { pe, bytes, base })
    }

    /// A PE in its mapped layout, such as a live module, whose RVA 0 is at
    /// `base`. Its addresses are the live ones.
    pub fn mapped(bytes: &'a [u8], base: u64) -> Result<Self> {
        let mut pe = PeImage::parse(bytes).context("parse the mapped image")?;
        pe.image_base = base;
        for s in &mut pe.sections {
            s.raw_offset = s.rva;
            s.raw_size = s.virtual_size;
        }
        // The function table was read through the file's offsets.
        let le = |o: usize| {
            bytes
                .get(o..o + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        };
        let nt = le(0x3c).context("no PE header")? as usize;
        let dir = nt + 24 + 112 + 3 * 8;
        let (rva, size) = (
            le(dir).unwrap_or(0) as usize,
            le(dir + 4).unwrap_or(0) as usize,
        );
        pe.functions = (0..size / 12)
            .filter_map(|i| Some((le(rva + i * 12)?, le(rva + i * 12 + 4)?)))
            .filter(|&(b, e)| b != 0 && e > b)
            .collect();
        pe.functions.sort_unstable();
        pe.functions.dedup();
        Ok(Self { pe, bytes, base })
    }

    /// The file of a module loaded with its RVA 0 at `base`: an ELF or a
    /// Mach-O, whose section table and function extents the loader leaves
    /// out of memory. Reads come from the file, addresses are the live
    /// ones, and a pointer is the one the loader writes ([`Image::qword`]).
    pub fn loaded(file: &'a [u8], base: u64) -> Result<Self> {
        let pe = PeImage::parse(file).context("parse the client image")?;
        Ok(Self {
            pe,
            bytes: file,
            base,
        })
    }

    #[must_use]
    pub fn base(&self) -> u64 {
        self.base
    }

    #[must_use]
    pub fn entry(&self, rva: u32) -> u64 {
        self.base + u64::from(rva)
    }

    #[must_use]
    pub fn format(&self) -> Format {
        self.pe.format
    }

    #[must_use]
    pub fn machine(&self) -> Machine {
        self.pe.machine
    }

    /// The calling convention of the image's code.
    #[must_use]
    pub fn abi(&self) -> Abi {
        match (self.pe.machine, self.pe.format) {
            (Machine::Aarch64, _) => Abi::Aapcs64,
            (Machine::X86_64, Format::Pe) => Abi::Win64,
            (Machine::X86_64, _) => Abi::SysV,
        }
    }

    /// The x86-64 register argument `n` arrives in, as iced names it:
    /// `rdx` for the second on Windows, `rsi` on Linux and macOS. `None` on
    /// AArch64 and for an argument passed on the stack.
    #[must_use]
    pub fn arg_register(&self, n: usize) -> Option<iced_x86::Register> {
        use iced_x86::Register as R;
        const GPR: [R; 16] = [
            R::RAX,
            R::RCX,
            R::RDX,
            R::RBX,
            R::RSP,
            R::RBP,
            R::RSI,
            R::RDI,
            R::R8,
            R::R9,
            R::R10,
            R::R11,
            R::R12,
            R::R13,
            R::R14,
            R::R15,
        ];
        if self.abi() == Abi::Aapcs64 {
            return None;
        }
        GPR.get(usize::from(self.abi().arg(n)?.0)).copied()
    }

    fn rva(&self, va: u64) -> Option<u32> {
        u32::try_from(va.checked_sub(self.base)?).ok()
    }

    /// The bytes at a virtual address, if the whole range is mapped.
    #[must_use]
    pub fn read(&self, va: u64, len: usize) -> Option<&'a [u8]> {
        let off = self.pe.rva_to_offset(self.rva(va)?)?;
        self.bytes.get(off..off + len)
    }

    /// The function extent containing `va`, as `(start, end)` virtual
    /// addresses.
    #[must_use]
    pub fn function(&self, va: u64) -> Option<(u64, u64)> {
        let rva = self.rva(va)?;
        let index = self
            .pe
            .functions
            .binary_search_by(|(start, _)| start.cmp(&rva))
            .unwrap_or_else(|i| i.saturating_sub(1));
        let &(start, end) = self.pe.functions.get(index)?;
        (start <= rva && rva < end)
            .then(|| (self.base + u64::from(start), self.base + u64::from(end)))
    }

    /// The function extent containing `va`, or an error naming it.
    pub fn function_named(&self, what: &str, va: u64) -> Result<(u64, u64)> {
        self.function(va)
            .with_context(|| format!("{what} at {va:#x} is outside the function table"))
    }

    /// What the function starting at `start` does with its registers.
    #[must_use]
    pub fn flow(&self, start: u64) -> Option<Flow> {
        let (start, end) = self.function(start)?;
        let code = self.read(start, usize::try_from(end - start).ok()?)?;
        Some(flow::read_with(self.abi(), code, start, &|slot| {
            self.got(slot)
        }))
    }

    /// The pointer the loader writes to `slot` when `slot` is in an ELF's
    /// GOT or a Mach-O's `__got`. Code outside a PE reaches another
    /// crate's function or data through it (`call [rip + slot]`).
    #[must_use]
    pub fn got(&self, slot: u64) -> Option<u64> {
        if self.pe.format == Format::Pe {
            return None;
        }
        let section = self.section_at(slot)?;
        if !matches!(section.name.as_str(), ".got" | "__got" | ".got.plt") {
            return None;
        }
        let target = self.pe.loaded_pointer(self.rva(slot)?)?;
        Some(self.base + u64::from(target))
    }

    /// What the decoded x86-64 call `i` reaches: a direct call's target,
    /// or the pointer in the GOT slot a `call [rip + slot]` goes through.
    #[must_use]
    pub fn callee(&self, i: &iced_x86::Instruction) -> Option<u64> {
        if i.mnemonic() != iced_x86::Mnemonic::Call {
            return None;
        }
        if i.op0_kind() == iced_x86::OpKind::NearBranch64 {
            return Some(i.near_branch64());
        }
        if i.is_ip_rel_memory_operand() {
            return self.got(i.ip_rel_memory_address());
        }
        None
    }

    /// Where the thin wrapper at `va` jumps, followed through every
    /// wrapper it reaches, or `va` itself when it isn't one. A wrapper only
    /// sets up a frame and jumps: `jmp target`, `jmp [rip + slot]` through
    /// a GOT, or macOS's `push rbp; mov rbp, rsp; pop rbp; jmp target`
    /// around it. On AArch64 it is a lone `b target`.
    #[must_use]
    pub fn through_thunks(&self, va: u64) -> u64 {
        let mut at = va;
        for _ in 0..4 {
            match self.thunk_target(at) {
                Some(next) if next != at => at = next,
                _ => break,
            }
        }
        at
    }

    fn thunk_target(&self, va: u64) -> Option<u64> {
        use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};
        let code = self.read(va, 24)?;
        if self.pe.machine == Machine::Aarch64 {
            let w = u32::from_le_bytes(code.get(..4)?.try_into().ok()?);
            if w & 0xfc00_0000 == 0x1400_0000 {
                let imm = i64::from(((w & 0x03ff_ffff) << 6).cast_signed() >> 6) * 4;
                return Some(va.wrapping_add_signed(imm));
            }
            return None;
        }
        for insn in Decoder::with_ip(64, code, va, DecoderOptions::NONE) {
            match insn.mnemonic() {
                Mnemonic::Endbr64 | Mnemonic::Nop => {}
                Mnemonic::Push | Mnemonic::Pop if insn.op0_register() == Register::RBP => {}
                Mnemonic::Mov
                    if insn.op0_register() == Register::RBP
                        && insn.op1_register() == Register::RSP => {}
                Mnemonic::Jmp => {
                    return match insn.op0_kind() {
                        OpKind::NearBranch64 => Some(insn.near_branch64()),
                        OpKind::Memory if insn.is_ip_rel_memory_operand() => {
                            self.got(insn.ip_rel_memory_address())
                        }
                        _ => None,
                    };
                }
                _ => return None,
            }
        }
        None
    }

    /// [`Image::flow`] for a function the table may not list, such as a
    /// Windows leaf function, which needs no unwind data: the function's
    /// extent if it has one, else the `len` bytes at `start`.
    #[must_use]
    pub fn flow_leaf(&self, start: u64, len: usize) -> Option<Flow> {
        if let Some(flow) = self.flow(start) {
            return Some(flow);
        }
        let code = self.read(start, len)?;
        Some(flow::read_with(self.abi(), code, start, &|slot| {
            self.got(slot)
        }))
    }

    fn extents(
        &self,
        keep: impl Fn(&rekindle_sigmatch::short::Section) -> bool,
    ) -> Vec<(u64, u64)> {
        self.pe
            .sections
            .iter()
            .filter(|s| keep(s))
            .map(|s| {
                let start = self.base + u64::from(s.rva);
                (start, start + u64::from(s.virtual_size))
            })
            .collect()
    }

    /// The executable sections, as `(start, end)` virtual addresses.
    #[must_use]
    pub fn text(&self) -> Vec<(u64, u64)> {
        self.extents(|s| s.executable)
    }

    /// What the code from `va` on does with its registers, to the end of
    /// the function holding it, or over `len` bytes outside the function
    /// table. A function the table doesn't start at `va` (a Mach-O's
    /// `LC_FUNCTION_STARTS` leaves some out) is read from `va`, not from
    /// the start of the one around it.
    #[must_use]
    pub fn flow_at(&self, va: u64, len: usize) -> Option<Flow> {
        let end = match self.function(va) {
            Some((start, _)) if start == va => return self.flow(va),
            Some((_, end)) => end,
            None => va + len as u64,
        };
        let code = self.read(va, usize::try_from(end - va).ok()?)?;
        Some(flow::read_with(self.abi(), code, va, &|slot| {
            self.got(slot)
        }))
    }

    /// The function a call to `f` ends up in: `f`, or while `f` is a thin
    /// wrapper, the one function it calls or jumps to. A wrapper here is
    /// a call or a tail jump within `f`'s first 0x30 bytes with nothing
    /// else called before it returns. Builds differ in whether such a
    /// wrapper is inlined, kept, or compiled as a jump through the GOT.
    #[must_use]
    pub fn through_wrappers(&self, mut f: u64) -> u64 {
        for _ in 0..4 {
            let Some(flow) = self.flow_leaf(f, 0x40) else {
                break;
            };
            let Some(end) = flow
                .returns
                .iter()
                .map(|r| r.0)
                .chain(flow.calls.iter().filter(|c| c.tail).map(|c| c.at))
                .min()
            else {
                break;
            };
            let calls: Vec<_> = flow.calls.iter().filter(|c| c.at <= end).collect();
            match calls[..] {
                [c] if end - f <= 0x30 => match c.target {
                    Some(t) if t != f => f = t,
                    _ => break,
                },
                _ => break,
            }
        }
        f
    }

    /// The non-executable, initialized data sections.
    #[must_use]
    pub fn data(&self) -> Vec<(u64, u64)> {
        self.extents(|s| !s.executable && s.name != ".reloc" && s.virtual_size > 0)
    }

    fn section_at(&self, va: u64) -> Option<&rekindle_sigmatch::short::Section> {
        let rva = self.rva(va)?;
        self.pe
            .sections
            .iter()
            .find(|s| s.rva <= rva && rva < s.rva + s.virtual_size)
    }

    /// Whether `va` is in an executable section.
    #[must_use]
    pub fn is_code(&self, va: u64) -> bool {
        self.section_at(va).is_some_and(|s| s.executable)
    }

    /// Whether `va` is in data that is read-only once loaded: `.rdata`,
    /// `.rodata` and `.data.rel.ro`, `__TEXT,__const` and `__DATA_CONST`.
    #[must_use]
    pub fn is_constant(&self, va: u64) -> bool {
        self.section_at(va)
            .is_some_and(|s| !s.executable && !s.writable)
    }

    /// Whether `va` is in data the client writes: `.data`, `__DATA`.
    #[must_use]
    pub fn is_writable(&self, va: u64) -> bool {
        self.section_at(va).is_some_and(|s| s.writable)
    }

    /// The first of `names` the image holds: a type's names under each
    /// crate that has held it, in the order they're tried.
    #[must_use]
    pub fn first_of<'n>(&self, names: &[&'n [u8]]) -> Option<&'n [u8]> {
        names
            .iter()
            .copied()
            .find(|name| !self.find(name).is_empty())
    }

    /// Every VA where `needle` starts in an initialized section.
    #[must_use]
    pub fn find(&self, needle: &[u8]) -> Vec<u64> {
        let mut out = Vec::new();
        for section in &self.pe.sections {
            let size = match section.virtual_size {
                0 => section.raw_size,
                v => section.raw_size.min(v),
            } as usize;
            let start = section.raw_offset as usize;
            let Some(bytes) = self.bytes.get(start..start + size) else {
                continue;
            };
            let mut pos = 0;
            while let Some(at) = find_from(bytes, needle, pos) {
                out.push(self.base + u64::from(section.rva) + at as u64);
                pos = at + 1;
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The functions that pass `text` as a `&str`: its address and its
    /// length as consecutive arguments of a call, or stored side by side.
    ///
    /// A Rust string literal carries no NUL, and the linker packs literals
    /// end to end and merges one that ends another into it, so the bytes
    /// alone don't say where a literal starts or ends. The address and the
    /// length the code passes do.
    #[must_use]
    pub fn str_users(&self, text: &[u8]) -> Vec<u64> {
        let Ok(len) = u64::try_from(text.len()) else {
            return Vec::new();
        };
        let places = self.find(text);
        let mut functions: Vec<u64> = self
            .leas_into(&places)
            .into_iter()
            .filter_map(|(site, _)| Some(self.function(site)?.0))
            .collect();
        functions.sort_unstable();
        functions.dedup();
        functions.retain(|&f| {
            let Some(flow) = self.flow(f) else {
                return false;
            };
            let is_text =
                |v: flow::Value| v.addr().is_some_and(|a| places.binary_search(&a).is_ok());
            let as_arg = flow.calls.iter().any(|c| {
                c.args
                    .windows(2)
                    .any(|w| is_text(w[0]) && w[1] == flow::Value::Imm(len))
            });
            as_arg
                || flow.stores.iter().any(|s| {
                    is_text(s.value)
                        && flow.stores.iter().any(|l| {
                            l.base == s.base
                                && l.disp == s.disp + 8
                                && l.value == flow::Value::Imm(len)
                        })
                })
        });
        functions
    }

    /// A NUL-terminated UTF-8 string at `va`, if printable.
    #[must_use]
    pub fn string(&self, va: u64, max: usize) -> Option<&'a str> {
        let bytes = self.read(va, max)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let text = std::str::from_utf8(&bytes[..end]).ok()?;
        text.bytes()
            .all(|b| (0x20..0x7f).contains(&b))
            .then_some(text)
    }

    /// Every instruction in executable code that forms an address in
    /// `[lo, hi)`: on x86-64 a `lea r64, [rip + disp]` (the eight REX.W
    /// encodings, scanned directly; each is seven bytes), on AArch64 an
    /// `adr`, or the `add` that completes an `adrp`.
    #[must_use]
    pub fn leas_to(&self, lo: u64, hi: u64) -> Vec<u64> {
        let mut out: Vec<u64> = self
            .addresses(|t| (lo..hi).contains(&t))
            .into_iter()
            .map(|(site, _)| site)
            .collect();
        out.sort_unstable();
        out
    }

    /// Every instruction that forms one of `targets` ([`Image::leas_to`]'s),
    /// as `(site, target)`, from one pass over the code.
    #[must_use]
    pub fn leas_into(&self, targets: &[u64]) -> Vec<(u64, u64)> {
        let mut sorted = targets.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        self.addresses(|t| sorted.binary_search(&t).is_ok())
    }

    fn addresses(&self, keep: impl Fn(u64) -> bool) -> Vec<(u64, u64)> {
        const MODRM: [u8; 8] = [0x05, 0x0d, 0x15, 0x1d, 0x25, 0x2d, 0x35, 0x3d];
        let mut out = Vec::new();
        for (start, end) in self.text() {
            let Some(code) = self.read(start, (end - start) as usize) else {
                continue;
            };
            if self.pe.machine == Machine::Aarch64 {
                a64_addresses(code, start, &keep, &mut out);
                continue;
            }
            for at in 0..code.len().saturating_sub(6) {
                if (code[at] == 0x48 || code[at] == 0x4c)
                    && code[at + 1] == 0x8d
                    && MODRM.contains(&code[at + 2])
                {
                    let disp = i32::from_le_bytes(code[at + 3..at + 7].try_into().unwrap());
                    let target = (start + at as u64 + 7).wrapping_add_signed(i64::from(disp));
                    if keep(target) {
                        out.push((start + at as u64, target));
                    }
                }
            }
        }
        out
    }

    /// Every direct call (`call rel32`, `bl`) to one of `targets`, as
    /// `(site, target)`, from one pass over the code.
    #[must_use]
    pub fn calls_into(&self, targets: &[u64]) -> Vec<(u64, u64)> {
        let mut sorted = targets.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut out = Vec::new();
        for (start, end) in self.text() {
            let Some(code) = self.read(start, (end - start) as usize) else {
                continue;
            };
            if self.pe.machine == Machine::Aarch64 {
                for (pc, insn) in a64::instructions(code, start) {
                    if let a64::Insn::Bl { target } = insn
                        && sorted.binary_search(&target).is_ok()
                    {
                        out.push((pc, target));
                    }
                }
                continue;
            }
            for at in 0..code.len().saturating_sub(4) {
                // `call [rip + slot]` through a GOT entry.
                if code[at] == 0xff
                    && code.get(at + 1) == Some(&0x15)
                    && let Some(disp) = code.get(at + 2..at + 6)
                {
                    let disp = i32::from_le_bytes(disp.try_into().unwrap());
                    let slot = (start + at as u64 + 6).wrapping_add_signed(i64::from(disp));
                    if let Some(target) = self.got(slot)
                        && sorted.binary_search(&target).is_ok()
                    {
                        out.push((start + at as u64, target));
                    }
                    continue;
                }
                if code[at] != 0xe8 {
                    continue;
                }
                let rel = i32::from_le_bytes(code[at + 1..at + 5].try_into().unwrap());
                let target = (start + at as u64 + 5).wrapping_add_signed(i64::from(rel));
                if sorted.binary_search(&target).is_ok() {
                    out.push((start + at as u64, target));
                }
            }
        }
        out
    }

    /// Every comparison of a register with the constant `imm`: on x86-64
    /// `cmp r64, imm8` or `cmp r32, imm8`, on AArch64 `cmp xN, #imm` or
    /// `cmp wN, #imm`. A cheap first pass for a function that checks a
    /// length, a capacity or a tag, before reading it with [`Image::flow`].
    #[must_use]
    pub fn cmp_imm_sites(&self, imm: u8) -> Vec<u64> {
        let mut out = Vec::new();
        for (start, end) in self.text() {
            let Some(code) = self.read(start, (end - start) as usize) else {
                continue;
            };
            if self.pe.machine == Machine::Aarch64 {
                let want = 0x7100_001f | (u32::from(imm) << 10);
                for (i, w) in code.chunks_exact(4).enumerate() {
                    let w = u32::from_le_bytes(w.try_into().unwrap());
                    if w & 0x7fff_fc1f == want {
                        out.push(start + 4 * i as u64);
                    }
                }
                continue;
            }
            // `83 /7 ib`: ModRM `11 111 rrr`.
            for at in 0..code.len().saturating_sub(2) {
                if code[at] == 0x83 && code[at + 1] >= 0xf8 && code[at + 2] == imm {
                    let rex = at > 0 && (0x40..0x50).contains(&code[at - 1]);
                    out.push(start + at as u64 - u64::from(rex));
                }
            }
        }
        out
    }

    /// A pointer-sized value at `va`, as the client sees it once loaded:
    /// a slot an ELF's relocation or a Mach-O's chained fixup fills reads
    /// as the pointer written there, and a stored pointer moves with the
    /// module.
    #[must_use]
    pub fn qword(&self, va: u64) -> Option<u64> {
        if let Some(target) = self.rva(va).and_then(|rva| self.pe.loaded_pointer(rva)) {
            return Some(self.base + u64::from(target));
        }
        let raw = u64::from_le_bytes(self.read(va, 8)?.try_into().ok()?);
        let file_base = self.pe.image_base;
        if self.base != file_base
            && let Some(rva) = raw.checked_sub(file_base)
            && self.pe.rva_to_offset(u32::try_from(rva).ok()?).is_some()
        {
            return Some(self.base + rva);
        }
        Some(raw)
    }

    /// Every pointer-sized slot in a data section that holds one of
    /// `targets` once loaded, as `(slot, target)`: the words the file
    /// holds, and the slots an ELF's relocations or a Mach-O's fixups
    /// fill (which hold no address in the file).
    #[must_use]
    pub fn pointers_into(&self, targets: &[u64]) -> Vec<(u64, u64)> {
        let set: std::collections::BTreeSet<u64> = targets.iter().copied().collect();
        let mut out = Vec::new();
        for (start, end) in self.data() {
            let Some(bytes) = usize::try_from(end - start)
                .ok()
                .and_then(|n| self.read(start, n & !7))
            else {
                continue;
            };
            for (k, w) in bytes.chunks_exact(8).enumerate() {
                let v = u64::from_le_bytes(w.try_into().unwrap_or_default());
                if set.contains(&v) {
                    out.push((start + 8 * k as u64, v));
                }
            }
        }
        if self.pe.format != Format::Pe {
            for (&slot, &target) in self.pe.loaded_pointers() {
                let target = self.base + u64::from(target);
                if set.contains(&target) {
                    out.push((self.base + u64::from(slot), target));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// A u32 at `va`.
    #[must_use]
    pub fn dword(&self, va: u64) -> Option<u32> {
        Some(u32::from_le_bytes(self.read(va, 4)?.try_into().ok()?))
    }

    /// The section name containing `va`, for reports.
    #[must_use]
    pub fn section(&self, va: u64) -> Option<&str> {
        self.section_at(va).map(|s| s.name.as_str())
    }

    /// The `(data_va, end_va)` extents of an aligned pointer table in a data
    /// section: every pointer in `[start, end)` that points into executable
    /// code.
    pub fn data_pointers(&self, start: u64, end: u64) -> Result<Vec<(u64, u64)>> {
        let len = usize::try_from(end - start).context("table too large")?;
        self.read(start, len)
            .with_context(|| format!("table {start:#x}..{end:#x} is not mapped"))?;
        let text = self.text();
        let mut out = Vec::new();
        for slot in (start..end).step_by(8) {
            let Some(value) = self.qword(slot) else {
                continue;
            };
            if text.iter().any(|&(lo, hi)| (lo..hi).contains(&value)) {
                out.push((slot, value));
            }
        }
        Ok(out)
    }
}

/// How many instructions after an `adrp` an `add` on its register still
/// completes the address.
const PAGE_REACH: usize = 32;

/// The addresses AArch64 code forms: `adr`, and `adrp` completed by an `add`
/// on the same register, reported at the `add`.
fn a64_addresses(code: &[u8], start: u64, keep: &impl Fn(u64) -> bool, out: &mut Vec<(u64, u64)>) {
    // Register -> (page, instructions since the adrp).
    let mut pages: [Option<(u64, usize)>; 32] = [None; 32];
    for (pc, insn) in a64::instructions(code, start) {
        for page in pages.iter_mut().flatten() {
            page.1 += 1;
        }
        for page in &mut pages {
            if page.is_some_and(|(_, age)| age > PAGE_REACH) {
                *page = None;
            }
        }
        match insn {
            a64::Insn::Adrp { rd, page } => pages[usize::from(rd)] = Some((page, 0)),
            a64::Insn::Adr { target, rd } => {
                pages[usize::from(rd)] = None;
                if keep(target) {
                    out.push((pc, target));
                }
            }
            a64::Insn::AddImm { rd, rn, imm } => {
                let from = pages.get(usize::from(rn)).copied().flatten();
                if let Some(slot) = pages.get_mut(usize::from(rd)) {
                    *slot = None;
                }
                if let Some((page, _)) = from {
                    let target = page.wrapping_add_signed(imm);
                    if keep(target) {
                        out.push((pc, target));
                    }
                }
            }
            a64::Insn::Bl { .. } | a64::Insn::Blr { .. } | a64::Insn::Ret | a64::Insn::B { .. } => {
                pages = [None; 32];
            }
            a64::Insn::Load { rt, .. } | a64::Insn::MovImm { rd: rt, .. } => {
                if let Some(slot) = pages.get_mut(usize::from(rt)) {
                    *slot = None;
                }
            }
            a64::Insn::Other { writes } => {
                for r in writes.into_iter().flatten() {
                    pages[usize::from(r)] = None;
                }
            }
            _ => {}
        }
    }
}

fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|at| from + at)
}

/// Fail unless `[values]` are all distinct.
pub fn one_of<T: std::fmt::Debug + Copy>(what: &str, values: &[T]) -> Result<T> {
    match values {
        [one] => Ok(*one),
        [] => bail!("{what}: nothing found"),
        many => bail!("{what}: {} candidates {many:?}", many.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_at_the_start_and_later() {
        let hay = b"abcabc";
        assert_eq!(find_from(hay, b"abc", 0), Some(0));
        assert_eq!(find_from(hay, b"abc", 1), Some(3));
        assert_eq!(find_from(hay, b"zzz", 0), None);
    }

    #[test]
    fn an_adrp_and_its_add_form_one_address() {
        let words = [
            0x9000_0001u32, // adrp x1, page of 0x1000
            0xaa00_03e2,    // mov x2, x0
            0x9104_0021,    // add x1, x1, #0x100
            0x1000_0003,    // adr x3, #0
        ];
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut out = Vec::new();
        a64_addresses(&code, 0x1000, &|_| true, &mut out);
        assert_eq!(out, vec![(0x1008, 0x1100), (0x100c, 0x100c)]);
    }
}
