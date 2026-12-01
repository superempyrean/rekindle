//! Plugins' `ui-tree` roots on a client split across a wire: popouts as
//! bottom sheets and modals as a card over the screen, each node one of the
//! guest's own element kinds.
//!
//! The runtime tells the shared model which roots and components the phones
//! draw ([`drawing`], before the plugins start), and the model keeps those
//! roots here instead of lowering them to panel rows. [`draw`] makes one
//! mount for each open root, under the look's `modal_under`, with its cells
//! from the [`Look`] the client's own rows were read into. A node keeps its
//! mount node ids from one draw to the next ([`Ids`]), and the engine
//! changes a mount in place node by node, so a field the user is typing in
//! keeps its node, its focus and its caret while the results under it
//! change.
//!
//! What the user does comes back as presses and text on handlers of
//! [`SURFACE`], whose element names the root, the node and what it does
//! ([`deliver`]). It goes through the shared model's `press`, `input`,
//! `submit`, `change` and `closed`, so the plugin receives the events every
//! platform sends.

use crate::icons::icon_uri;
use std::collections::{BTreeMap, BTreeSet};

use rekindle_extension::trees::{self, Drawing, Kind};
use rekindle_plugin_host::model::components::drawn_variant;
use rekindle_plugin_host::model::{
    Mods, NodeId as TreeNode, PropValue, RootKind, TreeValue, TreeView,
};
use rekindle_wire::a11y::{Role, ids as a11y};
use rekindle_wire::{ElementKind, NodeId, PropId, Value};
use rekindle_wire_inject::{Cell, Handler, Mount, MountNode, RESERVED, TEXT};

use crate::look::Look;
use crate::rows::Over;

/// The handler surface of every node of a drawn root.
pub(crate) const SURFACE: &str = "ui-tree";

/// The first node id of the roots' mounts. Each open root takes a block of
/// [`BLOCK`] ids, so its nodes never meet another root's.
const TREE_IDS: NodeId = RESERVED + 0x0A00_0000;
const BLOCK: NodeId = 0x0010_0000;
/// Roots drawn at once, one block each.
const BLOCKS: u32 = 16;

/// The components and variants the phones draw.
pub(crate) const COMPONENTS: &[(&str, &[&str])] = &[
    (
        "text",
        &["body", "muted", "heading", "subheading", "code", "danger"],
    ),
    ("span", &[]),
    (
        "button",
        &["secondary", "primary", "danger", "ghost", "pill", "icon"],
    ),
    ("input", &["default", "search", "multiline"]),
    ("switch", &[]),
    ("select", &[]),
    ("slider", &[]),
    ("color-picker", &[]),
    ("tabs", &["underline", "pill"]),
    ("tab", &[]),
    ("row", &["plain", "tile", "card"]),
    ("column", &["plain", "tile", "card"]),
    ("scroll", &[]),
    ("separator", &[]),
    ("avatar", &["md", "sm", "lg"]),
    ("icon", &[]),
    ("image", &[]),
    ("badge", &["mention", "new"]),
    ("field", &[]),
    ("table", &[]),
    ("string-list", &[]),
    ("popout", &[]),
    ("modal", &[]),
    ("page", &[]),
];

/// What a draw reads from the client besides the look: the keyboard's
/// height, and the avatars the guest shows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Context {
    /// The keyboard's height in points, 0 while it is down.
    pub(crate) keyboard: f32,
    /// The status bar's height in points.
    pub(crate) top: f32,
    /// The `uri` the guest gives each user's avatar, by the user's id.
    pub(crate) avatars: BTreeMap<String, String>,
    /// The guest shows a sheet of its own, such as a profile's
    /// ([`sheet_up`]).
    pub(crate) guest_sheet: bool,
    /// Each sheet the guest shows has a stack that fills it
    /// ([`sheet_stack`]), as a profile's has and a menu's hasn't.
    pub(crate) sheet_stacks: bool,
    /// The screen on top, where the guest presents one over the rest
    /// ([`presented`]).
    pub(crate) presented: Option<usize>,
}

impl Context {
    /// What a modal of `look` goes over. A look with a `page_under` is a
    /// client's that draws the screens it presents over its other layers.
    pub(crate) fn over(&self, look: &Look) -> Over {
        match self.presented {
            _ if self.guest_sheet => Over::Sheet,
            Some(nth) if look.page_under.is_some() => Over::Presented(nth),
            _ => Over::Screen,
        }
    }

    /// Whether what `over` names is still up.
    pub(crate) fn up(&self, over: Over) -> bool {
        match over {
            Over::Sheet => self.guest_sheet,
            Over::Presented(nth) => self.presented >= Some(nth),
            Over::Screen | Over::Windows => true,
        }
    }
}

/// The screen on top in a navigator of `tree` that presents one over the
/// rest, as iOS does the settings. A screen pushed from there has no
/// presentation and is over it too. Its place among [`screens`].
pub(crate) fn presented(tree: &rekindle_wire::Tree) -> Option<usize> {
    let (index, presentation) = (prop("index"), prop("presentation"));
    let over = |id: &NodeId| matches!(tree.props().get(*id, presentation), Some(Value::Str(_)));
    let (mut before, mut top) = (0, None);
    let mut stack: Vec<NodeId> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop().and_then(|id| tree.node(id)) {
        stack.extend(n.children.iter().rev());
        if n.kind != ElementKind::NAVIGATOR || !n.children.iter().any(over) {
            continue;
        }
        let shown = tree
            .props()
            .get(n.id, index)
            .and_then(Value::as_int)
            .and_then(|i| usize::try_from(i).ok())
            .map_or(n.children.len(), |i| n.children.len().min(i + 1));
        if n.children.iter().take(shown).any(over) {
            top = Some(before + shown - 1);
        }
        before += n.children.len();
    }
    top
}

/// The screens of the navigators that present one.
fn screens() -> rekindle_wire_inject::Selector {
    use rekindle_wire_inject::Selector;
    let presented = Selector::HasCell(prop("presentation"));
    Selector::All(vec![
        Selector::Kind(ElementKind::NAVIGATOR),
        presented.parent_of(),
    ])
    .child_of()
}

/// The screen at `nth` of [`screens`].
pub(crate) fn screen(nth: usize) -> rekindle_wire_inject::Selector {
    screens().nth(nth)
}

/// The sheets `tree` shows, other than `closing`, a menu's on its way out.
/// A modal put in that one would go with it.
fn sheets(
    tree: &rekindle_wire::Tree,
    closing: Option<rekindle_wire::NodeId>,
) -> impl Iterator<Item = &rekindle_wire::Node> {
    tree.nodes()
        .filter(move |n| n.kind == ElementKind::SHEET && Some(n.id) != closing)
}

/// Whether `tree` shows a sheet other than `closing`.
pub(crate) fn sheet_up(tree: &rekindle_wire::Tree, closing: Option<rekindle_wire::NodeId>) -> bool {
    sheets(tree, closing).next().is_some()
}

/// Whether each sheet `tree` shows other than `closing` has a stack of its
/// own.
pub(crate) fn sheet_stacks(
    tree: &rekindle_wire::Tree,
    closing: Option<rekindle_wire::NodeId>,
) -> bool {
    let stack =
        |id: &rekindle_wire::NodeId| tree.node(*id).is_some_and(|n| n.kind == ElementKind::STACK);
    sheets(tree, closing).all(|s| s.children.iter().any(stack))
}

/// The stack of a sheet of the guest's. What goes in it is over the sheet.
pub(crate) fn sheet_stack() -> rekindle_wire_inject::Selector {
    use rekindle_wire_inject::Selector;
    Selector::All(vec![
        Selector::Kind(ElementKind::STACK),
        Selector::Kind(ElementKind::SHEET).child_of(),
    ])
}

/// The avatars in `tree`, by user id: the CDN URLs of its images that hold
/// `/avatars/<id>/`.
pub(crate) fn avatars(tree: &rekindle_wire::Tree) -> BTreeMap<String, String> {
    let uri = prop("uri");
    let mut out = BTreeMap::new();
    for n in tree.nodes() {
        let Some(Value::Str(u)) = tree.props().get(n.id, uri) else {
            continue;
        };
        let Some((_, rest)) = u.split_once("/avatars/") else {
            continue;
        };
        let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if !id.is_empty() {
            out.entry(id).or_insert_with(|| u.clone());
        }
    }
    out
}

/// Whether an open root draws an avatar, so the draw needs [`avatars`].
pub(crate) fn wants_avatars(roots: &[trees::Drawn]) -> bool {
    fn has(v: &TreeView) -> bool {
        v.component == "avatar" || v.children.iter().any(has)
    }
    roots.iter().any(|r| has(&r.root.view))
}

fn components() -> Vec<(String, Vec<String>)> {
    COMPONENTS
        .iter()
        .map(|(c, v)| {
            (
                (*c).to_string(),
                v.iter().map(|s| (*s).to_string()).collect(),
            )
        })
        .collect()
}

/// What the phones draw, for `trees::draw`: popouts and modals over the
/// screen, a plugin's generated settings, settings extras and pages on its
/// page in rekindle's settings, and with an emoji picker to put them in
/// (`picker`), the bodies of the plugins' tabs there.
pub(crate) fn drawing(picker: bool) -> Drawing {
    let mut kinds = vec![
        Kind::Popout,
        Kind::Modal,
        Kind::Settings,
        Kind::SettingsExtra,
        Kind::Page,
    ];
    if picker {
        kinds.push(Kind::PickerTab);
    }
    Drawing {
        kinds,
        components: components(),
    }
}

/// What a handler's element asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    /// A press on a button, a tile or a span.
    Press,
    /// An edit or a submit of a field.
    Field,
    /// A change to this value.
    Change(TreeValue),
    /// A slider's new value, from `min` in steps of `step` (0 for any).
    Slide { min: f64, step: f64 },
    /// An edit of one cell of a table, by its place in `rows`.
    Cell(u32),
    /// A string list's field, whose submit adds its text to the list.
    Add,
    /// Dismiss the root.
    Close,
    /// Nothing: a press on a modal's card, which keeps it from the scrim.
    Nothing,
}

/// A handler's element: the root's surface, the node and the action.
fn element(surface: &str, node: TreeNode, action: &Action) -> String {
    let what = match action {
        Action::Press => "press".to_string(),
        Action::Field => "field".to_string(),
        Action::Change(v) => format!(
            "change:{}",
            serde_json::to_string(v).expect("a tree value serializes")
        ),
        Action::Slide { min, step } => format!("slide:{min}:{step}"),
        Action::Cell(i) => format!("cell:{i}"),
        Action::Add => "add".to_string(),
        Action::Close => "close".to_string(),
        Action::Nothing => "none".to_string(),
    };
    format!("{surface}|{node}|{what}")
}

/// The root's surface, the node and the action a handler's element names.
pub(crate) fn action(element: &str) -> Option<(String, TreeNode, Action)> {
    let mut parts = element.splitn(3, '|');
    let surface = parts.next()?.to_string();
    let node = parts.next()?.parse().ok()?;
    let action = match parts.next()? {
        "press" => Action::Press,
        "field" => Action::Field,
        "add" => Action::Add,
        "close" => Action::Close,
        "none" => Action::Nothing,
        other => {
            if let Some(slide) = other.strip_prefix("slide:") {
                let (min, step) = slide.split_once(':')?;
                Action::Slide {
                    min: min.parse().ok()?,
                    step: step.parse().ok()?,
                }
            } else if let Some(i) = other.strip_prefix("cell:") {
                Action::Cell(i.parse().ok()?)
            } else {
                Action::Change(serde_json::from_str(other.strip_prefix("change:")?).ok()?)
            }
        }
    };
    Some((surface, node, action))
}

/// What an action is called in a test run's `@tree` press: `press`,
/// `field`, `change`, `slide`, `cell`, `add`, `close` or `none`.
pub(crate) fn action_name(a: &Action) -> &'static str {
    match a {
        Action::Press => "press",
        Action::Field => "field",
        Action::Change(_) => "change",
        Action::Slide { .. } => "slide",
        Action::Cell(_) => "cell",
        Action::Add => "add",
        Action::Close => "close",
        Action::Nothing => "none",
    }
}

/// Of `nodes`, the `index`th whose handler does `what` ([`action_name`])
/// for the tree node `node`, in mount order, with its handler's element.
/// A select's options, a table's cells and a colour picker's swatches are
/// in their order. Nodes with the same element count once.
pub(crate) fn tree_handler<'a>(
    nodes: impl IntoIterator<Item = &'a MountNode>,
    node: TreeNode,
    what: &str,
    index: usize,
) -> Option<(&'a MountNode, String)> {
    let mut seen: Vec<&str> = Vec::new();
    nodes
        .into_iter()
        .filter_map(|n| match &n.on_press {
            Some(Handler::Plugin { element, .. }) => {
                let (_, of, a) = action(element)?;
                if of != node || action_name(&a) != what || seen.contains(&element.as_str()) {
                    return None;
                }
                seen.push(element);
                Some((n, element.clone()))
            }
            _ => None,
        })
        .nth(index)
}

/// A slider's `value` from `min` in steps of `step`.
fn snap(value: f64, min: f64, step: f64) -> f64 {
    if step > 0.0 {
        min + ((value - min) / step).round() * step
    } else {
        value
    }
}

/// A table's `rows` with cell `i` set to `text`, or a list's `items` with
/// `text` added, from the node as the plugin last drew it.
fn edited(plugin: &str, node: TreeNode, action: &Action, text: &str) -> Option<Vec<String>> {
    let v = trees::view(plugin, node)?;
    match action {
        Action::Cell(i) => {
            let mut rows = v
                .prop("rows")
                .and_then(PropValue::as_texts)
                .map(<[String]>::to_vec)
                .unwrap_or_default();
            *rows.get_mut(*i as usize)? = text.to_string();
            Some(rows)
        }
        Action::Add if !text.trim().is_empty() => {
            let mut items = v
                .prop("items")
                .and_then(PropValue::as_texts)
                .map(<[String]>::to_vec)
                .unwrap_or_default();
            items.push(text.trim().to_string());
            Some(items)
        }
        _ => None,
    }
}

