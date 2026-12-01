//! Plugins' keyed decorations and message accessories, as the runtime sets
//! them, for a host that draws them.
//!
//! A decoration is a small badge a plugin keys by a user, channel, guild or
//! message id, in one of the contract's kinds (`user.name-badge`,
//! `member-list.trailing`, ...). An accessory is a plugin's lines under one
//! message. The host says which kinds it draws ([`set_decoration_kinds`])
//! and whether it draws accessories ([`set_accessories_drawn`]) and ghost
//! rows ([`set_ghosts_drawn`]); the runtime refuses the others as
//! unavailable. [`generation`] moves on every change,
//! so a host can poll it and read the lists only when it moved.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A plugin's decoration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecorationItem {
    pub plugin: String,
    pub kind: String,
    pub key: u64,
    /// Its text. A decoration with neither text nor an icon shows its
    /// tooltip.
    pub text: String,
    pub tooltip: String,
    /// Its icon's contract name (`screen`, `globe`), drawn with the
    /// client's own icon set, and a glyph for a platform that draws text.
    pub icon: Option<String>,
    pub glyph: String,
    /// `0xRRGGBBAA`; 0 is the client's own colour.
    pub color: u32,
}

/// A plugin's lines under a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessoryItem {
    pub plugin: String,
    pub message: u64,
    pub channel: u64,
    pub lines: Vec<String>,
}

/// A plugin's ghost row: a message the client no longer shows, such as a
/// deleted one, placed in its channel by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhostItem {
    pub plugin: String,
    pub channel: u64,
    pub id: u64,
    pub author: String,
    pub text: String,
    /// `deleted`, `edited` or `note`.
    pub style: String,
}

static KINDS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static ACCESSORIES_DRAWN: AtomicBool = AtomicBool::new(false);
static GHOSTS_DRAWN: AtomicBool = AtomicBool::new(false);
static DECORATIONS: Mutex<Vec<DecorationItem>> = Mutex::new(Vec::new());
static ACCESSORIES: Mutex<Vec<AccessoryItem>> = Mutex::new(Vec::new());
static GHOSTS: Mutex<Vec<GhostItem>> = Mutex::new(Vec::new());
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn changed() {
    GENERATION.fetch_add(1, Ordering::Release);
}

/// The decoration kinds the host draws.
pub fn set_decoration_kinds(kinds: Vec<String>) {
    *lock(&KINDS) = kinds;
}

pub fn decoration_kinds() -> Vec<String> {
    lock(&KINDS).clone()
}

/// The theme token an accessory's text takes on every platform.
pub const ACCESSORY_TOKEN: &str = "text-muted";

/// Whether the host draws message accessories.
pub fn set_accessories_drawn(drawn: bool) {
    ACCESSORIES_DRAWN.store(drawn, Ordering::Release);
}

pub fn accessories_drawn() -> bool {
    ACCESSORIES_DRAWN.load(Ordering::Acquire)
}

/// Whether the host draws ghost rows.
pub fn set_ghosts_drawn(drawn: bool) {
    GHOSTS_DRAWN.store(drawn, Ordering::Release);
}

pub fn ghosts_drawn() -> bool {
    GHOSTS_DRAWN.load(Ordering::Acquire)
}

pub fn ghosts() -> Vec<GhostItem> {
    lock(&GHOSTS).clone()
}

/// Set `plugin`'s ghost row `id` in `channel`, or take it off.
pub fn put_ghost(plugin: &str, channel: u64, id: u64, item: Option<GhostItem>) {
    let mut all = lock(&GHOSTS);
    all.retain(|g| !(g.plugin == plugin && g.channel == channel && g.id == id));
    all.extend(item);
    changed();
}

/// The messages `ghosts` show as deleted.
pub fn deleted(ghosts: &[GhostItem]) -> BTreeSet<u64> {
    ghosts
        .iter()
        .filter(|g| g.style == "deleted")
        .map(|g| g.id)
        .collect()
}

