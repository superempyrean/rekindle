//! [`Work`]: what the engine does to a client's turns and events.

use std::collections::BTreeSet;
use std::fmt;

use rekindle_wire::{ElementKind, NodeId, PropId, Value};
use serde::{Deserialize, Serialize};

use crate::{RESERVED, Selector};

/// What the engine does to a client's turns and events. Every list may be
/// empty, and a `Work` with nothing in it leaves the wire alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    /// Subtrees rekindle creates and keeps mounted under a node of the
    /// client's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mounts: Vec<Mount>,
    /// Cells written on the nodes a selector finds in the host's tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Write>,
    /// What happens to the guest's nodes a selector finds in the guest's
    /// tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowRule>,
    /// What happens to presses on the guest's nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presses: Vec<PressRule>,
    /// `accessibilityLabel`s for nodes the guest left without one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<LabelRule>,
    /// Colours the guest writes, replaced wherever it writes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recolors: Vec<Recolor>,
    /// Colour cells replaced by which cell they are, whatever colour the
    /// guest writes in them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prop_recolors: Vec<PropRecolor>,
    /// What the system back gesture or button does while one of rekindle's
    /// pages or modals is on top. The guest never receives the back, and a
    /// [`Handler::Plugin`] keeps it as a press on `element`, as a press on
    /// a node would be. Only a [`Handler::Plugin`] is allowed here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<Handler>,
    /// Every corner radius the guest writes, times this. A cell a rule
    /// writes keeps the rule's value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_scale: Option<f32>,
}

/// One cell: a `PropId` and its value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    #[serde(with = "crate::json::prop")]
    pub prop: PropId,
    #[serde(with = "crate::json::value")]
    pub value: Value,
    /// A cell of a mount that the recolours leave as it is, like a colour
    /// of the guest's that its worklet paints over the cell.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
}

impl Cell {
    pub fn new(prop: PropId, value: Value) -> Self {
        Cell {
            prop,
            value,
            fixed: false,
        }
    }
}

/// A subtree rekindle creates once, the first time `under` finds a node in
/// the host's tree, and adds to that node's children: before the first child
/// `before` finds, else after the first child `after` finds, else at the
/// end. When the guest rewrites the children, the root is spliced into the
/// guest's own list, so the host's keyed diff keeps it. A mount is known by
/// its `root`: new work that keeps the root and the place only changes what
/// differs. A node that keeps its id and kind keeps its node in the host's
/// tree, so a text field the user is typing in keeps its focus and caret.
/// When a turn deletes the node the mount is under, the mount is deleted
/// with it and created again the next time `under` finds a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    pub under: Selector,
    /// The child of `under`'s node the root goes after. Matched in the
    /// host's tree. Without one, or when it finds no child, the root goes
    /// last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Selector>,
    /// The child of `under`'s node the root goes before. Matched in the
    /// host's tree, and tried ahead of `after`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Selector>,
    /// The node appended under `under`. One of `nodes`.
    pub root: NodeId,
    /// Every node of the subtree. Ids are [`RESERVED`] and up.
    pub nodes: Vec<MountNode>,
}

/// One node of a [`Mount`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountNode {
    pub id: NodeId,
    #[serde(with = "crate::json::kind")]
    pub kind: ElementKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Cell>,
    /// Nodes of the same mount, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<NodeId>,
    /// What a press on this node does. A press on any of rekindle's nodes
    /// is consumed, with or without a handler, so the guest never receives
    /// an event for a node it didn't create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_press: Option<Handler>,
}

/// What rekindle does with a press on one of its own nodes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Handler {
    /// Count the presses, reply with the count as an `i32`, and write it
    /// into the `prop` cell of `node`, a node of the same mount: `one`
    /// after one press, `many` with `{n}` replaced by the count otherwise.
    /// The cell starts at zero presses.
    Count {
        node: NodeId,
        #[serde(with = "crate::json::prop")]
        prop: PropId,
        one: String,
        many: String,
    },
    /// Hand the press to a plugin. The engine consumes it with no reply and
    /// keeps it for [`Engine::take_presses`](crate::Engine::take_presses),
    /// so the host delivers it on its own thread, as it delivers a click on
    /// any other of the plugin's controls. `surface` says what the control
    /// is to the host (a slot such as `chat-bar.button`), and `element` is
    /// the plugin's id for it.
    Plugin {
        plugin: String,
        surface: String,
        element: String,
    },
}