/// Hand what the user did on a drawn root to the shared model: a press, or
/// the field's `text` with whether it was submitted. A line for the log.
pub(crate) fn deliver(plugin: &str, element: &str, text: Option<(&str, bool)>) -> String {
    let Some((surface, node, action)) = action(element) else {
        return format!("tree: {element:?} names nothing");
    };
    match (action, text) {
        (Action::Field, Some((t, false))) => {
            trees::input(plugin, node, t);
            format!(
                "tree: input {plugin} n{node}, {} characters",
                t.chars().count()
            )
        }
        (Action::Field, Some((t, true))) => {
            trees::submit(plugin, node, t, Mods::default());
            format!("tree: submit {plugin} n{node}")
        }
        (Action::Field, None) => format!("tree: a press on field {plugin} n{node}"),
        (Action::Press, _) => {
            trees::press(plugin, node, Mods::default());
            format!("tree: press {plugin} n{node}")
        }
        (Action::Change(v), _) => {
            let line = format!("tree: change {plugin} n{node} {v:?}");
            trees::change(plugin, node, v);
            line
        }
        (Action::Slide { min, step }, Some((t, _))) => match t.parse::<f64>() {
            Ok(n) => {
                let n = snap(n, min, step);
                trees::change(plugin, node, TreeValue::Number(n));
                format!("tree: change {plugin} n{node} slid to {n}")
            }
            Err(_) => format!("tree: slider {plugin} n{node} reported {t:?}"),
        },
        (a @ (Action::Cell(_) | Action::Add), Some((t, submit)))
            if submit == matches!(a, Action::Add) =>
        {
            match edited(plugin, node, &a, t) {
                Some(texts) => {
                    let line = format!("tree: change {plugin} n{node}, {} texts", texts.len());
                    trees::change(plugin, node, TreeValue::Texts(texts));
                    line
                }
                None => String::new(),
            }
        }
        (Action::Close, _) => {
            trees::closed(plugin, &surface);
            format!("tree: {plugin} {surface} dismissed")
        }
        (Action::Slide { .. } | Action::Cell(_) | Action::Add | Action::Nothing, _) => {
            String::new()
        }
    }
}

/// One root's block of mount ids.
#[derive(Clone, Debug, Default)]
struct Block {
    base: NodeId,
    next: NodeId,
    /// By the tree's node and the part of it.
    ids: BTreeMap<(TreeNode, u32), NodeId>,
    used: BTreeSet<(TreeNode, u32)>,
}

impl Block {
    fn id(&mut self, node: TreeNode, part: u32) -> NodeId {
        self.used.insert((node, part));
        if let Some(id) = self.ids.get(&(node, part)) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        self.ids.insert((node, part), id);
        id
    }

    /// Forget the ids this draw didn't use, and start the block over when
    /// it runs out.
    fn settle(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.ids.retain(|k, _| used.contains(k));
        if self.next - self.base > BLOCK - 0x1_0000 {
            self.ids.clear();
            self.next = self.base;
        }
    }
}

/// The mount ids of each open root's nodes, kept from one draw to the
/// next, and the roots drawn before.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ids {
    blocks: BTreeMap<(String, String), Block>,
}

impl Ids {
    fn block(&mut self, plugin: &str, surface: &str) -> Option<&mut Block> {
        let key = (plugin.to_string(), surface.to_string());
        if !self.blocks.contains_key(&key) {
            let taken: BTreeSet<NodeId> = self.blocks.values().map(|b| b.base).collect();
            let base = (0..BLOCKS)
                .map(|i| TREE_IDS + i * BLOCK)
                .find(|b| !taken.contains(b))?;
            self.blocks.insert(
                key.clone(),
                Block {
                    base,
                    next: base,
                    ..Block::default()
                },
            );
        }
        self.blocks.get_mut(&key)
    }
}

/// What the toasts go over while `roots` are open.
pub(crate) fn toasts_over(look: &Look, roots: &[trees::Drawn], ctx: &Context) -> Over {
    // A plugin's popout is a sheet, and its child is a scroll.
    let popout = roots
        .iter()
        .any(|r| matches!(r.root.kind, RootKind::Popout { .. }));
    if popout || ctx.guest_sheet && !ctx.sheet_stacks {
        Over::Windows
    } else {
        ctx.over(look)
    }
}

/// What the open roots put on the wire.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) mounts: Vec<Mount>,
    /// What the system back does: dismiss the root on top.
    pub(crate) back: Option<Handler>,
    /// The field to focus: the `autofocus` field of a root drawn for the
    /// first time.
    pub(crate) focus: Option<NodeId>,
    /// What the modals go over.
    pub(crate) over: Over,
    /// The close of each modal drawn in a sheet or a presented screen of
    /// the guest's. The platform dismisses those itself, on the system back
    /// or a drag, and such a modal closes with it.
    pub(crate) closes: Vec<Handler>,
}

/// Draw the open popouts and modals in `roots`, the last on top. Picker
/// tabs' bodies are [`picker_body`]'s, and the roots on a plugin's page
/// [`page_trees`]'. A popout is the guest's own `sheet`, which
/// the platform raises above the keyboard. A modal's layer leaves the
/// keyboard's height free at its foot. Nothing without a place for modals
/// in the look.
pub(crate) fn draw(look: &Look, roots: &[trees::Drawn], ids: &mut Ids, ctx: &Context) -> Drawn {
    let mut out = Drawn::default();
    let Some(under) = &look.modal_under else {
        return out;
    };
    out.over = ctx.over(look);
    let roots: Vec<&trees::Drawn> = roots
        .iter()
        .filter(|r| matches!(r.root.kind, RootKind::Popout { .. } | RootKind::Modal))
        .collect();
    let open: BTreeSet<(String, String)> = roots
        .iter()
        .map(|r| (r.plugin.clone(), r.root.surface.clone()))
        .collect();
    ids.blocks.retain(|k, _| {
        open.contains(k) || k.1.starts_with(PICKER_KEY) || k.1.starts_with(PAGE_KEY)
    });
    let style = Style::new(look);
    let drawn = components();
    for r in roots {
        let fresh = !ids
            .blocks
            .contains_key(&(r.plugin.clone(), r.root.surface.clone()));
        let Some(block) = ids.block(&r.plugin, &r.root.surface) else {
            continue;
        };
        let mut b = Builder {
            style: &style,
            ctx,
            drawn: &drawn,
            plugin: &r.plugin,
            surface: &r.root.surface,
            block,
            nodes: Vec::new(),
            autofocus: None,
            in_row: false,
        };
        let root = if matches!(r.root.kind, RootKind::Popout { .. }) {
            b.sheet(&r.root.view)
        } else {
            b.modal(&r.root.view)
        };
        let autofocus = b.autofocus;
        let nodes = b.nodes;
        block.settle();
        if fresh {
            out.focus = autofocus.or(out.focus);
        }
        let close = handler(
            &r.plugin,
            &element(&r.root.surface, r.root.root, &Action::Close),
        );
        out.back = Some(close.clone());
        // A popout is the guest's own sheet. The platform draws the guest's
        // sheets over the rest of its screen, so while one is open, such as
        // the profile a menu was opened from, a modal goes in its stack. One
        // over a screen the guest presents goes in that screen.
        let layer = matches!(r.root.kind, RootKind::Modal)
            .then(|| out.over.layer())
            .flatten();
        if layer.is_some() {
            out.closes.push(close);
        }
        let under = layer.unwrap_or_else(|| under.clone());
        out.mounts.push(Mount {
            under,
            after: None,
            before: None,
            root,
            nodes,
        });
    }
    out
}

/// What starts the key of a picker tab's block in [`Ids`].
const PICKER_KEY: &str = "\u{1f}picker:";

/// The body of a plugin's tab in the client's emoji picker, from its tree:
/// the root's children in a column with `cells`. Its root's id and its
/// nodes, `None` when every block of ids is taken.
pub(crate) fn picker_body(
    look: &Look,
    root: &trees::Drawn,
    ids: &mut Ids,
    cells: Vec<Cell>,
    ctx: &Context,
) -> Option<(NodeId, Vec<MountNode>)> {
    let key = format!("{PICKER_KEY}{}", root.root.surface);
    ids.blocks
        .retain(|k, _| !k.1.starts_with(PICKER_KEY) || (k.0 == root.plugin && k.1 == key));
    let style = Style::new(look);
    let drawn = components();
    let block = ids.block(&root.plugin, &key)?;
    let mut b = Builder {
        style: &style,
        ctx,
        drawn: &drawn,
        plugin: &root.plugin,
        surface: &root.root.surface,
        block,
        nodes: Vec::new(),
        autofocus: None,
        in_row: false,
    };
    let children = b.children(&root.root.view);
    let id = b.block.id(root.root.view.node, 0);
    let mut nodes = b.nodes;
    nodes.push(MountNode {
        id,
        kind: ElementKind::VIEW,
        cells,
        children,
        on_press: None,
    });
    block.settle();
    Some((id, nodes))
}

/// What starts the key of a block of a plugin's page in [`Ids`].
const PAGE_KEY: &str = "\u{1f}page:";

/// The accessibility id of the node of rekindle's page that a plugin's
/// trees go under.
pub(crate) const PAGE_TREES: &str = "rekindle.page.trees";

/// Where a root goes on its plugin's page, by kind: the generated settings,
/// then what the plugin adds under them, then its pages.
fn page_order(kind: &RootKind) -> Option<u8> {
    match kind {
        RootKind::Settings => Some(0),
        RootKind::SettingsExtra => Some(1),
        RootKind::Page => Some(2),
        _ => None,
    }
}

/// The trees `plugin` shows on its page in rekindle's settings, as a mount
/// under the page's [`PAGE_TREES`] node: its generated settings, what it
/// adds under them, then its pages, each under its title. `None` when it
/// shows none, or every block of ids is taken.
pub(crate) fn page_trees(
    look: &Look,
    roots: &[trees::Drawn],
    plugin: &str,
    ids: &mut Ids,
    ctx: &Context,
) -> Option<Mount> {
    let mut mine: Vec<&trees::Drawn> = roots
        .iter()
        .filter(|r| r.plugin == plugin && page_order(&r.root.kind).is_some())
        .collect();
    mine.sort_by_key(|r| page_order(&r.root.kind));
    let keys: BTreeSet<String> = mine
        .iter()
        .map(|r| format!("{PAGE_KEY}{}", r.root.surface))
        .chain(std::iter::once(PAGE_KEY.to_string()))
        .collect();
    ids.blocks
        .retain(|k, _| !k.1.starts_with(PAGE_KEY) || (k.0 == plugin && keys.contains(&k.1)));
    if mine.is_empty() {
        return None;
    }
    let style = Style::new(look);
    let drawn = components();
    let mut nodes = Vec::new();
    let mut sections = Vec::new();
    for r in mine {
        let key = format!("{PAGE_KEY}{}", r.root.surface);
        let block = ids.block(&r.plugin, &key)?;
        let mut b = Builder {
            style: &style,
            ctx,
            drawn: &drawn,
            plugin: &r.plugin,
            surface: &r.root.surface,
            block,
            nodes: Vec::new(),
            autofocus: None,
            in_row: false,
        };
        let v = &r.root.view;
        let mut children = Vec::new();
        if matches!(r.root.kind, RootKind::Page) {
            let rule = with(style.rule.clone(), [c("height", f(1.0))]);
            let rule_id = b.block.id(v.node, 1);
            children.push(b.node(rule_id, ElementKind::VIEW, rule, Vec::new(), None));
            if let Some(title) = text_of(v, "title").filter(|t| !t.is_empty()) {
                let cells = with(style.heading.clone(), [c("role", s("header"))]);
                children.push(b.text((v.node, 2), &cells, &title));
            }
        }
        children.extend(b.children(v));
        let id = b.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("column")),
            c("align", s("stretch")),
            c("gap", f(12.0)),
            Cell::new(
                a11y::ID,
                s(&format!("rekindle.{}.tree.{}", r.plugin, r.root.surface)),
            ),
        ];
        b.node(id, ElementKind::VIEW, cells, children, None);
        nodes.append(&mut b.nodes);
        block.settle();
        sections.push(id);
    }
    let root = ids.block(plugin, PAGE_KEY)?.id(0, 0);
    nodes.push(MountNode {
        id: root,
        kind: ElementKind::VIEW,
        cells: vec![
            c("direction", s("column")),
            c("align", s("stretch")),
            c("gap", f(16.0)),
        ],
        children: sections,
        on_press: None,
    });
    Some(Mount {
        under: rekindle_wire_inject::Selector::Cell {
            prop: a11y::ID,
            value: s(PAGE_TREES),
        },
        after: None,
        before: None,
        root,
        nodes,
    })
}

/// Forget the picker tab's ids, when no tab of a plugin's tree is shown.
pub(crate) fn picker_closed(ids: &mut Ids) {
    ids.blocks.retain(|k, _| !k.1.starts_with(PICKER_KEY));
}

fn handler(plugin: &str, element: &str) -> Handler {
    Handler::Plugin {
        plugin: plugin.into(),
        surface: SURFACE.into(),
        element: element.into(),
    }
}

fn prop(name: &str) -> PropId {
    PropId::from_name(name).unwrap_or_else(|| panic!("the PropId table has `{name}`"))
}

fn c(name: &str, value: Value) -> Cell {
    Cell::new(prop(name), value)
}

fn s(v: &str) -> Value {
    Value::Str(v.into())
}

fn f(v: f64) -> Value {
    Value::F64(v)
}

fn quad(left: f32, top: f32, right: f32, bottom: f32) -> Value {
    Value::Quad([left, top, right, bottom])
}

