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

/// The handler surface of every node of a drawn root.
pub(crate) const SURFACE: &str = "ui-tree";

/// The first node id of the roots' mounts. Each open root takes a block of
/// [`BLOCK`] ids, so its nodes never meet another root's.
const TREE_IDS: NodeId = RESERVED + 0x0A00_0000;
const BLOCK: NodeId = 0x0010_0000;
/// Roots drawn at once, one block each.
const BLOCKS: u32 = 16;

/// The components and variants the phones draw. Sliders, colour pickers,
/// tables, string lists, avatars and images aren't drawn yet.
pub(crate) const COMPONENTS: &[(&str, &[&str])] = &[
    (
        "text",
        &["body", "muted", "heading", "subheading", "code", "danger"],
    ),
    ("span", &[]),
    (
        "button",
        &["secondary", "primary", "danger", "ghost", "icon"],
    ),
    ("input", &["default", "search"]),
    ("switch", &[]),
    ("select", &[]),
    ("tabs", &["pill"]),
    ("tab", &[]),
    ("row", &["plain", "tile", "card"]),
    ("column", &["plain", "tile", "card"]),
    ("scroll", &[]),
    ("separator", &[]),
    ("icon", &[]),
    ("badge", &["mention", "new"]),
    ("field", &[]),
    ("popout", &[]),
    ("modal", &[]),
];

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
/// screen, and with an emoji picker to put them in (`picker`), the bodies
/// of the plugins' tabs there.
pub(crate) fn drawing(picker: bool) -> Drawing {
    let mut kinds = vec![Kind::Popout, Kind::Modal];
    if picker {
        kinds.push(Kind::PickerTab);
    }
    Drawing {
        kinds,
        components: components(),
    }
}

/// The client's icon for each of the contract's, by its asset name.
const ICONS: &[(&str, &str)] = &[
    ("star", "star"),
    ("bookmark", "bookmark"),
    ("note", "file"),
    ("palette", "paint_palette"),
    ("bolt", "flash"),
    ("heart", "heart"),
    ("bell", "bell"),
    ("gear", "settings"),
    ("link", "link"),
    ("search", "magnifying_glass"),
    ("sparkle", "sparkles"),
    ("eye", "eye"),
    ("eye-off", "eye_slash"),
    ("clock", "clock"),
    ("pin", "pin"),
    ("puzzle", "puzzle_piece"),
    ("translate", "language"),
    ("microphone", "microphone"),
    ("headphones", "headphones"),
    ("camera", "camera"),
    ("shield", "shield"),
    ("lock", "lock"),
    ("user", "user"),
    ("users", "group"),
    ("chat", "chat"),
    ("reply", "arrow_angle_left_up"),
    ("copy", "copy"),
    ("trash", "trash"),
    ("edit", "pencil"),
    ("check", "checkmark_large"),
    ("cross", "x_small"),
    ("info", "circle_information"),
    ("warning", "warning"),
    ("download", "download"),
    ("upload", "upload"),
    ("globe", "globe_earth"),
    ("code", "angle_brackets"),
    ("hash", "hashmark"),
    ("at", "at"),
    ("smile", "reaction"),
    ("image", "image"),
    ("music", "music"),
    ("play", "play"),
    ("pause", "pause"),
];

/// The `uri` of a contract icon.
fn icon_uri(name: &str) -> Option<String> {
    ICONS
        .iter()
        .find(|(c, _)| *c == name)
        .map(|(_, client)| format!("res://ic_mana_{client}"))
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
    /// Dismiss the root.
    Close,
    /// Nothing: a press on a sheet's card, which keeps it from the scrim.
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
        "close" => Action::Close,
        "none" => Action::Nothing,
        other => Action::Change(serde_json::from_str(other.strip_prefix("change:")?).ok()?),
    };
    Some((surface, node, action))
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
        (Action::Close, _) => {
            trees::closed(plugin, &surface);
            format!("tree: {plugin} {surface} dismissed")
        }
        (Action::Nothing, _) => String::new(),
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

/// What the open roots put on the wire.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) mounts: Vec<Mount>,
    /// What the system back does: dismiss the root on top.
    pub(crate) back: Option<Handler>,
    /// The field to focus: the `autofocus` field of a root drawn for the
    /// first time.
    pub(crate) focus: Option<NodeId>,
}

