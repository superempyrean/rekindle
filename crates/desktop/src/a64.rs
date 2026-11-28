//! AArch64 instructions, decoded as far as [`crate::flow`] reads them: the
//! addresses code forms, the constants it moves, its loads, stores and
//! calls, and which general registers every other instruction writes.
//!
//! Registers are numbered 0 to 30 (`x0` to `x30`). Number 31 is `sp` where
//! the instruction reads it as a base or adds to it, and the zero register
//! elsewhere; [`ZR`] stands for the zero register as a source.

/// The stack pointer, as a base or an `add`'s operand.
pub const SP: u8 = 31;
/// The zero register as a source operand.
pub const ZR: u8 = 32;

/// One decoded instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insn {
    /// `adrp rd, page`.
    Adrp {
        rd: u8,
        page: u64,
    },
    /// `adr rd, target`.
    Adr {
        rd: u8,
        target: u64,
    },
    /// `add rd, rn, #imm` or `sub` (a negative `imm`). `rd` and `rn` may be
    /// [`SP`]; `mov rd, sp` is `add rd, sp, #0`.
    AddImm {
        rd: u8,
        rn: u8,
        imm: i64,
    },
    /// `movz`, `movn`, or `orr rd, zr, #bitmask`: `rd` holds `imm`.
    MovImm {
        rd: u8,
        imm: u64,
    },
    /// `movk rd, #imm16, lsl #shift`.
    MovK {
        rd: u8,
        imm16: u16,
        shift: u8,
    },
    /// `mov rd, rm` (`orr rd, zr, rm`). `rm` may be [`ZR`].
    MovReg {
        rd: u8,
        rm: u8,
    },
    /// `ldr` of `width` bytes into `rt` from `[rn + imm]`, any addressing
    /// form; `writeback` is the change to `rn` of a pre- or post-indexed
    /// form, applied after the access for a post-index (`imm` is then 0).
    Load {
        rt: u8,
        rn: u8,
        imm: i64,
        width: u8,
        writeback: Option<i64>,
    },
    /// `str` of `width` bytes from `rt` ([`ZR`] for `wzr`/`xzr`).
    Store {
        rt: u8,
        rn: u8,
        imm: i64,
        width: u8,
        writeback: Option<i64>,
    },
    /// `ldp rt, rt2, [rn + imm]`.
    LoadPair {
        rt: u8,
        rt2: u8,
        rn: u8,
        imm: i64,
        width: u8,
        writeback: Option<i64>,
    },
    /// `stp rt, rt2, [rn + imm]`.
    StorePair {
        rt: u8,
        rt2: u8,
        rn: u8,
        imm: i64,
        width: u8,
        writeback: Option<i64>,
    },
    /// A load into SIMD registers (`ldr q0`, `ldp q0, q1`), `width` bytes
    /// in all.
    LoadSimd {
        rn: u8,
        imm: i64,
        width: u8,
        writeback: Option<i64>,
    },
    /// A store from SIMD registers.
    StoreSimd {
        rn: u8,
        imm: i64,
        width: u8,
        writeback: Option<i64>,
    },
    /// `ldr rt, target`: a PC-relative literal load.
    LoadLiteral {
        rt: u8,
        target: u64,
        width: u8,
    },
    /// `bl target`.
    Bl {
        target: u64,
    },
    /// `blr rn`.
    Blr {
        rn: u8,
    },
    /// `b target`.
    B {
        target: u64,
    },
    /// `br rn`.
    Br {
        rn: u8,
    },
    Ret,
    /// `b.cond`, `cbz`, `cbnz`, `tbz`, `tbnz`. `zero` is the register
    /// `cbz` and `cbnz` compare with zero.
    CondBranch {
        target: u64,
        zero: Option<u8>,
    },
    /// `cmp rn, #imm` (`subs zr, rn, #imm`).
    CmpImm {
        rn: u8,
        imm: u64,
    },
    /// Anything else, with the general registers it writes.
    Other {
        writes: [Option<u8>; 2],
    },
}

fn sext(value: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((value << shift) as i64) >> shift
}

/// `DecodeBitMasks` for a logical immediate: the value `orr` with an
/// immediate operand puts in a register, or `None` for a reserved encoding.
fn bitmask(n: u32, immr: u32, imms: u32, sf: bool) -> Option<u64> {
    let combined = (n << 6) | (!imms & 0x3f);
    if combined == 0 {
        return None;
    }
    let len = combined.ilog2();
    if len == 0 {
        return None;
    }
    let size = 1u32 << len;
    let levels = size - 1;
    let s = imms & levels;
    let r = immr & levels;
    if s == levels {
        return None;
    }
    let welem = if s + 1 == 64 {
        u64::MAX
    } else {
        (1u64 << (s + 1)) - 1
    };
    let elem = if size == 64 {
        welem.rotate_right(r)
    } else {
        let mask = (1u64 << size) - 1;
        ((welem >> r) | (welem << (size - r))) & mask
    };
    let mut out = 0u64;
    let mut at = 0;
    while at < 64 {
        out |= elem << at;
        at += size;
    }
    Some(if sf { out } else { out & 0xffff_ffff })
}