/// A press on a node with a [`Handler::Plugin`], waiting for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPress {
    pub plugin: String,
    pub surface: String,
    pub element: String,
}

/// Text the user typed in an `input` node of a mount with a
/// [`Handler::Plugin`]: the field's whole text after the edit, or its text
/// when the user pressed Enter or the keyboard's return key in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginText {
    pub press: PluginPress,
    pub text: String,
    /// The user submitted the field rather than edited it.
    pub submit: bool,
}

impl Handler {
    /// What a [`Handler::Count`] writes after `n` presses.
    pub fn count_text(one: &str, many: &str, n: u32) -> String {
        if n == 1 {
            one.to_string()
        } else {
            many.replace("{n}", &n.to_string())
        }
    }
}

/// Cells written on every node `select` finds in the host's tree, in a
/// turn after the guest's own ops. A cell is written again only when the
/// tree holds a different value, which happens when the guest writes its
/// own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Write {
    pub select: Selector,
    pub cells: Vec<Cell>,
}

/// What happens to the guest's nodes `select` finds. Nodes are found in the
/// guest's tree, so a node rekindle dropped or rewrote is still found by
/// what the guest said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowRule {
    pub select: Selector,
    pub action: RowAction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RowAction {
    /// The node and everything under it never reach the host's tree. If it
    /// stops matching, it is rebuilt from the guest's cells. If it starts
    /// matching after the host mounted it, it is removed.
    Drop,
    /// Rewrite `from` to `to` in the node's `prop` string cell, inside the
    /// guest's own op.
    Replace {
        #[serde(with = "crate::json::prop")]
        prop: PropId,
        from: String,
        to: String,
    },
    /// Write cells on the node, as a [`Write`] does.
    Cells(Vec<Cell>),
    /// Colours a node with the guest's `press_look` worklet moves to while
    /// it is pressed, eased as the worklet eases its own. A node without
    /// one is left alone.
    Pressed(Pressed),
    /// The node's `prop` string cell, when it holds one of `to`'s keys, is
    /// written as that key's value: one rule for a table of images by
    /// name. The `prop` of each `image` record in the node's `spans` (a
    /// message's emoji) is written the same way.
    Map {
        #[serde(with = "crate::json::prop")]
        prop: PropId,
        to: std::collections::BTreeMap<String, String>,
    },
    /// Place the node among its siblings by this number, lowest first, as
    /// CSS's `order`: a sibling without one is 0, a mount of rekindle's too,
    /// and siblings with the same number keep the guest's order. A node
    /// that is its parent's only child carries the number up to its parent,
    /// so a button the guest wraps in a slot moves with its slot. The
    /// guest's child list is sorted wherever it reaches the host, and sent
    /// again when the rule changes.
    Order(i32),
    /// Ease the node into a look while it is pressed or selected, through a
    /// `press_look` worklet of rekindle's own on the guest's motion engine.
    /// For a node the guest gives no worklet, such as a row. See [`Eased`].
    Eased(Eased),
    /// Close the room the node kept clear while it is dropped: each
    /// sibling's `margin` edge that faces the node and equals its `width`
    /// or `height` is written as 0. See [`crate::style::rules`].
    CloseGap,
}

/// What moves an [`Eased`] look in and out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EasedBy {
    /// The platform's pressed state of the node, which the engine's
    /// pressed input reports.
    Pressed,
    /// The guest's `accessibilitySelected` on the node or a node above it.
    /// rekindle sets the worklet's value in a Motion op when it changes.
    Selected,
}

/// What [`RowAction::Eased`] draws in its state, and how it moves there.
/// `None` leaves a property alone. Each value of the look at rest that the
/// rule leaves out is the node's own, as the guest last drew it outside the
/// state (or when the node was first found, if it was in the state then),
/// or the state's colour made clear when it has none.
///
/// The node's own cell of each eased property is written at rest, so a
/// change the guest draws at once in the state (a selected row's fill)
/// doesn't show under the eased one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Eased {
    pub by: EasedBy,
    /// The fill, `0xAARRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<u32>,
    /// The border's colour, `0xAARRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<u32>,
    /// The corners' radius, in logical pixels, eased by a second worklet on
    /// the node. A node whose corners differ at rest changes at once, since
    /// the engine moves one radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// A text node's colour, `0xAARRGGBB`. Other nodes keep theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// The look at rest. `None` in a field takes the node's own.
    #[serde(default)]
    pub rest: EasedRest,
    /// How the look moves into the state.
    pub press: Ease,
    /// How it moves back.
    pub release: Ease,
}

