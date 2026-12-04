//! The user's boolean settings, as the client's settings page reads and
//! writes them: "Share my activity" (`status.show_current_game`) and the
//! rest of the Activity Privacy page's switches.
//!
//! Each switch of that page is a row built with a kind byte, an index into
//! the client's own enum of boolean settings, and a weak handle to the
//! entity that holds the user's settings. Its click handler calls the
//! client's `set_toggle(kind, value, weak, cx)`, which logs the change
//! under the setting's analytics name (a `&str` table indexed by the kind,
//! `activity_privacy_setting` for "Share my activity"), then stores the
//! change and sends it to Discord.
//!
//! [`resolve`] finds:
//!
//! - `set`, `set_toggle`: the function that loads the names table at the
//!   kind's index and whose first call, `upgrade`, takes the weak handle,
//!   its third and fourth arguments, as its own first two.
//! - `kind`, the "Share my activity" switch's kind: the index of
//!   `activity_privacy_setting` in the table.
//! - `get`, the reader the page's rows call for their switch's state,
//!   `get(view, &kind) -> bool`, where the view holds the settings entity
//!   at `+0x20`: the first call of the row builder that the page calls
//!   after loading the `ap-share` row's id.
//! - `downgrade`, the row builder's call that makes the weak handle from
//!   the view: it passes the view plus `0x20`, and a word it loads from the
//!   view, to the function it jumps to.
//! - `lock`, the read of the settings entity the reader calls, `lock(out,
//!   &Entity, location)`. It loads the entity's state from the `Entity`
//!   and passes that state plus `0x10` on. Most builds keep the load in a
//!   small function that jumps to the rest. Linux inlines it into the
//!   rest. The page calls it, and so do many renders, so a host that hooks
//!   its entry soon has the entity's two words.

use anyhow::{Result, bail};

use crate::flow::{Flow, Value};
use crate::image::{Image, one_of};

const NAME: &[u8] = b"activity_privacy_setting";
const NEXT: &[u8] = b"activity_privacy_notify_friends_online_setting";
const ROW_ID: &[u8] = b"ap-share";
/// The enum's size, an upper bound for the names table.
const KINDS: u64 = 64;

/// What [`resolve`] finds, as VAs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    pub set: u64,
    pub get: u64,
    pub lock: u64,
    pub downgrade: u64,
    /// `set_toggle`'s first call, the upgrade of its weak handle,
    /// `upgrade(id, weak, cx) -> Option<&View>`.
    pub upgrade: u64,
    /// The "Share my activity" switch's kind.
    pub kind: u8,
}

/// The names table's slot for [`NAME`]: one whose next slot points at
/// [`NEXT`].
fn name_slot(image: &Image<'_>) -> Result<u64> {
    let next = image.find(NEXT);
    let slots: Vec<u64> = image
        .pointers_into(&image.find(NAME))
        .into_iter()
        .filter(|&(slot, _)| image.qword(slot + 8).is_some_and(|v| next.contains(&v)))
        .map(|(slot, _)| slot)
        .collect();
    one_of("the activity_privacy_setting name's slot", &slots)
}

/// Whether `v` is the entity's state plus `0x10`, as the lock reads it:
/// `[[arg 1] + d] + 0x10`.
fn entity_state(flow: &Flow, v: Value) -> bool {
    let Value::Load(_, 0x10) = v else {
        return false;
    };
    flow.load(v).is_some_and(|state| {
        state.disp > 0 && state.width == 8 && flow.arg_offset(state.base, 1) == Some(0)
    })
}

/// Whether the function at `va` reads the settings entity as the lock
/// does: it passes the entity's state plus `0x10` to a call.
#[must_use]
pub fn is_lock(image: &Image<'_>, va: u64) -> bool {
    image
        .flow_at(va, 0x40)
        .is_some_and(|f| f.calls.iter().any(|c| entity_state(&f, c.arg(1))))
}