/// The cells of `cells` that style text, so a look's title keeps its
/// font and colour and drops its place in a row.
fn text_only(cells: &[Cell]) -> Vec<Cell> {
    const TEXT_PROPS: &[&str] = &[
        "color",
        "fontSize",
        "fontWeight",
        "fontFamily",
        "lineHeight",
        "lineHeightExact",
        "includeFontPadding",
        "textTransform",
    ];
    cells
        .iter()
        .filter(|c| c.prop.name().is_some_and(|n| TEXT_PROPS.contains(&n)))
        .cloned()
        .collect()
}

/// `cells` with each of `extra` in place of one of the same prop.
fn with(mut cells: Vec<Cell>, extra: impl IntoIterator<Item = Cell>) -> Vec<Cell> {
    for e in extra {
        cells.retain(|x| x.prop != e.prop);
        cells.push(e);
    }
    cells
}

/// The colours and text cells of the look, read once per draw.
struct Style {
    body: Vec<Cell>,
    muted: Vec<Cell>,
    heading: Vec<Cell>,
    subheading: Vec<Cell>,
    content: Value,
    muted_colour: Value,
    brand: Value,
    danger: Value,
    white: Value,
    fill: Value,
    surface: Value,
    rule: Vec<Cell>,
    rule_colour: Value,
    /// What a pressable node adds: the row's pressed fill.
    pressed: Vec<Cell>,
    scrim: Vec<Cell>,
    card: Vec<Cell>,
    sheet: Vec<Cell>,
    input: Vec<Cell>,
    track: [Vec<Cell>; 3],
    thumb: [Vec<Cell>; 3],
}

impl Style {
    fn new(look: &Look) -> Style {
        let colour = |cells: &[Cell], name: &str, fallback: u32| {
            Value::color(Look::colour(cells, name).unwrap_or(fallback))
        };
        let content = colour(&look.title, "color", 0xff28_282d);
        let muted_colour = colour(&look.subtitle, "color", 0xff59_5a63);
        let danger = Value::color(
            look.toast_bar
                .get("error")
                .and_then(|c| Look::colour(c, "background"))
                .unwrap_or(0xfff2_3f43),
        );
        let input = if look.input.is_empty() {
            with(
                text_only(&look.title),
                [c("placeholderColor", muted_colour.clone())],
            )
        } else {
            look.input.clone()
        };
        let rule_colour = colour(&look.rule, "background", 0x4797_979f);
        let surface = colour(&look.card, "background", 0xffff_ffff);
        let sheet = if look.sheet.is_empty() {
            vec![
                c("background", surface.clone()),
                c("handleColor", rule_colour.clone()),
                c("scrimColor", colour(&look.scrim, "background", 0xcc00_0000)),
                c("radiusTopLeft", f(24.0)),
                c("radiusTopRight", f(24.0)),
                c("fit", Value::Bool(true)),
                c("mana", Value::Bool(true)),
                c("dismissLabel", s("Dismiss")),
            ]
        } else {
            look.sheet.clone()
        };
        Style {
            body: text_only(&look.title),
            muted: text_only(&look.subtitle),
            heading: text_only(&look.page_title),
            subheading: text_only(&look.header),
            content,
            muted_colour,
            brand: colour(&look.track_on, "background", 0xff58_65f2),
            danger,
            white: colour(&look.thumb, "background", 0xffff_ffff),
            fill: colour(&look.row, "background", 0x1497_979f),
            surface,
            rule: look.rule.clone(),
            rule_colour,
            pressed: look
                .row
                .iter()
                .filter(|c| c.prop.name() == Some("activeBackground"))
                .cloned()
                .collect(),
            scrim: look.scrim.clone(),
            card: look.card.clone(),
            sheet,
            input,
            track: [
                look.track.clone(),
                look.track_on.clone(),
                look.track_off.clone(),
            ],
            thumb: [
                look.thumb.clone(),
                look.thumb_on.clone(),
                look.thumb_off.clone(),
            ],
        }
    }
}

fn flag(v: &TreeView, name: &str) -> bool {
    v.prop(name).and_then(PropValue::as_flag).unwrap_or(false)
}

fn text_of(v: &TreeView, name: &str) -> Option<String> {
    v.prop(name)
        .and_then(PropValue::as_text)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn number(v: &TreeView, name: &str) -> Option<f64> {
    v.prop(name).and_then(PropValue::as_number)
}

fn listens(v: &TreeView, kind: &str) -> bool {
    v.listens.iter().any(|l| l == kind)
}

/// A gap's size in points, as desktop spaces them.
fn gap(v: &TreeView) -> f64 {
    match v.prop("gap").and_then(PropValue::as_text) {
        Some("xs") => 4.0,
        Some("sm") => 8.0,
        Some("lg") => 16.0,
        Some("xl") => 24.0,
        _ => 12.0,
    }
}

fn label(v: &TreeView) -> String {
    text_of(v, "label").unwrap_or_else(|| v.text_content())
}

/// The `forceValue` seq of rekindle's tree fields: the plugin's writes
/// counted from here, so none equals the guest's.
const FORCE_SEQ: i64 = 0x5245_4B54_0000_0000;

/// Builds one root's mount.
struct Builder<'a> {
    style: &'a Style,
    ctx: &'a Context,
    drawn: &'a [(String, Vec<String>)],
    plugin: &'a str,
    surface: &'a str,
    block: &'a mut Block,
    nodes: Vec<MountNode>,
    autofocus: Option<NodeId>,
    /// The node being drawn is a child of a row.
    in_row: bool,
}