impl Eased {
    /// Whether the rule moves anything.
    pub fn moves(&self) -> bool {
        self.moves_shape() || self.color.is_some()
    }

    /// Whether it moves more than a text node's colour.
    pub fn moves_shape(&self) -> bool {
        self.background.is_some()
            || self.border.is_some()
            || self.radius.is_some()
            || self.opacity.is_some()
    }
}

/// The look at rest of an [`Eased`] rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EasedRest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
}

/// What [`RowAction::Pressed`] draws while a node is pressed. `None` leaves
/// the worklet's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pressed {
    /// The fill, `0xAARRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<u32>,
    /// The border's colour, `0xAARRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<u32>,
    /// 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// The corners' radius, and the one at rest where a rule sets it, eased
    /// by a second worklet on the node. A node whose corners differ at rest
    /// changes at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_rest: Option<f32>,
    /// How the look moves in when the node is pressed. `None` keeps the
    /// worklet's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<Ease>,
    /// How they move back when it is let go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<Ease>,
}

impl Pressed {
    /// Whether the rule draws anything.
    pub fn draws(&self) -> bool {
        self.background.is_some()
            || self.border.is_some()
            || self.radius.is_some()
            || self.opacity.is_some()
    }
}

/// How the motion engine moves a value: a timed curve or a spring.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Ease {
    /// `ms` along `easing`, the engine's kind: 0 linear, 1 ease-in-out,
    /// 2 ease-in, 3 ease-out (quadratic), 4 ease-out cubic, 5 the cubic
    /// Bezier `bezier`.
    Curve {
        ms: f32,
        easing: u32,
        #[serde(default)]
        bezier: [f32; 4],
    },
    /// A spring of `stiffness` and `damping` on `mass`.
    Spring {
        mass: f32,
        stiffness: f32,
        damping: f32,
    },
}

impl Ease {
    /// `base` moving this way. Its other half stays as it is, since the
    /// engine reads both.
    pub fn on(
        self,
        mut base: rekindle_wire::motion::worklet::Transition,
    ) -> rekindle_wire::motion::worklet::Transition {
        match self {
            Ease::Curve { ms, easing, bezier } => {
                base.kind = 2;
                base.ms = ms.max(0.0);
                base.easing = easing.min(5);
                base.bezier = bezier;
            }
            Ease::Spring {
                mass,
                stiffness,
                damping,
            } => {
                base.kind = 1;
                base.mass = mass;
                base.stiffness = stiffness;
                base.damping = damping;
            }
        }
        base
    }
}

/// What happens to a press on a guest node `select` finds. The first rule
/// that matches and applies decides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PressRule {
    pub select: Selector,
    pub action: PressAction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PressAction {
    /// The guest never receives the press.
    Drop,
    /// The guest receives the press on the first node this selector finds
    /// instead. If it finds none, the next rule applies.
    Retarget(Selector),
    /// The press is kept for the host as a press on one of rekindle's nodes
    /// with a [`Handler::Plugin`] would be
    /// ([`Engine::take_presses`](crate::Engine::take_presses)). The guest
    /// receives it too when `forward` is set, and never otherwise.
    Plugin {
        plugin: String,
        surface: String,
        element: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        forward: bool,
    },
}

/// An `accessibilityLabel` for each node `select` finds that the guest
/// gave none: `prefix` and the string in the node's `from` cell. A node
/// without that cell gets none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelRule {
    pub select: Selector,
    #[serde(default)]
    pub prefix: String,
    #[serde(with = "crate::json::prop")]
    pub from: PropId,
}