/// The data-processing (immediate) instructions [`decode`] reads:
/// PC-relative addresses, `add` and `sub`, moves and `orr` with a bitmask.
fn data_immediate(w: u32, pc: u64) -> Option<Insn> {
    let rd = (w & 31) as u8;
    let rn = ((w >> 5) & 31) as u8;
    let sf = w >> 31 == 1;
    let wd = |r: u8| Insn::Other {
        writes: [(r != 31).then_some(r), None],
    };
    // PC-relative addressing.
    if w & 0x1f00_0000 == 0x1000_0000 {
        let imm = sext(u64::from(((w >> 3) & 0x1f_fffc) | ((w >> 29) & 3)), 21);
        return Some(if w >> 31 == 1 {
            Insn::Adrp {
                rd,
                page: (pc & !0xfff).wrapping_add_signed(imm << 12),
            }
        } else {
            Insn::Adr {
                rd,
                target: pc.wrapping_add_signed(imm),
            }
        });
    }
    // Add/subtract (immediate).
    if w & 0x1f80_0000 == 0x1100_0000 {
        let imm12 = u64::from((w >> 10) & 0xfff);
        let imm = if (w >> 22) & 1 == 1 {
            imm12 << 12
        } else {
            imm12
        };
        let sub = (w >> 30) & 1 == 1;
        let flags = (w >> 29) & 1 == 1;
        if flags {
            if rd == 31 && sub {
                return Some(Insn::CmpImm { rn, imm });
            }
            return Some(wd(rd));
        }
        let imm = i64::try_from(imm).unwrap_or(0);
        return Some(Insn::AddImm {
            rd,
            rn,
            imm: if sub { -imm } else { imm },
        });
    }
    // Move wide (immediate).
    if w & 0x1f80_0000 == 0x1280_0000 {
        let imm16 = u64::from((w >> 5) & 0xffff);
        let shift = ((w >> 21) & 3) * 16;
        return Some(match (w >> 29) & 3 {
            0 => {
                let v = !(imm16 << shift);
                Insn::MovImm {
                    rd,
                    imm: if sf { v } else { v & 0xffff_ffff },
                }
            }
            2 => Insn::MovImm {
                rd,
                imm: imm16 << shift,
            },
            3 => Insn::MovK {
                rd,
                imm16: imm16 as u16,
                shift: shift as u8,
            },
            _ => wd(rd),
        });
    }
    // Logical (immediate): `mov rd, #bitmask` is `orr rd, zr, #imm`.
    if w & 0x1f80_0000 == 0x1200_0000 {
        let opc = (w >> 29) & 3;
        if opc == 1
            && rn == 31
            && let Some(imm) = bitmask((w >> 22) & 1, (w >> 16) & 0x3f, (w >> 10) & 0x3f, sf)
        {
            return Some(Insn::MovImm { rd, imm });
        }
        return Some(wd(rd));
    }
    None
}

