//! The member list's width.
//!
//! The client asks one function for the width each time it renders the
//! list: the list's own render, the render of the column around it, which
//! makes the list's panel a pixel wider for its border, and a few others.
//! The function takes no arguments and picks one of three widths by the
//! client's density:
//!
//! ```text
//! movss xmm0, [rip + compact]    ; 256.0 on builds 2208 and 2498
//! movss xmm1, [rip + default]    ; 264.0
//! movss xmm2, [rip + spacious]   ; 268.0
//! jmp   by_density
//! ```
//!
//! On macOS the loads sit inside `push rbp; mov rbp, rsp` and `pop rbp`.
//! Build 2.0.3 reads the density itself and indexes a table of the three
//! widths:
//!
//! ```text
//! call  density
//! movzx eax, al
//! lea   rcx, [rip + widths]
//! movss xmm0, [rcx + rax*4]
//! ret
//! ```
//!
//! [`resolve`] finds it among the calls of the list's render, the function
//! that names `member-list-aside`, direct or through the GOT (Linux). The widths are constants other code
//! loads too, so a host that gives the list a width writes [`fixed`] over
//! the start of the function instead, and the bytes it held back to undo
//! it. The client then lays out the list, its rows and the chat beside it
//! itself.

use anyhow::{Context, Result};
use iced_x86::{Code, Decoder, DecoderOptions, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

use crate::image::{Image, one_of};

const ROOT: &[u8] = b"member-list-aside";

/// The function that gives the member list's width.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemberWidth {
    /// Its address.
    pub width: u64,
    /// Its widths for the compact, default and spacious densities.
    pub widths: [f32; 3],
    /// Its first [`FIXED_LEN`] bytes, which [`fixed`] replaces.
    pub original: Vec<u8>,
}

/// The length of [`fixed`].
pub const FIXED_LEN: usize = 10;

/// `mov eax, width; movd xmm0, eax; ret`: the function returning `width`.
#[must_use]
pub fn fixed(width: f32) -> [u8; FIXED_LEN] {
    let w = width.to_bits().to_le_bytes();
    [0xb8, w[0], w[1], w[2], w[3], 0x66, 0x0f, 0x6e, 0xc0, 0xc3]
}

/// The three widths of a function shaped as in the [module docs](self):
/// constant loads into `xmm0`, `xmm1` and `xmm2`, in any order, then a
/// `jmp`, with nothing else but a frame around them.
fn widths_of(image: &Image<'_>, at: u64) -> Option<[f32; 3]> {
    let code = image.read(at, 48)?;
    let mut widths: [Option<f32>; 3] = [None; 3];
    for i in Decoder::with_ip(64, code, at, DecoderOptions::NONE) {
        match i.code() {
            Code::Push_r64 | Code::Pop_r64 if i.op0_register() == Register::RBP => {}
            Code::Mov_r64_rm64 | Code::Mov_rm64_r64
                if i.op0_register() == Register::RBP && i.op1_register() == Register::RSP => {}
            Code::Endbr64 => {}
            Code::Movss_xmm_xmmm32 if i.is_ip_rel_memory_operand() => {
                let n = match i.op0_register() {
                    Register::XMM0 => 0,
                    Register::XMM1 => 1,
                    Register::XMM2 => 2,
                    _ => return None,
                };
                widths[n] = Some(f32::from_bits(image.dword(i.ip_rel_memory_address())?));
            }
            _ if i.mnemonic() == Mnemonic::Jmp && i.op0_kind() == OpKind::NearBranch64 => {
                let [Some(a), Some(b), Some(c)] = widths else {
                    return None;
                };
                return Some([a, b, c]);
            }
            _ => return None,
        }
    }
    None
}

/// The three widths of a function shaped as in 2.0.3: a short function
/// that loads its result from a table of floats, `movss xmm0, [table +
/// index*4]`, with the table's address formed by `lea` before it.
fn table_widths(image: &Image<'_>, at: u64) -> Option<[f32; 3]> {
    const SPAN: usize = 64;
    let code = image.read(at, SPAN)?;
    let mut table: Option<(Register, u64)> = None;
    for i in Decoder::with_ip(64, code, at, DecoderOptions::NONE) {
        if i.is_invalid() || i.mnemonic() == Mnemonic::Ret || i.mnemonic() == Mnemonic::Int3 {
            return None;
        }
        if i.mnemonic() == Mnemonic::Lea && i.is_ip_rel_memory_operand() {
            table = Some((i.op0_register(), i.ip_rel_memory_address()));
            continue;
        }
        if i.code() == Code::Movss_xmm_xmmm32
            && i.op0_register() == Register::XMM0
            && i.memory_index_scale() == 4
            && i.memory_displacement64() == 0
            && let Some((base, address)) = table
            && i.memory_base() == base
        {
            let width = |k: u64| Some(f32::from_bits(image.dword(address + 4 * k)?));
            let widths = [width(0)?, width(1)?, width(2)?];
            return widths
                .iter()
                .all(|w| w.is_finite() && *w > 0.0)
                .then_some(widths);
        }
    }
    None
}

/// The widths of a function shaped either way.
fn widths(image: &Image<'_>, at: u64) -> Option<[f32; 3]> {
    widths_of(image, at).or_else(|| table_widths(image, at))
}

/// Find the member list's width in `image`.
pub fn resolve(image: &Image<'_>) -> Result<MemberWidth> {
    let mut renders: Vec<(u64, u64)> = image
        .leas_into(&image.find(ROOT))
        .into_iter()
        .filter_map(|(site, _)| image.function(site))
        .collect();
    renders.sort_unstable();
    renders.dedup();
    let mut found = Vec::new();
    for &(start, end) in &renders {
        let code = image
            .read(start, usize::try_from(end - start)?)
            .context("the list's render")?;
        for i in Decoder::with_ip(64, code, start, DecoderOptions::NONE) {
            if let Some(target) = image.callee(&i).map(|t| image.through_thunks(t))
                && widths(image, target).is_some()
            {
                found.push(target);
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    let width = one_of("the member list's width", &found)
        .with_context(|| format!("{} functions name {ROOT:?}", renders.len()))?;
    Ok(MemberWidth {
        width,
        widths: widths(image, width).context("the width's loads")?,
        original: image
            .read(width, FIXED_LEN)
            .context("the width's bytes")?
            .to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_returns_the_width() {
        let code = fixed(200.0);
        let insns: Vec<_> = Decoder::with_ip(64, &code, 0, DecoderOptions::NONE)
            .into_iter()
            .collect();
        assert_eq!(insns.len(), 3);
        assert_eq!(insns[0].code(), Code::Mov_r32_imm32);
        assert_eq!(insns[0].immediate32(), 200.0f32.to_bits());
        assert_eq!(insns[1].code(), Code::Movd_xmm_rm32);
        assert_eq!(insns[2].mnemonic(), Mnemonic::Ret);
    }

    #[test]
    fn finds_the_member_list_width_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let m = resolve(&image).unwrap();
        assert_eq!(m.width - image.base(), 0x509_1800);
        assert_eq!(
            m.widths.map(f32::to_bits),
            [256.0f32, 264.0, 268.0].map(f32::to_bits)
        );
    }
}
