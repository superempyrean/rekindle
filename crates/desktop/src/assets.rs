//! The client's asset loader, which every bundled file goes through: its
//! icons (`icons/<Name>.svg`) and its sounds (`sounds/<name>.mp3`).
//!
//! The client keeps its bundled files in tables of records sorted by path,
//! `{path ptr, path len, index}`, each table behind a descriptor `{first
//! record, count, ...}`. The loader is
//! `AssetSource::load(&self, path: &str) -> Result<Option<Cow<[u8]>>>`,
//! `(sret, self, path ptr, path len)`, and looks the path up in each table
//! through a static that holds the descriptor's address. A hook on it can
//! answer a path with other bytes: an owned `Cow`, the three words of a
//! `Vec<u8>` (capacity, pointer, length) from the client's allocator.
//!
//! The table holding [`ANCHOR`] is found by the record that points at it,
//! the descriptor by the pointer to its first record, and the loader as the
//! function loading the static whose word is the descriptor's address that
//! tests the path's length (`test r9, r9`) first.

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};

use crate::image::{Image, one_of};

/// A bundled icon every build so far has.
const ANCHOR: &[u8] = b"icons/Settings.svg";

/// What the resolver found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loader {
    /// `AssetSource::load`.
    pub load: u64,
    /// The table's first record and how many it has.
    pub records: u64,
    pub count: u64,
}

fn record(image: &Image<'_>, slot: u64) -> Option<(u64, u64)> {
    let ptr = image.qword(slot)?;
    let len = image.qword(slot + 8)?;
    let index = image.qword(slot + 16)?;
    if !(3..=200).contains(&len) || index >= 100_000 {
        return None;
    }
    let path = image.read(ptr, len as usize)?;
    path.iter()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(b))
        .then_some((ptr, len))
}

/// `mov r64, [rip + disp]` and `lea r64, [rip + disp]` whose target is
/// `target`.
fn loads_of(image: &Image<'_>, target: u64) -> Vec<u64> {
    const MODRM: [u8; 8] = [0x05, 0x0d, 0x15, 0x1d, 0x25, 0x2d, 0x35, 0x3d];
    let mut out = Vec::new();
    for (start, end) in image.text() {
        let Some(code) = image.read(start, (end - start) as usize) else {
            continue;
        };
        for at in 0..code.len().saturating_sub(6) {
            if (code[at] == 0x48 || code[at] == 0x4c)
                && (code[at + 1] == 0x8b || code[at + 1] == 0x8d)
                && MODRM.contains(&code[at + 2])
            {
                let disp = i32::from_le_bytes(code[at + 3..at + 7].try_into().unwrap());
                if (start + at as u64 + 7).wrapping_add_signed(i64::from(disp)) == target {
                    out.push(start + at as u64);
                }
            }
        }
    }
    out
}

/// Whether the function at `start` tests `r9`, the path's length, among
/// its first instructions.
fn tests_length_first(image: &Image<'_>, start: u64) -> bool {
    let Some(code) = image.read(start, 0x40) else {
        return false;
    };
    let mut d = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    for _ in 0..16 {
        let i = d.decode();
        if i.mnemonic() == Mnemonic::Test
            && i.op0_kind() == OpKind::Register
            && i.op0_register() == Register::R9
            && i.op1_register() == Register::R9
        {
            return true;
        }
        if i.mnemonic() == Mnemonic::Call {
            return false;
        }
    }
    false
}

/// Find the loader.
pub fn resolve(image: &Image<'_>) -> Result<Loader> {
    let mut slots: Vec<u64> = image
        .find(ANCHOR)
        .into_iter()
        .flat_map(|s| image.find(&s.to_le_bytes()))
        .filter(|&slot| {
            record(image, slot).is_some() && image.qword(slot + 8) == Some(ANCHOR.len() as u64)
        })
        .collect();
    slots.dedup();
    // The icon table's own entries point at the path too; the bundle is the
    // run of records, hundreds long.
    let runs: Vec<(u64, u64)> = slots
        .iter()
        .map(|&slot| {
            let mut start = slot;
            while record(image, start - 24).is_some() {
                start -= 24;
            }
            let mut end = slot;
            while record(image, end + 24).is_some() {
                end += 24;
            }
            (start, (end - start) / 24 + 1)
        })
        .filter(|&(_, count)| count >= 100)
        .collect();
    let (start, count) = one_of("the bundled record of icons/Settings.svg", &runs)?;
    let descriptors: Vec<u64> = image
        .find(&start.to_le_bytes())
        .into_iter()
        .filter(|&d| image.qword(d + 8) == Some(count))
        .collect();
    let descriptor = one_of("the icon table's descriptor", &descriptors)?;
    let statics = image.find(&descriptor.to_le_bytes());
    let mut loads: Vec<u64> = statics
        .iter()
        .chain(std::iter::once(&descriptor))
        .flat_map(|&s| loads_of(image, s))
        .filter_map(|site| image.function(site).map(|(f, _)| f))
        .filter(|&f| tests_length_first(image, f))
        .collect();
    loads.sort_unstable();
    loads.dedup();
    let load = match loads.as_slice() {
        [one] => *one,
        [] => bail!("no function loads the icon table's descriptor and tests a path length"),
        many => bail!("{} functions look like the asset loader", many.len()),
    };
    Ok(Loader {
        load,
        records: start,
        count,
    })
}

/// The bundled paths, for a check that a pack's names are the client's.
pub fn paths(image: &Image<'_>, loader: &Loader) -> Result<Vec<String>> {
    (0..loader.count)
        .map(|i| {
            let (ptr, len) = record(image, loader.records + i * 24).context("a record")?;
            let bytes = image.read(ptr, len as usize).context("a path")?;
            Ok(String::from_utf8_lossy(bytes).into_owned())
        })
        .collect()
}
