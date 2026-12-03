//! The client's own text element: GPUI's `impl Element for SharedString`,
//! and the function that turns one into an `AnyElement`.
//!
//! Every `AnyElement::new::<E>` the client kept out of line moves the
//! element into the frame's element arena through the same closure, and
//! panics with `arena callback produces a result` when the arena returns
//! nothing. Each one then writes the `AnyElement`:
//!
//! ```text
//! [sret + 0]    = valid flag (Rc<Cell<bool>>)
//! [sret + 8]    = Drawable<E>
//! [sret + 0x10] = ElementObject vtable for Drawable<E>
//! [sret + 0x18] = 0
//! ```
//!
//! The `SharedString` one takes the 24-byte string by pointer, and drops
//! what the closure left behind with `SharedString`'s own drop check: an
//! `Option<SharedString>` whose `None` is tag `0xFF`, and an `Arc<str>` for
//! tags from `0x19`. Its vtable's `inner_element` entry returns the element
//! 24 bytes before the end of the `Drawable`.

use anyhow::{Result, bail};

use crate::flow::Flow;
use crate::image::Image;

const ARENA_PANIC: &[u8] = b"arena callback produces a result";

/// The size of a `SharedString`.
pub const SHARED_STRING: usize = 24;

/// The recovered text element.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Text {
    /// `AnyElement::new::<SharedString>`: `(sret, &SharedString) -> sret`.
    /// The string is moved in.
    pub into_any: u64,
    /// The `ElementObject` vtable for `Drawable<SharedString>`.
    pub vtable: u64,
    /// `Drawable<SharedString>`'s size.
    pub drawable_size: usize,
    /// The `SharedString`'s offset in the `Drawable`.
    pub element_at: usize,
}

/// The out-of-line `AnyElement::new` functions: the ones that load the
/// arena panic message.
fn arena_conversions(image: &Image<'_>) -> Vec<u64> {
    let mut out = Vec::new();
    for string in image.find(ARENA_PANIC) {
        for lea in image.leas_to(string, string + 1) {
            if let Some((start, _)) = image.function(lea) {
                out.push(start);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The vtable a conversion stores at `[sret + 0x10]`: an image address
/// the code formed, stored at that displacement.
fn stored_vtable(flow: &Flow) -> Option<u64> {
    flow.stores
        .iter()
        .find(|s| s.disp == 0x10 && s.width == 8 && s.value.addr().is_some())
        .and_then(|s| s.value.addr())
}

/// Whether the function compares a byte with `imm`: `cmp cl, imm` on
/// x86-64, `cmp w8, #imm` on AArch64.
fn compares(flow: &Flow, imm: u64) -> bool {
    flow.cmps.iter().any(|c| c.imm == imm)
}

/// The offset `inner_element` returns: `self` plus that offset, as `lea
/// rax, [rcx + X]` or `add x0, x0, #X` and a return.
fn inner_element_offset(image: &Image<'_>, entry: u64) -> Option<usize> {
    let flow = image.flow_leaf(entry, 16)?;
    let (_, value) = flow.returns.first()?;
    usize::try_from(flow.arg_offset(*value, 0)?).ok()
}

/// Resolve `AnyElement::new::<SharedString>` and its vtable.
pub fn resolve(image: &Image<'_>) -> Result<Text> {
    let conversions = arena_conversions(image);
    if conversions.is_empty() {
        bail!("no AnyElement::new loads the arena panic message");
    }
    // The conversions whose element is 24 bytes, as a `SharedString` is,
    // and whether each drops a `SharedString` (`None` is 0xFF, an
    // `Arc<str>` from 0x19), itself or in a function it calls.
    let mut found = Vec::new();
    for start in conversions {
        let Some(flow) = image.flow(start) else {
            continue;
        };
        let Some(vtable) = stored_vtable(&flow) else {
            continue;
        };
        let Some(size) = image
            .qword(vtable + 8)
            .and_then(|s| usize::try_from(s).ok())
        else {
            continue;
        };
        let Some(element_at) = image
            .qword(vtable + 0x18)
            .and_then(|inner| inner_element_offset(image, inner))
        else {
            continue;
        };
        if element_at + SHARED_STRING != size {
            continue;
        }
        let drops = |f: &Flow| compares(f, 0xFF) && compares(f, 0x19);
        let drops_string = drops(&flow)
            || flow
                .calls
                .iter()
                .filter_map(|c| image.flow(c.target?))
                .any(|f| drops(&f));
        found.push((
            Text {
                into_any: start,
                vtable,
                drawable_size: size,
                element_at,
            },
            drops_string,
        ));
    }
    if found.len() > 1 {
        found.retain(|(_, drops_string)| *drops_string);
    }
    // Build 2498 has a second 24-byte element that drops a string. Every
    // `.child("...")` converts a `SharedString`, so its conversion is the
    // one called from the most places (17 sites on build 2208, 16 against
    // 1 on 2498).
    if found.len() > 1 {
        let starts: Vec<u64> = found.iter().map(|t| t.0.into_any).collect();
        let sites = image.calls_into(&starts);
        let count = |at: u64| sites.iter().filter(|(_, to)| *to == at).count();
        let most = starts.iter().map(|s| count(*s)).max().unwrap_or(0);
        if starts.iter().filter(|s| count(**s) == most).count() == 1 {
            found.retain(|t| count(t.0.into_any) == most);
        }
    }
    match found.len() {
        1 => Ok(found.remove(0).0),
        0 => bail!("no AnyElement::new for a 24-byte SharedString element"),
        n => bail!(
            "{n} SharedString AnyElement::new candidates: {:x?}",
            found.iter().map(|t| t.0.into_any).collect::<Vec<_>>()
        ),
    }
}

/// An inline `SharedString` holding `text`: its length in the first byte,
/// the bytes after it. Inline strings hold up to 23 bytes and own nothing.
pub fn inline(text: &str) -> Result<[u8; SHARED_STRING]> {
    let bytes = text.as_bytes();
    if bytes.len() >= SHARED_STRING {
        bail!(
            "{} bytes is too long for an inline SharedString",
            bytes.len()
        );
    }
    let mut out = [0u8; SHARED_STRING];
    out[0] = bytes.len() as u8;
    out[1..=bytes.len()].copy_from_slice(bytes);
    Ok(out)
}

/// A `SharedString` borrowing `text`, of any length: tag 24, the pointer at
/// `+8` and the length at `+16`. It owns nothing, so the client never frees
/// `text`.
pub fn borrowed(text: &'static str) -> [u8; SHARED_STRING] {
    let mut out = [0u8; SHARED_STRING];
    out[0] = 24;
    out[8..16].copy_from_slice(&(text.as_ptr() as u64).to_le_bytes());
    out[16..24].copy_from_slice(&(text.len() as u64).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_string() {
        let s = inline("rekindle").unwrap();
        assert_eq!(s[0], 8);
        assert_eq!(&s[1..9], b"rekindle");
        assert!(s[9..].iter().all(|&b| b == 0));
        assert!(inline(&"x".repeat(24)).is_err());
        assert_eq!(inline(&"x".repeat(23)).unwrap()[0], 23);
    }

    #[test]
    fn borrowed_string() {
        let text: &'static str = "a toast longer than an inline string";
        let s = borrowed(text);
        assert_eq!(s[0], 24);
        assert_eq!(
            u64::from_le_bytes(s[8..16].try_into().unwrap()),
            text.as_ptr() as u64
        );
        assert_eq!(
            u64::from_le_bytes(s[16..24].try_into().unwrap()),
            text.len() as u64
        );
    }
}