impl Builder<'_> {
    fn variant<'v>(&'v self, v: &TreeView) -> &'v str {
        drawn_variant(self.drawn, &v.component, v.variant()).unwrap_or("")
    }

    fn node(
        &mut self,
        id: NodeId,
        kind: ElementKind,
        cells: Vec<Cell>,
        children: Vec<NodeId>,
        on_press: Option<Handler>,
    ) -> NodeId {
        self.nodes.push(MountNode {
            id,
            kind,
            cells,
            children,
            on_press,
        });
        id
    }

    fn handler(&self, node: TreeNode, action: &Action) -> Handler {
        handler(self.plugin, &element(self.surface, node, action))
    }

    fn text(&mut self, key: (TreeNode, u32), cells: &[Cell], text: &str) -> NodeId {
        let id = self.block.id(key.0, key.1);
        let mut all = vec![Cell::new(TEXT, s(text))];
        all.extend(cells.iter().cloned());
        self.node(id, ElementKind::TEXT, all, Vec::new(), None)
    }

    fn image(&mut self, key: (TreeNode, u32), uri: &str, size: f64, tint: Value) -> NodeId {
        let id = self.block.id(key.0, key.1);
        let cells = vec![
            c("uri", s(uri)),
            c("width", f(size)),
            c("height", f(size)),
            c("tint", tint),
            c("scale", s("fit")),
        ];
        self.node(id, ElementKind::IMAGE, cells, Vec::new(), None)
    }

    /// A root's title, and the button that dismisses it.
    fn title_bar(&mut self, node: TreeNode, title: &str, close: Handler) -> NodeId {
        let st = self.style;
        let cells = with(
            st.heading.clone(),
            [c("flex", f(1.0)), c("role", s("header"))],
        );
        let title_text = self.text((node, 2), &cells, title);
        let uri = icon_uri("cross").expect("the cross icon");
        let cross = self.image((node, 3), &uri, 20.0, st.muted_colour.clone());
        let close_id = self.block.id(node, 4);
        let close_cells = vec![
            c("width", f(32.0)),
            c("height", f(32.0)),
            c("radius", f(8.0)),
            c("align", s("center")),
            c("justify", s("center")),
            Cell::new(a11y::ROLE, s(Role::Button.name())),
            Cell::new(a11y::LABEL, s("Close")),
        ];
        let close_button = self.node(
            close_id,
            ElementKind::VIEW,
            close_cells,
            vec![cross],
            Some(close),
        );
        let bar_id = self.block.id(node, 5);
        let cells = vec![
            c("direction", s("row")),
            c("align", s("center")),
            c("gap", f(8.0)),
        ];
        self.node(
            bar_id,
            ElementKind::VIEW,
            cells,
            vec![title_text, close_button],
            None,
        )
    }

    /// The root's title bar and its children, in a column.
    fn content(&mut self, v: &TreeView) -> (String, Vec<NodeId>) {
        let close = self.handler(v.node, &Action::Close);
        let title = text_of(v, "title").unwrap_or_default();
        let bar = self.title_bar(v.node, &title, close);
        let body = self.children(v);
        let body_id = self.block.id(v.node, 6);
        let body = self.node(
            body_id,
            ElementKind::VIEW,
            vec![
                c("direction", s("column")),
                c("align", s("stretch")),
                c("gap", f(8.0)),
            ],
            body,
            None,
        );
        (title, vec![bar, body])
    }

    /// A popout: the guest's own `sheet`, which the platform slides up from
    /// the bottom of the screen and above the keyboard, and which the user
    /// drags down to dismiss. Its content scrolls when it is taller than
    /// the room the sheet has.
    fn sheet(&mut self, v: &TreeView) -> NodeId {
        let (title, children) = self.content(v);
        let column_id = self.block.id(v.node, 7);
        let column = self.node(
            column_id,
            ElementKind::VIEW,
            vec![
                c("direction", s("column")),
                c("align", s("stretch")),
                c("gap", f(12.0)),
                c("padding", quad(16., 4., 16., 24.)),
                c("width", s("fill")),
                Cell::new(a11y::LABEL, s(&title)),
            ],
            children,
            None,
        );
        let scroll_id = self.block.id(v.node, 1);
        let scroll = self.node(
            scroll_id,
            ElementKind::SCROLL,
            vec![
                c("width", s("fill")),
                c("keyboardShouldPersistTaps", s("handled")),
                c("keyboardDismiss", s("interactive")),
            ],
            vec![column],
            None,
        );
        let mut cells = self.style.sheet.clone();
        cells.push(Cell::new(
            a11y::ID,
            s(&format!("rekindle.{}.tree.{}", self.plugin, self.surface)),
        ));
        let id = self.block.id(v.node, 0);
        let close = self.handler(v.node, &Action::Close);
        self.node(id, ElementKind::SHEET, cells, vec![scroll], Some(close))
    }

    /// A modal: a card in the middle of the screen over a scrim whose press
    /// dismisses it. The scrim leaves the status bar and the keyboard free,
    /// so the card centres in the room between them.
    fn modal(&mut self, v: &TreeView) -> NodeId {
        let scrim_id = self.block.id(v.node, 0);
        let close = self.handler(v.node, &Action::Close);
        let [l, t, r, b] = Look::edges(&self.style.scrim, "padding").unwrap_or_default();
        let mut scrim = with(
            self.style.scrim.clone(),
            [c(
                "padding",
                quad(l, t.max(self.ctx.top + 8.0), r, b + self.ctx.keyboard),
            )],
        );
        scrim.push(Cell::new(
            a11y::ID,
            s(&format!("rekindle.{}.tree.{}", self.plugin, self.surface)),
        ));
        let (title, mut children) = self.content(v);
        // The body scrolls, and the card shrinks to the room the scrim
        // leaves it, so a tall modal stays on the screen.
        if let Some(body) = children.pop() {
            let scroll_id = self.block.id(v.node, 1);
            let cells = vec![
                c("shrink", f(1.0)),
                c("width", s("fill")),
                c("keyboardShouldPersistTaps", s("handled")),
            ];
            children.push(self.node(scroll_id, ElementKind::SCROLL, cells, vec![body], None));
        }
        let mut card = with(self.style.card.clone(), [c("shrink", f(1.0))]);
        card.push(Cell::new(a11y::LABEL, s(&title)));
        let card_id = self.block.id(v.node, 7);
        let card = self.node(
            card_id,
            ElementKind::VIEW,
            card,
            children,
            Some(self.handler(v.node, &Action::Nothing)),
        );
        self.node(scrim_id, ElementKind::VIEW, scrim, vec![card], Some(close))
    }

    fn children(&mut self, v: &TreeView) -> Vec<NodeId> {
        let outer = std::mem::replace(&mut self.in_row, v.component == "row");
        let out = v.children.iter().filter_map(|c| self.draw(c)).collect();
        self.in_row = outer;
        out
    }

    /// `v` as the guest's elements, or `None` for a component the phones
    /// don't draw.
    fn draw(&mut self, v: &TreeView) -> Option<NodeId> {
        if v.component == "#text" {
            let cells = self.style.body.clone();
            return Some(self.text((v.node, 0), &cells, &v.text));
        }
        if !self.drawn.iter().any(|(c, _)| *c == v.component) {
            return None;
        }
        Some(match v.component.as_str() {
            "text" => self.text_node(v),
            "button" => self.button(v),
            "input" => self.input(v),
            "switch" => self.switch(v),
            "select" => self.select(v),
            "tabs" => self.tabs(v),
            "slider" => self.slider(v),
            "color-picker" => self.color_picker(v),
            "table" => self.table(v),
            "string-list" => self.string_list(v),
            "avatar" => self.avatar(v),
            "image" => self.plugin_image(v)?,
            "row" | "column" => self.flex(v),
            "scroll" => self.scroll(v),
            "separator" => {
                let id = self.block.id(v.node, 0);
                let rule = self.style.rule.clone();
                self.node(id, ElementKind::VIEW, rule, Vec::new(), None)
            }
            "icon" => {
                let uri = icon_uri(&text_of(v, "name")?)?;
                let tint = match v.prop("color") {
                    Some(PropValue::Color(c)) => rgba(*c),
                    _ => self.style.muted_colour.clone(),
                };
                self.image((v.node, 0), &uri, number(v, "size").unwrap_or(20.0), tint)
            }
            "badge" => self.badge(v),
            "field" => self.key_value(v),
            _ => return None,
        })
    }

    /// A select as a row of chips, the selected one filled.
    fn select(&mut self, v: &TreeView) -> NodeId {
        let options = v
            .prop("options")
            .and_then(PropValue::as_texts)
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        let selected = number(v, "selected").map(|n| n as usize);
        let chips: Vec<(String, bool, TreeValue)> = options
            .into_iter()
            .enumerate()
            .map(|(i, o)| (o, selected == Some(i), TreeValue::Index(i as u32)))
            .collect();
        self.chips(v, &chips)
    }

    /// Tabs, underlined or as chips by their variant.
    fn tabs(&mut self, v: &TreeView) -> NodeId {
        let value = text_of(v, "value");
        let tabs: Vec<(String, bool, TreeValue)> = v
            .children
            .iter()
            .filter(|t| t.component == "tab")
            .map(|t| {
                let tv = text_of(t, "value").unwrap_or_else(|| t.text_content());
                let on = value.as_deref() == Some(tv.as_str());
                (t.text_content(), on, TreeValue::Text(tv))
            })
            .collect();
        if self.variant(v) == "underline" {
            self.underline_tabs(v, &tabs)
        } else {
            self.chips(v, &tabs)
        }
    }

    fn badge(&mut self, v: &TreeView) -> NodeId {
        let fill = if self.variant(v) == "new" {
            self.style.brand.clone()
        } else {
            self.style.danger.clone()
        };
        let cells = vec![
            c("fontSize", f(12.0)),
            c("fontWeight", Value::I32(700)),
            c("color", self.style.white.clone()),
        ];
        let text = self.text((v.node, 1), &cells, &v.text_content());
        let id = self.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("row")),
            c("minWidth", f(16.0)),
            c("height", f(16.0)),
            c("radius", f(8.0)),
            c("padding", quad(5., 0., 5., 0.)),
            c("align", s("center")),
            c("justify", s("center")),
            c("background", fill),
        ];
        self.node(id, ElementKind::VIEW, cells, vec![text], None)
    }

    /// A `field`: its label and its value in a row.
    fn key_value(&mut self, v: &TreeView) -> NodeId {
        let muted = self.style.muted.clone();
        let body = self.style.body.clone();
        let key = self.text(
            (v.node, 1),
            &muted,
            &text_of(v, "label").unwrap_or_default(),
        );
        let value = self.text((v.node, 2), &body, &text_of(v, "value").unwrap_or_default());
        let id = self.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("row")),
            c("justify", s("between")),
            c("align", s("center")),
            c("gap", f(8.0)),
        ];
        self.node(id, ElementKind::VIEW, cells, vec![key, value], None)
    }

    fn text_node(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let mut cells = match self.variant(v) {
            "muted" => st.muted.clone(),
            "heading" => st.heading.clone(),
            "subheading" => st.subheading.clone(),
            "danger" => with(st.body.clone(), [c("color", st.danger.clone())]),
            "code" => with(
                st.muted.clone(),
                [
                    c("fontFamily", s("monospace")),
                    c("background", st.fill.clone()),
                    c("radius", f(4.0)),
                    c("padding", quad(4., 2., 4., 2.)),
                ],
            ),
            _ => st.body.clone(),
        };
        if let Some(n) = number(v, "lines") {
            cells.push(c("maxLines", f(n.max(1.0))));
        }
        if !v.children.iter().any(|c| c.component == "span") {
            return self.text((v.node, 0), &cells, &v.text_content());
        }
        // Spans as texts of their own in a row that wraps, so each one with
        // a press takes it.
        let mut parts = Vec::new();
        for (i, child) in (1u32..).zip(&v.children) {
            if child.component != "span" {
                parts.push(self.text((v.node, i), &cells, &child.text_content()));
                continue;
            }
            let mut own = cells.clone();
            if flag(child, "bold") {
                own = with(own, [c("fontWeight", Value::I32(700))]);
            }
            if flag(child, "code") {
                own = with(own, [c("fontFamily", s("monospace"))]);
            }
            if flag(child, "italic") {
                own = with(own, [c("italic", Value::Bool(true))]);
            }
            let pressable = listens(child, "press");
            let colour = match (text_of(child, "token").as_deref(), child.prop("color")) {
                (Some("text-muted"), _) => Some(st.muted_colour.clone()),
                (Some("text-feedback-critical"), _) => Some(st.danger.clone()),
                (Some("text-link" | "text-brand"), _) => Some(st.brand.clone()),
                (_, Some(PropValue::Color(c))) => Some(rgba(*c)),
                _ if pressable => Some(st.brand.clone()),
                _ => None,
            };
            if let Some(colour) = colour {
                own = with(own, [c("color", colour)]);
            }
            let id = self.text((child.node, 0), &own, &child.text_content());
            if pressable {
                let h = self.handler(child.node, &Action::Press);
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
                    n.on_press = Some(h);
                    n.cells.push(Cell::new(a11y::ROLE, s(Role::Link.name())));
                }
            }
            parts.push(id);
        }
        let id = self.block.id(v.node, 0);
        let cells = vec![c("direction", s("row")), c("align", s("end"))];
        self.node(id, ElementKind::FLOW, cells, parts, None)
    }

    fn button(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let variant = self.variant(v).to_string();
        let disabled = flag(v, "disabled");
        let active = flag(v, "active");
        let label = label(v);
        let presses = listens(v, "press") && !disabled;
        let id = self.block.id(v.node, 0);
        let mut cells = vec![
            c("direction", s("row")),
            c("align", s("center")),
            c("justify", s("center")),
            Cell::new(a11y::ROLE, s(Role::Button.name())),
            Cell::new(a11y::LABEL, s(&label)),
        ];
        cells.extend(rekindle_wire_inject::tooltip::hint(text_of(v, "tooltip")));
        if disabled {
            cells.push(c("opacity", f(0.5)));
        }
        if presses {
            cells.extend(st.pressed.iter().cloned());
        }
        let on_press = presses.then(|| self.handler(v.node, &Action::Press));
        if variant == "icon" {
            cells.extend([
                c("width", f(32.0)),
                c("height", f(32.0)),
                c("radius", f(8.0)),
            ]);
            let tint = if active {
                st.brand.clone()
            } else {
                st.muted_colour.clone()
            };
            let glyph = if let Some(uri) = text_of(v, "icon").and_then(|i| icon_uri(&i)) {
                self.image((v.node, 1), &uri, 20.0, tint)
            } else {
                let cells = with(st.body.clone(), [c("color", tint)]);
                let first: String = label.chars().take(1).collect();
                self.text((v.node, 1), &cells, &first)
            };
            return self.node(id, ElementKind::VIEW, cells, vec![glyph], on_press);
        }
        let (fill, ink) = match (variant.as_str(), active) {
            ("primary", _) | (_, true) => (Some(st.brand.clone()), st.white.clone()),
            ("danger", _) => (Some(st.danger.clone()), st.white.clone()),
            ("ghost", _) => (None, st.content.clone()),
            _ => (Some(st.fill.clone()), st.content.clone()),
        };
        let (radius, min_height, padding) = match variant.as_str() {
            "ghost" => (8.0, 36.0, quad(8., 6., 8., 6.)),
            // Rounded at the ends, as the client's chips are.
            "pill" => (16.0, 32.0, quad(14., 6., 14., 6.)),
            _ => (8.0, 36.0, quad(12., 8., 12., 8.)),
        };
        cells.extend([
            c("radius", f(radius)),
            c("gap", f(6.0)),
            c("minHeight", f(min_height)),
            c("padding", padding),
        ]);
        if let Some(fill) = fill {
            cells.push(c("background", fill));
        }
        let mut children = Vec::new();
        if let Some(uri) = text_of(v, "icon").and_then(|i| icon_uri(&i)) {
            children.push(self.image((v.node, 1), &uri, 18.0, ink.clone()));
        }
        let text = with(st.body.clone(), [c("color", ink), c("maxLines", f(1.0))]);
        children.push(self.text((v.node, 2), &text, &label));
        self.node(id, ElementKind::VIEW, cells, children, on_press)
    }

    fn input(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let multiline = self.variant(v) == "multiline";
        let mut cells = with(st.input.clone(), [c("flex", f(1.0))]);
        if multiline {
            cells.extend([c("multiline", Value::Bool(true)), c("minHeight", f(72.0))]);
        }
        if let Some(n) = number(v, "max-length") {
            cells.push(c("maxLength", Value::I32(n.max(0.0) as i32)));
        }
        let value = text_of(v, "value").unwrap_or_default();
        cells.push(c("value", s(&value)));
        if v.writes > 0 {
            let force =
                rekindle_wire::text::ForceValue::new(FORCE_SEQ + i64::from(v.writes), &*value);
            cells.push(Cell::new(
                rekindle_wire_inject::FORCE_VALUE,
                force.to_value(),
            ));
        }
        if let Some(p) = text_of(v, "placeholder") {
            cells.push(c("placeholder", s(&p)));
        }
        cells.push(Cell::new(
            a11y::ID,
            s(&format!("rekindle.{}.tree.n{}", self.plugin, v.node)),
        ));
        if let Some(l) = text_of(v, "label").or_else(|| text_of(v, "placeholder")) {
            cells.push(Cell::new(a11y::LABEL, s(&l)));
        }
        let field_id = self.block.id(v.node, 1);
        let on = (listens(v, "input") || listens(v, "submit"))
            .then(|| self.handler(v.node, &Action::Field));
        let field = self.node(field_id, ElementKind::INPUT, cells, Vec::new(), on);
        if flag(v, "autofocus") && self.autofocus.is_none() {
            self.autofocus = Some(field_id);
        }
        let mut children = Vec::new();
        if self.variant(v) == "search" {
            let uri = icon_uri("search").expect("the search icon");
            children.push(self.image((v.node, 2), &uri, 16.0, st.muted_colour.clone()));
        }
        children.push(field);
        let box_id = self.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("row")),
            c("align", s(if multiline { "start" } else { "center" })),
            c("gap", f(8.0)),
            c("padding", quad(12., 8., 12., 8.)),
            c("minHeight", f(40.0)),
            c("radius", f(8.0)),
            c("background", st.fill.clone()),
        ];
        // Beside other nodes in a row, the field takes the room they leave.
        let cells = if self.in_row {
            with(cells, [c("flex", f(1.0))])
        } else {
            cells
        };
        let boxed = self.node(box_id, ElementKind::VIEW, cells, children, None);
        let Some(label) = text_of(v, "label") else {
            return boxed;
        };
        let muted = st.muted.clone();
        let text = self.text((v.node, 3), &muted, &label);
        let id = self.block.id(v.node, 4);
        let cells = vec![
            c("direction", s("column")),
            c("align", s("stretch")),
            c("gap", f(4.0)),
        ];
        self.node(id, ElementKind::VIEW, cells, vec![text, boxed], None)
    }

    fn switch(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let on = flag(v, "on");
        let state = |cells: &[Vec<Cell>; 3]| {
            let mut c = cells[0].clone();
            c.extend(if on { &cells[1] } else { &cells[2] }.iter().cloned());
            c
        };
        let body = st.body.clone();
        let muted = st.muted.clone();
        let mut lines =
            vec![self.text((v.node, 1), &body, &text_of(v, "label").unwrap_or_default())];
        if let Some(d) = text_of(v, "description") {
            lines.push(self.text((v.node, 2), &muted, &d));
        }
        let column_id = self.block.id(v.node, 3);
        let column = self.node(
            column_id,
            ElementKind::VIEW,
            vec![c("direction", s("column")), c("flex", f(1.0))],
            lines,
            None,
        );
        let thumb_id = self.block.id(v.node, 4);
        let thumb = self.node(
            thumb_id,
            ElementKind::VIEW,
            state(&st.thumb),
            Vec::new(),
            None,
        );
        let track_id = self.block.id(v.node, 5);
        let track = self.node(
            track_id,
            ElementKind::VIEW,
            state(&st.track),
            vec![thumb],
            None,
        );
        let id = self.block.id(v.node, 0);
        let mut cells = vec![
            c("direction", s("row")),
            c("align", s("center")),
            c("gap", f(12.0)),
            Cell::new(a11y::ROLE, s(Role::Switch.name())),
            Cell::new(a11y::LABEL, s(&text_of(v, "label").unwrap_or_default())),
            Cell::new(a11y::CHECKED, Value::Bool(on)),
        ];
        cells.extend(st.pressed.iter().cloned());
        let h = listens(v, "change")
            .then(|| self.handler(v.node, &Action::Change(TreeValue::Flag(!on))));
        self.node(id, ElementKind::VIEW, cells, vec![column, track], h)
    }

    /// A row of chips that scrolls sideways, each reporting `change` with
    /// its value, the selected one filled.
    fn chips(&mut self, v: &TreeView, chips: &[(String, bool, TreeValue)]) -> NodeId {
        let st = self.style;
        let changes = listens(v, "change");
        let mut list = Vec::new();
        for (i, (text, on, value)) in (0u32..).zip(chips) {
            let ink = if *on {
                st.white.clone()
            } else {
                st.content.clone()
            };
            let cells = with(st.body.clone(), [c("color", ink), c("maxLines", f(1.0))]);
            let t = self.text((v.node, 0x1000 + 2 * i), &cells, text);
            let id = self.block.id(v.node, 0x1001 + 2 * i);
            let mut cells = vec![
                c("direction", s("row")),
                c("align", s("center")),
                c("justify", s("center")),
                c("padding", quad(12., 6., 12., 6.)),
                c("radius", f(16.0)),
                c(
                    "background",
                    if *on {
                        st.brand.clone()
                    } else {
                        st.fill.clone()
                    },
                ),
                Cell::new(a11y::ROLE, s(Role::Tab.name())),
                Cell::new(a11y::LABEL, s(text)),
                Cell::new(prop("accessibilitySelected"), Value::Bool(*on)),
            ];
            cells.extend(st.pressed.iter().cloned());
            let h = changes.then(|| self.handler(v.node, &Action::Change(value.clone())));
            list.push(self.node(id, ElementKind::VIEW, cells, vec![t], h));
        }
        let mut row = vec![
            c("direction", s("row")),
            c("gap", f(6.0)),
            c("align", s("center")),
        ];
        let mut outer = Vec::new();
        if let Some(l) = text_of(v, "label") {
            let muted = st.muted.clone();
            outer.push(self.text((v.node, 2), &muted, &l));
            row.push(c("flex", f(1.0)));
        }
        let row_id = self.block.id(v.node, 1);
        let row = self.node(row_id, ElementKind::VIEW, row, list, None);
        let id = self.block.id(v.node, 0);
        // Beside other nodes in a row, the chips take the room they leave
        // and scroll within it.
        let share = |cells: Vec<Cell>, in_row: bool| {
            if in_row {
                with(cells, [c("flex", f(1.0)), c("minWidth", f(0.0))])
            } else {
                cells
            }
        };
        let bare = outer.is_empty();
        let scroll = self.node(
            id,
            ElementKind::HSCROLL,
            share(vec![c("width", s("fill"))], self.in_row && bare),
            vec![row],
            None,
        );
        if bare {
            return scroll;
        }
        outer.push(scroll);
        let id = self.block.id(v.node, 3);
        let cells = vec![c("direction", s("column")), c("gap", f(4.0))];
        self.node(
            id,
            ElementKind::VIEW,
            share(cells, self.in_row),
            outer,
            None,
        )
    }

    /// Tabs as the client's underlined ones: each label over a bar, the
    /// selected one's in the brand colour, in a row that scrolls sideways.
    fn underline_tabs(&mut self, v: &TreeView, tabs: &[(String, bool, TreeValue)]) -> NodeId {
        let st = self.style;
        let changes = listens(v, "change");
        let mut list = Vec::new();
        for (i, (text, on, value)) in (0u32..).zip(tabs) {
            let mut cells = if *on {
                with(st.body.clone(), [c("fontWeight", Value::I32(600))])
            } else {
                st.muted.clone()
            };
            cells.push(c("maxLines", f(1.0)));
            let label = self.text((v.node, 0x1000 + 3 * i), &cells, text);
            let bar_id = self.block.id(v.node, 0x1001 + 3 * i);
            let mut bar = vec![
                c("height", f(2.0)),
                c("radius", f(1.0)),
                c("width", s("fill")),
            ];
            if *on {
                bar.push(c("background", st.brand.clone()));
            }
            let bar = self.node(bar_id, ElementKind::VIEW, bar, Vec::new(), None);
            let id = self.block.id(v.node, 0x1002 + 3 * i);
            let mut cells = vec![
                c("direction", s("column")),
                c("align", s("center")),
                c("gap", f(6.0)),
                c("padding", quad(4., 8., 4., 0.)),
                Cell::new(a11y::ROLE, s(Role::Tab.name())),
                Cell::new(a11y::LABEL, s(text)),
                Cell::new(prop("accessibilitySelected"), Value::Bool(*on)),
            ];
            cells.extend(st.pressed.iter().cloned());
            let h = changes.then(|| self.handler(v.node, &Action::Change(value.clone())));
            list.push(self.node(id, ElementKind::VIEW, cells, vec![label, bar], h));
        }
        let row_id = self.block.id(v.node, 1);
        let row = vec![
            c("direction", s("row")),
            c("gap", f(16.0)),
            c("align", s("end")),
        ];
        let row = self.node(row_id, ElementKind::VIEW, row, list, None);
        let id = self.block.id(v.node, 0);
        self.node(
            id,
            ElementKind::HSCROLL,
            vec![c("width", s("fill"))],
            vec![row],
            None,
        )
    }

    /// The guest's own `slider`, in the brand colour, reporting each value
    /// it moves to, with its label above and its markers spread under it.
    fn slider(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let min = number(v, "min").unwrap_or(0.0);
        let max = number(v, "max").unwrap_or(100.0).max(min);
        let step = number(v, "step").unwrap_or(0.0).max(0.0);
        let value = number(v, "value").unwrap_or(min).clamp(min, max);
        let label = text_of(v, "label");
        let mut cells = vec![
            c("value", f(value)),
            c("min", f(min)),
            c("max", f(max)),
            c("minTrackTint", st.brand.clone()),
            c("maxTrackTint", st.fill.clone()),
            c("thumbTint", st.white.clone()),
            c("width", s("fill")),
            Cell::new(a11y::ROLE, s(Role::Adjustable.name())),
        ];
        if step > 0.0 {
            cells.push(c("steps", f(((max - min) / step).round())));
        }
        if let Some(l) = &label {
            cells.push(Cell::new(a11y::LABEL, s(l)));
        }
        let h = listens(v, "change").then(|| self.handler(v.node, &Action::Slide { min, step }));
        let slider_id = self.block.id(v.node, 1);
        let slider = self.node(slider_id, ElementKind::SLIDER, cells, Vec::new(), h);
        let mut parts = Vec::new();
        if let Some(l) = label {
            let body = st.body.clone();
            let shown = format!("{l}: {}", trim_number(value));
            parts.push(self.text((v.node, 2), &body, &shown));
        }
        parts.push(slider);
        let markers = v
            .prop("markers")
            .and_then(PropValue::as_texts)
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        if !markers.is_empty() {
            let muted = st.muted.clone();
            let texts: Vec<NodeId> = (0x100u32..)
                .zip(&markers)
                .map(|(i, m)| self.text((v.node, i), &muted, m))
                .collect();
            let row_id = self.block.id(v.node, 3);
            let cells = vec![c("direction", s("row")), c("justify", s("between"))];
            parts.push(self.node(row_id, ElementKind::VIEW, cells, texts, None));
        }
        let id = self.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("column")),
            c("align", s("stretch")),
            c("gap", f(4.0)),
        ];
        self.node(id, ElementKind::VIEW, cells, parts, None)
    }

    /// A colour picker: its label and the colour beside it, then a row of
    /// swatches to pick from, the client's own accents first. A press on a
    /// swatch reports its colour.
    fn color_picker(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let value = match v.prop("value") {
            Some(PropValue::Color(c)) => Some(*c),
            _ => None,
        };
        let mut head = Vec::new();
        let body = with(st.body.clone(), [c("flex", f(1.0))]);
        head.push(self.text((v.node, 1), &body, &text_of(v, "label").unwrap_or_default()));
        let current_id = self.block.id(v.node, 2);
        let mut cells = vec![
            c("width", f(28.0)),
            c("height", f(28.0)),
            c("radius", f(14.0)),
            c("borderWidth", f(1.0)),
            c("borderColor", st.rule_colour.clone()),
        ];
        if let Some(c0) = value {
            cells.push(c("background", rgba(c0)));
        }
        head.push(self.node(current_id, ElementKind::VIEW, cells, Vec::new(), None));
        let head_id = self.block.id(v.node, 3);
        let head = self.node(
            head_id,
            ElementKind::VIEW,
            vec![
                c("direction", s("row")),
                c("align", s("center")),
                c("gap", f(8.0)),
            ],
            head,
            None,
        );
        let changes = listens(v, "change");
        let mut swatches = Vec::new();
        for (i, hex) in (0u32..).zip(SWATCHES) {
            let colour = rekindle_plugin_host::model::Color {
                r: (hex >> 16) as u8,
                g: (hex >> 8) as u8,
                b: *hex as u8,
                a: 0xff,
            };
            let picked = value.is_some_and(|c| (c.r, c.g, c.b) == (colour.r, colour.g, colour.b));
            let id = self.block.id(v.node, 0x100 + i);
            let mut cells = vec![
                c("width", f(32.0)),
                c("height", f(32.0)),
                c("radius", f(16.0)),
                c("background", rgba(colour)),
                Cell::new(a11y::ROLE, s(Role::Button.name())),
                Cell::new(a11y::LABEL, s(&format!("#{hex:06x}"))),
                Cell::new(prop("accessibilitySelected"), Value::Bool(picked)),
            ];
            if picked {
                cells.extend([
                    c("borderWidth", f(3.0)),
                    c("borderColor", st.content.clone()),
                ]);
            }
            let h =
                changes.then(|| self.handler(v.node, &Action::Change(TreeValue::Color(colour))));
            swatches.push(self.node(id, ElementKind::VIEW, cells, Vec::new(), h));
        }
        let flow_id = self.block.id(v.node, 4);
        let flow = self.node(
            flow_id,
            ElementKind::FLOW,
            vec![c("direction", s("row")), c("gap", f(8.0))],
            swatches,
            None,
        );
        let id = self.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("column")),
            c("align", s("stretch")),
            c("gap", f(8.0)),
        ];
        self.node(id, ElementKind::VIEW, cells, vec![head, flow], None)
    }

    /// A text field of rekindle's that isn't a node of the tree: a table's
    /// cell or a list's new item, reporting through `action`.
    fn own_field(
        &mut self,
        key: (TreeNode, u32),
        value: &str,
        placeholder: &str,
        action: &Action,
        force: Option<i64>,
    ) -> NodeId {
        let st = self.style;
        let mut cells = with(st.input.clone(), [c("flex", f(1.0)), c("value", s(value))]);
        if !placeholder.is_empty() {
            cells.push(c("placeholder", s(placeholder)));
            cells.push(Cell::new(a11y::LABEL, s(placeholder)));
        }
        if let Some(seq) = force {
            let force = rekindle_wire::text::ForceValue::new(seq, value);
            cells.push(Cell::new(
                rekindle_wire_inject::FORCE_VALUE,
                force.to_value(),
            ));
        }
        let field_id = self.block.id(key.0, key.1);
        let h = self.handler(key.0, action);
        let field = self.node(field_id, ElementKind::INPUT, cells, Vec::new(), Some(h));
        let box_id = self.block.id(key.0, key.1 + 1);
        let cells = vec![
            c("direction", s("row")),
            c("align", s("center")),
            c("flex", f(1.0)),
            c("padding", quad(10., 6., 10., 6.)),
            c("minHeight", f(36.0)),
            c("radius", f(8.0)),
            c("background", st.fill.clone()),
        ];
        self.node(box_id, ElementKind::VIEW, cells, vec![field], None)
    }

    /// An icon button that reports `value` as the node's change.
    fn change_button(
        &mut self,
        key: (TreeNode, u32),
        icon: &str,
        label: &str,
        value: TreeValue,
    ) -> NodeId {
        let st = self.style;
        let uri = icon_uri(icon).expect("an icon of the table");
        let glyph = self.image((key.0, key.1 + 1), &uri, 18.0, st.muted_colour.clone());
        let id = self.block.id(key.0, key.1);
        let mut cells = vec![
            c("width", f(32.0)),
            c("height", f(32.0)),
            c("radius", f(8.0)),
            c("align", s("center")),
            c("justify", s("center")),
            Cell::new(a11y::ROLE, s(Role::Button.name())),
            Cell::new(a11y::LABEL, s(label)),
        ];
        cells.extend(st.pressed.iter().cloned());
        let h = self.handler(key.0, &Action::Change(value));
        self.node(id, ElementKind::VIEW, cells, vec![glyph], Some(h))
    }

    /// A label above a column of rows: a table's or a list's.
    fn labelled(&mut self, v: &TreeView, rows: Vec<NodeId>) -> NodeId {
        let mut parts = Vec::new();
        if let Some(l) = text_of(v, "label") {
            let muted = self.style.muted.clone();
            parts.push(self.text((v.node, 1), &muted, &l));
        }
        parts.extend(rows);
        let id = self.block.id(v.node, 0);
        let cells = vec![
            c("direction", s("column")),
            c("align", s("stretch")),
            c("gap", f(6.0)),
        ];
        self.node(id, ElementKind::VIEW, cells, parts, None)
    }

    fn row_of(&mut self, key: (TreeNode, u32), children: Vec<NodeId>) -> NodeId {
        let id = self.block.id(key.0, key.1);
        let cells = vec![
            c("direction", s("row")),
            c("align", s("center")),
            c("gap", f(6.0)),
        ];
        self.node(id, ElementKind::VIEW, cells, children, None)
    }

    /// A table: its headings, then a field for each cell, row by row, each
    /// row with a button that removes it, and one that adds a row.
    fn table(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let columns = v
            .prop("columns")
            .and_then(PropValue::as_texts)
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        let rows = v
            .prop("rows")
            .and_then(PropValue::as_texts)
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        let width = columns.len().max(1);
        let changes = listens(v, "change");
        let mut out = Vec::new();
        if !columns.is_empty() {
            let muted = with(st.muted.clone(), [c("flex", f(1.0))]);
            let mut heads: Vec<NodeId> = (0x100u32..)
                .zip(&columns)
                .map(|(i, h)| self.text((v.node, i), &muted, h))
                .collect();
            // Over the remove buttons.
            let pad = self.block.id(v.node, 0x1ff);
            heads.push(self.node(
                pad,
                ElementKind::VIEW,
                vec![c("width", f(32.0))],
                Vec::new(),
                None,
            ));
            out.push(self.row_of((v.node, 2), heads));
        }
        let count = rows.len().div_ceil(width);
        for r in 0..count {
            let mut cells = Vec::new();
            for col in 0..width {
                let i = r * width + col;
                let text = rows.get(i).map_or("", String::as_str);
                let key = (v.node, 0x1000 + 2 * i as u32);
                cells.push(if changes {
                    self.own_field(
                        key,
                        text,
                        columns.get(col).map_or("", String::as_str),
                        &Action::Cell(i as u32),
                        None,
                    )
                } else {
                    let body = with(st.body.clone(), [c("flex", f(1.0))]);
                    self.text(key, &body, text)
                });
            }
            if changes {
                let mut left = rows.clone();
                left.drain(r * width..((r + 1) * width).min(rows.len()));
                cells.push(self.change_button(
                    (v.node, 0x30000 + 2 * r as u32),
                    "trash",
                    "Remove row",
                    TreeValue::Texts(left),
                ));
            }
            out.push(self.row_of((v.node, 0x20000 + r as u32), cells));
        }
        if changes {
            let mut more = rows.clone();
            more.resize(count * width + width, String::new());
            let add = self.change_button((v.node, 3), "check", "Add row", TreeValue::Texts(more));
            let add_text = self.text((v.node, 5), &st.muted.clone(), "Add row");
            out.push(self.row_of((v.node, 6), vec![add, add_text]));
        }
        self.labelled(v, out)
    }

    /// A string list: each item with a button that removes it, then a
    /// field whose submit adds one.
    fn string_list(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let items = v
            .prop("items")
            .and_then(PropValue::as_texts)
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        let changes = listens(v, "change");
        let mut out = Vec::new();
        for (i, item) in (0u32..).zip(&items) {
            let body = with(st.body.clone(), [c("flex", f(1.0))]);
            let mut parts = vec![self.text((v.node, 0x1000 + 4 * i), &body, item)];
            if changes {
                let mut left = items.clone();
                left.remove(i as usize);
                parts.push(self.change_button(
                    (v.node, 0x1001 + 4 * i),
                    "cross",
                    &format!("Remove {item}"),
                    TreeValue::Texts(left),
                ));
            }
            let row = self.row_of((v.node, 0x1003 + 4 * i), parts);
            let id = self.block.id(v.node, 0x8000 + i);
            let cells = vec![
                c("padding", quad(10., 4., 4., 4.)),
                c("radius", f(8.0)),
                c("background", st.fill.clone()),
            ];
            out.push(self.node(id, ElementKind::VIEW, cells, vec![row], None));
        }
        if changes {
            let placeholder = text_of(v, "placeholder").unwrap_or_default();
            // Emptied each time the list grows, so the next item starts
            // from nothing.
            let seq = FORCE_SEQ + 0x1_0000 + items.len() as i64;
            out.push(self.own_field((v.node, 2), "", &placeholder, &Action::Add, Some(seq)));
        }
        self.labelled(v, out)
    }

    /// A user's avatar, round, from the image the guest shows for the
    /// user, else the CDN's default one for the id.
    fn avatar(&mut self, v: &TreeView) -> NodeId {
        let user = text_of(v, "user").unwrap_or_default();
        let size = match self.variant(v) {
            "sm" => 24.0,
            "lg" => 48.0,
            _ => 32.0,
        };
        let uri = self.ctx.avatars.get(&user).cloned().unwrap_or_else(|| {
            let n = user.parse::<u64>().map_or(0, |id| (id >> 22) % 6);
            format!("https://cdn.discordapp.com/embed/avatars/{n}.png")
        });
        let id = self.block.id(v.node, 0);
        let mut cells = vec![
            c("uri", s(&uri)),
            c("width", f(size)),
            c("height", f(size)),
            c("radius", f(size / 2.0)),
            c("scale", s("fit")),
        ];
        let presses = listens(v, "press");
        let role = if presses {
            Role::ImageButton
        } else {
            Role::Image
        };
        cells.push(Cell::new(a11y::ROLE, s(role.name())));
        let h = presses.then(|| self.handler(v.node, &Action::Press));
        self.node(id, ElementKind::IMAGE, cells, Vec::new(), h)
    }

    /// One of the plugin's registered images, from a `data:` URI of its
    /// bytes. `None` for an image the plugin hasn't registered.
    fn plugin_image(&mut self, v: &TreeView) -> Option<NodeId> {
        let uri = data_uri(self.plugin, &text_of(v, "asset")?)?;
        let id = self.block.id(v.node, 0);
        let cells = vec![
            c("uri", s(&uri)),
            c("width", f(number(v, "width").unwrap_or(64.0))),
            c("height", f(number(v, "height").unwrap_or(64.0))),
            c("scale", s("fit")),
        ];
        Some(self.node(id, ElementKind::IMAGE, cells, Vec::new(), None))
    }

    fn flex(&mut self, v: &TreeView) -> NodeId {
        let st = self.style;
        let row = v.component == "row";
        let variant = self.variant(v).to_string();
        let align = v
            .prop("align")
            .and_then(PropValue::as_text)
            .unwrap_or(if row { "center" } else { "stretch" })
            .to_string();
        let mut justify = v
            .prop("justify")
            .and_then(PropValue::as_text)
            .map(str::to_string);
        let mut cells = vec![
            c("direction", s(if row { "row" } else { "column" })),
            c("align", s(&align)),
        ];
        let mut space = gap(v);
        match variant.as_str() {
            "tile" => {
                space = 4.0;
                justify = justify.or_else(|| Some("between".into()));
                cells.extend([
                    c("background", st.fill.clone()),
                    c("radius", f(8.0)),
                    c("padding", quad(8., 4., 4., 4.)),
                ]);
            }
            "card" => cells.extend([
                c("background", st.surface.clone()),
                c("radius", f(12.0)),
                c("padding", quad(12., 12., 12., 12.)),
                c("borderColor", st.rule_colour.clone()),
                c("borderWidth", f(1.0)),
            ]),
            _ => {}
        }
        cells.push(c("gap", f(space)));
        if let Some(j) = justify {
            cells.push(c("justify", s(&j)));
        }
        let presses = listens(v, "press");
        if presses {
            cells.extend(st.pressed.iter().cloned());
            cells.push(Cell::new(a11y::ROLE, s(Role::Button.name())));
        }
        let kind = if flag(v, "wrap") {
            ElementKind::FLOW
        } else {
            ElementKind::VIEW
        };
        let children = self.children(v);
        let id = self.block.id(v.node, 0);
        let h = presses.then(|| self.handler(v.node, &Action::Press));
        self.node(id, kind, cells, children, h)
    }

    /// Its children in a scroll as tall as `max-height` at most, in rows of
    /// `columns`.
    fn scroll(&mut self, v: &TreeView) -> NodeId {
        let columns = number(v, "columns").map_or(1, |n| n.max(1.0) as usize);
        let children = self.children(v);
        let mut content = Vec::new();
        if columns == 1 {
            content = children;
        } else {
            for (r, chunk) in (0u32..).zip(children.chunks(columns)) {
                let mut cells = Vec::new();
                for (i, child) in (0u32..).zip(chunk) {
                    let id = self.block.id(v.node, 0x8000 + r * columns as u32 + i);
                    let cell = vec![
                        c("direction", s("column")),
                        c("align", s("stretch")),
                        c("flex", f(1.0)),
                    ];
                    cells.push(self.node(id, ElementKind::VIEW, cell, vec![*child], None));
                }
                // A short last row keeps the columns' widths.
                for i in chunk.len()..columns {
                    let id = self
                        .block
                        .id(v.node, 0x8000 + r * columns as u32 + i as u32);
                    let cell = vec![
                        c("flex", f(1.0)),
                        Cell::new(a11y::HIDDEN, Value::Bool(true)),
                    ];
                    cells.push(self.node(id, ElementKind::VIEW, cell, Vec::new(), None));
                }
                let id = self.block.id(v.node, 0x1000 + r);
                let row = vec![
                    c("direction", s("row")),
                    c("align", s("stretch")),
                    c("gap", f(4.0)),
                ];
                content.push(self.node(id, ElementKind::VIEW, row, cells, None));
            }
        }
        let inner_id = self.block.id(v.node, 1);
        let inner = self.node(
            inner_id,
            ElementKind::VIEW,
            vec![
                c("direction", s("column")),
                c("align", s("stretch")),
                c("gap", f(4.0)),
            ],
            content,
            None,
        );
        let mut cells = vec![c("width", s("fill"))];
        if let Some(h) = number(v, "max-height") {
            cells.push(c("maxHeight", f(h)));
        }
        let id = self.block.id(v.node, 0);
        self.node(id, ElementKind::SCROLL, cells, vec![inner], None)
    }
}

