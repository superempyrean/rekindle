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

use rekindle_plugin_host::model::{Mods, NodeId, RootKind, TreeRoot, TreeValue, TreeView};

/// The kinds of root a platform draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Popout,
    Modal,
    Page,
    /// The body of a plugin's tab in the client's emoji picker.
    PickerTab,
    /// What a plugin adds under its generated settings.
    SettingsExtra,
    /// A plugin's generated settings page, with its `settings-field` roots
    /// in it. The host builds it while the plugin's page is shown.
    Settings,
    /// Lines under a message.
    Accessory,
    /// A section of a user's profile.
    ProfileSection,
}

impl Kind {
    fn of(kind: &RootKind) -> Option<Kind> {
        match kind {
            RootKind::Popout { .. } => Some(Kind::Popout),
            RootKind::Modal => Some(Kind::Modal),
            RootKind::Page => Some(Kind::Page),
            RootKind::PickerTab { .. } => Some(Kind::PickerTab),
            RootKind::SettingsExtra => Some(Kind::SettingsExtra),
            RootKind::Settings => Some(Kind::Settings),
            RootKind::Accessory { .. } => Some(Kind::Accessory),
            RootKind::ProfileSection { .. } => Some(Kind::ProfileSection),
            // A settings field is drawn in the plugin's `Settings` root.
            RootKind::SettingsField { .. } | RootKind::Element { .. } => None,
        }
    }
}

/// A plugin's item in a slot whose roots the platform draws, such as a
/// picker tab or a profile section: where the platform finds its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub plugin: String,
    pub slot: String,
    pub id: String,
    pub title: String,
}

static ITEMS: Mutex<Vec<Item>> = Mutex::new(Vec::new());

/// The plugins' items in `slot`, in the order they were added.
pub fn items(slot: &str) -> Vec<Item> {
    lock(&ITEMS)
        .iter()
        .filter(|i| i.slot == slot)
        .cloned()
        .collect()
}

pub(crate) fn put_item(item: Item) {
    let mut items = lock(&ITEMS);
    match items
        .iter_mut()
        .find(|i| (&i.plugin, &i.slot, &i.id) == (&item.plugin, &item.slot, &item.id))
    {
        Some(i) if *i == item => return,
        Some(i) => *i = item,
        None => items.push(item),
    }
    GENERATION.fetch_add(1, Ordering::Release);
}

pub(crate) fn remove_item(plugin: &str, slot: &str, id: &str) {
    let mut items = lock(&ITEMS);
    let before = items.len();
    items.retain(|i| !(i.plugin == plugin && i.slot == slot && i.id == id));
    if items.len() != before {
        GENERATION.fetch_add(1, Ordering::Release);
    }
}

/// A plugin's image, from `ui.register-image`, decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Row after row, four bytes a pixel.
    pub rgba: std::sync::Arc<Vec<u8>>,
}

static IMAGES: Mutex<Vec<((String, String), Image)>> = Mutex::new(Vec::new());

/// The image `id` of `plugin`'s, for an `image` node.
pub fn image(plugin: &str, id: &str) -> Option<Image> {
    lock(&IMAGES)
        .iter()
        .find(|(k, _)| k.0 == plugin && k.1 == id)
        .map(|(_, i)| i.clone())
}

pub(crate) fn register_image(plugin: &str, id: &str, png: &[u8]) {
    let decoded = image::load_from_memory(png).map(|i| i.to_rgba8());
    let mut images = lock(&IMAGES);
    images.retain(|(k, _)| !(k.0 == plugin && k.1 == id));
    match decoded {
        Ok(img) => images.push((
            (plugin.to_string(), id.to_string()),
            Image {
                width: img.width(),
                height: img.height(),
                rgba: std::sync::Arc::new(img.into_raw()),
            },
        )),
        Err(e) => say!("rekindle: image `{id}` from `{plugin}` did not decode: {e}"),
    }
    GENERATION.fetch_add(1, Ordering::Release);
}

/// Whether the platform draws roots of `kind`.
pub(crate) fn draws_kind(kind: Kind) -> bool {
    lock(&DRAWING)
        .as_ref()
        .is_some_and(|d| d.kinds.contains(&kind))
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
pub enum Input {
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

/// Keep `root` of `plugin`'s for the platform, as the backend does when the
/// plugin opens it. A test draws roots this way without a plugin.
pub fn show(plugin: &str, root: &TreeRoot) {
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

/// The node `node` of `plugin`'s open roots, as last drawn.
pub fn view(plugin: &str, node: NodeId) -> Option<TreeView> {
    fn find(v: &TreeView, node: NodeId) -> Option<&TreeView> {
        if v.node == node {
            return Some(v);
        }
        v.children.iter().find_map(|c| find(c, node))
    }
    lock(&ROOTS)
        .iter()
        .filter(|d| d.plugin == plugin)
        .find_map(|d| find(&d.root.view, node).cloned())
}

/// Forget every root of `plugin`'s, when it unloads.
pub(crate) fn unloaded(plugin: &str) {
    let mut roots = lock(&ROOTS);
    let mut items = lock(&ITEMS);
    let mut images = lock(&IMAGES);
    let before = roots.len() + items.len() + images.len();
    roots.retain(|d| d.plugin != plugin);
    items.retain(|i| i.plugin != plugin);
    images.retain(|(k, _)| k.0 != plugin);
    if roots.len() + items.len() + images.len() != before {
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

/// Take what was queued for `plugin` alone, as the runtime's tick would,
/// for a test that drives a platform's drawing without a runtime.
pub fn take(plugin: &str) -> Vec<Input> {
    let mut queue = lock(&QUEUE);
    let (mine, rest): (Vec<Input>, Vec<Input>) = queue.drain(..).partition(|i| match i {
        Input::Event { plugin: p, .. } | Input::Closed { plugin: p, .. } => p == plugin,
    });
    *queue = rest;
    drop(queue);
    coalesce(&mine)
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
