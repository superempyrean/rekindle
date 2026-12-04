//! The emoji picker's sprite sheets and the HTTP cache the client reads
//! them from.
//!
//! The picker's grid draws Unicode emoji from sprite sheets, one per size
//! and skin tone, which the client names in a table of `(&str, &str)`
//! pairs in its read-only data: `spritesheet-emoji-40` and its URL on
//! `cdn.discordapp.com`. libdiscord's HTTP layer caches each response in a
//! file of its own, `LDHTTP1\n`, a `u32` length, the metadata as JSON and
//! the body, and reads it back with one function, [`CacheRead::read`]:
//! `read(out, cache, url: *const u8, url_len, max_bytes) -> out`. Its
//! result is `2` for none; otherwise the body is a `Vec<u8>` (`capacity,
//! pointer, length`) at [`CacheRead::body_at`]. The media loader writes a
//! body it fetched with [`CacheRead::write`], which takes ten words and
//! borrows the body as a `&[u8]` among them.
//!
//! The read and the write both load the magic. The read compares the
//! file's start with it, `lea r8, magic; push 8; pop r9; call`; the write
//! appends it, `lea rdx, magic`. The read fills its result last: a
//! `movups [out + body_at], xmm` and `mov [out + body_at + 0x10], r`, then
//! the tag, `setnz cl; mov [out], rcx`.

use anyhow::{Context, Result};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::image::{Image, one_of};

const MAGIC: &[u8] = b"LDHTTP1\n";
const SHEET: &[u8] = b"spritesheet-";

/// The HTTP cache's read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CacheRead {
    pub read: u64,
    pub body_at: usize,
    pub write: u64,
}

/// One of the picker's sprite sheets: its name, `spritesheet-<tone>-<size>`,
/// and its URL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sheet {
    pub name: String,
    pub url: String,
}

impl Sheet {
    /// The size the name gives, `40` for `spritesheet-emoji-40`.
    pub fn size(&self) -> Option<u32> {
        self.name.rsplit('-').next()?.parse().ok()
    }
}

fn decode(image: &Image<'_>, start: u64, end: u64) -> Option<Vec<Instruction>> {
    let code = image.read(start, usize::try_from(end - start).ok()?)?;
    Some(
        Decoder::with_ip(64, code, start, DecoderOptions::NONE)
            .into_iter()
            .collect(),
    )
}

/// Where the read writes the body: the last `movups [r + a], xmm` followed
/// by `mov [r + a + 0x10], reg` before the tag's `setnz cl`.
fn body_at(insns: &[Instruction]) -> Option<usize> {
    let tag = insns
        .iter()
        .position(|i| i.mnemonic() == Mnemonic::Setne && i.op0_register() == Register::CL)?;
    let stores: Vec<&Instruction> = insns[..tag]
        .iter()
        .filter(|i| {
            i.op0_kind() == OpKind::Memory
                && i.memory_index() == Register::None
                && matches!(i.mnemonic(), Mnemonic::Movups | Mnemonic::Mov)
        })
        .collect();
    stores.windows(2).rev().find_map(|w| {
        let (wide, word) = (w[0], w[1]);
        (wide.mnemonic() == Mnemonic::Movups
            && word.mnemonic() == Mnemonic::Mov
            && word.memory_base() == wide.memory_base()
            && word.memory_displacement64() == wide.memory_displacement64() + 0x10
            && (0x8..0x40).contains(&wide.memory_displacement64()))
        .then(|| wide.memory_displacement64() as usize)
    })
}

/// Find the HTTP cache's read in `image`.
pub fn cache_read(image: &Image<'_>) -> Result<CacheRead> {
    let (mut found, mut writes) = (Vec::new(), Vec::new());
    for (lea, _) in image.leas_into(&image.find(MAGIC)) {
        let Some((start, end)) = image.function(lea) else {
            continue;
        };
        let Some(insns) = decode(image, start, end) else {
            continue;
        };
        let Some(at) = insns.iter().position(|i| i.ip() == lea) else {
            continue;
        };
        match insns[at].op0_register() {
            Register::R8 => {
                if let Some(body) = body_at(&insns) {
                    found.push((start, body));
                }
            }
            Register::RDX => writes.push(start),
            _ => {}
        }
    }
    found.sort_unstable();
    found.dedup();
    writes.sort_unstable();
    writes.dedup();
    let (read, body_at) = one_of("the HTTP cache's read", &found)?;
    let write = one_of("the HTTP cache's write", &writes)?;
    Ok(CacheRead {
        read,
        body_at,
        write,
    })
}

/// The picker's sprite sheets: each `(name, url)` pair of the table whose
/// name starts with `spritesheet-`.
pub fn sheets(image: &Image<'_>) -> Result<Vec<Sheet>> {
    let names = image.find(SHEET);
    let text = |at: u64| -> Option<String> {
        let (ptr, len) = (image.qword(at)?, image.qword(at + 8)?);
        if len == 0 || len > 256 {
            return None;
        }
        let bytes = image.read(ptr, len as usize)?;
        std::str::from_utf8(bytes).ok().map(String::from)
    };
    let mut out = Vec::new();
    for (start, end) in image.data() {
        let mut at = start;
        while at + 32 <= end {
            if let Some(p) = image.qword(at)
                && names.contains(&p)
                && let (Some(name), Some(url)) = (text(at), text(at + 16))
                && name.starts_with("spritesheet-")
                && url.starts_with("https://")
            {
                out.push(Sheet { name, url });
            }
            at += 8;
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup();
    if out.is_empty() {
        return None.context("no sprite sheet table");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_cache_read_and_the_sheets_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let r = cache_read(&image).unwrap();
        assert_eq!((r.read - image.base(), r.body_at), (0x79fc740, 0x10));
        assert_eq!(r.write - image.base(), 0x79fd050);
        let s = sheets(&image).unwrap();
        let emoji = s.iter().find(|s| s.name == "spritesheet-emoji-40").unwrap();
        assert_eq!(
            emoji.url,
            "https://cdn.discordapp.com/assets/content/c357d57faac49918709981e6fb30e526fa62b6d440f99fd8bd2b88f0542ad6c5.png"
        );
        assert_eq!(emoji.size(), Some(40));
        assert!(s.iter().any(|s| s.name == "spritesheet--40"));
    }
}