/// The colours a colour picker offers: the client's accents, then greys.
const SWATCHES: &[u32] = &[
    0x5865f2, 0x57f287, 0xfee75c, 0xeb459e, 0xed4245, 0xf0b232, 0x00a8fc, 0x9b59b6, 0x1abc9c,
    0xf2f3f5, 0x80848e, 0x000000,
];

/// A number as a person writes it: no `.0` on a whole one.
fn trim_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n:.2}").trim_end_matches('0').to_string()
    }
}

/// The `data:` URI of the image `plugin` registered as `asset`, a PNG made
/// once for each image it registers.
pub(crate) fn data_uri(plugin: &str, asset: &str) -> Option<String> {
    type Made = BTreeMap<(String, String), (usize, String)>;
    static MADE: std::sync::Mutex<Made> = std::sync::Mutex::new(BTreeMap::new());
    let image = trees::image(plugin, asset)?;
    let key = (plugin.to_string(), asset.to_string());
    let at = std::sync::Arc::as_ptr(&image.rgba) as usize;
    let mut made = MADE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((was, uri)) = made.get(&key)
        && *was == at
    {
        return Some(uri.clone());
    }
    let png = png(image.width, image.height, &image.rgba)?;
    let uri = format!("data:image/png;base64,{}", base64(&png));
    made.insert(key, (at, uri.clone()));
    Some(uri)
}

