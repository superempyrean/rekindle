//! Plugins' buttons in the channel header (`channel.toolbar`), for a
//! platform that draws them.
//!
//! The platform calls [`offer`] before the plugins start, and reads the
//! buttons with [`all`] and [`generation`]. A click on one is
//! `Click::Slot` with the slot `channel.toolbar`, whose target is the
//! channel open.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// A plugin's button in the channel header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarButton {
    pub plugin: String,
    pub id: String,
    /// The contract icon's name: `star`, `eye-off`.
    pub icon: String,
    pub tooltip: String,
    pub active: bool,
}

static BUTTONS: Mutex<Option<Vec<ToolbarButton>>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn with<T>(f: impl FnOnce(&mut Option<Vec<ToolbarButton>>) -> T) -> T {
    let out = f(&mut BUTTONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner));
    GENERATION.fetch_add(1, Ordering::Release);
    out
}

/// The platform draws the channel header's plugin buttons.
pub fn offer() {
    with(|b| {
        b.get_or_insert_with(Vec::new);
    });
}

pub(crate) fn offered() -> bool {
    BUTTONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
}

/// Add a button, or replace the plugin's button with the same id in place.
/// False when the platform draws none.
pub(crate) fn put(button: ToolbarButton) -> bool {
    with(|b| {
        let Some(list) = b else { return false };
        match list
            .iter_mut()
            .find(|x| x.plugin == button.plugin && x.id == button.id)
        {
            Some(x) => *x = button,
            None => list.push(button),
        }
        true
    })
}

/// Draw the plugin's button `id` as selected, or not. False when it has
/// none.
pub(crate) fn set_active(plugin: &str, id: &str, active: bool) -> bool {
    with(|b| {
        b.as_mut()
            .and_then(|list| list.iter_mut().find(|x| x.plugin == plugin && x.id == id))
            .map(|x| x.active = active)
            .is_some()
    })
}

pub(crate) fn remove(plugin: &str, id: &str) {
    with(|b| {
        if let Some(list) = b {
            list.retain(|x| !(x.plugin == plugin && x.id == id));
        }
    });
}

pub(crate) fn plugin_unloaded(plugin: &str) {
    with(|b| {
        if let Some(list) = b {
            list.retain(|x| x.plugin != plugin);
        }
    });
}

/// The buttons, in the order the plugins added them.
pub fn all() -> Vec<ToolbarButton> {
    BUTTONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

/// Counts the changes to the buttons.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}
