//! A read-only view of the client image, by virtual address.
//!
//! Everything the resolver does is reading the image the client's loader
//! mapped: section bytes, function extents (`.pdata`, `.eh_frame` or
//! `LC_FUNCTION_STARTS`), and the addresses code forms. The image is a PE
//! on Windows, an ELF on Linux and a Mach-O on macOS, with x86-64 or AArch64
//! code; [`Image::abi`] says which calling convention its code follows.
//! Nothing here calls into the client.
//!
//! The addresses the code forms, the calls it makes, the words the data
//! holds and the printable byte pairs in each 64 KB of the image are each
//! read in one pass over the image, the first time a search needs them or
//! when [`Image::prepare`] reads them up front, and looked up from then on.

use std::sync::OnceLock;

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
    /// The sections' RVA ranges and file offsets, sorted by RVA, or `None`
    /// when two overlap and the section table's order decides.
    spans: Option<Vec<Span>>,
    code: OnceLock<Option<CodeIndex>>,
    pointers: OnceLock<Option<Vec<u64>>>,
    words: OnceLock<Option<Vec<u64>>>,
    grams: OnceLock<Grams>,
    filled: OnceLock<Option<Filled>>,
}

/// A section's bytes: RVAs `[start, end)` at file offset `offset`.
#[derive(Clone, Copy)]
struct Span {
    start: u32,
    end: u64,
    offset: usize,
}

/// The addresses the code forms and the calls it makes, each packed as
/// `target RVA << 32 | site RVA` and sorted, so the sites of one target are
/// adjacent and in address order.
struct CodeIndex {
    /// On x86-64 the `ModRM` byte of every `[rip + disp32]` operand, an
    /// instruction or not (a byte with mod 00 and r/m 101 followed by four
    /// bytes of the code); on AArch64 each `adr` and `adrp`'s `add`.
    addrs: Vec<u64>,
    /// Every `call rel32` byte pattern and, outside a PE, `call [rip +
    /// slot]` through a GOT entry; on AArch64 each `bl`.
    calls: Vec<u64>,
}

/// The slots the loader writes a pointer to, as one bit for each 8 bytes
/// from the lowest of them, so a slot the loader leaves alone needs no
/// lookup in [`PeImage::loaded_pointers`].
struct Filled {
    lo: u32,
    bits: Vec<u64>,
}

impl Filled {
    /// `None` when a slot isn't 8-aligned.
    fn read(pointers: &std::collections::HashMap<u32, u32>) -> Option<Self> {
        if pointers.keys().any(|s| !s.is_multiple_of(8)) {
            return None;
        }
        let lo = pointers.keys().min().copied().unwrap_or(0);
        let hi = pointers.keys().max().copied().unwrap_or(0);
        let mut bits = vec![0u64; ((hi - lo) / 8 / 64) as usize + 1];
        for &s in pointers.keys() {
            let k = ((s - lo) / 8) as usize;
            bits[k / 64] |= 1 << (k % 64);
        }
        Some(Self { lo, bits })
    }

    fn holds(&self, rva: u32) -> bool {
        let d = rva.wrapping_sub(self.lo);
        let k = (d / 8) as usize;
        let word = self.bits.get(k / 64).copied().unwrap_or(0);
        d.is_multiple_of(8) && word >> (k % 64) & 1 != 0
    }
}

fn pack(target: u32, site: u32) -> u64 {
    u64::from(target) << 32 | u64::from(site)
}

/// The entries of `index` whose target RVA is in `[lo, hi]`.
fn targets_in(index: &[u64], lo: u32, hi: u32) -> &[u64] {
    let from = index.partition_point(|&k| k >> 32 < u64::from(lo));
    let to = index.partition_point(|&k| k >> 32 <= u64::from(hi));
    &index[from..to]
}

