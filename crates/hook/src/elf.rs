//! Where an ELF image keeps the pointers a slot swap replaces: the GOT slot
//! of an imported function, and the live address of any slot.
//!
//! Addresses here are the image's own virtual addresses (its `p_vaddr`s),
//! which an Android or Linux shared object links at base 0. A slot in the
//! loaded image is at its load bias plus that address.

use anyhow::{Context, Result};
use object::elf::{
    R_AARCH64_GLOB_DAT, R_AARCH64_JUMP_SLOT, R_X86_64_GLOB_DAT, R_X86_64_JUMP_SLOT, RelocationType,
};
use object::{
    Object, ObjectSegment, ObjectSymbol, ObjectSymbolTable, RelocationFlags, RelocationTarget,
};

/// The GOT slots the dynamic linker fills with the address of the imported
/// `symbol`: its `JUMP_SLOT` (the PLT's) and `GLOB_DAT` (an address taken)
/// relocations, sorted. Empty if the image doesn't import it.
///
/// Relocations in Android's packed format (`APS2`) are not read. lld packs
/// only `.rela.dyn` there, and keeps `.rela.plt`, which holds every
/// `JUMP_SLOT`, as plain records.
pub fn got_slots(image: &[u8], symbol: &str) -> Result<Vec<u64>> {
    let obj = object::File::parse(image).context("parsing the ELF image")?;
    let mut out = Vec::new();
    let Some(relocations) = obj.dynamic_relocations() else {
        return Ok(out);
    };
    for (slot, r) in relocations {
        let RelocationFlags::Elf { r_type } = r.flags() else {
            continue;
        };
        if !is_got(r_type) {
            continue;
        }
        let RelocationTarget::Symbol(index) = r.target() else {
            continue;
        };
        if obj
            .dynamic_symbol_table()
            .and_then(|t| t.symbol_by_index(index).ok())
            .is_some_and(|s| s.name() == Ok(symbol))
        {
            out.push(slot);
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn is_got(r_type: RelocationType) -> bool {
    [
        R_AARCH64_JUMP_SLOT,
        R_AARCH64_GLOB_DAT,
        R_X86_64_JUMP_SLOT,
        R_X86_64_GLOB_DAT,
    ]
    .contains(&r_type)
}

/// The live address of the slot at the image's virtual address `vaddr`,
/// with the image mapped at `load_bias` (the address its `p_vaddr` 0 is
/// mapped at). `None` if it overflows.
pub fn slot_address(load_bias: usize, vaddr: u64) -> Option<usize> {
    load_bias.checked_add(usize::try_from(vaddr).ok()?)
}

/// The virtual address (`p_vaddr`) the byte at file `offset` is loaded at,
/// from the ELF's program headers: the `PT_LOAD` segment whose file range
/// holds the offset decides it. `None` if no loaded segment covers the
/// offset, or the image doesn't parse. The anchor sets give file offsets;
/// an image whose segments sit at their file offsets (as Android's host
/// does) maps each to the same number, but this reads the headers rather
/// than assume it.
pub fn offset_to_vaddr(image: &[u8], offset: u64) -> Option<u64> {
    let obj = object::File::parse(image).ok()?;
    for seg in obj.segments() {
        let (start, len) = seg.file_range();
        if offset >= start && offset < start + len {
            return (seg.address()).checked_add(offset - start);
        }
    }
    None
}

/// The GNU build ID (`NT_GNU_BUILD_ID`) in `notes`, the bytes of a
/// `PT_NOTE` segment. `None` if the segment holds no build ID.
///
/// The linker hashes the image into it, so two images with the same ID are
/// the same build. A patch the dynamic linker never sees (code rewritten in
/// place) keeps the ID.
pub fn gnu_build_id(notes: &[u8]) -> Option<&[u8]> {
    const NT_GNU_BUILD_ID: u32 = 3;
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(notes.get(at..at + 4)?.try_into().ok()?))
    };
    let pad = |n: usize| n.checked_add(3).map(|n| n & !3);
    let mut at = 0;
    while at + 12 <= notes.len() {
        let (namesz, descsz, kind) = (word(at)? as usize, word(at + 4)? as usize, word(at + 8)?);
        let name = at + 12;
        let desc = name.checked_add(pad(namesz)?)?;
        let end = desc.checked_add(pad(descsz)?)?;
        if kind == NT_GNU_BUILD_ID && notes.get(name..name + namesz)? == b"GNU\0" {
            return notes.get(desc..desc + descsz);
        }
        at = end;
    }
    None
}

/// The GNU build ID of a 64-bit little-endian ELF file, from `head`, the
/// file's first bytes: its `PT_NOTE` segments, read through the program
/// headers. `None` if `head` is too short to hold them, or no note holds a
/// build ID. The notes of a linked shared object follow its program headers
/// within the first page.
pub fn file_build_id(head: &[u8]) -> Option<&[u8]> {
    const PT_NOTE: u32 = 4;
    let u16_at = |at: usize| Some(u16::from_le_bytes(head.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?));
    let u64_at = |at: usize| {
        let v = u64::from_le_bytes(head.get(at..at + 8)?.try_into().ok()?);
        usize::try_from(v).ok()
    };
    // ELFCLASS64, ELFDATA2LSB.
    if head.get(..6)? != b"\x7fELF\x02\x01" {
        return None;
    }
    let (phoff, phentsize, phnum) = (u64_at(0x20)?, usize::from(u16_at(0x36)?), u16_at(0x38)?);
    for i in 0..usize::from(phnum) {
        let ph = phoff.checked_add(i.checked_mul(phentsize)?)?;
        if u32_at(ph)? != PT_NOTE {
            continue;
        }
        let (offset, size) = (u64_at(ph + 8)?, u64_at(ph + 0x20)?);
        if let Some(id) = gnu_build_id(head.get(offset..offset.checked_add(size)?)?) {
            return Some(id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(name: &[u8], kind: u32, desc: &[u8]) -> Vec<u8> {
        let mut n = Vec::new();
        n.extend_from_slice(&(name.len() as u32).to_le_bytes());
        n.extend_from_slice(&(desc.len() as u32).to_le_bytes());
        n.extend_from_slice(&kind.to_le_bytes());
        for part in [name, desc] {
            n.extend_from_slice(part);
            n.resize(n.len().next_multiple_of(4), 0);
        }
        n
    }

    #[test]
    fn the_build_id_is_read_past_other_notes() {
        let id = [0x9c, 0x88, 0xd1, 0x2e, 0xbb, 0x61, 0x90];
        let mut notes = note(b"Android\0", 1, &[0x18, 0, 0, 0, b'r', b'2']);
        notes.extend(note(b"GNU\0", 3, &id));
        assert_eq!(gnu_build_id(&notes), Some(&id[..]));
        // A note of another owner with the same type is not a build ID.
        assert_eq!(gnu_build_id(&note(b"Go\0\0", 3, &id)), None);
        assert_eq!(gnu_build_id(&notes[..notes.len() - 4]), None);
        assert_eq!(gnu_build_id(&[]), None);
    }

    /// An ELF64 header and two program headers, a `PT_LOAD` and a
    /// `PT_NOTE`, then the notes.
    fn elf_with_notes(notes: &[u8]) -> Vec<u8> {
        let (phoff, phentsize) = (0x40usize, 0x38usize);
        let notes_at = phoff + 2 * phentsize;
        let mut f = vec![0u8; notes_at];
        f[..6].copy_from_slice(b"\x7fELF\x02\x01");
        f[0x20..0x28].copy_from_slice(&(phoff as u64).to_le_bytes());
        f[0x36..0x38].copy_from_slice(&(phentsize as u16).to_le_bytes());
        f[0x38..0x3a].copy_from_slice(&2u16.to_le_bytes());
        let ph = |f: &mut Vec<u8>, i: usize, kind: u32, offset: usize, size: usize| {
            let at = phoff + i * phentsize;
            f[at..at + 4].copy_from_slice(&kind.to_le_bytes());
            f[at + 8..at + 16].copy_from_slice(&(offset as u64).to_le_bytes());
            f[at + 0x20..at + 0x28].copy_from_slice(&(size as u64).to_le_bytes());
        };
        ph(&mut f, 0, 1, 0, 0x1000);
        ph(&mut f, 1, 4, notes_at, notes.len());
        f.extend_from_slice(notes);
        f
    }

    #[test]
    fn a_files_build_id_is_read_from_its_note_segment() {
        let id = [0x0b, 0xad, 0xf0, 0x0d, 0x11];
        let mut notes = note(b"Android\0", 1, &[0x18, 0, 0, 0]);
        notes.extend(note(b"GNU\0", 3, &id));
        let elf = elf_with_notes(&notes);
        assert_eq!(file_build_id(&elf), Some(&id[..]));
        // The notes cut off, or no ELF.
        assert_eq!(file_build_id(&elf[..elf.len() - 4]), None);
        assert_eq!(file_build_id(b"MZ not an elf"), None);
        assert_eq!(
            file_build_id(&elf_with_notes(&note(b"Android\0", 1, &[1]))),
            None
        );
    }

    #[test]
    fn slot_addresses_add_the_load_bias() {
        assert_eq!(
            slot_address(0x7000_0000_0000, 0x60efb98),
            Some(0x7000_060e_fb98)
        );
        assert_eq!(slot_address(usize::MAX, 8), None);
    }

    #[test]
    fn a_non_elf_image_is_an_error() {
        assert!(got_slots(b"MZ not an elf", "malloc").is_err());
    }

    /// On Linux a section's file offset maps to its own virtual address.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_offset_maps_to_the_vaddr_of_its_segment() {
        use object::ObjectSection;
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let obj = object::File::parse(&*exe).unwrap();
        let text = obj.section_by_name(".text").unwrap();
        let (off, _) = text.file_range().unwrap();
        assert_eq!(offset_to_vaddr(&exe, off), Some(text.address()));
        assert_eq!(offset_to_vaddr(b"MZ not an elf", 0), None);
    }

    /// The test's own executable on Linux imports libc's `malloc` through
    /// its GOT.
    #[cfg(target_os = "linux")]
    #[test]
    fn this_executable_has_a_got_slot_for_an_import() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(!got_slots(&exe, "malloc").unwrap().is_empty());
        assert!(got_slots(&exe, "no such import").unwrap().is_empty());
    }
}