/// Every colour cell of the guest's that holds `from` gets `to` in the
/// host's tree. A cell is one of [`COLOR_PROPS`](crate::COLOR_PROPS) holding
/// an integer colour, `0xAARRGGBB`, and it matches when its red, green and
/// blue are `from` and the cell is one `role` names. The cell's alpha is
/// kept, multiplied by `to`'s. When two recolours have the same `from` and
/// role, the later one applies, and one for the cell's own role applies
/// over one for [`ColorRole::Any`]. A cell a `cells`, `labels` or row rule
/// writes keeps the rule's value.
///
/// Cells are matched in the guest's tree, so a cell the engine recoloured is
/// still found by the colour the guest wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recolor {
    /// `0xRRGGBB`, spelled as six hex digits.
    #[serde(with = "crate::json::rgb")]
    pub from: u32,
    /// `0xRRGGBBAA`, spelled as eight hex digits.
    #[serde(with = "crate::json::rgba")]
    pub to: u32,
    #[serde(default, skip_serializing_if = "ColorRole::is_any")]
    pub role: ColorRole,
}

impl Recolor {
    /// `from` to `to` in every colour cell.
    pub fn new(from: u32, to: u32) -> Recolor {
        Recolor {
            from,
            to,
            role: ColorRole::Any,
        }
    }
}

/// Which colour cells a [`Recolor`] reaches, by what the cell paints. A
/// light theme's text colour can be a dark theme's surface, and in one
/// theme the white of a surface is also the label on a brand button, so a
/// colour alone doesn't say which token a cell holds. The cell it's in
/// does.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ColorRole {
    /// Every colour cell.
    #[default]
    Any,
    /// Surfaces: `background`, `activeBackground`, the scrims and
    /// `elevationColor`, and the fills a press look's worklet paints.
    Fill,
    /// `borderColor`, `focusBorderColor` and `activeBorderColor`.
    Border,
    /// Text and icons: `color`, `tint`, `placeholderColor`,
    /// `selectionColor` and `handleColor`.
    Content,
}

impl ColorRole {
    /// The role of colour cell `prop`, or `None` for a cell that isn't one
    /// of [`COLOR_PROPS`](crate::COLOR_PROPS).
    pub fn of(prop: PropId) -> Option<ColorRole> {
        use rekindle_wire::ids;
        Some(match prop {
            ids::BACKGROUND
            | ids::ACTIVE_BACKGROUND
            | ids::SCRIM
            | ids::SCRIM_COLOR
            | ids::NAV_SCRIM_COLOR
            | ids::ELEVATION_COLOR => ColorRole::Fill,
            ids::BORDER_COLOR | ids::FOCUS_BORDER_COLOR | ids::ACTIVE_BORDER_COLOR => {
                ColorRole::Border
            }
            ids::COLOR
            | ids::TINT
            | ids::PLACEHOLDER_COLOR
            | ids::SELECTION_COLOR
            | ids::HANDLE_COLOR => ColorRole::Content,
            _ => return None,
        })
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `skip_serializing_if` passes a reference"
    )]
    pub(crate) fn is_any(&self) -> bool {
        *self == ColorRole::Any
    }
}

/// The guest's colour cells that are one of `props`, given `to` whatever
/// colour they hold. Where a [`Recolor`] needs the colour a theme gave a
/// surface, this names the cell: `background` is a node's fill in every
/// theme, and the text's colour is `color`, a different cell. A gradient
/// cell has each of its stops replaced as a colour cell would be.
///
/// The cell's alpha is kept, multiplied by `to`'s, and a transparent cell is
/// left alone. With `select`, only the cells of the nodes it finds in the
/// guest's tree are replaced, and a mount's cells never are. With
/// `max_chroma`, only cells whose red, green and blue are at most that far
/// apart, the greys a theme paints its surfaces with, so a coloured fill
/// such as a brand button keeps its colour. When two of these replace the same cell, the later one applies,
/// and either applies over a [`Recolor`]. A cell a `cells`, `labels` or row
/// rule writes keeps the rule's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropRecolor {
    /// Each one of [`COLOR_PROPS`](crate::COLOR_PROPS) or
    /// [`GRADIENT_PROPS`](crate::GRADIENT_PROPS).
    #[serde(with = "crate::json::props")]
    pub props: Vec<PropId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<Selector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_chroma: Option<u8>,
    /// Only opaque cells. A theme's surfaces are opaque, and the
    /// translucent fills drawn over them (a hover, a scrim over an image)
    /// keep their colour.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opaque: bool,
    /// `0xRRGGBBAA`, spelled as eight hex digits.
    #[serde(with = "crate::json::rgba")]
    pub to: u32,
}