/// The message the ghost row of message `id` follows: the last one before
/// it that isn't `deleted`. The client may store a message for a moment
/// after its delete, and its row is gone. `before` gives the message the
/// client stores just before another.
pub fn followed(
    id: u64,
    deleted: &BTreeSet<u64>,
    before: impl Fn(u64) -> Option<u64>,
) -> Option<u64> {
    let mut at = before(id)?;
    while deleted.contains(&at) {
        at = before(at)?;
    }
    Some(at)
}

/// Moves on every change to the decorations, the accessories or the ghost
/// rows.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

pub fn decorations() -> Vec<DecorationItem> {
    lock(&DECORATIONS).clone()
}

pub fn accessories() -> Vec<AccessoryItem> {
    lock(&ACCESSORIES).clone()
}

/// Set `plugin`'s decoration of `kind` on `key`, or take it off.
pub fn put_decoration(plugin: &str, kind: &str, key: u64, item: Option<DecorationItem>) {
    let mut all = lock(&DECORATIONS);
    all.retain(|d| !(d.plugin == plugin && d.kind == kind && d.key == key));
    all.extend(item);
    changed();
}

/// Take off every decoration of `kind` that `plugin` set.
pub fn clear_decorations(plugin: &str, kind: &str) {
    lock(&DECORATIONS).retain(|d| !(d.plugin == plugin && d.kind == kind));
    changed();
}

/// Set `plugin`'s accessory on `message`, or take it off.
pub fn put_accessory(plugin: &str, message: u64, item: Option<AccessoryItem>) {
    let mut all = lock(&ACCESSORIES);
    all.retain(|a| !(a.plugin == plugin && a.message == message));
    all.extend(item);
    changed();
}

/// Drop everything `plugin` set.
pub fn plugin_unloaded(plugin: &str) {
    lock(&DECORATIONS).retain(|d| d.plugin != plugin);
    lock(&ACCESSORIES).retain(|a| a.plugin != plugin);
    lock(&GHOSTS).retain(|g| g.plugin != plugin);
    changed();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn badge(plugin: &str, key: u64, text: &str) -> DecorationItem {
        DecorationItem {
            plugin: plugin.into(),
            kind: "test.kind".into(),
            key,
            text: text.into(),
            tooltip: String::new(),
            icon: None,
            glyph: String::new(),
            color: 0,
        }
    }

    /// A decoration replaces the plugin's own on the same key, and leaves
    /// other plugins' alone.
    #[test]
    fn a_decoration_replaces_the_plugins_own() {
        put_decoration("a", "test.kind", 1, Some(badge("a", 1, "x")));
        put_decoration("b", "test.kind", 1, Some(badge("b", 1, "y")));
        let before = generation();
        put_decoration("a", "test.kind", 1, Some(badge("a", 1, "z")));
        assert!(generation() > before);
        let mine: Vec<String> = decorations()
            .into_iter()
            .filter(|d| d.kind == "test.kind" && d.key == 1)
            .map(|d| d.text)
            .collect();
        assert_eq!(mine, ["y", "z"]);
        clear_decorations("a", "test.kind");
        plugin_unloaded("b");
        assert!(decorations().iter().all(|d| d.kind != "test.kind"));
    }

    #[test]
    fn a_ghost_follows_no_deleted_message() {
        let ghost = |id, style: &str| GhostItem {
            plugin: "dev.test.log".into(),
            channel: 5,
            id,
            author: "someone".into(),
            text: "gone".into(),
            style: style.into(),
        };
        let gone = deleted(&[
            ghost(30, "deleted"),
            ghost(40, "deleted"),
            ghost(20, "note"),
        ]);
        let followed = |stored: &[u64], id| {
            followed(id, &gone, |m| {
                stored.iter().copied().filter(|s| *s < m).max()
            })
        };
        assert_eq!(followed(&[10, 20, 30, 40, 50], 40), Some(20));
        assert_eq!(followed(&[10, 20, 30, 40, 50], 30), Some(20));
        assert_eq!(followed(&[30, 40], 40), None);
    }
}