/// Whether the function at `va` is the downgrade: a call or jump that
/// passes a word loaded from the view and the view plus `0x20`. The word
/// sits at view offset `0x28` on build 2208 and `0x30` on build 2498, so
/// its offset is read loosely.
#[must_use]
pub fn is_downgrade(image: &Image<'_>, va: u64) -> bool {
    let Some(f) = image.flow_at(va, 0x20) else {
        return false;
    };
    let (Some(view), Some(arg)) = (f.entry_arg(0), f.abi.arg(0)) else {
        return false;
    };
    f.calls.first().is_some_and(|c| {
        c.arg(1) == Value::Entry(arg, 0x20)
            && matches!(c.arg(0), Value::Load(_, 0))
            && f.load(c.arg(0))
                .is_some_and(|l| l.base == view && (0x20..0x40).contains(&l.disp) && l.width == 8)
    })
}

/// The calls' targets in `f`, in code order.
fn targets(f: &Flow) -> impl Iterator<Item = u64> + '_ {
    f.calls.iter().filter_map(|c| c.target)
}

/// The page builder's lock, and the reader and downgrade its rows call.
fn page(image: &Image<'_>) -> Result<(u64, u64, u64)> {
    // "ap-share" exactly: the id is a `&str` of 8 bytes, so only a lea of
    // its start counts.
    let ids = image.find(ROW_ID);
    let mut found = Vec::new();
    for (lea, _) in image.leas_into(&ids) {
        let Some(page) = image.function(lea).and_then(|(start, _)| image.flow(start)) else {
            continue;
        };
        // The row builder is the first call after the id's lea; its first
        // call reads the switch's state.
        let Some(row) = page
            .calls
            .iter()
            .filter(|c| c.at > lea)
            .find_map(|c| c.target)
            .and_then(|r| image.flow_at(r, 0x400))
        else {
            continue;
        };
        let Some(get) = targets(&row).next() else {
            continue;
        };
        let lock = image
            .flow_at(get, 0x100)
            .and_then(|g| targets(&g).find(|&t| is_lock(image, t)));
        let downgrade = targets(&row).find(|&t| is_downgrade(image, t));
        if let (Some(lock), Some(downgrade)) = (lock, downgrade) {
            found.push((lock, get, downgrade));
        }
    }
    found.sort_unstable();
    found.dedup();
    one_of(
        "the Activity Privacy page's lock, reader and downgrade",
        &found,
    )
}

/// `set_toggle`, its upgrade and the kind, from a lea of the names table
/// at `lea`.
fn setter(image: &Image<'_>, slot: u64, lea: u64) -> Option<(u64, u64, u8)> {
    let (start, _) = image.function(lea)?;
    let f = image.flow(start)?;
    let &(_, table) = f.addrs.iter().find(|&&(at, _)| at == lea)?;
    if table > slot || !(slot - table).is_multiple_of(8) {
        return None;
    }
    // A table of names holds pointers: a table of lengths beside it
    // doesn't.
    image.qword(table).and_then(|p| image.read(p, 1))?;
    let upgrade = f.calls.first()?;
    let weak = (f.entry_arg(2)?, f.entry_arg(3)?);
    if (upgrade.arg(0), upgrade.arg(1)) != weak {
        return None;
    }
    Some((
        start,
        upgrade.target?,
        u8::try_from((slot - table) / 8).ok()?,
    ))
}

pub fn resolve(image: &Image<'_>) -> Result<Activity> {
    let slot = name_slot(image)?;
    let mut found: Vec<(u64, u64, u8)> = image
        .leas_to(slot - 8 * (KINDS - 1), slot + 1)
        .into_iter()
        .filter_map(|lea| setter(image, slot, lea))
        .collect();
    found.sort_unstable();
    found.dedup();
    let (set, upgrade, kind) = one_of("set_toggle", &found)?;
    let (lock, get, downgrade) = page(image)?;
    if !is_lock(image, lock) {
        bail!("the lock at {lock:#x} isn't the store's guard");
    }
    Ok(Activity {
        set,
        get,
        lock,
        downgrade,
        upgrade,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_activity_setting_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let a = resolve(&image).unwrap();
        let rva = |va: u64| va - image.base();
        assert_eq!(
            (
                rva(a.set),
                rva(a.get),
                rva(a.lock),
                rva(a.downgrade),
                rva(a.upgrade),
                a.kind
            ),
            (0x5c29ac3, 0x19e2fc, 0x6e09090, 0x8de698f, 0x8de7c77, 22)
        );
    }
}