/// Every address where `needle` starts in `sections`, `(address, bytes)`
/// in [`Image::searched`]'s order, sorted. With `grams`, the sections'
/// [`Grams`], only the blocks that hold the needle's pairs are read.
fn find_in(sections: &[(u64, &[u8])], grams: Option<&Grams>, needle: &[u8]) -> Vec<u64> {
    let finder = memchr::memmem::Finder::new(needle);
    let want = Grams::of(needle);
    let grams = grams.filter(|_| !want.is_empty() && needle.len() <= GRAM_BLOCK);
    let mut out = Vec::new();
    for (k, &(at, bytes)) in sections.iter().enumerate() {
        let Some(grams) = grams else {
            out.extend(positions(&finder, bytes).map(|p| at + p as u64));
            continue;
        };
        // Each run of blocks that may hold a match, and the needle's length
        // past it, for a match that starts in its last block.
        for (from, to) in grams.runs(k, &want) {
            let end = (to * GRAM_BLOCK + needle.len() - 1).min(bytes.len());
            let from = from * GRAM_BLOCK;
            out.extend(positions(&finder, &bytes[from..end]).map(|p| at + (from + p) as u64));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The slots `at` a walk over `sections` visits, 8 bytes apart from each
/// section's start while `at + span` is within it, whose `at + anchor` is
/// one of `held` (sorted): in the walk's order.
fn walk(sections: &[(u64, u64)], held: &[u64], anchor: u64, span: u64) -> Vec<u64> {
    let mut out = Vec::new();
    for &(start, end) in sections {
        let from = held.partition_point(|&s| s < start + anchor);
        for &slot in &held[from..] {
            let at = slot - anchor;
            if at + span > end {
                break;
            }
            if (at - start).is_multiple_of(8) {
                out.push(at);
            }
        }
    }
    out
}

/// `f(0)` to `f(n - 1)` on up to `threads` threads, the calling one
/// included, in order.
fn par<T: Send>(threads: usize, n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        loop {
            let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if k >= n {
                break done;
            }
            done.push((k, f(k)));
        }
    };
    let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
        let others: Vec<_> = (1..threads.clamp(1, n.max(1)))
            .map(|_| s.spawn(run))
            .collect();
        let mut all = run();
        for h in others {
            match h.join() {
                Ok(done) => all.extend(done),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    });
    all.sort_unstable_by_key(|(k, _)| *k);
    all.into_iter().map(|(_, t)| t).collect()
}

/// The size of a [`Grams`] block.
const GRAM_BLOCK: usize = 64 << 10;
/// The pairs of printable ASCII bytes, `0x20` to `0x7e`: 95 by 95.
const GRAM_BITS: usize = 95 * 95;
const GRAM_WORDS: usize = GRAM_BITS.div_ceil(64);

/// Which pairs of printable ASCII bytes each 64 KB block of the searched
/// sections holds, by the position of the pair's first byte. A match of a
/// needle that starts in a block has all of the needle's pairs in that
/// block or the next, so [`Image::find`] reads only the blocks that have
/// them: under a tenth of the image for the strings the resolvers look
/// for. The bitmaps take about 1.7% of the image's size.
struct Grams {
    /// Per section, in [`Image::searched`]'s order, a bitmap per block.
    sections: Vec<Vec<[u64; GRAM_WORDS]>>,
}

impl Grams {
    fn pair(a: u8, b: u8) -> Option<usize> {
        let printable = |c: u8| (0x20..0x7f).contains(&c);
        (printable(a) && printable(b)).then(|| usize::from(a - 0x20) * 95 + usize::from(b - 0x20))
    }

    /// The needle's pairs, as `(word, bits)` of a block's bitmap.
    fn of(needle: &[u8]) -> Vec<(usize, u64)> {
        let mut words: Vec<(usize, u64)> = Vec::new();
        for w in needle.windows(2) {
            let Some(bit) = Self::pair(w[0], w[1]) else {
                continue;
            };
            match words.iter_mut().find(|(k, _)| *k == bit / 64) {
                Some((_, bits)) => *bits |= 1 << (bit % 64),
                None => words.push((bit / 64, 1 << (bit % 64))),
            }
        }
        words
    }

    fn read(sections: &[(u64, &[u8])], threads: usize) -> Self {
        let blocks: Vec<(usize, usize)> = sections
            .iter()
            .enumerate()
            .flat_map(|(k, (_, bytes))| (0..bytes.len().div_ceil(GRAM_BLOCK)).map(move |b| (k, b)))
            .collect();
        let maps = par(threads, blocks.len(), |n| {
            let (k, b) = blocks[n];
            let bytes = sections[k].1;
            // The pairs that start in the block, the last one ending in
            // the next.
            let from = b * GRAM_BLOCK;
            let to = (from + GRAM_BLOCK + 1).min(bytes.len());
            let mut map = [0u64; GRAM_WORDS];
            for w in bytes[from..to].windows(2) {
                if let Some(bit) = Self::pair(w[0], w[1]) {
                    map[bit / 64] |= 1 << (bit % 64);
                }
            }
            map
        });
        let mut out: Vec<Vec<[u64; GRAM_WORDS]>> = vec![Vec::new(); sections.len()];
        for ((k, _), map) in blocks.into_iter().zip(maps) {
            out[k].push(map);
        }
        Self { sections: out }
    }

    /// The runs of blocks of section `k` where a match of the needle whose
    /// pairs are `want` may start, as `[from, to)` block numbers.
    fn runs(&self, k: usize, want: &[(usize, u64)]) -> Vec<(usize, usize)> {
        let maps = &self.sections[k];
        let mut out: Vec<(usize, usize)> = Vec::new();
        for b in 0..maps.len() {
            let next = maps.get(b + 1);
            let holds = want
                .iter()
                .all(|&(w, bits)| (maps[b][w] | next.map_or(0, |m| m[w])) & bits == bits);
            if !holds {
                continue;
            }
            match out.last_mut() {
                Some((_, to)) if *to == b => *to = b + 1,
                _ => out.push((b, b + 1)),
            }
        }
        out
    }
}

impl<'a> Image<'a> {
    fn new(pe: PeImage<'a>, bytes: &'a [u8], base: u64) -> Self {
        let mut spans: Vec<Span> = pe
            .sections
            .iter()
            .map(|s| {
                let size = match s.virtual_size {
                    0 => s.raw_size,
                    v => s.raw_size.min(v),
                };
                Span {
                    start: s.rva,
                    end: u64::from(s.rva) + u64::from(size),
                    offset: s.raw_offset as usize,
                }
            })
            .filter(|s| s.end > u64::from(s.start))
            .collect();
        spans.sort_unstable_by_key(|s| s.start);
        let disjoint = spans.windows(2).all(|w| w[0].end <= u64::from(w[1].start));
        Self {
            pe,
            bytes,
            base,
            spans: disjoint.then_some(spans),
            code: OnceLock::new(),
            pointers: OnceLock::new(),
            words: OnceLock::new(),
            grams: OnceLock::new(),
            filled: OnceLock::new(),
        }
    }

    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let pe = PeImage::parse(bytes).context("parse the client image")?;
        let base = pe.image_base;
        Ok(Self::new(pe, bytes, base))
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
        Ok(Self::new(pe, bytes, base))
    }

    /// The file of a module loaded with its RVA 0 at `base`: an ELF or a
    /// Mach-O, whose section table and function extents the loader leaves
    /// out of memory. Reads come from the file, addresses are the live
    /// ones, and a pointer is the one the loader writes ([`Image::qword`]).
    pub fn loaded(file: &'a [u8], base: u64) -> Result<Self> {
        let pe = PeImage::parse(file).context("parse the client image")?;
        Ok(Self::new(pe, file, base))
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

    /// The file offset of `rva`: [`PeImage::rva_to_offset`]'s, from the
    /// sorted sections.
    fn offset(&self, rva: u32) -> Option<usize> {
        let Some(spans) = &self.spans else {
            return self.pe.rva_to_offset(rva);
        };
        let span = spans.get(spans.partition_point(|s| s.start <= rva).checked_sub(1)?)?;
        (u64::from(rva) < span.end).then(|| span.offset + (rva - span.start) as usize)
    }

    /// The bytes at a virtual address, if the whole range is mapped.
    #[must_use]
    pub fn read(&self, va: u64, len: usize) -> Option<&'a [u8]> {
        let off = self.offset(self.rva(va)?)?;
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

    /// [`flow`](Self::flow) of the function holding `from`, read along the
    /// one path that runs on from `from` (see [`flow::read_along`]).
    /// x86-64 only.
    #[must_use]
    pub fn flow_along(&self, from: u64) -> Option<flow::Path> {
        let (start, end) = self.function(from)?;
        let code = self.read(start, usize::try_from(end - start).ok()?)?;
        flow::read_along(self.abi(), code, start, from, &|slot| self.got(slot))
    }

    /// The pointer the loader writes to `slot` when `slot` is in an ELF's
    /// GOT or a Mach-O's `__got`. Code outside a PE reaches another
    /// crate's function or data through it (`call [rip + slot]`).
    #[must_use]
    pub fn got(&self, slot: u64) -> Option<u64> {
        if self.pe.format == Format::Pe {
            return None;
        }
        let target = self.loaded_pointer(self.rva(slot)?)?;
        let section = self.section_at(slot)?;
        if !matches!(section.name.as_str(), ".got" | "__got" | ".got.plt") {
            return None;
        }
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

    /// Every VA where `needle` starts in an initialized section, overlapping
    /// matches included.
    #[must_use]
    pub fn find(&self, needle: &[u8]) -> Vec<u64> {
        if needle.is_empty() {
            return Vec::new();
        }
        let filtered = !Grams::of(needle).is_empty() && needle.len() <= GRAM_BLOCK;
        find_in(&self.searched(), filtered.then(|| self.grams()), needle)
    }

    /// The bytes [`Image::find`] searches: each section's mapped bytes, as
    /// `(address, bytes)` in the section table's order.
    fn searched(&self) -> Vec<(u64, &'a [u8])> {
        self.pe
            .sections
            .iter()
            .filter_map(|section| {
                let size = match section.virtual_size {
                    0 => section.raw_size,
                    v => section.raw_size.min(v),
                } as usize;
                let start = section.raw_offset as usize;
                let bytes = self.bytes.get(start..start + size)?;
                Some((self.base + u64::from(section.rva), bytes))
            })
            .collect()
    }

    fn grams(&self) -> &Grams {
        self.grams.get_or_init(|| Grams::read(&self.searched(), 1))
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
    /// encodings, matched as bytes; each is seven bytes), on AArch64 an
    /// `adr`, or the `add` that completes an `adrp`.
    #[must_use]
    pub fn leas_to(&self, lo: u64, hi: u64) -> Vec<u64> {
        if lo >= hi {
            return Vec::new();
        }
        if let (Some(index), Some(l), Some(h)) = (self.code_index(), self.rva(lo), self.rva(hi - 1))
        {
            let mut out: Vec<u64> = targets_in(&index.addrs, l, h)
                .iter()
                .filter_map(|&k| self.lea_site(k))
                .collect();
            out.sort_unstable();
            return out;
        }
        let mut out: Vec<u64> = self
            .addresses(|t| (lo..hi).contains(&t))
            .into_iter()
            .map(|(site, _)| site)
            .collect();
        out.sort_unstable();
        out
    }

    /// Every instruction that forms one of `targets` ([`Image::leas_to`]'s),
    /// as `(site, target)` in address order.
    #[must_use]
    pub fn leas_into(&self, targets: &[u64]) -> Vec<(u64, u64)> {
        let mut sorted = targets.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        if let Some(index) = self.code_index()
            && let Some(rvas) = self.rvas(&sorted)
        {
            let mut out: Vec<(u64, u64)> = rvas
                .iter()
                .flat_map(|&t| targets_in(&index.addrs, t, t))
                .filter_map(|&k| Some((self.lea_site(k)?, self.base + (k >> 32))))
                .collect();
            out.sort_unstable();
            return out;
        }
        self.addresses(|t| sorted.binary_search(&t).is_ok())
    }

    /// The RVA of each of `vas`, or `None` if one is outside the 4 GB the
    /// indexes cover.
    fn rvas(&self, vas: &[u64]) -> Option<Vec<u32>> {
        vas.iter().map(|&va| self.rva(va)).collect()
    }

    /// The `lea` whose operand an [`CodeIndex::addrs`] entry is, as its
    /// address: on x86-64 the two bytes before the `ModRM` must be `REX.W`
    /// (`48` or `4c`) and `8d`.
    fn lea_site(&self, entry: u64) -> Option<u64> {
        let site = self.base + (entry & 0xffff_ffff);
        if self.pe.machine == Machine::Aarch64 {
            return Some(site);
        }
        let at = site - 2;
        matches!(self.read(at, 2)?, [0x48 | 0x4c, 0x8d]).then_some(at)
    }

    /// Every `[rip + disp32]` operand on x86-64 whose address is one of
    /// `targets`, as `(ModRM, target)` in address order: the byte with mod
    /// 00 and r/m 101 that is followed by the displacement. The bytes before
    /// it say which instruction it is. `None` where the index can't answer:
    /// on AArch64, or a target more than 4 GB past the image's base.
    #[must_use]
    pub fn rip_operands(&self, targets: &[u64]) -> Option<Vec<(u64, u64)>> {
        if self.pe.machine == Machine::Aarch64 {
            return None;
        }
        let index = self.code_index()?;
        let mut rvas = self.rvas(targets)?;
        rvas.sort_unstable();
        rvas.dedup();
        let mut out: Vec<(u64, u64)> = rvas
            .iter()
            .flat_map(|&t| targets_in(&index.addrs, t, t))
            .map(|&k| (self.base + (k & 0xffff_ffff), self.base + (k >> 32)))
            .collect();
        out.sort_unstable();
        Some(out)
    }

    /// The instructions of [`Image::rip_operands`] that start `before`
    /// bytes ahead of the `ModRM` and whose bytes up to `after` past it are
    /// in the same executable section, as `(instruction, target)`.
    #[must_use]
    pub fn rip_instructions(
        &self,
        targets: &[u64],
        before: u64,
        after: u64,
    ) -> Option<Vec<(u64, u64)>> {
        let text = self.text();
        let operands = self.rip_operands(targets)?;
        Some(
            operands
                .into_iter()
                .filter_map(|(modrm, target)| {
                    let at = modrm.checked_sub(before)?;
                    text.iter()
                        .any(|&(s, e)| s <= at && modrm + after <= e)
                        .then_some((at, target))
                })
                .collect(),
        )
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

    /// Every direct call (`call rel32`, `bl`) to one of `targets`, and
    /// outside a PE every `call [rip + slot]` whose GOT slot holds one, as
    /// `(site, target)` in address order.
    #[must_use]
    pub fn calls_into(&self, targets: &[u64]) -> Vec<(u64, u64)> {
        let mut sorted = targets.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        if let Some(index) = self.code_index()
            && let Some(rvas) = self.rvas(&sorted)
        {
            let mut out: Vec<(u64, u64)> = rvas
                .iter()
                .flat_map(|&t| targets_in(&index.calls, t, t))
                .map(|&k| (self.base + (k & 0xffff_ffff), self.base + (k >> 32)))
                .collect();
            out.sort_unstable();
            return out;
        }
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

    /// Read the code and data indexes now, on up to `threads` threads, so
    /// that the searches running beside each other later don't wait for one
    /// of them to read the image. Without it, each index is read on the
    /// thread of the first search that needs it, and no thread is started.
    pub fn prepare(&self, threads: usize) {
        self.code.get_or_init(|| self.read_code(threads));
        self.words.get_or_init(|| self.read_words(threads));
        self.grams
            .get_or_init(|| Grams::read(&self.searched(), threads));
        self.pointer_index();
    }

    fn code_index(&self) -> Option<&CodeIndex> {
        self.code.get_or_init(|| self.read_code(1)).as_ref()
    }

    /// The [`CodeIndex`], read on `threads` threads. `None` when the
    /// executable sections aren't in address order or a site is more than
    /// 4 GB past the base, where the searches read the code instead.
    fn read_code(&self, threads: usize) -> Option<CodeIndex> {
        // Chunks of each section, read on `threads` threads. A chunk reads
        // past its end into the rest of the section for the bytes its last
        // sites need.
        const CHUNK: usize = 8 << 20;
        let text = self.text();
        if text.windows(2).any(|w| w[1].0 < w[0].1) {
            return None;
        }
        let mut sections = Vec::new();
        for &(start, end) in &text {
            self.rva(end)?;
            sections.push((start, self.read(start, usize::try_from(end - start).ok()?)?));
        }
        if self.pe.machine == Machine::Aarch64 {
            let (mut addrs, mut calls) = (Vec::new(), Vec::new());
            for &(start, code) in &sections {
                let mut found = Vec::new();
                a64_addresses(code, start, &|_| true, &mut found);
                addrs.extend(
                    found
                        .into_iter()
                        .filter_map(|(site, t)| Some(pack(self.rva(t)?, self.rva(site)?))),
                );
                for (pc, insn) in a64::instructions(code, start) {
                    if let a64::Insn::Bl { target } = insn
                        && let (Some(t), Some(site)) = (self.rva(target), self.rva(pc))
                    {
                        calls.push(pack(t, site));
                    }
                }
            }
            addrs.sort_unstable();
            calls.sort_unstable();
            return Some(CodeIndex { addrs, calls });
        }
        let chunks: Vec<(u64, &[u8], usize)> = sections
            .iter()
            .flat_map(|&(start, code)| {
                (0..code.len())
                    .step_by(CHUNK)
                    .map(move |at| (start, code, at))
            })
            .collect();
        let parts = par(threads, chunks.len(), |k| {
            let (start, code, from) = chunks[k];
            let (mut addrs, mut calls) = (Vec::new(), Vec::new());
            self.read_x64(
                start,
                code,
                from..(from + CHUNK).min(code.len()),
                &mut addrs,
                &mut calls,
            );
            (addrs, calls)
        });
        let (mut addrs, mut calls) = (Vec::new(), Vec::new());
        for (a, c) in parts {
            addrs.extend(a);
            calls.extend(c);
        }
        if threads > 1 {
            std::thread::scope(|s| {
                s.spawn(|| addrs.sort_unstable());
                calls.sort_unstable();
            });
        } else {
            addrs.sort_unstable();
            calls.sort_unstable();
        }
        Some(CodeIndex { addrs, calls })
    }

    /// The [`CodeIndex`] entries of the sites `range` of the x86-64 section
    /// `code` at `start`. The bounds are the searches': a `lea` needs its
    /// seven bytes, a `call rel32` five and a `call [rip + slot]` six.
    fn read_x64(
        &self,
        start: u64,
        code: &[u8],
        range: std::ops::Range<usize>,
        addrs: &mut Vec<u64>,
        calls: &mut Vec<u64>,
    ) {
        let disp = |at: usize| i64::from(i32::from_le_bytes(code[at..at + 4].try_into().unwrap()));
        let site = |at: usize| (start - self.base) as u32 + at as u32;
        let len = code.len();
        for at in range {
            let b = code[at];
            if b & 0xc7 == 0x05 && at >= 2 && at + 5 <= len {
                let target = (start + at as u64 + 5).wrapping_add_signed(disp(at + 1));
                if let Some(t) = self.rva(target) {
                    addrs.push(pack(t, site(at)));
                }
            }
            if b == 0xe8 && at + 5 <= len {
                let target = (start + at as u64 + 5).wrapping_add_signed(disp(at + 1));
                if let Some(t) = self.rva(target) {
                    calls.push(pack(t, site(at)));
                }
            } else if b == 0xff
                && self.pe.format != Format::Pe
                && at + 6 <= len
                && code[at + 1] == 0x15
            {
                let slot = (start + at as u64 + 6).wrapping_add_signed(disp(at + 2));
                if let Some(t) = self.got(slot).and_then(|t| self.rva(t)) {
                    calls.push(pack(t, site(at)));
                }
            }
        }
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
            let end = code.len().saturating_sub(2);
            for at in memchr::memchr_iter(0x83, &code[..end]) {
                if code[at + 1] >= 0xf8 && code[at + 2] == imm {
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
        // A PE's loader rebases its pointers in place; it writes none the
        // file leaves out.
        if self.pe.format != Format::Pe
            && let Some(target) = self.rva(va).and_then(|rva| self.loaded_pointer(rva))
        {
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

    /// [`PeImage::loaded_pointer`], answered from [`Filled`] for a slot the
    /// loader leaves alone.
    fn loaded_pointer(&self, rva: u32) -> Option<u32> {
        let filled = self
            .filled
            .get_or_init(|| Filled::read(self.pe.loaded_pointers()));
        if filled.as_ref().is_some_and(|f| !f.holds(rva)) {
            return None;
        }
        self.pe.loaded_pointer(rva)
    }

    /// The slots `at` that a walk over the data sections visits, 8 bytes
    /// apart from each section's start while `at + span` is within it,
    /// whose word at `at + anchor` ([`Image::qword`]'s) is in one of the
    /// inclusive `ranges`: in the walk's order, sections in the order
    /// [`Image::data`] lists them.
    ///
    /// The words are looked up by value, so a walk that looks for a word it
    /// knows (a string's address, a vtable's, code) reads only the slots
    /// that hold it.
    #[must_use]
    pub fn slots_holding(&self, ranges: &[(u64, u64)], anchor: u64, span: u64) -> Vec<u64> {
        let indexed: Option<Vec<(u32, u32)>> = ranges
            .iter()
            .map(|&(lo, hi)| Some((self.rva(lo)?, self.rva(hi)?)))
            .collect();
        let mut held: Vec<u64> = Vec::new();
        if let (Some(index), Some(rvas)) = (self.word_index(), indexed) {
            held.extend(
                rvas.iter()
                    .filter(|(lo, hi)| lo <= hi)
                    .flat_map(|&(lo, hi)| targets_in(index, lo, hi))
                    .map(|&k| self.base + (k & 0xffff_ffff)),
            );
        } else {
            for (start, end) in self.data() {
                for slot in (start..end).step_by(8) {
                    if self
                        .qword(slot)
                        .is_some_and(|v| ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&v)))
                    {
                        held.push(slot);
                    }
                }
            }
        }
        held.sort_unstable();
        held.dedup();
        walk(&self.data(), &held, anchor, span)
    }

    /// The panic `Location`s whose file ends at one of `ends`: 24 bytes of
    /// a `&str` shorter than 0x200 bytes, then the line and column, in the
    /// data sections' order.
    #[must_use]
    pub fn locations_ending(&self, ends: &[u64]) -> Vec<u64> {
        const MAX: u64 = 0x200;
        // The text starts `len < MAX` bytes before its end, the address
        // wrapping past zero for an end below MAX.
        let ranges: Vec<(u64, u64)> = ends
            .iter()
            .flat_map(|&e| match e.checked_sub(MAX - 1) {
                Some(lo) => vec![(lo, e)],
                None => vec![(0, e), (e.wrapping_sub(MAX - 1), u64::MAX)],
            })
            .collect();
        self.slots_holding(&ranges, 0, 24)
            .into_iter()
            .filter(|&at| {
                matches!(
                    (self.qword(at), self.qword(at + 8)),
                    (Some(ptr), Some(len)) if len < MAX && ends.contains(&ptr.wrapping_add(len))
                )
            })
            .collect()
    }

    /// Each slot `start + 8k` of each data section whose word, as
    /// [`Image::qword`] reads it, is within 4 GB of the base, packed as
    /// `word RVA << 32 | slot RVA` and sorted. `None` when a section ends
    /// more than 4 GB past the base.
    fn word_index(&self) -> Option<&Vec<u64>> {
        self.words.get_or_init(|| self.read_words(1)).as_ref()
    }

    fn read_words(&self, threads: usize) -> Option<Vec<u64>> {
        const CHUNK: u64 = 4 << 20;
        let mut chunks = Vec::new();
        for (start, end) in self.data() {
            self.rva(end)?;
            chunks.extend(
                (start..end)
                    .step_by(CHUNK as usize)
                    .map(|at| (at, (at + CHUNK).min(end))),
            );
        }
        let parts = par(threads, chunks.len(), |k| {
            let (from, to) = chunks[k];
            (from..to)
                .step_by(8)
                .filter_map(|slot| Some(pack(self.rva(self.qword(slot)?)?, self.rva(slot)?)))
                .collect::<Vec<u64>>()
        });
        let mut out = parts.concat();
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// Every pointer-sized slot in a data section that holds one of
    /// `targets` once loaded, as `(slot, target)`: the words the file
    /// holds, and the slots an ELF's relocations or a Mach-O's fixups
    /// fill (which hold no address in the file).
    #[must_use]
    pub fn pointers_into(&self, targets: &[u64]) -> Vec<(u64, u64)> {
        if let Some(index) = self.pointer_index()
            && let Some(mut rvas) = self.rvas(targets)
        {
            rvas.sort_unstable();
            rvas.dedup();
            let mut out: Vec<(u64, u64)> = rvas
                .iter()
                .flat_map(|&t| targets_in(index, t, t))
                .map(|&k| (self.base + (k & 0xffff_ffff), self.base + (k >> 32)))
                .collect();
            out.sort_unstable();
            out.dedup();
            return out;
        }
        let set: std::collections::BTreeSet<u64> = targets.iter().copied().collect();
        let mut out = Vec::new();
        for (start, words) in self.data_words() {
            for (k, w) in words.chunks_exact(8).enumerate() {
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

    /// Each data section's start and its whole words.
    fn data_words(&self) -> Vec<(u64, &'a [u8])> {
        self.data()
            .into_iter()
            .filter_map(|(start, end)| {
                let n = usize::try_from(end - start).ok()?;
                Some((start, self.read(start, n & !7)?))
            })
            .collect()
    }

    /// Every slot [`Image::pointers_into`] finds, packed as `target RVA <<
    /// 32 | slot RVA` and sorted: the words of the data sections that hold
    /// an address within 4 GB of the base, and the slots the loader fills.
    /// `None` when a data section ends more than 4 GB past the base.
    fn pointer_index(&self) -> Option<&Vec<u64>> {
        self.pointers
            .get_or_init(|| {
                let mut out = Vec::new();
                for (start, words) in self.data_words() {
                    let first = self.rva(start)?;
                    self.rva(start + words.len() as u64)?;
                    for (k, w) in words.chunks_exact(8).enumerate() {
                        let v = u64::from_le_bytes(w.try_into().unwrap_or_default());
                        if let Some(t) = self.rva(v) {
                            out.push(pack(t, first + 8 * k as u32));
                        }
                    }
                }
                if self.pe.format != Format::Pe {
                    out.extend(
                        self.pe
                            .loaded_pointers()
                            .iter()
                            .map(|(&slot, &target)| pack(target, slot)),
                    );
                }
                out.sort_unstable();
                Some(out)
            })
            .as_ref()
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

/// Every position where `finder`'s needle starts in `haystack`,
/// overlapping matches included.
fn positions<'h>(
    finder: &'h memchr::memmem::Finder<'_>,
    haystack: &'h [u8],
) -> impl Iterator<Item = usize> + 'h {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let at = pos + finder.find(haystack.get(pos..)?)?;
        pos = at + 1;
        Some(at)
    })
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
    fn find_at_the_start_later_and_overlapping() {
        let all = |hay: &[u8], needle: &[u8]| {
            positions(&memchr::memmem::Finder::new(needle), hay).collect::<Vec<_>>()
        };
        assert_eq!(all(b"abcabc", b"abc"), [0, 3]);
        assert_eq!(all(b"ababa", b"aba"), [0, 2]);
        assert_eq!(all(b"aaaa", b"aa"), [0, 1, 2]);
        assert!(all(b"abcabc", b"zzz").is_empty());
    }

    /// Bytes that look like an image's: mostly code-like noise, some text.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut x = seed;
        (0..len)
            .map(|_| {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (x >> 56) as u8
            })
            .collect()
    }

    #[test]
    fn the_gram_filter_finds_every_match() {
        let mut a = noise(3 * GRAM_BLOCK + 17, 1);
        let mut b = noise(GRAM_BLOCK - 5, 2);
        let needles: [&[u8]; 5] = [
            b"gpui-pre/src\\taffy.rs",
            b"app-body",
            b"aba",
            b"q\0r\xffs",
            b"x",
        ];
        // At the start, across each block's end, overlapping, at the end.
        for (k, needle) in needles.iter().enumerate() {
            let n = needle.len();
            for at in [0, GRAM_BLOCK - n / 2, 2 * GRAM_BLOCK - 1, a.len() - n] {
                a[at..at + n].copy_from_slice(needle);
            }
            b[100 + k * 50..100 + k * 50 + n].copy_from_slice(needle);
        }
        a[5000..5005].copy_from_slice(b"ababa");
        let sections: [(u64, &[u8]); 2] = [(0x1000, &a), (0x10_0000, &b)];
        let grams = Grams::read(&sections, 3);
        for needle in needles.iter().copied().chain([&b"ab"[..], b"zzzz-none"]) {
            let all = find_in(&sections, None, needle);
            assert_eq!(find_in(&sections, Some(&grams), needle), all, "{needle:?}");
            if needle != b"zzzz-none" {
                assert!(!all.is_empty());
            }
        }
    }

    #[test]
    fn a_walk_visits_the_slots_holding_a_word() {
        // Sections with unaligned starts, a gap, and one inside another.
        let sections = [(0x1003, 0x1203), (0x1300, 0x1500), (0x1100, 0x1180)];
        let held: Vec<u64> = (0x1000..0x1600)
            .step_by(4)
            .filter(|v| v % 12 != 0)
            .collect();
        for (anchor, span) in [(0, 8), (0, 0x40), (0x28, 0x30), (24, 40)] {
            let mut want = Vec::new();
            for &(start, end) in &sections {
                let mut at = start;
                while at + span <= end {
                    if held.contains(&(at + anchor)) {
                        want.push(at);
                    }
                    at += 8;
                }
            }
            assert_eq!(
                walk(&sections, &held, anchor, span),
                want,
                "{anchor} {span}"
            );
        }
    }

    #[test]
    fn an_index_range_reaches_the_last_rva() {
        let index = [pack(0, 1), pack(5, 2), pack(5, 3), pack(u32::MAX, 4)];
        assert_eq!(targets_in(&index, 5, 5), &index[1..3]);
        assert_eq!(targets_in(&index, 1, u32::MAX), &index[1..]);
        assert!(targets_in(&index, 6, 7).is_empty());
    }

    #[test]
    fn filled_holds_exactly_the_loaders_slots() {
        let slots: std::collections::HashMap<u32, u32> =
            [0x1000, 0x1008, 0x1200, 0x3ff8].map(|s| (s, 0)).into();
        let filled = Filled::read(&slots).expect("aligned slots");
        for rva in (0xff0..0x4010).chain([0, 4, u32::MAX - 7]) {
            assert_eq!(filled.holds(rva), slots.contains_key(&rva), "{rva:#x}");
        }
        let none = std::collections::HashMap::default();
        assert!(!Filled::read(&none).expect("no slots").holds(0));
        assert!(Filled::read(&[(0x1004, 0)].into()).is_none());
    }

    #[test]
    fn par_returns_in_order() {
        for threads in [1, 4] {
            assert_eq!(
                par(threads, 100, |k| k * 2),
                (0..100).map(|k| k * 2).collect::<Vec<_>>()
            );
        }
        assert!(par(4, 0, |k| k).is_empty());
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