/// Decode the instruction `w` at `pc`.
#[must_use]
pub fn decode(w: u32, pc: u64) -> Insn {
    let rd = (w & 31) as u8;
    let rn = ((w >> 5) & 31) as u8;
    let wd = |r: u8| Insn::Other {
        writes: [(r != 31).then_some(r), None],
    };

    if w & 0x1c00_0000 == 0x1000_0000
        && let Some(insn) = data_immediate(w, pc)
    {
        return insn;
    }
    // Logical (shifted register): `mov rd, rm` is `orr rd, zr, rm`.
    if w & 0x1f00_0000 == 0x0a00_0000 {
        let opc = (w >> 29) & 3;
        let rm = ((w >> 16) & 31) as u8;
        let plain = (w >> 21) & 1 == 0 && (w >> 10).trailing_zeros() >= 6;
        if opc == 1 && rn == 31 && plain {
            return Insn::MovReg {
                rd,
                rm: if rm == 31 { ZR } else { rm },
            };
        }
        return wd(rd);
    }
    // Unconditional branch (immediate).
    if w & 0x7c00_0000 == 0x1400_0000 {
        let target = pc.wrapping_add_signed(sext(u64::from(w & 0x03ff_ffff), 26) << 2);
        return if w >> 31 == 1 {
            Insn::Bl { target }
        } else {
            Insn::B { target }
        };
    }
    // Unconditional branch (register).
    if w & 0xffff_fc1f == 0xd63f_0000 {
        return Insn::Blr { rn };
    }
    if w & 0xffff_fc1f == 0xd61f_0000 {
        return Insn::Br { rn };
    }
    if w & 0xffff_fc1f == 0xd65f_0000 {
        return Insn::Ret;
    }
    // Conditional branches and compare-and-branch.
    if w & 0xff00_0010 == 0x5400_0000 || w & 0x7e00_0000 == 0x3400_0000 {
        let target = pc.wrapping_add_signed(sext(u64::from((w >> 5) & 0x7_ffff), 19) << 2);
        let zero = (w & 0x7e00_0000 == 0x3400_0000).then_some(rd);
        return Insn::CondBranch { target, zero };
    }
    if w & 0x7e00_0000 == 0x3600_0000 {
        let target = pc.wrapping_add_signed(sext(u64::from((w >> 5) & 0x3fff), 14) << 2);
        return Insn::CondBranch { target, zero: None };
    }
    // Loads and stores.
    if w & 0x0a00_0000 == 0x0800_0000 {
        return load_store(w, pc);
    }
    // System register reads write `rt`.
    if w & 0xfff0_0000 == 0xd530_0000 {
        return wd(rd);
    }
    // Data processing (register): every form writes `rd`, flag-setting
    // forms with `rd` 31 write nothing.
    if w & 0x0e00_0000 == 0x0a00_0000 {
        return wd(rd);
    }
    // Data processing (immediate) not decoded above: bitfield moves and
    // extracts.
    if w & 0x1c00_0000 == 0x1000_0000 {
        return wd(rd);
    }
    Insn::Other {
        writes: [None, None],
    }
}

/// A load or store of a register pair.
fn pair(w: u32) -> Insn {
    let rt = (w & 31) as u8;
    let rn = ((w >> 5) & 31) as u8;
    let simd = (w >> 26) & 1 == 1;
    let rt2 = ((w >> 10) & 31) as u8;
    let load = (w >> 22) & 1 == 1;
    let opc = w >> 30;
    let width: u8 = if simd {
        4 << opc
    } else if opc == 0 {
        4
    } else {
        8
    };
    let imm = sext(u64::from((w >> 15) & 0x7f), 7) * i64::from(width);
    let (imm, writeback) = match (w >> 23) & 3 {
        1 => (0, Some(imm)),
        3 => (imm, Some(imm)),
        _ => (imm, None),
    };
    if simd {
        let width = width.saturating_mul(2);
        return if load {
            Insn::LoadSimd {
                rn,
                imm,
                width,
                writeback,
            }
        } else {
            Insn::StoreSimd {
                rn,
                imm,
                width,
                writeback,
            }
        };
    }
    let rt = if rt == 31 && !load { ZR } else { rt };
    let rt2 = if rt2 == 31 && !load { ZR } else { rt2 };
    if load {
        Insn::LoadPair {
            rt,
            rt2,
            rn,
            imm,
            width,
            writeback,
        }
    } else {
        Insn::StorePair {
            rt,
            rt2,
            rn,
            imm,
            width,
            writeback,
        }
    }
}

fn load_store(w: u32, pc: u64) -> Insn {
    let rt = (w & 31) as u8;
    let rn = ((w >> 5) & 31) as u8;
    let simd = (w >> 26) & 1 == 1;
    let none = Insn::Other {
        writes: [None, None],
    };
    let gpr = |r: u8| (!simd && r != 31).then_some(r);

    // Load register (literal).
    if w & 0x3b00_0000 == 0x1800_0000 {
        let target = pc.wrapping_add_signed(sext(u64::from((w >> 5) & 0x7_ffff), 19) << 2);
        if simd {
            return none;
        }
        let width = match w >> 30 {
            0 => 4,
            1 | 2 => 8,
            _ => return none, // prfm
        };
        return Insn::LoadLiteral { rt, target, width };
    }
    if w & 0x3a00_0000 == 0x2800_0000 {
        return pair(w);
    }
    // Load/store register: unsigned offset, unscaled, pre- and post-index.
    let size = w >> 30;
    let opc = (w >> 22) & 3;
    let (imm, writeback) = if w & 0x3b00_0000 == 0x3900_0000 {
        (i64::from((w >> 10) & 0xfff) << size, None)
    } else if w & 0x3b20_0000 == 0x3800_0000 {
        let imm9 = sext(u64::from((w >> 12) & 0x1ff), 9);
        match (w >> 10) & 3 {
            0 => (imm9, None),
            1 => (0, Some(imm9)),
            3 => (imm9, Some(imm9)),
            _ => return none, // unprivileged forms
        }
    } else {
        // Register offsets, atomics and exclusives: only what they write
        // is read.
        return Insn::Other {
            writes: [if opc == 0 { None } else { gpr(rt) }, None],
        };
    };
    if simd {
        // `size` and `opc` together give the width; a 128-bit access has
        // `size` 0 and `opc` 2 or 3.
        let width = if opc & 2 != 0 && size == 0 {
            16
        } else {
            1u8 << size
        };
        let imm = if w & 0x3b00_0000 == 0x3900_0000 {
            i64::from((w >> 10) & 0xfff) * i64::from(width)
        } else {
            imm
        };
        return if opc & 1 == 1 {
            Insn::LoadSimd {
                rn,
                imm,
                width,
                writeback,
            }
        } else {
            Insn::StoreSimd {
                rn,
                imm,
                width,
                writeback,
            }
        };
    }
    let width = 1u8 << size;
    if opc == 0 {
        Insn::Store {
            rt: if rt == 31 { ZR } else { rt },
            rn,
            imm,
            width,
            writeback,
        }
    } else if size == 3 && opc == 2 {
        none // prfm
    } else {
        Insn::Load {
            rt,
            rn,
            imm,
            width,
            writeback,
        }
    }
}