/// An RGBA image as a PNG, its pixels in stored (uncompressed) deflate
/// blocks: a plugin's images are small, and the platform decodes it once.
fn png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let row = width as usize * 4;
    if row == 0 || rgba.len() != row * height as usize {
        return None;
    }
    // Each row led by filter type 0.
    let mut raw = Vec::with_capacity(rgba.len() + height as usize);
    for line in rgba.chunks(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = block.len() as u16;
        z.extend(len.to_le_bytes());
        z.extend((!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    for (kind, data) in [(b"IHDR", ihdr), (b"IDAT", z), (b"IEND", Vec::new())] {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }
    Some(out)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for b in bytes {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Standard base64, padded.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A plugin's colour as the wire carries it.
fn rgba(c: rekindle_plugin_host::model::Color) -> Value {
    rekindle_wire_inject::rgba(u32::from_be_bytes([c.r, c.g, c.b, c.a]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekindle_plugin_host::model::{Placement, TreeRoot};

    fn n(
        node: TreeNode,
        component: &str,
        props: &[(&str, PropValue)],
        children: Vec<TreeView>,
    ) -> TreeView {
        TreeView {
            node,
            component: component.into(),
            props: props
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
            text: String::new(),
            listens: Vec::new(),
            writes: 0,
            children,
        }
    }

    fn t(node: TreeNode, text: &str) -> TreeView {
        TreeView {
            text: text.into(),
            ..n(node, "#text", &[], Vec::new())
        }
    }

    fn listening(mut v: TreeView, events: &[&str]) -> TreeView {
        v.listens = events.iter().map(|e| (*e).to_string()).collect();
        v
    }

    fn text(s: &str) -> PropValue {
        PropValue::Text(s.into())
    }

    /// A popout of the kaomoji picker's shape with these faces.
    fn picker(faces: &[&str]) -> trees::Drawn {
        let mut field = listening(
            n(
                2,
                "input",
                &[
                    ("variant", text("search")),
                    ("autofocus", PropValue::Flag(true)),
                ],
                vec![],
            ),
            &["input"],
        );
        field.writes = 1;
        let tabs = listening(
            n(
                3,
                "tabs",
                &[("value", text("Happy"))],
                vec![
                    n(4, "tab", &[("value", text("Happy"))], vec![t(5, "Happy")]),
                    n(6, "tab", &[("value", text("Sad"))], vec![t(7, "Sad")]),
                ],
            ),
            &["change"],
        );
        let tiles = faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let base = 100 + 10 * i as u32;
                n(
                    base,
                    "row",
                    &[("variant", text("tile"))],
                    vec![listening(
                        n(
                            base + 1,
                            "button",
                            &[("variant", text("ghost"))],
                            vec![t(base + 2, face)],
                        ),
                        &["press"],
                    )],
                )
            })
            .collect();
        let grid = n(
            8,
            "scroll",
            &[
                ("max-height", PropValue::Number(240.0)),
                ("columns", PropValue::Number(2.0)),
            ],
            tiles,
        );
        let root = n(
            1,
            "popout",
            &[("title", text("Kaomoji"))],
            vec![field, tabs, grid],
        );
        trees::Drawn {
            plugin: "dev.rekindle.kaomoji".into(),
            root: TreeRoot {
                root: 1,
                kind: RootKind::Popout {
                    slot: "chat-bar".into(),
                    item: "open".into(),
                    placement: Placement::Above,
                },
                surface: "kaomoji".into(),
                view: root,
            },
        }
    }

    fn look() -> Look {
        crate::rows::test_look()
    }

    /// A conformance fixture node as the model holds it, its node ids in
    /// creation order from `next`.
    fn view_of(f: &rekindle_conformance::Node, next: &mut TreeNode) -> TreeView {
        use rekindle_conformance::Prop;
        let node = *next;
        *next += 1;
        let mut props: BTreeMap<String, PropValue> = f
            .props
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    Prop::Flag(b) => PropValue::Flag(*b),
                    Prop::Number(n) => PropValue::Number(*n),
                    Prop::Text(t) => PropValue::Text(t.clone()),
                    Prop::Texts(t) => PropValue::Texts(t.clone()),
                    Prop::Color([r, g, b, a]) => {
                        PropValue::Color(rekindle_plugin_host::model::Color {
                            r: *r,
                            g: *g,
                            b: *b,
                            a: *a,
                        })
                    }
                };
                (k.clone(), v)
            })
            .collect();
        if !f.id.is_empty() {
            props.insert("id".into(), PropValue::Text(f.id.clone()));
        }
        TreeView {
            node,
            component: f.component.clone(),
            props,
            text: f.text.clone(),
            listens: f.listens.clone(),
            writes: 0,
            children: f.children.iter().map(|c| view_of(c, next)).collect(),
        }
    }

    fn value_of(v: &TreeValue) -> rekindle_conformance::Value {
        use rekindle_conformance::Value;
        match v {
            TreeValue::None => Value::None,
            TreeValue::Flag(b) => Value::Flag(*b),
            TreeValue::Number(n) => Value::Number(*n),
            TreeValue::Index(i) => Value::Index(*i),
            TreeValue::Text(t) => Value::Text(t.clone()),
            TreeValue::Color(c) => Value::Color([c.r, c.g, c.b, c.a]),
            TreeValue::Texts(t) => Value::Texts(t.clone()),
        }
    }

    /// The conformance suite's roots of the phones, drawn, with every step
    /// taken on the handlers the draw made, as the test run's `@tree`
    /// presses take them on a phone. Each event goes through the shared
    /// model's queue, and the record passes the suite's check.
    #[test]
    #[expect(clippy::too_many_lines, reason = "one walk over every root and step")]
    fn the_conformance_suites_roots_draw_and_send_their_events() {
        use rekindle_conformance::{self as suite, Act, Kind, Line};
        let mut lines = vec![Line::Components {
            components: drawing(true).components,
        }];
        for r in suite::platform_roots("phones") {
            let plugin = format!("conformance.{}", r.name);
            let mut view = view_of(&r.tree, &mut 1);
            let kind = match r.kind {
                Kind::Popout => RootKind::Popout {
                    slot: "chat-bar.button".into(),
                    item: "cf".into(),
                    placement: Placement::Above,
                },
                Kind::Modal => RootKind::Modal,
                Kind::PickerTab => RootKind::PickerTab { item: "cf".into() },
                Kind::Page => RootKind::Page,
                Kind::SettingsExtra => RootKind::SettingsExtra,
                // A settings field is drawn in the generated settings page,
                // a root of the host's.
                Kind::SettingsField => {
                    view = TreeView {
                        node: rekindle_plugin_host::model::HOST_NODES,
                        component: "column".into(),
                        props: BTreeMap::new(),
                        text: String::new(),
                        listens: Vec::new(),
                        writes: 0,
                        children: vec![view],
                    };
                    RootKind::Settings
                }
                other => panic!("the phones don't draw {other}"),
            };
            let root = TreeRoot {
                root: 1,
                kind,
                surface: r.name.clone(),
                view,
            };
            trees::show(&plugin, &root);
            let drawn = trees::Drawn {
                plugin: plugin.clone(),
                root,
            };
            let mut ids = Ids::default();
            let nodes: Vec<MountNode> = if r.kind == Kind::PickerTab {
                picker_body(&look(), &drawn, &mut ids, Vec::new(), &Context::default())
                    .expect("the picker tab draws")
                    .1
            } else if matches!(
                r.kind,
                Kind::Page | Kind::SettingsExtra | Kind::SettingsField
            ) {
                let m = page_trees(&look(), &[drawn], &plugin, &mut ids, &Context::default())
                    .expect("the page draws");
                assert_eq!(
                    m.under,
                    rekindle_wire_inject::Selector::Cell {
                        prop: a11y::ID,
                        value: s(PAGE_TREES)
                    }
                );
                m.nodes
            } else {
                let d = draw(&look(), &[drawn], &mut ids, &Context::default());
                assert_eq!(d.mounts.len(), 1, "{}", r.name);
                d.mounts[0].nodes.clone()
            };
            let node_ids = r.node_ids(1);
            lines.push(Line::Opened {
                root: r.name.clone(),
                nodes: node_ids.clone(),
            });
            for s in suite::root_steps(&r) {
                let node = node_ids[&s.id];
                let fixture = r.tree.find(&s.id).unwrap();
                let (what, index, text): (&str, usize, Option<(String, bool)>) = match &s.act {
                    Act::Press => ("press", 0, None),
                    Act::Type { text } => ("field", 0, Some((text.clone(), false))),
                    Act::Submit => ("field", 0, Some(("abc".into(), true))),
                    Act::Toggle => ("change", 0, None),
                    Act::Pick { index } => ("change", *index as usize, None),
                    Act::Slide { value } => ("slide", 0, Some((value.to_string(), false))),
                    Act::EditCell { cell, text } => {
                        let Some(rekindle_conformance::Prop::Texts(rows)) = fixture.prop("rows")
                        else {
                            panic!("a table without rows")
                        };
                        let full = format!("{}{text}", rows[*cell as usize]);
                        ("cell", *cell as usize, Some((full, false)))
                    }
                    Act::Add { text } => ("add", 0, Some((text.clone(), true))),
                    Act::Dismiss => ("close", 0, None),
                };
                let (_, element) = tree_handler(&nodes, node, what, index)
                    .unwrap_or_else(|| panic!("{}: no {what} {index} for {}", r.name, s.id));
                deliver(
                    &plugin,
                    &element,
                    text.as_ref().map(|(t, submit)| (t.as_str(), *submit)),
                );
                let by_node: BTreeMap<TreeNode, &String> =
                    node_ids.iter().map(|(id, n)| (*n, id)).collect();
                for i in trees::take(&plugin) {
                    lines.push(match i {
                        trees::Input::Event {
                            node, kind, value, ..
                        } => Line::Event {
                            root: r.name.clone(),
                            id: by_node[&node].clone(),
                            event: kind.into(),
                            value: value_of(&value),
                        },
                        trees::Input::Closed { .. } => Line::Closed {
                            root: r.name.clone(),
                        },
                    });
                }
            }
        }
        let report = suite::check("phones", &lines);
        assert!(report.ok() && report.not_run.is_empty(), "{report}");
    }

    fn by_label<'m>(m: &'m Mount, label: &str) -> &'m MountNode {
        m.nodes
            .iter()
            .find(|n| {
                n.cells
                    .iter()
                    .any(|c| c.prop == a11y::LABEL && c.value == s(label))
            })
            .unwrap_or_else(|| panic!("no node labelled {label}"))
    }

    #[test]
    fn a_popout_is_a_sheet_whose_nodes_report_through_the_model() {
        let mut ids = Ids::default();
        let d = draw(
            &look(),
            &[picker(&["(^_^)", "(T_T)", "(o_o)"])],
            &mut ids,
            &Context::default(),
        );
        let [m] = &d.mounts[..] else { panic!("{d:?}") };
        rekindle_wire_inject::Work {
            mounts: d.mounts.clone(),
            ..Default::default()
        }
        .check()
        .unwrap();
        assert_eq!(&m.under, look().modal_under.as_ref().unwrap());
        // The guest's own sheet: its dismiss closes it, and so does the
        // system back.
        let scrim = m.nodes.iter().find(|n| n.id == m.root).unwrap();
        assert_eq!(scrim.kind, ElementKind::SHEET);
        let Some(Handler::Plugin {
            element: el,
            surface,
            ..
        }) = &scrim.on_press
        else {
            panic!()
        };
        assert_eq!(surface, SURFACE);
        assert_eq!(action(el), Some(("kaomoji".into(), 1, Action::Close)));
        assert_eq!(d.back, scrim.on_press);
        assert!(scrim.cells.contains(&c("fit", Value::Bool(true))));
        // A face's button presses its node.
        let face = by_label(m, "(T_T)");
        let Some(Handler::Plugin { element: el, .. }) = &face.on_press else {
            panic!()
        };
        assert_eq!(action(el).unwrap().1, 111);
        assert_eq!(action(el).unwrap().2, Action::Press);
        // A tab changes to its value.
        let sad = by_label(m, "Sad");
        let Some(Handler::Plugin { element: el, .. }) = &sad.on_press else {
            panic!()
        };
        assert_eq!(
            action(el).unwrap().2,
            Action::Change(TreeValue::Text("Sad".into()))
        );
        // The field takes the focus, the first time only.
        let field = m
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::INPUT)
            .unwrap();
        assert_eq!(d.focus, Some(field.id));
        // Outside a row, its box keeps its own height.
        let boxed = m
            .nodes
            .iter()
            .find(|n| n.children.contains(&field.id))
            .unwrap();
        assert!(boxed.cells.iter().all(|c| c.prop != prop("flex")));
        assert!(
            field
                .cells
                .iter()
                .any(|c| c.prop == rekindle_wire_inject::FORCE_VALUE)
        );
        let again = draw(
            &look(),
            &[picker(&["(^_^)"])],
            &mut ids,
            &Context::default(),
        );
        assert_eq!(again.focus, None);
        // The field and the tabs keep their ids while the faces change.
        let field_again = again.mounts[0]
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::INPUT)
            .unwrap();
        assert_eq!(field_again.id, field.id);
        assert_eq!(by_label(&again.mounts[0], "Sad").id, sad.id);
        assert!(again.mounts[0].same_place(m));
        // Two columns of faces: three faces make two rows.
        let rows = m
            .nodes
            .iter()
            .filter(|n| {
                n.kind == ElementKind::VIEW
                    && n.children.len() == 2
                    && n.cells.contains(&c("gap", f(4.0)))
                    && n.cells.contains(&c("direction", s("row")))
            })
            .count();
        assert_eq!(rows, 2);
        // Closing it gives its block back.
        let d = draw(&look(), &[], &mut ids, &Context::default());
        assert!(d.mounts.is_empty() && d.back.is_none());
        assert!(ids.blocks.is_empty());
    }

    #[test]
    fn a_modal_leaves_room_for_the_keyboard() {
        let mut modal = picker(&["(^_^)"]);
        modal.root.kind = RootKind::Modal;
        let up = Context {
            keyboard: 300.0,
            ..Context::default()
        };
        let d = draw(
            &look(),
            std::slice::from_ref(&modal),
            &mut Ids::default(),
            &up,
        );
        let m = &d.mounts[0];
        let scrim = m.nodes.iter().find(|n| n.id == m.root).unwrap();
        let [_, _, _, bottom] = Look::edges(&scrim.cells, "padding").unwrap();
        assert!(bottom >= 300.0, "{bottom}");
    }

    #[test]
    fn a_menus_closing_sheet_takes_no_modal() {
        let mut t = rekindle_wire::Turn::new();
        for (node, kind) in [(1, ElementKind::VIEW), (2, ElementKind::SHEET)] {
            t.push(rekindle_wire::NodeOp::Create {
                node,
                kind,
                props: vec![],
            });
        }
        let mut tree = rekindle_wire::Tree::new();
        tree.apply(&t);
        assert!(sheet_up(&tree, None));
        assert!(!sheet_up(&tree, Some(2)));
        assert!(sheet_up(&tree, Some(1)));
        // Nor does it say where the toasts go.
        assert!(!sheet_stacks(&tree, None));
        assert!(sheet_stacks(&tree, Some(2)));
        let mut t = rekindle_wire::Turn::new();
        t.push(rekindle_wire::NodeOp::Create {
            node: 3,
            kind: ElementKind::STACK,
            props: vec![],
        });
        t.push(rekindle_wire::NodeOp::Children {
            node: 2,
            children: vec![3],
        });
        tree.apply(&t);
        assert!(sheet_stacks(&tree, None));
    }

    #[test]
    fn toasts_go_over_the_sheet_that_is_up() {
        let sheet = |sheet_stacks| Context {
            guest_sheet: true,
            sheet_stacks,
            ..Context::default()
        };
        let mut modal = picker(&["(^_^)"]);
        modal.root.kind = RootKind::Modal;
        let look = look();
        let of = |roots: &[trees::Drawn], ctx: &Context| toasts_over(&look, roots, ctx);
        assert_eq!(of(&[modal], &Context::default()), Over::Screen);
        assert_eq!(of(&[], &sheet(true)), Over::Sheet);
        assert_eq!(of(&[], &sheet(false)), Over::Windows);
        let popout = [picker(&["(^_^)"])];
        assert_eq!(of(&popout, &Context::default()), Over::Windows);
        assert_eq!(of(&popout, &sheet(true)), Over::Windows);
    }

    #[test]
    fn layers_go_over_the_screen_on_top() {
        let nav = |node, props, children: &[NodeId]| {
            [
                rekindle_wire::NodeOp::Create {
                    node,
                    kind: ElementKind::NAVIGATOR,
                    props,
                },
                rekindle_wire::NodeOp::Children {
                    node,
                    children: children.to_vec(),
                },
            ]
        };
        let view = |node, presented: bool| rekindle_wire::NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props: presented
                .then(|| (prop("presentation"), s("pageSheet")))
                .into_iter()
                .collect(),
        };
        let index = |i| vec![(prop("index"), Value::I32(i))];
        // The main screen has a navigator of its own.
        let mut t = rekindle_wire::Turn::new();
        for (n, p) in [(2, false), (3, true), (4, true), (5, false), (7, false)] {
            t.push(view(n, p));
        }
        for op in nav(6, index(0), &[7])
            .into_iter()
            .chain(nav(1, index(3), &[2, 3, 4, 5]))
        {
            t.push(op);
        }
        t.push(rekindle_wire::NodeOp::Children {
            node: 2,
            children: vec![6],
        });
        t.push(rekindle_wire::NodeOp::Root { node: 1 });
        let mut e =
            rekindle_wire_inject::Engine::new(rekindle_wire_inject::Work::default()).unwrap();
        e.filter(&t.to_bytes()).unwrap();
        let at = |e: &rekindle_wire_inject::Engine| {
            presented(e.guest()).and_then(|n| e.find(&screen(n)))
        };
        assert_eq!(at(&e), Some(5), "a screen pushed over it");
        let show = |e: &mut rekindle_wire_inject::Engine, i| {
            let mut t = rekindle_wire::Turn::new();
            t.push(rekindle_wire::NodeOp::Update {
                node: 1,
                props: index(i),
            });
            e.filter(&t.to_bytes()).unwrap();
        };
        show(&mut e, 2);
        assert_eq!(at(&e), Some(4));
        let settings = Context {
            presented: presented(e.guest()),
            ..Context::default()
        };
        show(&mut e, 1);
        let under = Context {
            presented: presented(e.guest()),
            ..Context::default()
        };
        show(&mut e, 0);
        assert_eq!(presented(e.guest()), None, "nothing is presented");
        // Only a client that draws it over the other layers.
        let mut l = look();
        assert_eq!(settings.over(&l), Over::Screen);
        l.page_under = Some(rekindle_wire_inject::Selector::cell(a11y::ID, "settings"));
        let over = settings.over(&l);
        assert_eq!(over, Over::Presented(2));
        assert!(settings.up(over) && !under.up(over) && !Context::default().up(over));
        assert_eq!(toasts_over(&l, &[], &settings), over);
        let mut modal = picker(&["(^_^)"]);
        modal.root.kind = RootKind::Modal;
        let d = draw(&l, &[modal], &mut Ids::default(), &settings);
        assert_eq!(d.mounts[0].under, screen(2));
        assert_eq!(d.closes, vec![d.back.clone().unwrap()]);
    }

    #[test]
    fn a_modal_in_the_guests_sheet_reports_its_close() {
        let mut modal = picker(&["(^_^)"]);
        modal.root.kind = RootKind::Modal;
        let open = Context {
            guest_sheet: true,
            ..Context::default()
        };
        let mut ids = Ids::default();
        let d = draw(&look(), std::slice::from_ref(&modal), &mut ids, &open);
        assert_eq!(d.closes, vec![d.back.clone().unwrap()]);
        assert_ne!(&d.mounts[0].under, look().modal_under.as_ref().unwrap());
        let d = draw(
            &look(),
            std::slice::from_ref(&modal),
            &mut ids,
            &Context::default(),
        );
        assert!(d.closes.is_empty());
    }

    #[test]
    fn a_picker_tabs_tree_is_its_bodys_column_and_keeps_its_ids() {
        let mut tab = picker(&["(^_^)", "(T_T)"]);
        tab.root.kind = RootKind::PickerTab {
            item: "kaomoji".into(),
        };
        tab.root.view.component = "column".into();
        let mut ids = Ids::default();
        // Picker tabs aren't drawn over the screen.
        assert!(
            draw(
                &look(),
                std::slice::from_ref(&tab),
                &mut ids,
                &Context::default()
            )
            .mounts
            .is_empty()
        );
        let cells = vec![c("flex", f(1.0))];
        let (root, nodes) =
            picker_body(&look(), &tab, &mut ids, cells.clone(), &Context::default()).unwrap();
        let body = nodes.iter().find(|n| n.id == root).unwrap();
        assert_eq!(body.cells, cells);
        assert_eq!(body.children.len(), 3, "the field, the tabs and the grid");
        // A popout drawn meanwhile keeps the tab's ids.
        draw(
            &look(),
            &[picker(&["(o_o)"])],
            &mut ids,
            &Context::default(),
        );
        let (again, _) = picker_body(&look(), &tab, &mut ids, cells, &Context::default()).unwrap();
        assert_eq!(again, root);
        picker_closed(&mut ids);
        assert!(ids.blocks.keys().all(|k| !k.1.starts_with(PICKER_KEY)));
        assert_eq!(ids.blocks.len(), 1, "the popout's");
    }

    #[test]
    fn the_phones_draw_popouts_modals_and_pages_and_report_through_the_model() {
        let d = drawing(false);
        assert_eq!(
            d.kinds,
            [
                Kind::Popout,
                Kind::Modal,
                Kind::Settings,
                Kind::SettingsExtra,
                Kind::Page
            ]
        );
        assert!(drawing(true).kinds.contains(&Kind::PickerTab));
        assert_eq!(d.components.len(), COMPONENTS.len());
        assert!(deliver("p", "nonsense", None).contains("names nothing"));
        assert_eq!(deliver("p", &element("s", 1, &Action::Nothing), None), "");
    }

    #[test]
    fn an_element_reads_back_whatever_its_value() {
        for a in [
            Action::Press,
            Action::Field,
            Action::Close,
            Action::Nothing,
            Action::Change(TreeValue::Text("a|b".into())),
            Action::Change(TreeValue::Index(3)),
            Action::Change(TreeValue::Flag(true)),
        ] {
            let e = element("my.root", 42, &a);
            assert_eq!(action(&e), Some(("my.root".into(), 42, a)));
        }
        assert_eq!(action("nonsense"), None);
    }

    #[test]
    fn every_drawn_component_is_in_the_schema_and_every_icon_has_a_uri() {
        let schema = rekindle_plugin_host::model::components::schema();
        for (name, variants) in COMPONENTS {
            let c = schema.component(name).unwrap_or_else(|| panic!("{name}"));
            for v in *variants {
                assert!(c.variants.iter().any(|x| x == v), "{name}/{v}");
            }
        }
        for i in &schema.icons {
            assert!(icon_uri(i).is_some(), "{i}");
        }
    }

    #[test]
    fn a_component_the_phones_dont_draw_is_left_out() {
        let root = n(
            1,
            "modal",
            &[],
            vec![n(2, "page", &[], vec![]), n(3, "separator", &[], vec![])],
        );
        let d = trees::Drawn {
            plugin: "p".into(),
            root: TreeRoot {
                root: 1,
                kind: RootKind::Modal,
                surface: "m".into(),
                view: root,
            },
        };
        let drawn = draw(&look(), &[d], &mut Ids::default(), &Context::default());
        let m = &drawn.mounts[0];
        // The scrim keeps a modal in the middle of the screen.
        let scrim = m.nodes.iter().find(|n| n.id == m.root).unwrap();
        assert!(!scrim.cells.contains(&c("justify", s("end"))));
        // The body holds the separator only.
        let body = m
            .nodes
            .iter()
            .find(|n| {
                n.cells.contains(&c("gap", f(8.0)))
                    && n.cells.contains(&c("direction", s("column")))
            })
            .unwrap();
        assert_eq!(body.children.len(), 1);
    }

    /// A modal holding `children`, drawn with `ctx`.
    fn modal_of(children: Vec<TreeView>, ctx: &Context) -> Mount {
        let d = trees::Drawn {
            plugin: "p".into(),
            root: TreeRoot {
                root: 1,
                kind: RootKind::Modal,
                surface: "m".into(),
                view: n(1, "modal", &[], children),
            },
        };
        let drawn = draw(&look(), &[d], &mut Ids::default(), ctx);
        drawn.mounts[0].clone()
    }

    fn element_of(n: &MountNode) -> (TreeNode, Action) {
        let Some(Handler::Plugin { element, .. }) = &n.on_press else {
            panic!("{n:?}")
        };
        let (_, node, a) = action(element).unwrap();
        (node, a)
    }

    #[test]
    fn a_slider_is_the_guests_and_reports_its_value_in_steps() {
        let slider = listening(
            n(
                2,
                "slider",
                &[
                    ("min", PropValue::Number(0.0)),
                    ("max", PropValue::Number(10.0)),
                    ("step", PropValue::Number(2.0)),
                    ("value", PropValue::Number(4.0)),
                    ("label", text("Size")),
                ],
                vec![],
            ),
            &["change"],
        );
        let m = modal_of(vec![slider], &Context::default());
        let node = m
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::SLIDER)
            .unwrap();
        assert!(node.cells.contains(&c("value", f(4.0))));
        assert!(node.cells.contains(&c("steps", f(5.0))));
        let (at, a) = element_of(node);
        assert_eq!(
            (at, a),
            (
                2,
                Action::Slide {
                    min: 0.0,
                    step: 2.0
                }
            )
        );
        assert!((snap(4.9, 0.0, 2.0) - 4.0).abs() < 1e-9);
        assert!((snap(5.1, 0.0, 2.0) - 6.0).abs() < 1e-9);
        assert_eq!(by_label(&m, "Size").kind, ElementKind::SLIDER);
    }

    #[test]
    fn a_colour_picker_offers_swatches_that_change_its_value() {
        let red = rekindle_plugin_host::model::Color {
            r: 0xed,
            g: 0x42,
            b: 0x45,
            a: 0xff,
        };
        let picker = listening(
            n(
                2,
                "color-picker",
                &[("value", PropValue::Color(red))],
                vec![],
            ),
            &["change"],
        );
        let m = modal_of(vec![picker], &Context::default());
        let swatch = by_label(&m, "#ed4245");
        assert!(
            swatch
                .cells
                .contains(&Cell::new(prop("accessibilitySelected"), Value::Bool(true)))
        );
        assert_eq!(element_of(swatch).1, Action::Change(TreeValue::Color(red)));
        let changes = m
            .nodes
            .iter()
            .filter(|n| n.on_press.is_some() && matches!(element_of(n).1, Action::Change(_)))
            .count();
        assert_eq!(changes, SWATCHES.len());
    }

    #[test]
    fn a_table_edits_cells_and_adds_and_removes_rows() {
        let table = listening(
            n(
                2,
                "table",
                &[
                    (
                        "columns",
                        PropValue::Texts(vec!["From".into(), "To".into()]),
                    ),
                    (
                        "rows",
                        PropValue::Texts(["a", "b", "c", "d"].map(String::from).to_vec()),
                    ),
                ],
                vec![],
            ),
            &["change"],
        );
        let m = modal_of(vec![table], &Context::default());
        let fields: Vec<&MountNode> = m
            .nodes
            .iter()
            .filter(|n| n.kind == ElementKind::INPUT)
            .collect();
        assert_eq!(fields.len(), 4);
        assert!(fields.iter().any(|f| element_of(f) == (2, Action::Cell(3))));
        let remove: Vec<Action> = m
            .nodes
            .iter()
            .filter(|n| n.cells.contains(&Cell::new(a11y::LABEL, s("Remove row"))))
            .map(|n| element_of(n).1)
            .collect();
        assert_eq!(
            remove,
            [
                Action::Change(TreeValue::Texts(vec!["c".into(), "d".into()])),
                Action::Change(TreeValue::Texts(vec!["a".into(), "b".into()])),
            ]
        );
        assert_eq!(
            element_of(by_label(&m, "Add row")).1,
            Action::Change(TreeValue::Texts(
                ["a", "b", "c", "d", "", ""].map(String::from).to_vec()
            ))
        );
    }

    #[test]
    fn a_string_list_removes_items_and_its_field_adds_one() {
        let list = listening(
            n(
                2,
                "string-list",
                &[
                    (
                        "items",
                        PropValue::Texts(vec!["spoiler".into(), "leak".into()]),
                    ),
                    ("placeholder", text("Add a word")),
                ],
                vec![],
            ),
            &["change"],
        );
        let m = modal_of(vec![list], &Context::default());
        assert_eq!(
            element_of(by_label(&m, "Remove spoiler")).1,
            Action::Change(TreeValue::Texts(vec!["leak".into()]))
        );
        let field = m
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::INPUT)
            .unwrap();
        assert_eq!(element_of(field), (2, Action::Add));
        // Emptied anew once the list grows.
        assert!(
            field
                .cells
                .iter()
                .any(|c| c.prop == rekindle_wire_inject::FORCE_VALUE)
        );
    }

    #[test]
    fn an_avatar_is_the_guests_image_of_the_user_else_the_default() {
        let a = |user: &str| {
            n(
                2,
                "avatar",
                &[("user", text(user)), ("variant", text("lg"))],
                vec![],
            )
        };
        assert!(wants_avatars(&[trees::Drawn {
            plugin: "p".into(),
            root: TreeRoot {
                root: 1,
                kind: RootKind::Modal,
                surface: "m".into(),
                view: n(1, "modal", &[], vec![a("1")]),
            },
        }]));
        let mut ctx = Context::default();
        ctx.avatars.insert(
            "42".into(),
            "https://cdn.example/avatars/42/abc.webp".into(),
        );
        let m = modal_of(vec![a("42")], &ctx);
        let img = m
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::IMAGE && n.cells.contains(&c("width", f(48.0))))
            .unwrap();
        assert!(
            img.cells
                .contains(&c("uri", s("https://cdn.example/avatars/42/abc.webp")))
        );
        assert!(img.cells.contains(&c("radius", f(24.0))));
        let m = modal_of(vec![a("4194304")], &ctx);
        let default = c("uri", s("https://cdn.discordapp.com/embed/avatars/1.png"));
        assert!(m.nodes.iter().any(|n| n.cells.contains(&default)));
    }

    #[test]
    fn the_guests_avatars_are_found_by_user_id() {
        use rekindle_wire::{NodeOp, Turn};
        let mut tree = rekindle_wire::Tree::new();
        let mut t = Turn::new();
        t.push(NodeOp::Create {
            node: 1,
            kind: ElementKind::IMAGE,
            props: vec![(
                prop("uri"),
                s("https://cdn.example/avatars/1234/f00.png?size=64"),
            )],
        });
        tree.apply(&t);
        assert_eq!(
            avatars(&tree).get("1234").map(String::as_str),
            Some("https://cdn.example/avatars/1234/f00.png?size=64")
        );
    }

    #[test]
    fn a_png_of_rgba_has_its_chunks_and_checksums() {
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        let made = png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        assert!(made.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"));
        assert!(made.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]));
        assert_eq!(png(2, 2, &[0; 4]), None);
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn pills_multiline_fields_and_underlined_tabs_are_their_own() {
        let pill = n(
            2,
            "button",
            &[("variant", text("pill")), ("label", text("Pill"))],
            vec![],
        );
        let area = n(3, "input", &[("variant", text("multiline"))], vec![]);
        let tabs = listening(
            n(
                4,
                "tabs",
                &[("value", text("a")), ("variant", text("underline"))],
                vec![n(5, "tab", &[("value", text("a"))], vec![t(6, "A")])],
            ),
            &["change"],
        );
        let m = modal_of(vec![pill, area, tabs], &Context::default());
        assert!(by_label(&m, "Pill").cells.contains(&c("radius", f(16.0))));
        let field = m
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::INPUT)
            .unwrap();
        assert!(field.cells.contains(&c("multiline", Value::Bool(true))));
        let tab = by_label(&m, "A");
        let bar = m
            .nodes
            .iter()
            .find(|n| tab.children.contains(&n.id) && n.cells.contains(&c("height", f(2.0))))
            .unwrap();
        assert!(bar.cells.iter().any(|c| c.prop == prop("background")));
    }
}
