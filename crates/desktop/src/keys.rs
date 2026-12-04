//! The client's own keyboard shortcuts, so a plugin's keybind can be kept
//! off them.
//!
//! The client keeps its shortcuts in a static table of records, one per
//! action: the action's category and name as `&str`s, its handler, and its
//! default keys as a `&[&str]` in the client's notation (`mod+k`), with
//! the same layout in every record. The table is found from the record of
//! `QUICKSWITCHER_SHOW`, whose keys hold `mod+k`, and read by its pointers
//! as the client sees them once loaded, so a table the linker leaves to
//! relocations or chained fixups reads the same. Every key with at least
//! one modifier is a shortcut. Bare keys (`esc`, `pageup`) are left out,
//! since a plugin's keybind always has a modifier.

use anyhow::{Result, bail};
use serde::Serialize;

use crate::image::Image;

const ANCHOR: &[u8] = b"QUICKSWITCHER_SHOW";
const ANCHOR_KEYS: &str = "mod+k";
const MODIFIERS: &[&str] = &["mod", "ctrl", "alt", "shift", "meta", "cmd"];
/// The most keys one action has, and the most records the table holds.
const MAX_KEYS: u64 = 8;
const MAX_RECORDS: u64 = 2000;
/// How far from a table the keybind help's own keys are looked for.
const REACH: u64 = 0x4000;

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

/// The `&str` at `slot`, as `(ptr, len)` once loaded.
fn str_at<'a>(image: &Image<'a>, slot: u64, max: u64) -> Option<&'a str> {
    let ptr = image.qword(slot)?;
    let len = image.qword(slot + 8)?;
    if !(1..=max).contains(&len) {
        return None;
    }
    std::str::from_utf8(image.read(ptr, usize::try_from(len).ok()?)?).ok()
}

/// The action's name at `slot`: capitals, digits and underscores.
fn action_at(image: &Image<'_>, slot: u64) -> Option<String> {
    let name = str_at(image, slot, 64)?;
    (name.len() >= 3
        && name.as_bytes()[0].is_ascii_uppercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
    .then(|| name.to_string())
}

/// The `&[&str]` of keys at `slot`, each no longer than 24 bytes.
fn keys_at(image: &Image<'_>, slot: u64) -> Option<Vec<String>> {
    let ptr = image.qword(slot)?;
    let n = image.qword(slot + 8)?;
    if n > MAX_KEYS {
        return None;
    }
    (0..n)
        .map(|j| str_at(image, ptr + 16 * j, 24).map(str::to_string))
        .collect()
}

/// A table's layout, from the record whose action's name is at `action`:
/// where its lists of keys are after the name, and the records' stride. A
/// record of the shortcut table keeps two lists, the second often empty.
fn layout(image: &Image<'_>, action: u64) -> Option<(Vec<u64>, u64)> {
    let lists = |at: u64, stride: u64| -> Vec<u64> {
        (16..stride)
            .step_by(8)
            .filter(|&d| keys_at(image, at + d).is_some())
            .collect()
    };
    (0x18..=0x100).step_by(8).find_map(|stride| {
        let anchor = lists(action, stride);
        if !anchor.iter().any(|&d| {
            keys_at(image, action + d).is_some_and(|k| k.iter().any(|k| k == ANCHOR_KEYS))
        }) {
            return None;
        }
        let at = |n: u64| action + n * stride;
        if action_at(image, at(1)).is_none() || action_at(image, at(2)).is_none() {
            return None;
        }
        let kept: Vec<u64> = anchor
            .into_iter()
            .filter(|d| lists(at(1), stride).contains(d) && lists(at(2), stride).contains(d))
            .collect();
        (!kept.is_empty()).then_some((kept, stride))
    })
}

/// The record's action and keys, if `at` holds a record of the layout.
fn record(image: &Image<'_>, at: u64, lists: &[u64]) -> Option<(String, Vec<String>)> {
    let action = action_at(image, at)?;
    let mut keys = Vec::new();
    for &d in lists {
        keys.extend(keys_at(image, at + d)?);
    }
    Some((action, keys))
}

pub fn resolve(image: &Image<'_>) -> Result<Vec<Shortcut>> {
    // The client keeps the quick switcher in more than one table: its
    // shortcuts, and the keybind help's descriptions, whose records name
    // it `KEYBIND_DESCRIPTION_MODAL_QUICKSWITCHER`. A build may also keep
    // a table twice, one a subset of the other. Every table whose record
    // of the quick switcher lists `mod+k` is read. Its name is a literal
    // the linker may pack after another, so pointers to the bytes before
    // each occurrence count too.
    let near: Vec<u64> = image
        .find(b"QUICKSWITCHER")
        .into_iter()
        .flat_map(|at| at.saturating_sub(40)..=at)
        .collect();
    if near.is_empty() {
        bail!("the quick switcher's action: nothing found");
    }
    let mut anchors: Vec<(bool, u64)> = image
        .pointers_into(&near)
        .into_iter()
        .filter_map(|(slot, _)| {
            let name = action_at(image, slot)?;
            name.contains("QUICKSWITCHER")
                .then_some((name.as_bytes() != ANCHOR, slot))
        })
        .collect();
    // The shortcut table's own names first.
    anchors.sort_unstable();
    let mut named: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    let mut tables: Vec<(u64, u64)> = Vec::new();
    for (_, slot) in anchors {
        let Some((lists, stride)) = layout(image, slot) else {
            continue;
        };
        let mut first = slot;
        for _ in 0..MAX_RECORDS {
            if record(image, first - stride, &lists).is_none() {
                break;
            }
            first -= stride;
        }
        let mut at = first;
        for _ in 0..MAX_RECORDS {
            let Some((action, keys)) = record(image, at, &lists) else {
                break;
            };
            for k in keys.into_iter().filter(|k| is_shortcut(k)) {
                named.entry(k).or_insert_with(|| action.clone());
            }
            at += stride;
        }
        tables.push((first, at));
    }
    // The keybind help also lists keys of its own (`mod+d` switches
    // accounts), in records of another layout near the tables. They are
    // kept unnamed.
    for (start, end) in tables {
        for slot in (start.saturating_sub(REACH)..end + REACH).step_by(8) {
            if let Some(k) = str_at(image, slot, 24).filter(|k| is_shortcut(k)) {
                named.entry(k.to_string()).or_default();
            }
        }
    }
    let out: Vec<Shortcut> = named
        .into_iter()
        .map(|(keys, action)| Shortcut { keys, action })
        .collect();
    if !out.iter().any(|s| s.keys == ANCHOR_KEYS) {
        bail!("the shortcut table has no {ANCHOR_KEYS}");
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
