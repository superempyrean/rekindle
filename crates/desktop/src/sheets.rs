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
//! file's start with it, the magic and its length after the file's slice;
//! the write appends it to the file, the magic and its length after the
//! file. The read stores its result's tag at `out`, 2 for none, and copies
//! the body's three words into `out + body_at` from one place.

use anyhow::{Context, Result};
use serde::Serialize;

use std::collections::{BTreeMap, BTreeSet};

use iced_x86::{
    Code, Decoder, DecoderOptions, Instruction, InstructionInfoFactory, Mnemonic, OpAccess, OpKind,
    Register,
};

use crate::flow::Value;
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

/// Where the read writes the body into its result: three words at `out +
/// a`, stored as one 16-byte store and an 8-byte one or as three 8-byte
/// ones, from 24 consecutive bytes loaded off one base. `out` is any
/// register the read stores the `None` tag (2) at `[out]` through, as the
/// read keeps it in more than one register on its way.
fn body_at(image: &Image<'_>, start: u64) -> Vec<usize> {
    let Some((_, end)) = image.function(start) else {
        return Vec::new();
    };
    let Some(code) = image.read(start, usize::try_from(end - start).unwrap_or(0)) else {
        return Vec::new();
    };
    let insns: Vec<Instruction> = Decoder::with_ip(64, code, start, DecoderOptions::NONE)
        .into_iter()
        .collect();
    let outs: BTreeSet<Register> = insns
        .iter()
        .filter(|i| {
            i.code() == Code::Mov_rm64_imm32
                && i.memory_displacement64() == 0
                && i.immediate32() == 2
        })
        .map(Instruction::memory_base)
        .collect();
    // Each register's last load, `(base, disp)`, and each store into
    // `out` with the load it stores, keyed by `(out, disp, width)`.
    let mut loaded: BTreeMap<Register, (Register, u64)> = BTreeMap::new();
    let mut stores: BTreeMap<(Register, u64, usize), Vec<(Register, u64)>> = BTreeMap::new();
    let mut info = InstructionInfoFactory::new();
    for i in &insns {
        let moves = matches!(
            i.mnemonic(),
            Mnemonic::Mov
                | Mnemonic::Movups
                | Mnemonic::Movaps
                | Mnemonic::Movdqu
                | Mnemonic::Movdqa
        );
        if moves && i.op0_kind() == OpKind::Register && i.op1_kind() == OpKind::Memory {
            let r = i.op0_register().full_register();
            if i.memory_index() == Register::None {
                loaded.insert(r, (i.memory_base(), i.memory_displacement64()));
            } else {
                loaded.remove(&r);
            }
            continue;
        }
        if moves
            && i.op0_kind() == OpKind::Memory
            && i.op1_kind() == OpKind::Register
            && i.memory_index() == Register::None
            && outs.contains(&i.memory_base())
        {
            if let Some(&from) = loaded.get(&i.op1_register().full_register()) {
                stores
                    .entry((
                        i.memory_base(),
                        i.memory_displacement64(),
                        i.memory_size().size(),
                    ))
                    .or_default()
                    .push(from);
            }
            continue;
        }
        for u in info.info(i).used_registers() {
            if matches!(
                u.access(),
                OpAccess::Write
                    | OpAccess::CondWrite
                    | OpAccess::ReadWrite
                    | OpAccess::ReadCondWrite
            ) {
                loaded.remove(&u.register().full_register());
            }
        }
    }
    let at =
        |out: Register, d: u64, width: usize| stores.get(&(out, d, width)).into_iter().flatten();
    let mut found = BTreeSet::new();
    for (&(out, a, width), froms) in &stores {
        if !(0x8..0x40).contains(&a) {
            continue;
        }
        for &(base, s) in froms {
            let next = |k: u64, width: usize| at(out, a + k, width).any(|&f| f == (base, s + k));
            let whole = match width {
                16 => next(0x10, 8),
                8 => next(8, 8) && next(0x10, 8),
                _ => false,
            };
            if whole {
                found.extend(usize::try_from(a));
            }
        }
    }
    found.into_iter().collect()
}

/// Find the HTTP cache's read in `image`.
///
/// The read compares the file's first eight bytes with the magic, passing
/// it as a slice after the file's: `(_, _, magic, 8)`. Build 2.0.3 moved
/// that comparison into a helper of its own, which the read calls. The
/// write appends it to the file it builds: `(_, magic, 8)`.
pub fn cache_read(image: &Image<'_>) -> Result<CacheRead> {
    let magics = image.find(MAGIC);
    let is_magic = |v: Value| v.addr().is_some_and(|a| magics.contains(&a));
    let mut users: Vec<u64> = image
        .leas_into(&magics)
        .into_iter()
        .filter_map(|(lea, _)| image.function(lea).map(|f| f.0))
        .collect();
    users.sort_unstable();
    users.dedup();
    let (mut found, mut writes) = (Vec::new(), Vec::new());
    for start in users {
        let Some(flow) = image.flow(start) else {
            continue;
        };
        let passes = |n: usize| {
            flow.calls
                .iter()
                .any(|c| is_magic(c.arg(n)) && c.arg(n + 1) == Value::Imm(MAGIC.len() as u64))
        };
        if passes(2) {
            let own = body_at(image, start);
            if own.is_empty() {
                for (site, _) in image.calls_into(&[start]) {
                    if let Some((read, _)) = image.function(site) {
                        found.extend(body_at(image, read).into_iter().map(|b| (read, b)));
                    }
                }
            }
            found.extend(own.into_iter().map(|b| (start, b)));
        } else if passes(1) {
            writes.push(start);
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