impl PropRecolor {
    /// Whether this replaces cell `prop` holding `argb` on a node `select`
    /// finds.
    pub(crate) fn paints(&self, prop: PropId, argb: u32) -> bool {
        self.props.contains(&prop)
            && (!self.opaque || argb >> 24 == 0xff)
            && self.max_chroma.is_none_or(|m| chroma(argb) <= u32::from(m))
    }
}

/// How far apart a colour's red, green and blue are: 0 for a grey.
fn chroma(argb: u32) -> u32 {
    let [_, r, g, b] = argb.to_be_bytes().map(u32::from);
    r.max(g).max(b) - r.min(g).min(b)
}

/// A [`Work`] that can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkError(pub String);

impl fmt::Display for WorkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WorkError {}

impl Mount {
    /// Whether `other` goes in the same place with the same root, so it can
    /// replace this mount in the host's tree node by node.
    pub fn same_place(&self, other: &Mount) -> bool {
        self.under == other.under
            && self.after == other.after
            && self.before == other.before
            && self.root == other.root
            && self
                .nodes
                .iter()
                .find(|n| n.id == self.root)
                .map(|n| &n.kind)
                == other
                    .nodes
                    .iter()
                    .find(|n| n.id == other.root)
                    .map(|n| &n.kind)
    }

    /// Whether `other` is this mount with at most its cells and handlers
    /// changed: the same node, root, ids, kinds and children.
    pub fn same_shape(&self, other: &Mount) -> bool {
        self.under == other.under
            && self.after == other.after
            && self.before == other.before
            && self.root == other.root
            && self.nodes.len() == other.nodes.len()
            && self
                .nodes
                .iter()
                .zip(&other.nodes)
                .all(|(a, b)| a.id == b.id && a.kind == b.kind && a.children == b.children)
    }
}

impl Work {
    /// Read a `Work` from JSON. See [`json`](crate::json) for how cells are
    /// spelled.
    pub fn from_json(json: &str) -> Result<Work, WorkError> {
        let work: Work = serde_json::from_str(json).map_err(|e| WorkError(format!("work: {e}")))?;
        work.check()?;
        Ok(work)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a Work serializes")
    }

    pub fn is_empty(&self) -> bool {
        self.mounts.is_empty()
            && self.cells.is_empty()
            && self.rows.is_empty()
            && self.presses.is_empty()
            && self.labels.is_empty()
            && self.recolors.is_empty()
            && self.prop_recolors.is_empty()
            && self.back.is_none()
            && self.radius_scale.is_none()
    }

    /// Check that the mounts' ids are rekindle's, unique, and refer to each
    /// other.
    pub fn check(&self) -> Result<(), WorkError> {
        let err = |m: String| Err(WorkError(m));
        if matches!(self.back, Some(Handler::Count { .. })) {
            return err("the back handler counts nothing: use a plugin handler".into());
        }
        if let Some(p) = self
            .prop_recolors
            .iter()
            .flat_map(|r| &r.props)
            .find(|p| !crate::COLOR_PROPS.contains(p) && !crate::GRADIENT_PROPS.contains(p))
        {
            return err(format!("{p:?} is not a colour cell"));
        }
        let mut ids = BTreeSet::new();
        for n in self.mounts.iter().flat_map(|m| &m.nodes) {
            if n.id < RESERVED {
                return err(format!(
                    "mount node {} is below the reserved range ({RESERVED:#x})",
                    n.id
                ));
            }
            if !ids.insert(n.id) {
                return err(format!("mount node {} appears twice", n.id));
            }
        }
        for m in &self.mounts {
            let own: BTreeSet<NodeId> = m.nodes.iter().map(|n| n.id).collect();
            if !own.contains(&m.root) {
                return err(format!("mount root {} is not one of its nodes", m.root));
            }
            for n in &m.nodes {
                if let Some(c) = n.children.iter().find(|c| !own.contains(c)) {
                    return err(format!(
                        "mount node {} lists {c}, which is not in its mount",
                        n.id
                    ));
                }
                if let Some(Handler::Count { node, .. }) = &n.on_press
                    && !own.contains(node)
                {
                    return err(format!(
                        "the handler on {} writes {node}, which is not in its mount",
                        n.id
                    ));
                }
            }
        }
        Ok(())
    }
}
