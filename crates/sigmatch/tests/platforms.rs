//! The image model on each platform's build: sections, function extents and
//! the pointers the loader writes.
//!
//! Each test reads one executable named by an environment variable and is
//! skipped without it: `REKINDLE_DESKTOP_<PLATFORM>` for a desktop client
//! build, `REKINDLE_ZED_<PLATFORM>` for Zed's release build for that
//! platform, a GPUI application of the client's size. `<PLATFORM>` is
//! `LINUX_X64`, `LINUX_ARM64`, `MACOS_ARM64` or `MACOS_X64`, and
//! `REKINDLE_DESKTOP_EXE` is the Windows build.

use rekindle_sigmatch::short::{Format, Machine, PeImage};

fn check(var: &str, format: Format, machine: Machine) {
    let Ok(path) = std::env::var(var) else {
        eprintln!("{var} not set; skipped");
        return;
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let img = PeImage::parse(&bytes).unwrap_or_else(|e| panic!("{var}: {e:#}"));
    assert_eq!(img.format, format, "{var}");
    assert_eq!(img.machine, machine, "{var}");

    let in_code = |rva: u32| {
        img.sections
            .iter()
            .any(|s| s.executable && s.rva <= rva && rva < s.rva + s.virtual_size)
    };
    assert!(
        img.functions.len() > 100_000,
        "{var}: {} functions",
        img.functions.len()
    );
    for pair in img.functions.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "{var}: {pair:x?} overlap");
    }
    assert!(img.functions.iter().all(|&(b, _)| in_code(b)), "{var}");

    // The code pointers a PIE ELF or a Mach-O with chained fixups keeps out
    // of its data (vtable entries, function tables) land on function starts
    // once decoded. A PE, and a Mach-O with `LC_DYLD_INFO` rebases, store
    // theirs in the slots, so there is nothing to decode.
    let mut code_pointers = 0usize;
    let mut on_starts = 0usize;
    for s in img.sections.iter().filter(|s| !s.executable) {
        for slot in (s.rva..s.rva + s.virtual_size).step_by(8) {
            let Some(target) = img.loaded_pointer(slot) else {
                continue;
            };
            if in_code(target) {
                code_pointers += 1;
                on_starts +=
                    usize::from(img.function_containing(target).map(|f| f.0) == Some(target));
            }
        }
    }
    if format == Format::Elf || code_pointers > 0 {
        assert!(
            code_pointers > 10_000,
            "{var}: {code_pointers} code pointers"
        );
        assert!(
            on_starts * 100 >= code_pointers * 95,
            "{var}: {on_starts} of {code_pointers} code pointers start a function"
        );
    }
    eprintln!(
        "{var}: {} functions, {on_starts} of {code_pointers} code pointers start one",
        img.functions.len()
    );
}

#[test]
fn linux_x64() {
    check("REKINDLE_DESKTOP_LINUX_X64", Format::Elf, Machine::X86_64);
    check("REKINDLE_ZED_LINUX_X64", Format::Elf, Machine::X86_64);
}

#[test]
fn linux_arm64() {
    check(
        "REKINDLE_DESKTOP_LINUX_ARM64",
        Format::Elf,
        Machine::Aarch64,
    );
    check(
        "REKINDLE_ZED_LINUX_ARM64",
        Format::Elf,
        Machine::Aarch64,
    );
}

#[test]
fn macos_arm64() {
    check(
        "REKINDLE_DESKTOP_MACOS_ARM64",
        Format::MachO,
        Machine::Aarch64,
    );
    check(
        "REKINDLE_ZED_MACOS_ARM64",
        Format::MachO,
        Machine::Aarch64,
    );
}

#[test]
fn macos_x64() {
    check("REKINDLE_DESKTOP_MACOS_X64", Format::MachO, Machine::X86_64);
    check("REKINDLE_ZED_MACOS_X64", Format::MachO, Machine::X86_64);
}

#[test]
fn windows_x64() {
    check("REKINDLE_DESKTOP_EXE", Format::Pe, Machine::X86_64);
}
