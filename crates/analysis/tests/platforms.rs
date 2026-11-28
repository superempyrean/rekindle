//! The analysis on each platform's build: the compiler, the crates, the GPUI
//! renderer and the panic locations the fork-point search reads.
//!
//! Each test reads one executable named by an environment variable and is
//! skipped without it. `REKINDLE_DESKTOP_<PLATFORM>` names a desktop client
//! build; `REKINDLE_STANDIN_<PLATFORM>` names another GPUI application
//! built for that platform (Zed's release builds are the ones used), which
//! checks the container and pointer formats before a client build exists.
//! `<PLATFORM>` is `LINUX_X64`, `LINUX_ARM64`, `MACOS_ARM64` or `MACOS_X64`.

use rekindle_analysis::gpui_stack::{self, Renderer};
use rekindle_analysis::{crates, locations, rustc_id, strings};

struct Analysis {
    commit: Option<String>,
    renderers: Vec<Renderer>,
    gpui_locations: usize,
    locations: usize,
}

fn analyse(var: &str) -> Option<Analysis> {
    let Ok(path) = std::env::var(var) else {
        eprintln!("{var} not set; skipped");
        return None;
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let found = strings::extract(&bytes, 5);
    let rustc = rustc_id::detect(&found);
    let stack = gpui_stack::classify(&crates::detect(&found));
    let locs = locations::extract(&bytes);
    let gpui_locations = locs
        .iter()
        .filter(|l| {
            let f = l.file.replace('\\', "/");
            f.contains("/gpui/src/") || f.contains("/gpui-pre/src/")
        })
        .count();
    Some(Analysis {
        commit: rustc.primary_commit().map(str::to_string),
        renderers: stack.renderers,
        gpui_locations,
        locations: locs.len(),
    })
}

fn check(var: &str, renderer: Renderer) {
    let Some(a) = analyse(var) else { return };
    assert!(a.commit.is_some(), "{var}: no compiler commit");
    assert!(
        a.renderers.contains(&renderer),
        "{var}: renderers {:?}, expected {renderer:?}",
        a.renderers
    );
    // Panic locations are read through the format's pointer encoding (an
    // ELF's relative relocations, a Mach-O's chained fixups); a wrong
    // decoding finds none.
    assert!(
        a.locations > 10_000,
        "{var}: only {} panic locations",
        a.locations
    );
    assert!(
        a.gpui_locations > 100,
        "{var}: only {} of the panic locations are GPUI's",
        a.gpui_locations
    );
    eprintln!(
        "{var}: {} panic locations, {} in GPUI, renderers {:?}",
        a.locations, a.gpui_locations, a.renderers
    );
}

#[test]
fn linux_x64() {
    check("REKINDLE_DESKTOP_LINUX_X64", Renderer::Wgpu);
    check("REKINDLE_STANDIN_LINUX_X64", Renderer::Wgpu);
}

#[test]
fn linux_arm64() {
    check("REKINDLE_DESKTOP_LINUX_ARM64", Renderer::Wgpu);
    check("REKINDLE_STANDIN_LINUX_ARM64", Renderer::Wgpu);
}

#[test]
fn macos_arm64() {
    check("REKINDLE_DESKTOP_MACOS_ARM64", Renderer::Metal);
    check("REKINDLE_STANDIN_MACOS_ARM64", Renderer::Metal);
}

#[test]
fn macos_x64() {
    check("REKINDLE_DESKTOP_MACOS_X64", Renderer::Metal);
    check("REKINDLE_STANDIN_MACOS_X64", Renderer::Metal);
}

#[test]
fn windows_x64() {
    check("REKINDLE_DESKTOP_EXE", Renderer::DirectX);
}
