//! GPUI's `TextSystem::resolve_font(&self, font: &Font) -> FontId`, which
//! every font the client draws with goes through before GPUI's caches.
//!
//! Its cold path panics with "failed to resolve font", and it is that
//! function's one caller. `self` is the `TextSystem`, whose first field is
//! `platform_text_system: Arc<dyn PlatformTextSystem>`: the trait's first
//! method, at `+0x18` of the vtable, is `add_fonts(&self, Vec<Cow<'static,
//! [u8]>>) -> Result<()>`. A `Font` is 48 bytes, its family the
//! `SharedString` at `+0`: a first byte under 24 holds the length of an
//! inline string at `+1`, 24 a borrowed `&'static str` at `+8` and `+16`,
//! 25 an `Arc<str>`.

use anyhow::{Context, Result};

use crate::image::{Image, one_of};

const PANIC: &[u8] = b"failed to resolve font";

/// `resolve_font`.
pub fn resolve(image: &Image<'_>) -> Result<u64> {
    let text = one_of("the font panic message", &image.find(PANIC))?;
    // A `&str` load can point at the length byte before the text.
    let mut panics: Vec<u64> = [text - 1, text]
        .into_iter()
        .flat_map(|at| image.leas_to(at, at + 1))
        .filter_map(|lea| image.function(lea).map(|(f, _)| f))
        .collect();
    panics.sort_unstable();
    panics.dedup();
    let panic = one_of("the function that panics with it", &panics)?;
    let mut callers: Vec<u64> = image
        .calls_into(&[panic])
        .into_iter()
        .filter_map(|(site, _)| image.function(site).map(|(f, _)| f))
        .collect();
    callers.sort_unstable();
    callers.dedup();
    one_of("resolve_font", &callers).context("resolve_font calls the panic once")
}
