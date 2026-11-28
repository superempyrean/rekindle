//! Plugins' `ui-tree` roots for a platform that draws them itself.
//!
//! A platform that draws trees calls [`draw`] before the runtime starts,
//! with the root kinds it draws and the components and variants it draws
//! them with. From then on the backend keeps each open root of those kinds
//! here instead of lowering it to panel elements, and `ui-tree.components`
//! reports the platform's set. The platform reads [`roots`] when
//! [`generation`] moves and draws each one.
//!
//! What the user does goes back through this module, so every platform
//! reports the same events with the same values: [`press`], [`input`],
//! [`submit`], [`change`] and [`closed`]. The runtime's next tick delivers
//! them. Keystrokes queued in one tick reach the plugin as the latest text
//! of each field, in the place of the last of them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use rekindle_plugin_host::model::{Mods, NodeId, RootKind, TreeRoot, TreeValue};

/// The kinds of root a platform draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Popout,
    Modal,
    Page,
    /// The body of a plugin's tab in the client's emoji picker.
    PickerTab,
}

impl Kind {
    fn of(kind: &RootKind) -> Option<Kind> {
        match kind {
            RootKind::Popout { .. } => Some(Kind::Popout),
            RootKind::Modal => Some(Kind::Modal),
            RootKind::Page => Some(Kind::Page),
            RootKind::PickerTab { .. } => Some(Kind::PickerTab),
            _ => None,
        }
    }
}

/// What a platform draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawing {
    pub kinds: Vec<Kind>,
    /// The components and the variants of each, as `ui-tree.components`
    /// reports them.
    pub components: Vec<(String, Vec<String>)>,
}

/// An open root of a plugin's.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub plugin: String,
    pub root: TreeRoot,
}

/// Something the user did to a drawn tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Input {
    Event {
        plugin: String,
        node: NodeId,
        kind: &'static str,
        value: TreeValue,
        mods: Mods,
    },
    Closed {
        plugin: String,
        surface: String,
    },
}

static DRAWING: Mutex<Option<Drawing>> = Mutex::new(None);
static ROOTS: Mutex<Vec<Drawn>> = Mutex::new(Vec::new());
static GENERATION: AtomicU64 = AtomicU64::new(0);
static QUEUE: Mutex<Vec<Input>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Draw the roots `drawing` names on this platform, or none with `None`.
pub fn draw(drawing: Option<Drawing>) {
    *lock(&DRAWING) = drawing;
    lock(&ROOTS).clear();
    GENERATION.fetch_add(1, Ordering::Release);
}

/// What the platform draws, if it draws trees.
pub(crate) fn drawing() -> Option<Drawing> {
    lock(&DRAWING).clone()
}

/// Whether the platform draws `root` itself.
pub(crate) fn draws(root: &TreeRoot) -> bool {
    let kind = Kind::of(&root.kind);
    lock(&DRAWING)
        .as_ref()
        .is_some_and(|d| kind.is_some_and(|k| d.kinds.contains(&k)))
}

/// The open roots the platform draws, in the order they opened.
pub fn roots() -> Vec<Drawn> {
    lock(&ROOTS).clone()
}

/// How many times [`roots`] changed.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

pub(crate) fn show(plugin: &str, root: &TreeRoot) {
    let mut roots = lock(&ROOTS);
    let drawn = Drawn {
        plugin: plugin.to_string(),
        root: root.clone(),
    };
    match roots
        .iter_mut()
        .find(|d| d.plugin == plugin && d.root.root == root.root)
    {
        Some(d) if *d == drawn => return,
        Some(d) => *d = drawn,
        None => roots.push(drawn),
    }
    GENERATION.fetch_add(1, Ordering::Release);
}

pub(crate) fn close(plugin: &str, root: &TreeRoot) {
    let mut roots = lock(&ROOTS);
    let before = roots.len();
    roots.retain(|d| !(d.plugin == plugin && d.root.root == root.root));
    if roots.len() != before {
        GENERATION.fetch_add(1, Ordering::Release);
    }
}

/// Forget every root of `plugin`'s, when it unloads.
pub(crate) fn unloaded(plugin: &str) {
    let mut roots = lock(&ROOTS);
    let before = roots.len();
    roots.retain(|d| d.plugin != plugin);
    if roots.len() != before {
        GENERATION.fetch_add(1, Ordering::Release);
    }
}

fn queue(i: Input) {
    lock(&QUEUE).push(i);
}

/// The user pressed `node`, a button, a tile, a span or an avatar.
pub fn press(plugin: &str, node: NodeId, mods: Mods) {
    queue(Input::Event {
        plugin: plugin.into(),
        node,
        kind: "press",
        value: TreeValue::None,
        mods,
    });
}

/// The text of the field `node` is now `text`.
pub fn input(plugin: &str, node: NodeId, text: &str) {
    queue(Input::Event {
        plugin: plugin.into(),
        node,
        kind: "input",
        value: TreeValue::Text(text.into()),
        mods: Mods::default(),
    });
}

/// The user pressed Enter in the field `node`, which holds `text`.
pub fn submit(plugin: &str, node: NodeId, text: &str, mods: Mods) {
    queue(Input::Event {
        plugin: plugin.into(),
        node,
        kind: "submit",
        value: TreeValue::Text(text.into()),
        mods,
    });
}

/// The user changed `node`, a switch, a select, a slider or tabs.
pub fn change(plugin: &str, node: NodeId, value: TreeValue) {
    queue(Input::Event {
        plugin: plugin.into(),
        node,
        kind: "change",
        value,
        mods: Mods::default(),
    });
}

/// The user dismissed the root at `surface` (Escape, a click outside, the
/// close button).
pub fn closed(plugin: &str, surface: &str) {
    queue(Input::Closed {
        plugin: plugin.into(),
        surface: surface.into(),
    });
}

/// What was queued since the last call, with each run of one field's
/// keystrokes as its latest text.
pub(crate) fn drain() -> Vec<Input> {
    coalesce(&std::mem::take(&mut *lock(&QUEUE)))
}

/// Drop an `input` when a later one of the same node follows it with no
/// other event of that node between them.
fn coalesce(queued: &[Input]) -> Vec<Input> {
    let same_node = |a: &Input, b: &Input| match (a, b) {
        (
            Input::Event {
                plugin: p, node: n, ..
            },
            Input::Event {
                plugin: q, node: m, ..
            },
        ) => p == q && n == m,
        _ => false,
    };
    let is_input = |i: &Input| matches!(i, Input::Event { kind: "input", .. });
    let mut out = Vec::with_capacity(queued.len());
    for (k, i) in queued.iter().enumerate() {
        let superseded = is_input(i)
            && queued[k + 1..]
                .iter()
                .find(|later| same_node(i, later))
                .is_some_and(is_input);
        if !superseded {
            out.push(i.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(node: NodeId, kind: &'static str, text: &str) -> Input {
        Input::Event {
            plugin: "p".into(),
            node,
            kind,
            value: TreeValue::Text(text.into()),
            mods: Mods::default(),
        }
    }

    #[test]
    fn keystrokes_of_one_field_coalesce_to_the_latest() {
        let got = coalesce(&[
            ev(1, "input", "a"),
            ev(2, "input", "x"),
            ev(1, "input", "ab"),
            ev(1, "submit", "ab"),
            ev(1, "input", ""),
            ev(1, "input", "c"),
        ]);
        assert_eq!(
            got,
            [
                ev(2, "input", "x"),
                ev(1, "input", "ab"),
                ev(1, "submit", "ab"),
                ev(1, "input", "c"),
            ]
        );
    }
}