/// Draw the open `roots`, the last on top, apart from picker tabs' bodies,
/// which [`picker_body`] draws. `focused` is the field of rekindle's that
/// has the keyboard: a popout holding it rises to the top of the screen,
/// above the keyboard. Nothing without a place for modals in the look.
pub(crate) fn draw(
    look: &Look,
    roots: &[trees::Drawn],
    ids: &mut Ids,
    focused: Option<NodeId>,
) -> Drawn {
    let mut out = Drawn::default();
    let Some(under) = &look.modal_under else {
        return out;
    };
    let roots: Vec<&trees::Drawn> = roots
        .iter()
        .filter(|r| !matches!(r.root.kind, RootKind::PickerTab { .. }))
        .collect();
    let open: BTreeSet<(String, String)> = roots
        .iter()
        .map(|r| (r.plugin.clone(), r.root.surface.clone()))
        .collect();
    ids.blocks
        .retain(|k, _| open.contains(k) || k.1.starts_with(PICKER_KEY));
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
            drawn: &drawn,
            plugin: &r.plugin,
            surface: &r.root.surface,
            block,
            nodes: Vec::new(),
            autofocus: None,
            in_row: false,
        };
        let sheet = matches!(r.root.kind, RootKind::Popout { .. });
        let raised = sheet && focused.is_some_and(|f| b.block.ids.values().any(|v| *v == f));
        let root = b.root(&r.root.view, sheet, raised);
        let autofocus = b.autofocus;
        let nodes = b.nodes;
        block.settle();
        if fresh {
            out.focus = autofocus.or(out.focus);
        }
        out.back = Some(handler(
            &r.plugin,
            &element(&r.root.surface, r.root.root, &Action::Close),
        ));
        out.mounts.push(Mount {
            under: under.clone(),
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
) -> Option<(NodeId, Vec<MountNode>)> {
    let key = format!("{PICKER_KEY}{}", root.root.surface);
    ids.blocks
        .retain(|k, _| !k.1.starts_with(PICKER_KEY) || (k.0 == root.plugin && k.1 == key));
    let style = Style::new(look);
    let drawn = components();
    let block = ids.block(&root.plugin, &key)?;
    let mut b = Builder {
        style: &style,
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
            surface: colour(&look.card, "background", 0xffff_ffff),
            rule: look.rule.clone(),
            rule_colour: colour(&look.rule, "background", 0x4797_979f),
            pressed: look
                .row
                .iter()
                .filter(|c| c.prop.name() == Some("activeBackground"))
                .cloned()
                .collect(),
            scrim: look.scrim.clone(),
            card: look.card.clone(),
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

    /// The root: a sheet at the bottom of the screen for a popout, a card
    /// in its middle for a modal, over a scrim whose press dismisses it. A
    /// `raised` sheet hangs from the top of the screen instead, its grabber
    /// at its foot, so the keyboard leaves it in view.
    fn root(&mut self, v: &TreeView, sheet: bool, raised: bool) -> NodeId {
        let scrim_id = self.block.id(v.node, 0);
        let close = self.handler(v.node, &Action::Close);
        let mut scrim = self.style.scrim.clone();
        if sheet {
            let (justify, top) = if raised { ("start", 40.) } else { ("end", 0.) };
            scrim = with(
                scrim,
                [
                    c("justify", s(justify)),
                    c("padding", quad(0., top, 0., 0.)),
                ],
            );
        }
        scrim.push(Cell::new(
            a11y::ID,
            s(&format!("rekindle.{}.tree.{}", self.plugin, self.surface)),
        ));
        let mut children = Vec::new();
        if sheet {
            // The sheet's grabber, centred in a row of its own.
            let grab = self.block.id(v.node, 1);
            let cells = vec![
                c("width", f(36.0)),
                c("height", f(4.0)),
                c("radius", f(2.0)),
                c("background", self.style.rule_colour.clone()),
            ];
            let grab = self.node(grab, ElementKind::VIEW, cells, Vec::new(), None);
            let row = self.block.id(v.node, 8);
            let cells = vec![c("direction", s("row")), c("justify", s("center"))];
            children.push(self.node(row, ElementKind::VIEW, cells, vec![grab], None));
        }
        let grabber = children.pop();
        if !raised {
            children.extend(grabber);
        }
        let title = text_of(v, "title").unwrap_or_default();
        children.push(self.title_bar(v.node, &title, close.clone()));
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
        children.push(body);
        if raised {
            children.extend(grabber);
        }
        let mut card = self.style.card.clone();
        if sheet {
            card.retain(|c| c.prop.name() != Some("radius"));
            let (corners, padding) = if raised {
                (
                    ["radiusBottomLeft", "radiusBottomRight"],
                    quad(16., 16., 16., 8.),
                )
            } else {
                (["radiusTopLeft", "radiusTopRight"], quad(16., 8., 16., 32.))
            };
            card = with(
                card,
                [
                    c(corners[0], f(16.0)),
                    c(corners[1], f(16.0)),
                    c("padding", padding),
                    c("gap", f(12.0)),
                ],
            );
        }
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
            "select" => {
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
            "tabs" => {
                let value = text_of(v, "value");
                let chips: Vec<(String, bool, TreeValue)> = v
                    .children
                    .iter()
                    .filter(|t| t.component == "tab")
                    .map(|t| {
                        let tv = text_of(t, "value").unwrap_or_else(|| t.text_content());
                        let on = value.as_deref() == Some(tv.as_str());
                        (t.text_content(), on, TreeValue::Text(tv))
                    })
                    .collect();
                self.chips(v, &chips)
            }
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
            "badge" => {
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
            "field" => {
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
            _ => return None,
        })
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
        cells.extend([
            c("radius", f(8.0)),
            c("gap", f(6.0)),
            c("minHeight", f(36.0)),
            c(
                "padding",
                if variant == "ghost" {
                    quad(8., 6., 8., 6.)
                } else {
                    quad(12., 8., 12., 8.)
                },
            ),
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
        let mut cells = with(st.input.clone(), [c("flex", f(1.0))]);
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
            c("align", s("center")),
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
        let scroll = self.node(
            id,
            ElementKind::HSCROLL,
            vec![c("width", s("fill"))],
            vec![row],
            None,
        );
        if outer.is_empty() {
            return scroll;
        }
        outer.push(scroll);
        let id = self.block.id(v.node, 3);
        let cells = vec![c("direction", s("column")), c("gap", f(4.0))];
        self.node(id, ElementKind::VIEW, cells, outer, None)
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
            None,
        );
        let [m] = &d.mounts[..] else { panic!("{d:?}") };
        rekindle_wire_inject::Work {
            mounts: d.mounts.clone(),
            ..Default::default()
        }
        .check()
        .unwrap();
        assert_eq!(&m.under, look().modal_under.as_ref().unwrap());
        // The scrim's press dismisses it, and so does the system back.
        let scrim = m.nodes.iter().find(|n| n.id == m.root).unwrap();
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
        assert!(scrim.cells.contains(&c("justify", s("end"))));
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
        let again = draw(&look(), &[picker(&["(^_^)"])], &mut ids, None);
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
        let d = draw(&look(), &[], &mut ids, None);
        assert!(d.mounts.is_empty() && d.back.is_none());
        assert!(ids.blocks.is_empty());
    }

    #[test]
    fn a_sheet_whose_field_has_the_keyboard_hangs_from_the_top() {
        let mut ids = Ids::default();
        let d = draw(&look(), &[picker(&["(^_^)"])], &mut ids, None);
        let field = d.mounts[0]
            .nodes
            .iter()
            .find(|n| n.kind == ElementKind::INPUT)
            .unwrap()
            .id;
        let scrim = |d: &Drawn| {
            let m = &d.mounts[0];
            m.nodes.iter().find(|n| n.id == m.root).unwrap().clone()
        };
        assert!(scrim(&d).cells.contains(&c("justify", s("end"))));
        let raised = draw(&look(), &[picker(&["(^_^)"])], &mut ids, Some(field));
        assert!(scrim(&raised).cells.contains(&c("justify", s("start"))));
        // The same nodes, so the engine moves the sheet without making it
        // again, and the field keeps the keyboard.
        assert!(raised.mounts[0].same_place(&d.mounts[0]));
        let ids_of = |d: &Drawn| {
            let mut v: Vec<NodeId> = d.mounts[0].nodes.iter().map(|n| n.id).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(ids_of(&raised), ids_of(&d));
        // Another root's field leaves it at the bottom.
        let other = draw(&look(), &[picker(&["(^_^)"])], &mut ids, Some(RESERVED));
        assert!(scrim(&other).cells.contains(&c("justify", s("end"))));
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
            draw(&look(), std::slice::from_ref(&tab), &mut ids, None)
                .mounts
                .is_empty()
        );
        let cells = vec![c("flex", f(1.0))];
        let (root, nodes) = picker_body(&look(), &tab, &mut ids, cells.clone()).unwrap();
        let body = nodes.iter().find(|n| n.id == root).unwrap();
        assert_eq!(body.cells, cells);
        assert_eq!(body.children.len(), 3, "the field, the tabs and the grid");
        // A popout drawn meanwhile keeps the tab's ids.
        draw(&look(), &[picker(&["(o_o)"])], &mut ids, None);
        let (again, _) = picker_body(&look(), &tab, &mut ids, cells).unwrap();
        assert_eq!(again, root);
        picker_closed(&mut ids);
        assert!(ids.blocks.keys().all(|k| !k.1.starts_with(PICKER_KEY)));
        assert_eq!(ids.blocks.len(), 1, "the popout's");
    }

    #[test]
    fn the_phones_draw_popouts_and_modals_and_report_through_the_model() {
        let d = drawing(false);
        assert_eq!(d.kinds, [Kind::Popout, Kind::Modal]);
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
            vec![n(2, "slider", &[], vec![]), n(3, "separator", &[], vec![])],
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
        let drawn = draw(&look(), &[d], &mut Ids::default(), None);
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
}