/// The instructions of `code` at `start`, with their addresses.
pub fn instructions(code: &[u8], start: u64) -> impl Iterator<Item = (u64, Insn)> + '_ {
    code.chunks_exact(4).enumerate().map(move |(i, w)| {
        let pc = start + 4 * i as u64;
        (pc, decode(u32::from_le_bytes(w.try_into().unwrap()), pc))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        // adrp x8, #0x46a000 at 0x5459f58
        assert_eq!(
            decode(0xb000_2348, 0x5459f58),
            Insn::Adrp {
                rd: 8,
                page: 0x58c2000
            }
        );
        // add x8, x8, #0x9ff
        assert_eq!(
            decode(0x9127_fd08, 0),
            Insn::AddImm {
                rd: 8,
                rn: 8,
                imm: 0x9ff
            }
        );
        // sub sp, sp, #0x40
        assert_eq!(
            decode(0xd101_03ff, 0),
            Insn::AddImm {
                rd: 31,
                rn: 31,
                imm: -0x40
            }
        );
    }

    #[test]
    fn moves() {
        // mov w0, #0x4e8 (movz)
        assert_eq!(decode(0x5280_9d00, 0), Insn::MovImm { rd: 0, imm: 0x4e8 });
        // mov x0, #-1 (movn)
        assert_eq!(
            decode(0x9280_0000, 0),
            Insn::MovImm {
                rd: 0,
                imm: u64::MAX
            }
        );
        // movk x0, #0x1234, lsl #16
        assert_eq!(
            decode(0xf2a2_4680, 0),
            Insn::MovK {
                rd: 0,
                imm16: 0x1234,
                shift: 16
            }
        );
        // mov x19, x0
        assert_eq!(decode(0xaa00_03f3, 0), Insn::MovReg { rd: 19, rm: 0 });
        // mov w1, #0xff00ff00 (orr w1, wzr, #0xff00ff00)
        assert_eq!(
            decode(0x3208_9fe1, 0),
            Insn::MovImm {
                rd: 1,
                imm: 0xff00_ff00
            }
        );
    }

    #[test]
    fn loads_stores_and_branches() {
        // ldr x8, [x0, #0x18]
        assert_eq!(
            decode(0xf940_0c08, 0),
            Insn::Load {
                rt: 8,
                rn: 0,
                imm: 0x18,
                width: 8,
                writeback: None
            }
        );
        // str xzr, [x8, #0x80]
        assert_eq!(
            decode(0xf900_411f, 0),
            Insn::Store {
                rt: ZR,
                rn: 8,
                imm: 0x80,
                width: 8,
                writeback: None
            }
        );
        // stp x29, x30, [sp, #-16]!
        assert_eq!(
            decode(0xa9bf_7bfd, 0),
            Insn::StorePair {
                rt: 29,
                rt2: 30,
                rn: 31,
                imm: -16,
                width: 8,
                writeback: Some(-16)
            }
        );
        // bl -4 at 0x1000
        assert_eq!(decode(0x97ff_ffff, 0x1000), Insn::Bl { target: 0xffc });
        assert_eq!(decode(0xd65f_03c0, 0), Insn::Ret);
        assert_eq!(decode(0xd63f_0100, 0), Insn::Blr { rn: 8 });
        // cmp x0, #3
        assert_eq!(decode(0xf100_0c1f, 0), Insn::CmpImm { rn: 0, imm: 3 });
    }
}
