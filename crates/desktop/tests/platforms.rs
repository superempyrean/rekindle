//! The resolvers on each platform's build.
//!
//! Each build is named by an environment variable, and a test skips what
//! isn't set. `REKINDLE_DESKTOP_<PLATFORM>` is a desktop client build and
//! `REKINDLE_DESKTOP_EXE` the Windows one. `REKINDLE_STANDIN_<PLATFORM>` is
//! the stand-in: a GPUI application built from the client's own GPUI
//! (gpui-pre 0.3.14) with its compiler and profile for that platform, so it
//! has GPUI's types but none of the client's. `<PLATFORM>` is `WINDOWS_X64`
//! (stand-ins only), `LINUX_X64`, `LINUX_ARM64`, `MACOS_ARM64` or
//! `MACOS_X64`.

use std::collections::BTreeMap;

use rekindle_desktop::Image;

const PLATFORMS: &[&str] = &[
    "WINDOWS_X64",
    "LINUX_X64",
    "LINUX_ARM64",
    "MACOS_ARM64",
    "MACOS_X64",
];

fn read(var: &str) -> Option<Vec<u8>> {
    let Ok(path) = std::env::var(var) else {
        eprintln!("{var} not set; skipped");
        return None;
    };
    Some(std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")))
}

fn style(var: &str) -> Option<BTreeMap<String, usize>> {
    let bytes = read(var)?;
    let image = Image::parse(&bytes).unwrap();
    let style = rekindle_desktop::debug::decode(&image).unwrap_or_else(|e| panic!("{var}: {e:#}"));
    eprintln!(
        "{var}: StyleRefinement {} bytes, {} fields, background {:#x}, mouse_cursor {:?}",
        style.size,
        style.fields.len(),
        style.fields["background"],
        style.fields.get("mouse_cursor"),
    );
    assert_eq!(style.size, 640, "{var}");
    Some(style.fields)
}

/// `StyleRefinement`'s fields, read from its `Debug::fmt`. The stand-ins
/// compile one source, so every platform's reads the same offsets.
#[test]
fn style_refinement() {
    for platform in &PLATFORMS[1..] {
        style(&format!("REKINDLE_DESKTOP_{platform}"));
    }
    let client =
        std::env::var_os("REKINDLE_DESKTOP_EXE").and_then(|_| style("REKINDLE_DESKTOP_EXE"));
    let mut first: Option<(String, BTreeMap<String, usize>)> = None;
    for platform in PLATFORMS {
        let var = format!("REKINDLE_STANDIN_{platform}");
        let Some(fields) = style(&var) else { continue };
        if let Some(client) = &client {
            let differ: Vec<_> = fields
                .iter()
                .filter(|(k, v)| client.get(*k) != Some(v))
                .collect();
            eprintln!("{var}: fields the Windows client has elsewhere: {differ:?}");
        }
        match &first {
            Some((name, seen)) => assert_eq!(&fields, seen, "{var} against {name}"),
            None => first = Some((var, fields)),
        }
    }
}

/// `AnyElement::new::<SharedString>`, the text element.
#[test]
fn text() {
    let mut vars: Vec<String> = PLATFORMS[1..]
        .iter()
        .map(|p| format!("REKINDLE_DESKTOP_{p}"))
        .collect();
    vars.extend(PLATFORMS.iter().map(|p| format!("REKINDLE_STANDIN_{p}")));
    vars.push("REKINDLE_DESKTOP_EXE".into());
    for var in vars {
        let Some(bytes) = read(&var) else { continue };
        let image = Image::parse(&bytes).unwrap();
        let text =
            rekindle_desktop::text::resolve(&image).unwrap_or_else(|e| panic!("{var}: {e:#}"));
        eprintln!(
            "{var}: text into_any {:#x}, Drawable<SharedString> {} bytes, element at {:#x}",
            text.into_any, text.drawable_size, text.element_at
        );
    }
}
