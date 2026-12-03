//! The client's own keyboard shortcuts, so a plugin's keybind can be kept
//! off them.
//!
//! The client keeps its shortcuts in a table of `&str`s: each action's name
//! and its keys in the client's notation, the literals packed one after
//! another (`QUICKSWITCHER_SHOWmod+k`). The table is found from that pair,
//! and its records are the `(ptr, len)` pairs in the data sections that
//! point near it. Every one whose text is a key with at least one modifier
//! is a shortcut, named by the run of capitals packed in front of it.
//! Bare keys (`esc`, `pageup`) are left out, since a plugin's keybind
//! always has a modifier.

use anyhow::{Result, bail};
use serde::Serialize;

use crate::image::Image;

const ANCHOR: &[u8] = b"QUICKSWITCHER_SHOWmod+k";
/// How far from the anchor the table's literals are looked for.
const REACH: u64 = 0x4000;
const MODIFIERS: &[&str] = &["mod", "ctrl", "alt", "shift", "meta", "cmd"];

/// One of the client's shortcuts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Shortcut {
    /// In the client's notation: `mod+shift+t`.
    pub keys: String,
    /// The action's name in the table, `CREATE_DM_GROUP`, or empty when the
    /// literal before it isn't one.
    pub action: String,
}

/// Whether `text` is a key with one or more modifiers in the client's
/// notation.
fn is_shortcut(text: &str) -> bool {
    let Some((mods, key)) = text.rsplit_once('+') else {
        return false;
    };
    // `mod++` is the plus key.
    let (mods, key) = match mods.strip_suffix('+') {
        Some(m) if key.is_empty() => (m, "+"),
        _ => (mods, key),
    };
    !key.is_empty()
        && key.len() <= 12
        && key
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b.is_ascii_uppercase())
        && mods.split('+').all(|m| MODIFIERS.contains(&m))
}

/// The capitals and underscores packed right before `va`.
fn action_before(image: &Image<'_>, va: u64) -> String {
    let Some(bytes) = image.read(va - 64, 64) else {
        return String::new();
    };
    let start = bytes
        .iter()
        .rposition(|&b| !(b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
        .map_or(0, |p| p + 1);
    let name = &bytes[start..];
    if name.len() < 3 || !name[0].is_ascii_uppercase() {
        return String::new();
    }
    String::from_utf8_lossy(name).into_owned()
}

pub fn resolve(image: &Image<'_>) -> Result<Vec<Shortcut>> {
    // build 2498 packs two copies of the anchor, each with its own table (one
    // a subset of the other). Take every occurrence and union their records,
    // rather than demanding a single anchor.
    let anchors = image.find(ANCHOR);
    if anchors.is_empty() {
        bail!("the quick switcher's shortcut: nothing found");
    }
    let near = |ptr: u64| {
        anchors
            .iter()
            .any(|&a| (a - REACH..a + REACH).contains(&ptr))
    };
    let mut out = Vec::new();
    for (start, end) in image.data() {
        let Some(bytes) = image.read(start, usize::try_from(end - start)?) else {
            continue;
        };
        let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        for at in (0..bytes.len().saturating_sub(15)).step_by(8) {
            let (ptr, len) = (word(at), word(at + 8));
            if !near(ptr) || !(3..=24).contains(&len) {
                continue;
            }
            let Some(text) = image
                .read(ptr, len as usize)
                .and_then(|b| std::str::from_utf8(b).ok())
            else {
                continue;
            };
            if is_shortcut(text) {
                out.push(Shortcut {
                    keys: text.to_string(),
                    action: action_before(image, ptr),
                });
            }
        }
    }
    // One entry per keys, named if any of its records is.
    out.sort_by(|a, b| (&a.keys, a.action.is_empty()).cmp(&(&b.keys, b.action.is_empty())));
    out.dedup_by(|a, b| a.keys == b.keys);
    if !out.iter().any(|s| s.keys == "mod+k") {
        bail!("the shortcut table has no mod+k");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_need_a_modifier() {
        assert!(is_shortcut("mod+shift+t"));
        assert!(is_shortcut("alt+up"));
        assert!(is_shortcut("mod++"));
        assert!(is_shortcut("ctrl+'"));
        assert!(!is_shortcut("esc"));
        assert!(!is_shortcut("SERVER_NEXT"));
        assert!(!is_shortcut("Open+Close"));
        assert!(!is_shortcut("hyper+k"));
    }
}
