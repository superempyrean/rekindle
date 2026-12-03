//! `rekindle-wire-inject`: rekindle's transforms on a split client's wire.
//!
//! On a wire-split build, every element the guest creates and every cell it
//! writes reaches the host as one op buffer per turn, and every event
//! reaches the guest as one buffer from the host. [`Engine`] rewrites both
//! before the other side sees them, as a [`Work`] value says:
//!
//! - **Mounts.** Subtrees rekindle creates and mounts under a node of the
//!   guest's, last, or before or after a child a selector finds. The root
//!   is spliced into the guest's own Children op when a later turn rewrites
//!   that list, so the host's keyed diff keeps its node across turns. A turn that
//!   deletes the node takes the mount out first, and the mount is created
//!   again under the next node its selector finds. New work that keeps a
//!   mount's root and place changes only what differs, node by node. A
//!   node with a press handler lists `press` in its `on` (320) cell, since
//!   a platform raises only the events a node lists, and a field lists
//!   `changeText` and `submit`.
//! - **Cells.** Cells written by `PropId` on the nodes a selector finds, after
//!   the guest's ops. A cell is written again only when the host's tree holds
//!   a different value, which happens when the guest writes its own.
//! - **Rows.** The guest's nodes a selector finds are dropped (every op on
//!   the node or a node under it is left out of the turn), have a string
//!   cell rewritten inside the guest's own op, or get cells written.
//! - **Presses.** A press on a guest node a selector finds is consumed,
//!   retargeted at another node, or kept for a plugin, and then passed on
//!   to the guest or not. A
//!   press on rekindle's own nodes is always consumed, after its
//!   [`Handler`] runs. A [`Handler::Plugin`] keeps the press for the host to
//!   deliver ([`Engine::take_presses`]).
//! - **Row events.** An event on a list names a row by its index, which the
//!   host counts in its own tree. It is given the guest's index, and a
//!   press on a row of rekindle's own is consumed.
//! - **Back.** While the work has a back handler, the system back reaches
//!   it as a press instead of reaching the guest, so a page of rekindle's
//!   closes before the client's own screen does.
//! - **Labels.** An `accessibilityLabel` for each node the guest left
//!   without one, made from another of its cells.
//! - **Recolours.** A colour the guest writes, replaced in every colour cell
//!   that holds it, the guest's and the mounts', or only in the cells of
//!   one [`ColorRole`]: fills, borders, or text and icons. A theme's tokens
//!   map to these through the palette the guest names ([`theme`]), one
//!   recolour for each token a plugin overrides, limited to the token's
//!   role. A mount written in the client's own palette follows the theme
//!   as the guest's nodes do.
//! - **Prop recolours.** Colour cells replaced by which cell they are,
//!   whatever colour they hold: a node's `background` in any theme. A light
//!   and a dark theme write different colours in the same cell, and one
//!   theme's text colour is the other's surface, so a recolour by value
//!   reaches the wrong cells in one of them. A prop recolour can be limited
//!   to the nodes a selector finds, to greys or to opaque cells, and it
//!   paints gradient stops too.
//!
//! - **Text.** Text put into the guest's text field the user last used, at
//!   its caret, as a `forceValue` ([`Engine::insert_text`], [`compose`]).
//! - **Picks.** After [`Engine::pick`], the next press on one of the guest's
//!   nodes is consumed, and its node's selectors are kept, ranked
//!   ([`Engine::take_pick`], [`pick`]).
//!
//! [`Engine::set_work`] replaces the work while turns go through. Cells the
//! old work wrote and the new one doesn't are set back to the guest's own
//! values in the next turn. A mount the new work leaves out is taken out of
//! the host's tree in the next turn, and a new one is created.
//! [`Engine::flush`] makes that turn when the guest has none to send.
//!
//! [`Engine`] keeps two trees: the guest's, from the turns as the guest sent
//! them, and a mirror of the host's, from the turns it rewrote. Rows,
//! presses and labels are matched in the guest's tree, so a dropped or
//! rewritten node is still found by what the guest said. Mounts and cells are
//! placed from the mirror.
//!
//! The turns are `rekindle_wire::turn` and the events
//! `rekindle_wire::event`, both read from Phoenix's Android host. A
//! `ChildEdits` op of the guest's is read as the Children op it amounts to,
//! and a turn the engine rewrites carries whole child lists and no tag-12
//! values, since each names a words list by its place in the buffer. Host
//! frames and UI events other than an event on a node pass unchanged. A
//! BATCH frame's UI events are filtered one by one as a bare event would
//! be, and the frames beside them in the batch pass.
//!
//! # Modelled
//!
//! The node ids rekindle takes ([`RESERVED`] and up) assume the guest never
//! reaches them. The real client should supply how its guest allocates ids,
//! or a range the host never hands out.

pub mod compose;
mod json;
mod painted;
pub mod pick;
mod select;
pub mod style;
mod switches;
pub mod theme;
pub mod tooltip;
mod work;

use std::collections::{BTreeMap, BTreeSet};

use rekindle_wire::a11y::ids as a11y;
use rekindle_wire::event::{self, Event, UiEvent};
use rekindle_wire::frame::{self, Frame};
use rekindle_wire::motion::ids::WORKLET;
use rekindle_wire::motion::worklet::{PressLook, Sampled, Worklet};
use rekindle_wire::turn::{ON, SPANS, create_props};
use rekindle_wire::{DecodeError, ElementKind, NodeId, NodeOp, PropId, Tree, Turn, Value};

pub use compose::{
    CHANGE_TEXT, Composer, FORCE_VALUE, Field, Found, Inserted, SELECTION_CHANGE, Typed, VALUE,
};
pub use pick::{Basis, Candidate, Pick};
pub use select::{Selector, TEXT};
pub use switches::{NodeCells, Switch, SwitchState, Switches};
pub use work::{
    Cell, ColorRole, Ease, Eased, EasedBy, EasedRest, Handler, LabelRule, Mount, MountNode,
    PluginPress, PluginText, PressAction, PressRule, Pressed, PropRecolor, Recolor, RowAction,
    RowRule, Work, WorkError, Write,
};

/// The first of the node ids rekindle takes for its own nodes.
pub const RESERVED: NodeId = 0xF000_0000;

/// The motion engine's values rekindle takes for its [`RowAction::Eased`]
/// worklets: two a node, from this one on. The engine keeps a table as long
/// as the highest value in use, about 290 bytes a value, and takes none at
/// 65536 or above. The guest numbers its own from 1 up and reuses them, and
/// its screens use a few hundred.
pub const EASED_VALUES: u32 = 0x1800;
/// How many nodes ease at once. A node past them changes at once.
pub const EASED_NODES: u32 = 1024;
/// The value every eased worklet's scale reads, which never moves.
const EASED_SCALE: u32 = EASED_VALUES - 1;
/// The kind of worklet that eases a node's radius, beside the one in its
/// `worklet` cell. The platform's kinds are 0 to 2.
const RADIUS_KIND: u32 = 0x524b;

/// A field's second submit within this long of its first is dropped.
const SUBMIT_AGAIN: std::time::Duration = std::time::Duration::from_millis(400);

/// The cells a [`Recolor`] or [`PropRecolor`] reads and writes: every
/// recolour id that holds one colour.
pub const COLOR_PROPS: &[PropId] = &[
    rekindle_wire::ids::BACKGROUND,
    rekindle_wire::ids::COLOR,
    rekindle_wire::ids::BORDER_COLOR,
    rekindle_wire::ids::TINT,
    rekindle_wire::ids::SCRIM,
    rekindle_wire::ids::SCRIM_COLOR,
    rekindle_wire::ids::FOCUS_BORDER_COLOR,
    rekindle_wire::ids::ELEVATION_COLOR,
    rekindle_wire::ids::NAV_SCRIM_COLOR,
    rekindle_wire::ids::PLACEHOLDER_COLOR,
    rekindle_wire::ids::SELECTION_COLOR,
    rekindle_wire::ids::HANDLE_COLOR,
    rekindle_wire::ids::ACTIVE_BACKGROUND,
    rekindle_wire::ids::ACTIVE_BORDER_COLOR,
];

/// The gradient cells a [`PropRecolor`] can also name. It paints each of
/// the gradient's colour stops as it would a colour cell, so a fade from a
/// surface to transparent stays a fade.
pub const GRADIENT_PROPS: &[PropId] = &[
    rekindle_wire::ids::BACKGROUND_GRADIENT,
    rekindle_wire::ids::TEXT_GRADIENT,
];

/// The `colors` field of a gradient written as an object.
const COLORS: PropId = PropId(577);

/// A colour as the wire carries it, an integer `0xAARRGGBB`, from
/// `0xRRGGBBAA`.
pub fn rgba(hex: u32) -> Value {
    Value::color(hex.rotate_right(8))
}

/// What [`Engine::event`] does with an event.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// The guest receives it as the host raised it.
    Pass,
    /// The guest receives this event instead.
    Replace(Event),
    /// The guest never receives it. If the event pressed one of rekindle's
    /// nodes with a handler, the value is the handler's reply. Phoenix's
    /// dispatch returns no data for an event, so the reply is rekindle's
    /// own model, which the mock's guest reads.
    Consume(Option<Value>),
    /// The guest receives this BATCH frame instead: the one it was sent,
    /// with each UI event in it dropped or replaced. A handler's reply to
    /// an event inside a batch isn't sent, since a dispatch has one reply
    /// slot and the batch's other entries still reach the guest.
    Batch(Vec<u8>),
}

/// Rewrites a guest's turns and the host's events, as its [`Work`] says.
/// See the crate docs.
pub struct Engine {
    work: Work,
    /// The tree as the guest's own turns would leave it.
    guest: Tree,
    /// The host's tree as the rewritten turns leave it.
    mirror: Tree,
    /// The roots of the mounts that have been created.
    created: BTreeSet<NodeId>,
    /// Mounts an earlier work made, to take out of the host's tree in the
    /// next turn.
    unmount: Vec<Mount>,
    /// The roots of mounts the work changed the shape of, to bring in line
    /// node by node in the next turn.
    reshape: BTreeSet<NodeId>,
    /// The text of each of rekindle's fields the user typed in, as its last
    /// edit left it.
    typed_in: BTreeMap<NodeId, String>,
    /// The field of rekindle's that has the keyboard focus.
    own_focus: Option<NodeId>,
    /// The field of rekindle's last submitted, when, and its text.
    submitted: Option<(NodeId, std::time::Instant, String)>,
    /// The node whose tooltip is open ([`tooltip`]).
    tooltip: Option<NodeId>,
    /// Set when an event of rekindle's own changed the work.
    redraw: bool,
    /// The keyboard's height and the top inset in dp, from the last
    /// `insets` event.
    keyboard: f32,
    top: f32,
    /// Presses on nodes with a [`Handler::Plugin`], for the host.
    presses: Vec<PluginPress>,
    /// Text typed in rekindle's own fields since the last [`Engine::take_texts`].
    texts: Vec<PluginText>,
    /// The guest's nodes kept out of the host's tree.
    dropped: BTreeSet<NodeId>,
    /// The guest's nodes whose children an order rule placed in the last
    /// turn.
    ordered: BTreeSet<NodeId>,
    /// The place each node the order rules place has this turn, for the
    /// lists the mounts are spliced into.
    orders: BTreeMap<NodeId, i32>,
    /// The cells each of rekindle's nodes should hold.
    cells: BTreeMap<NodeId, Vec<(PropId, Value)>>,
    /// Presses each handler has counted.
    counts: BTreeMap<NodeId, u32>,
    /// Cells an earlier work wrote, to set back to the guest's values unless
    /// the current work writes them.
    restore: BTreeSet<(NodeId, PropId)>,
    /// The cells the rules wrote in the last turn. One a rule no longer
    /// writes, because its node stopped matching (a row that is no longer
    /// selected), goes back to the guest's value.
    ruled: BTreeSet<(NodeId, PropId)>,
    /// The guest's text fields.
    fields: compose::Fields,
    /// Ops of rekindle's own on the guest's nodes, for the next turn.
    pending: Vec<NodeOp>,
    composer: Composer,
    /// Slash commands sent from a field, for the host.
    typed: Vec<Typed>,
    /// The last event of each name on one of the guest's nodes, with its
    /// place among all the events the engine saw.
    last: BTreeMap<PropId, (u64, Event)>,
    /// How many events the engine has seen.
    events: u64,
    /// Set by [`Engine::pick`] until a press arrives.
    picking: bool,
    picked: Option<Pick>,
    /// The guest's nodes a [`RowAction::Eased`] rule eases.
    eased: BTreeMap<NodeId, EasedNode>,
    /// Pairs of values freed by nodes that no longer ease, and the next
    /// pair never handed out.
    eased_free: Vec<u32>,
    eased_next: u32,
    /// The worklet that eases a node's radius, by node, as the engine last
    /// bound it.
    radii: BTreeMap<NodeId, Sampled>,
    /// The colours the guest's worklets paint from the engine's values.
    painted: painted::Painted,
}

/// The cells rekindle writes on a node.
type Cells = Vec<(PropId, Value)>;
/// The cells rekindle writes, a later one over an earlier.
type Writes = Vec<(NodeId, Cells)>;

/// A node a [`RowAction::Eased`] rule finds in a turn: the rule, whether
/// the node is in its state (for a selection), its look outside the eased
/// rules, whether it is a text node, and the guest's own `viewMotion`.
struct EasedFind {
    node: NodeId,
    eased: Eased,
    on: Option<bool>,
    own: EasedRest,
    /// Its corners have one radius at rest, so the radius can ease.
    round: bool,
    text: bool,
    view_motion: Option<Vec<u32>>,
}

/// A node a [`RowAction::Eased`] rule eases: the first of its two values
/// (the state, 0 or 1, and the look that eases after it), whether it was in
/// its state when the engine last set the first, and its look outside the
/// state as the guest last drew it there.
#[derive(Clone, Copy, Debug, Default)]
struct EasedNode {
    values: u32,
    on: bool,
    own: EasedRest,
}

impl Engine {
    pub fn new(work: Work) -> Result<Engine, WorkError> {
        work.check()?;
        let mut engine = Engine {
            work,
            guest: Tree::new(),
            mirror: Tree::new(),
            created: BTreeSet::new(),
            unmount: Vec::new(),
            reshape: BTreeSet::new(),
            typed_in: BTreeMap::new(),
            own_focus: None,
            submitted: None,
            tooltip: None,
            redraw: false,
            keyboard: 0.0,
            top: 0.0,
            presses: Vec::new(),
            texts: Vec::new(),
            dropped: BTreeSet::new(),
            ordered: BTreeSet::new(),
            orders: BTreeMap::new(),
            cells: BTreeMap::new(),
            counts: BTreeMap::new(),
            restore: BTreeSet::new(),
            ruled: BTreeSet::new(),
            fields: compose::Fields::default(),
            pending: Vec::new(),
            composer: Composer::default(),
            typed: Vec::new(),
            last: BTreeMap::new(),
            events: 0,
            picking: false,
            picked: None,
            eased: BTreeMap::new(),
            eased_free: Vec::new(),
            eased_next: EASED_VALUES,
            radii: BTreeMap::new(),
            painted: painted::Painted::default(),
        };
        engine.mount_cells();
        Ok(engine)
    }

    /// Set the cells of the mounts' nodes from the work, recoloured, with
    /// each count handler's count in its cell.
    fn mount_cells(&mut self) {
        let to = self.recolor_map();
        // A prop recolour's selector finds the guest's nodes, so only the
        // ones without one reach a mount.
        let roles: Vec<&PropRecolor> = self
            .work
            .prop_recolors
            .iter()
            .rev()
            .filter(|r| r.select.is_none())
            .collect();
        self.cells = self
            .work
            .mounts
            .iter()
            .flat_map(|m| &m.nodes)
            .map(|n| {
                let cells = n
                    .cells
                    .iter()
                    .map(|c| {
                        let value = if c.fixed {
                            None
                        } else {
                            prop_recolor_cell(c.prop, &c.value, roles.iter().copied())
                                .or_else(|| recolor_cell(c.prop, &c.value, &to))
                        };
                        (c.prop, value.unwrap_or_else(|| c.value.clone()))
                    })
                    .collect();
                (n.id, cells)
            })
            .collect();
        let handlers: Vec<NodeId> = self.handlers().map(|(id, _)| id).collect();
        for id in handlers {
            self.show_count(id);
        }
    }

    pub fn work(&self) -> &Work {
        &self.work
    }

    /// Replace the work. The trees and the counts stay. Cells the old
    /// work's rules wrote and the new one's don't go back to the guest's
    /// values in the next turn. A replaced text goes back only when the
    /// guest writes the cell again.
    ///
    /// A mount the new work keeps with the same shape stays in the host's
    /// tree, and only its cells change. One it keeps in the same place with
    /// another shape is brought in line in the next turn: its nodes the new
    /// shape drops are deleted, its new nodes created, and each child list
    /// that differs written again, so a node that keeps its id and kind
    /// keeps its node in the host. A mount the new work leaves out, or moves,
    /// is taken out in the next turn: its root out of its parent's children,
    /// then a Delete of its nodes. A new mount is created as in the first
    /// turn.
    pub fn set_work(&mut self, mut work: Work) -> Result<(), WorkError> {
        if !tooltip::attach(&mut work, self.tooltip) {
            self.tooltip = None;
        }
        work.check()?;
        let before = self.rule_writes();
        self.restore.extend(
            before
                .into_iter()
                .flat_map(|(n, cells)| cells.into_iter().map(move |(p, _)| (n, p))),
        );
        for old in &self.work.mounts {
            if let Some(new) = work.mounts.iter().find(|m| m.same_shape(old)) {
                // Cells the kept mount no longer writes go to null.
                for (o, n) in old.nodes.iter().zip(&new.nodes) {
                    for c in &o.cells {
                        if !n.cells.iter().any(|x| x.prop == c.prop) {
                            self.restore.insert((o.id, c.prop));
                        }
                    }
                }
                continue;
            }
            if let Some(new) = work.mounts.iter().find(|m| m.same_place(old))
                && self.created.contains(&old.root)
            {
                self.reshape.insert(old.root);
                for n in old
                    .nodes
                    .iter()
                    .filter(|o| new.nodes.iter().all(|n| n.id != o.id))
                {
                    self.counts.remove(&n.id);
                    self.typed_in.remove(&n.id);
                }
                continue;
            }
            if self.created.remove(&old.root) {
                self.unmount.push(old.clone());
            }
            self.reshape.remove(&old.root);
            for n in &old.nodes {
                self.counts.remove(&n.id);
                self.typed_in.remove(&n.id);
            }
        }
        let value = |cells: &BTreeMap<NodeId, Vec<(PropId, Value)>>, n: &NodeId| {
            cells
                .get(n)
                .and_then(|c| c.iter().find(|(p, _)| *p == compose::VALUE))
                .map(|(_, v)| v.clone())
        };
        let before = self.cells.clone();
        self.work = work;
        self.mount_cells();
        // A field whose text the work sets anew holds that text, whatever
        // the user typed in it before.
        let cells = &self.cells;
        self.typed_in
            .retain(|n, _| value(&before, n) == value(cells, n));
        Ok(())
    }

    /// The presses on nodes with a [`Handler::Plugin`] since the last call,
    /// in order.
    pub fn take_presses(&mut self) -> Vec<PluginPress> {
        std::mem::take(&mut self.presses)
    }

    /// The text typed in `input` nodes with a [`Handler::Plugin`] since the
    /// last call, in order, each the field's whole text after the edit, and
    /// the fields submitted, each with its text.
    pub fn take_texts(&mut self) -> Vec<PluginText> {
        std::mem::take(&mut self.texts)
    }

    /// Give one of rekindle's nodes the keyboard focus, as the guest focuses
    /// its own fields, in the next turn or [`Engine::flush`].
    pub fn focus(&mut self, node: NodeId) {
        self.pending.push(NodeOp::Focus { node: Some(node) });
    }

    /// The keyboard's height in dp, as the last `insets` event the platform
    /// raised gave it: 0 while it is down.
    pub fn keyboard(&self) -> f32 {
        self.keyboard
    }

    /// The window's top inset in dp, the status bar's, as the last `insets`
    /// event gave it.
    pub fn top_inset(&self) -> f32 {
        self.top
    }

    /// The field of rekindle's the user is typing in: the last one the
    /// platform reported a focus on, until its blur, while it is still one
    /// of the work's.
    pub fn own_focus(&self) -> Option<NodeId> {
        self.own_focus.filter(|n| {
            self.work
                .mounts
                .iter()
                .flat_map(|m| &m.nodes)
                .any(|x| x.id == *n)
        })
    }

    /// The text of one of rekindle's fields: what the user last typed in it,
    /// else the `value` its mount gives it.
    fn field_text(&self, node: NodeId) -> String {
        if let Some(t) = self.typed_in.get(&node) {
            return t.clone();
        }
        match self
            .cells
            .get(&node)
            .and_then(|c| c.iter().find(|(p, _)| *p == compose::VALUE))
        {
            Some((_, Value::Str(s))) => s.clone(),
            _ => String::new(),
        }
    }

    /// Put `text` at the caret of the guest's text field the user last
    /// focused or typed in, over its selection, or else the one the guest
    /// focused, the composer's field, or the only one on screen. The
    /// field's new text goes out as a `forceValue` in the next turn, or in
    /// [`Engine::flush`]. `None` when no field is found.
    pub fn insert_text(&mut self, text: &str) -> Option<Inserted> {
        let (node, found) = self.text_field()?;
        let force = self.fields.insert(node, text);
        self.write_force(node, &force);
        Some(Inserted { node, found, force })
    }

    /// The field [`Engine::insert_text`] would put text in.
    pub fn text_field(&self) -> Option<(NodeId, Found)> {
        self.fields
            .target(&self.guest, self.composer.field.as_ref())
    }

    /// Replace `field`'s text with `text`, the caret at its end, as
    /// [`Engine::insert_text`] writes it.
    pub fn set_text(&mut self, field: NodeId, text: &str) -> rekindle_wire::text::ForceValue {
        let force = self.fields.set(field, text);
        self.write_force(field, &force);
        force
    }

    fn write_force(&mut self, node: NodeId, force: &rekindle_wire::text::ForceValue) {
        self.pending.push(NodeOp::Update {
            node,
            props: vec![(FORCE_VALUE, force.to_value())],
        });
    }

    /// Describe the composer: its field, its send button and the slash
    /// commands the host runs.
    pub fn set_composer(&mut self, composer: Composer) {
        self.composer = composer;
    }

    /// Consume the next press or tap on one of the guest's nodes, and make
    /// selectors for its node ([`pick::pick`]), for [`Engine::take_pick`].
    /// The guest never receives the press. A pick that hasn't been taken
    /// is dropped.
    pub fn pick(&mut self) {
        self.picking = true;
        self.picked = None;
    }

    /// Stop waiting for a press after [`Engine::pick`].
    pub fn cancel_pick(&mut self) {
        self.picking = false;
    }

    /// Whether [`Engine::pick`] is waiting for a press.
    pub fn picking(&self) -> bool {
        self.picking
    }

    /// The selectors made for the press after [`Engine::pick`], once it
    /// arrived.
    pub fn take_pick(&mut self) -> Option<Pick> {
        self.picked.take()
    }

    /// Selectors for one of the guest's nodes, as a press on it would make
    /// them.
    pub fn pick_node(&self, node: NodeId) -> Option<Pick> {
        pick::pick(&self.guest, node)
    }

    /// The first of the guest's nodes `sel` matches, in id order.
    pub fn find(&self, sel: &Selector) -> Option<NodeId> {
        select::View::new(&self.guest).first(sel)
    }

    /// The last event named `name` the host raised on one of the guest's
    /// nodes, whatever was done with it: the `rowLongPress` that opened a
    /// menu, say.
    pub fn last_event(&self, name: PropId) -> Option<&Event> {
        self.last.get(&name).map(|(_, ev)| ev)
    }

    /// The latest of the last events of `names`, and its place among all
    /// the events the engine saw: the long press or the accessibility
    /// action that opened a menu, whichever came last.
    pub fn last_of(&self, names: &[PropId]) -> Option<(u64, &Event)> {
        names
            .iter()
            .filter_map(|n| self.last.get(n))
            .max_by_key(|(at, _)| *at)
            .map(|(at, ev)| (*at, ev))
    }

    /// The slash commands sent since the last call, in order.
    pub fn take_typed(&mut self) -> Vec<Typed> {
        std::mem::take(&mut self.typed)
    }

    /// The slash command a press on the send button or a field's `submit`
    /// sends, if the host runs it.
    fn typed_command(&self, ev: &Event) -> Option<Typed> {
        if self.composer.commands.is_empty() {
            return None;
        }
        let field = if ev.name == event::names::SUBMIT && self.fields.text(ev.node).is_some() {
            ev.node
        } else if ev.is_press()
            && let Some(send) = &self.composer.send
            && select::View::new(&self.guest).matches(ev.node, send)
        {
            self.fields
                .target(&self.guest, self.composer.field.as_ref())?
                .0
        } else {
            return None;
        };
        let text = self.fields.text(field)?;
        self.composer.command(text)?;
        Some(Typed {
            field,
            text: text.trim().to_string(),
        })
    }

    /// The guest's text fields, by node.
    pub fn fields(&self) -> &BTreeMap<NodeId, Field> {
        self.fields.all()
    }

    /// The tree as the guest's own turns leave it.
    pub fn guest(&self) -> &Tree {
        &self.guest
    }

    /// The tree as the host holds it after the turns this rewrote.
    pub fn mirror(&self) -> &Tree {
        &self.mirror
    }

    /// The guest's nodes the last turn left out of the host's tree.
    pub fn dropped(&self) -> &BTreeSet<NodeId> {
        &self.dropped
    }

    /// Presses the handler on `node` has counted.
    pub fn count(&self, node: NodeId) -> u32 {
        self.counts.get(&node).copied().unwrap_or(0)
    }

    fn handlers(&self) -> impl Iterator<Item = (NodeId, &Handler)> {
        self.work
            .mounts
            .iter()
            .flat_map(|m| &m.nodes)
            .filter_map(|n| n.on_press.as_ref().map(|h| (n.id, h)))
    }

    /// Write the count of the handler on `id` into the cell it shows it in.
    fn show_count(&mut self, id: NodeId) {
        let n = self.count(id);
        let Some(Handler::Count {
            node,
            prop,
            one,
            many,
        }) = self
            .handlers()
            .find(|(h, _)| *h == id)
            .map(|(_, h)| h.clone())
        else {
            return;
        };
        let value = Value::Str(Handler::count_text(&one, &many, n));
        let cells = self.cells.entry(node).or_default();
        match cells.iter_mut().find(|(p, _)| *p == prop) {
            Some((_, v)) => *v = value,
            None => cells.push((prop, value)),
        }
    }

    /// Whether an event of rekindle's own changed the work since the last
    /// call, so the host has a turn of rekindle's own to flush.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// Decide what happens to one event before the guest sees it. A UI
    /// event that isn't on a node passes, and so does a host frame other
    /// than a BATCH. In a BATCH, each UI event is decided as it would be on
    /// its own, and a batch left with no entries is consumed.
    pub fn event(&mut self, bytes: &[u8]) -> Result<Verdict, DecodeError> {
        if event::is_ui(bytes) {
            return self.ui_event(bytes);
        }
        if bytes.first() != Some(&frame::BATCH) {
            return Ok(Verdict::Pass);
        }
        let batch = Frame::from_bytes(bytes)?;
        let mut entries: Vec<Vec<u8>> = Vec::new();
        let mut changed = false;
        for entry in batch.batch()? {
            match self.event(entry)? {
                Verdict::Pass => entries.push(entry.to_vec()),
                Verdict::Replace(ev) => {
                    entries.push(ev.to_bytes());
                    changed = true;
                }
                Verdict::Batch(inner) => {
                    entries.push(inner);
                    changed = true;
                }
                Verdict::Consume(_) => changed = true,
            }
        }
        if !changed {
            return Ok(Verdict::Pass);
        }
        if entries.is_empty() {
            return Ok(Verdict::Consume(None));
        }
        let body = frame::batch_body(entries.iter().map(Vec::as_slice));
        Ok(Verdict::Batch(Frame { body, ..batch }.to_bytes()))
    }

    /// A long press on a node with a hint opens its tooltip, and the
    /// tooltip's `dismiss` closes it. Whether `ev` was one of those.
    fn tooltip_event(&mut self, ev: &Event) -> bool {
        let open = if ev.node == tooltip::POPOVER && ev.name == event::names::DISMISS {
            Some(None)
        } else if ev.name == event::names::LONG_PRESS
            && self
                .work
                .mounts
                .iter()
                .flat_map(|m| &m.nodes)
                .any(|n| n.id == ev.node && tooltip::hint_of(n).is_some())
        {
            Some(Some(ev.node))
        } else {
            None
        };
        let Some(open) = open else {
            return false;
        };
        self.tooltip = open;
        let _ = self.set_work(self.work.clone());
        self.redraw = true;
        true
    }

    /// A UI event on one of rekindle's own nodes: its handler runs, and the
    /// guest never receives it.
    fn own_event(&mut self, ev: &Event) -> Verdict {
        if self.tooltip_event(ev) {
            return Verdict::Consume(None);
        }
        let handler = self
            .handlers()
            .find(|(id, _)| *id == ev.node)
            .map(|(_, h)| h.clone());
        match handler {
            Some(Handler::Count { .. }) if ev.is_press() => {
                let n = self.count(ev.node).saturating_add(1);
                self.counts.insert(ev.node, n);
                self.show_count(ev.node);
                return Verdict::Consume(Some(Value::I32(i32::try_from(n).unwrap_or(i32::MAX))));
            }
            // A sheet's `dismiss` (the user dragged it down or tapped its
            // scrim) is its press.
            Some(Handler::Plugin {
                plugin,
                surface,
                element,
            }) if ev.is_press() || ev.name == event::names::DISMISS => {
                self.presses.push(PluginPress {
                    plugin,
                    surface,
                    element,
                });
            }
            // A slider's new value, as text.
            Some(Handler::Plugin {
                plugin,
                surface,
                element,
            }) if ev.name == event::names::CHANGE => {
                if let Some(text) = value_text(&ev.value) {
                    self.texts.push(PluginText {
                        press: PluginPress {
                            plugin,
                            surface,
                            element,
                        },
                        text,
                        submit: false,
                    });
                }
            }
            Some(Handler::Plugin {
                plugin,
                surface,
                element,
            }) if ev.name == compose::CHANGE_TEXT => {
                if let Some(text) = compose::changed_text(&ev.value) {
                    self.typed_in.insert(ev.node, text.clone());
                    self.texts.push(PluginText {
                        press: PluginPress {
                            plugin,
                            surface,
                            element,
                        },
                        text,
                        submit: false,
                    });
                }
            }
            Some(Handler::Plugin {
                plugin,
                surface,
                element,
            }) if ev.name == event::names::SUBMIT => {
                // Android raises a hardware Enter's submit on the key's
                // press and again on its release, by when the plugin may
                // have emptied the field. A second submit that soon, of the
                // same text or of nothing, is that one.
                let now = std::time::Instant::now();
                let text = self.field_text(ev.node);
                let again = self.submitted.as_ref().is_some_and(|(node, at, last)| {
                    *node == ev.node
                        && now.duration_since(*at) < SUBMIT_AGAIN
                        && (text.is_empty() || text == *last)
                });
                self.submitted = Some((ev.node, now, text.clone()));
                if again {
                    return Verdict::Consume(None);
                }
                self.texts.push(PluginText {
                    press: PluginPress {
                        plugin,
                        surface,
                        element,
                    },
                    text,
                    submit: true,
                });
            }
            Some(Handler::Plugin { .. }) if ev.name == event::names::FOCUS => {
                self.own_focus = Some(ev.node);
            }
            Some(Handler::Plugin { .. })
                if ev.name == event::names::BLUR && self.own_focus == Some(ev.node) =>
            {
                self.own_focus = None;
            }
            _ => {}
        }
        Verdict::Consume(None)
    }

    /// [`Engine::event`] for one UI event.
    fn ui_event(&mut self, bytes: &[u8]) -> Result<Verdict, DecodeError> {
        let ev = match UiEvent::from_bytes(bytes)? {
            UiEvent::Node(ev) => ev,
            UiEvent::Back => return Ok(self.back()),
            UiEvent::Insets(i) => {
                self.keyboard = i.keyboard.max(0.0);
                self.top = i.top.max(0.0);
                return Ok(Verdict::Pass);
            }
            _ => return Ok(Verdict::Pass),
        };
        if ev.node >= RESERVED {
            return Ok(self.own_event(&ev));
        }
        if self.picking && (ev.is_press() || ev.name == event::names::TAP) {
            self.picking = false;
            self.picked = pick::pick(&self.guest, ev.node);
            return Ok(Verdict::Consume(None));
        }
        let row = self.row_event(&ev);
        let ev = match &row {
            Row::Same => ev,
            Row::Own => return Ok(Verdict::Consume(None)),
            Row::At(at) => at.clone(),
        };
        self.events += 1;
        self.last.insert(ev.name, (self.events, ev.clone()));
        if let Some(typed) = self.typed_command(&ev) {
            self.typed.push(typed);
            return Ok(Verdict::Consume(None));
        }
        if !ev.is_press() {
            self.fields.on_event(&ev);
            return Ok(match row {
                Row::At(at) => Verdict::Replace(at),
                _ => Verdict::Pass,
            });
        }
        let guest = select::View::new(&self.guest);
        for rule in &self.work.presses {
            if !guest.matches(ev.node, &rule.select) {
                continue;
            }
            match &rule.action {
                PressAction::Drop => return Ok(Verdict::Consume(None)),
                PressAction::Retarget(to) => {
                    if let Some(target) = guest.first(to) {
                        return Ok(Verdict::Replace(Event { node: target, ..ev }));
                    }
                }
                PressAction::Plugin {
                    plugin,
                    surface,
                    element,
                    forward,
                } => {
                    self.presses.push(PluginPress {
                        plugin: plugin.clone(),
                        surface: surface.clone(),
                        element: element.clone(),
                    });
                    return Ok(if *forward {
                        Verdict::Pass
                    } else {
                        Verdict::Consume(None)
                    });
                }
            }
        }
        Ok(Verdict::Pass)
    }

    /// The row a list's event names, as the guest counts it. The host
    /// counts the rows of its own tree, which holds rekindle's mounts and
    /// lacks the nodes rekindle took out, from the list's `first`.
    fn row_event(&self, ev: &Event) -> Row {
        let (Some(index), Some(first)) = (PropId::from_name("index"), PropId::from_name("first"))
        else {
            return Row::Same;
        };
        let Value::Object(fields) = &ev.value else {
            return Row::Same;
        };
        let Some(Value::I32(at)) = fields.iter().find(|(p, _)| *p == index).map(|(_, v)| v) else {
            return Row::Same;
        };
        let (Some(guest), Some(host)) = (self.guest.node(ev.node), self.mirror.node(ev.node))
        else {
            return Row::Same;
        };
        if guest.kind != ElementKind::LIST || guest.children == host.children {
            return Row::Same;
        }
        let first = match self.guest.props().get(ev.node, first) {
            Some(Value::I32(n)) => *n,
            _ => 0,
        };
        let Some(row) = usize::try_from(at - first)
            .ok()
            .and_then(|i| host.children.get(i))
        else {
            return Row::Same;
        };
        let Some(i) = guest.children.iter().position(|c| c == row) else {
            return Row::Own;
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_possible_wrap,
            reason = "a row index"
        )]
        let to = first + i as i32;
        if to == *at {
            return Row::Same;
        }
        let mut ev = ev.clone();
        if let Value::Object(fields) = &mut ev.value {
            for (p, v) in fields {
                if *p == index {
                    *v = Value::I32(to);
                }
            }
        }
        Row::At(ev)
    }

    /// The system back: consumed and kept as a press while the work has a
    /// back handler, else passed to the guest.
    fn back(&mut self) -> Verdict {
        match &self.work.back {
            Some(Handler::Plugin {
                plugin,
                surface,
                element,
            }) => {
                self.presses.push(PluginPress {
                    plugin: plugin.clone(),
                    surface: surface.clone(),
                    element: element.clone(),
                });
                Verdict::Consume(None)
            }
            _ => Verdict::Pass,
        }
    }

    /// Rewrite one turn's bytes. `None` when the turn goes through unchanged.
    pub fn filter(&mut self, guest: &[u8]) -> Result<Option<Vec<u8>>, DecodeError> {
        let mut decoded = Turn::from_bytes(guest)?;
        // Dropping or adding ops would move the words lists a tag 12 names.
        decoded.own_words()?;
        let original = self.guest.resolve(&decoded)?;
        self.guest.apply(&original);
        self.fields.on_turn(&original, &self.guest);
        self.watch_painted(&original);
        Ok(self.rewrite(&original))
    }

    /// A turn of rekindle's own, for when the work changed and the guest
    /// has nothing to send: the ops that bring the host's tree in line with
    /// the work, as the guest's next turn would carry them. `None` when the
    /// host's tree already is. A host applies it as it applies the guest's
    /// turns, so it goes through the guest's transport like one.
    pub fn flush(&mut self) -> Option<Vec<u8>> {
        self.rewrite(&Turn::new())
    }

    /// The guest's turn `original`, already applied to the guest's tree, as
    /// the host should receive it. `None` when that is unchanged.
    fn rewrite(&mut self, original: &Turn) -> Option<Vec<u8>> {
        let mut turn = self.intercept(original);
        self.paint_motion(&mut turn);
        let mut front = self.unmount();
        front.append(&mut self.reshape());
        front.append(&mut self.orphans(&turn));
        self.mirror.apply(&turn);
        let (mut created, mut back) = self.inject(&mut turn);
        front.append(&mut created);
        front.append(&mut turn.ops);
        front.append(&mut back);
        let mut pending = std::mem::take(&mut self.pending);
        self.mirror.apply(&Turn {
            ops: pending.clone(),
        });
        front.append(&mut pending);
        if front == original.ops {
            return None;
        }
        Some(Turn { ops: front }.to_bytes())
    }

    /// The guest's nodes the row rules drop, the rewrites they make and the
    /// order they give nodes, as the guest's tree stands.
    fn row_rules(&self) -> (BTreeSet<NodeId>, Vec<Rewrite<'_>>, BTreeMap<NodeId, i32>) {
        let guest = select::View::new(&self.guest);
        let mut drop = BTreeSet::new();
        let mut rewrites = Vec::new();
        let mut orders = BTreeMap::new();
        for rule in &self.work.rows {
            match &rule.action {
                RowAction::Drop => {
                    for n in guest.select(&rule.select) {
                        guest.subtree(n, &mut drop);
                    }
                }
                RowAction::Replace { prop, from, to } => rewrites.push(Rewrite {
                    nodes: guest.select(&rule.select).into_iter().collect(),
                    prop: *prop,
                    from,
                    to,
                }),
                RowAction::Order(n) => {
                    for node in guest.select(&rule.select) {
                        orders.insert(placed(&guest, node), *n);
                    }
                }
                RowAction::Cells(_)
                | RowAction::Pressed(_)
                | RowAction::Map { .. }
                | RowAction::Eased(_)
                | RowAction::CloseGap => {}
            }
        }
        (drop, rewrites, orders)
    }

    /// The guest's turn with the dropped nodes taken out, the replaced
    /// text rewritten and the ordered children sorted, as the host should
    /// apply it.
    fn intercept(&mut self, original: &Turn) -> Turn {
        let (drop, rewrites, orders) = self.row_rules();
        let sort = |children: &mut Vec<NodeId>| {
            if children.iter().any(|c| orders.contains_key(c)) {
                children.sort_by_key(|c| orders.get(c).copied().unwrap_or(0));
            }
        };
        let rewrite = |node: NodeId, props: &mut [(PropId, Value)]| {
            for r in &rewrites {
                r.apply(node, props);
            }
        };
        let guest = select::View::new(&self.guest);
        let kept = |n: &NodeId| !drop.contains(n);

        // Nodes that stopped matching: rebuild them from the guest's tree.
        let restored: Vec<NodeId> = self
            .dropped
            .iter()
            .copied()
            .filter(|n| kept(n) && self.guest.node(*n).is_some())
            .collect();
        // Nodes that started matching after the host mounted them.
        let removed: Vec<NodeId> = drop
            .iter()
            .copied()
            .filter(|n| !self.dropped.contains(n) && self.mirror.node(*n).is_some())
            .collect();

        let mut ops = Vec::new();
        for &n in &restored {
            let Some(kind) = self.guest.node(n).map(|g| g.kind.clone()) else {
                continue;
            };
            let mut props: Vec<(PropId, Value)> = self
                .guest
                .props()
                .node_props(n)
                .map(|(p, v)| (p, v.clone()))
                .collect();
            rewrite(n, &mut props);
            ops.push(NodeOp::Create {
                node: n,
                kind,
                props: create_props(props),
            });
        }
        for &n in &restored {
            let mut children: Vec<NodeId> =
                guest.children(n).iter().copied().filter(kept).collect();
            sort(&mut children);
            if !children.is_empty() {
                ops.push(NodeOp::Children { node: n, children });
            }
        }

        for op in &original.ops {
            let mut op = op.clone();
            let node = match &mut op {
                NodeOp::Create { node, props, .. } | NodeOp::Update { node, props } => {
                    rewrite(*node, props);
                    Some(*node)
                }
                NodeOp::Children { node, children } => {
                    children.retain(kept);
                    sort(children);
                    Some(*node)
                }
                NodeOp::Delete { nodes } => {
                    nodes.retain(kept);
                    if nodes.is_empty() {
                        continue;
                    }
                    None
                }
                NodeOp::ScrollTo { node, .. } | NodeOp::Root { node } => Some(*node),
                NodeOp::Focus { node } => *node,
                NodeOp::ChildEdits { .. } | NodeOp::RequestFrame | NodeOp::Motion { .. } => None,
            };
            if node.is_none_or(|n| kept(&n)) {
                ops.push(op);
            }
        }

        // A parent whose children changed only by what was dropped or
        // restored gets its list again.
        let parents: BTreeSet<NodeId> = restored
            .iter()
            .chain(&removed)
            .filter_map(|n| guest.parent(*n))
            .filter(kept)
            .collect();
        for p in parents {
            if !ops
                .iter()
                .any(|op| matches!(op, NodeOp::Children { node, .. } if *node == p))
            {
                let mut children = guest.children(p).iter().copied().filter(kept).collect();
                sort(&mut children);
                ops.push(NodeOp::Children { node: p, children });
            }
        }
        ops.extend(self.reorder(&orders, &drop, &ops));
        self.orders = orders;
        if !removed.is_empty() {
            ops.push(NodeOp::Delete { nodes: removed });
        }
        self.dropped = drop;
        Turn { ops }
    }

    /// The lists the order rules place differently from the host's, and the
    /// guest's order for each one they no longer place, past those `ops`
    /// already sends. A mount of rekindle's in the list is where its own
    /// `before` or `after` puts it, then sorted at place 0 as the guest's
    /// nodes without a rule are. The parents ordered now are kept for the
    /// next turn.
    fn reorder(
        &mut self,
        orders: &BTreeMap<NodeId, i32>,
        drop: &BTreeSet<NodeId>,
        ops: &[NodeOp],
    ) -> Vec<NodeOp> {
        let guest = select::View::new(&self.guest);
        let kept = |n: &NodeId| !drop.contains(n);
        let ordered: BTreeSet<NodeId> = orders
            .keys()
            .filter_map(|n| guest.parent(*n))
            .filter(kept)
            .collect();
        let mut out = Vec::new();
        for &p in ordered.union(&self.ordered) {
            let listed = ops
                .iter()
                .any(|op| matches!(op, NodeOp::Children { node, .. } if *node == p));
            if listed || self.mirror.node(p).is_none() {
                continue;
            }
            let mut children: Vec<NodeId> =
                guest.children(p).iter().copied().filter(kept).collect();
            let mirror = select::View::new(&self.mirror);
            let host = mirror.children(p).to_vec();
            for m in self.work.mounts.iter().filter(|m| host.contains(&m.root)) {
                let at = mount_index(&mirror, &children, m);
                children.insert(at, m.root);
            }
            children.sort_by_key(|c| orders.get(c).copied().unwrap_or(0));
            if host != children {
                out.push(NodeOp::Children { node: p, children });
            }
        }
        self.ordered = ordered;
        out
    }

    /// The ops that take out the mounts an earlier work made, against the
    /// host's tree before this turn: each root out of its parent's
    /// children, then its nodes removed. They go in front of the turn, so a
    /// mount made again with the same ids is created after them.
    fn unmount(&mut self) -> Vec<NodeOp> {
        let mut ops = Vec::new();
        for m in std::mem::take(&mut self.unmount) {
            ops.append(&mut self.take_out(&m));
            // What the earlier work wrote on its nodes went with them.
            self.restore
                .retain(|(n, _)| m.nodes.iter().all(|x| x.id != *n));
        }
        ops
    }

    /// The ops that bring the mounts [`Engine::set_work`] reshaped in line
    /// with the work, against the host's tree before this turn. A node that
    /// keeps its id and kind stays, and gets the cells it lost written null
    /// and its `on` cell set again. Its list first loses the nodes that go,
    /// then those are deleted and the new ones created, then every list
    /// that differs from the work's is written, so no list ever names a node
    /// the host doesn't have.
    fn reshape(&mut self) -> Vec<NodeOp> {
        let mut ops = Vec::new();
        for root in std::mem::take(&mut self.reshape) {
            let Some(m) = self.work.mounts.iter().find(|m| m.root == root).cloned() else {
                continue;
            };
            if !self.created.contains(&root) || self.mirror.node(root).is_none() {
                continue;
            }
            let mut had = BTreeSet::new();
            let mut stack = vec![root];
            while let Some(n) = stack.pop() {
                if let Some(node) = self.mirror.node(n)
                    && had.insert(n)
                {
                    stack.extend(node.children.iter().copied());
                }
            }
            let kept: BTreeSet<NodeId> = m
                .nodes
                .iter()
                .filter(|n| {
                    had.contains(&n.id) && self.mirror.node(n.id).is_some_and(|h| h.kind == n.kind)
                })
                .map(|n| n.id)
                .collect();
            let mut out = Vec::new();
            for &n in &kept {
                let now = &self
                    .mirror
                    .node(n)
                    .expect("a kept node is in the mirror")
                    .children;
                if now.iter().any(|c| !kept.contains(c)) {
                    out.push(NodeOp::Children {
                        node: n,
                        children: now.iter().copied().filter(|c| kept.contains(c)).collect(),
                    });
                }
            }
            let gone: Vec<NodeId> = had.iter().copied().filter(|n| !kept.contains(n)).collect();
            if !gone.is_empty() {
                out.push(NodeOp::Delete { nodes: gone });
            }
            for n in m.nodes.iter().filter(|n| !kept.contains(&n.id)) {
                out.push(self.create_op(n));
            }
            self.mirror.apply(&Turn { ops: out.clone() });
            let first = out.len();
            for n in &m.nodes {
                let now = self
                    .mirror
                    .node(n.id)
                    .map_or_else(Vec::new, |h| h.children.clone());
                if now != n.children {
                    out.push(NodeOp::Children {
                        node: n.id,
                        children: n.children.clone(),
                    });
                }
            }
            for n in m.nodes.iter().filter(|n| kept.contains(&n.id)) {
                let want = self.cells.get(&n.id).cloned().unwrap_or_default();
                let mut props: Vec<(PropId, Value)> = self
                    .mirror
                    .props()
                    .node_props(n.id)
                    .filter(|(p, _)| *p != ON && want.iter().all(|(w, _)| w != p))
                    .map(|(p, _)| (p, Value::Null))
                    .collect();
                let on = on_cell(n).unwrap_or(Value::Null);
                if self.mirror.props().get(n.id, ON).unwrap_or(&Value::Null) != &on {
                    props.push((ON, on));
                }
                if !props.is_empty() {
                    out.push(NodeOp::Update { node: n.id, props });
                }
            }
            self.mirror.apply(&Turn {
                ops: out[first..].to_vec(),
            });
            ops.append(&mut out);
        }
        ops
    }

    /// The Create op of one of a mount's nodes, with its cells and, for a
    /// node with a handler, the events it reports.
    fn create_op(&self, n: &MountNode) -> NodeOp {
        let mut props = self.cells.get(&n.id).cloned().unwrap_or_default();
        if let Some(on) = on_cell(n) {
            props.push((ON, on));
        }
        NodeOp::Create {
            node: n.id,
            kind: n.kind.clone(),
            props: create_props(props),
        }
    }

    /// The ops that take mount `m` out: its root out of its parent's
    /// children, then its nodes removed. They are applied to the host's tree
    /// here, so when several mounts leave one parent, each list lacks the
    /// mounts taken out before it.
    fn take_out(&mut self, m: &Mount) -> Vec<NodeOp> {
        let mut ops = Vec::new();
        let view = select::View::new(&self.mirror);
        if let Some(parent) = view.parent(m.root) {
            let children = view
                .children(parent)
                .iter()
                .copied()
                .filter(|c| *c != m.root)
                .collect();
            ops.push(NodeOp::Children {
                node: parent,
                children,
            });
        }
        let nodes: Vec<NodeId> = m
            .nodes
            .iter()
            .filter(|n| self.mirror.node(n.id).is_some())
            .map(|n| n.id)
            .collect();
        if !nodes.is_empty() {
            ops.push(NodeOp::Delete { nodes });
        }
        self.mirror.apply(&Turn { ops: ops.clone() });
        ops
    }

    /// The ops that take out the work's mounts the host's tree has under a
    /// node `leave` says to leave, given the mount. Each is created again
    /// the next time its selector finds a node.
    fn take_out_where(
        &mut self,
        leave: impl Fn(&select::View<'_>, &Mount, NodeId) -> bool,
    ) -> Vec<NodeOp> {
        let view = select::View::new(&self.mirror);
        let gone: Vec<Mount> = self
            .work
            .mounts
            .iter()
            .filter(|m| self.created.contains(&m.root))
            .filter(|m| view.parent(m.root).is_some_and(|p| leave(&view, m, p)))
            .cloned()
            .collect();
        let mut ops = Vec::new();
        for m in &gone {
            ops.append(&mut self.take_out(m));
            self.created.remove(&m.root);
        }
        ops
    }

    /// The ops that take out the mounts whose node no longer matches their
    /// selector, against the host's tree after the guest's turn: a list
    /// that reuses its rows gives a row's node to another item, and the
    /// mount must not go with it. The turn rewrote no list a mount is in,
    /// or the mount would be out of it already, so the ops go in front of
    /// the turn's own. The mount is created again under the node its
    /// selector finds now.
    fn strays(&mut self) -> Vec<NodeOp> {
        self.take_out_where(|view, m, parent| !view.matches(parent, &m.under))
    }

    /// The ops that take out the mounts whose parent `turn` deletes, against
    /// the host's tree before the turn: each root out of its parent's
    /// children, then its nodes removed. The mount is created again the next
    /// time its selector finds a node, so it never depends on the host
    /// keeping a node whose parent went away.
    fn orphans(&mut self, turn: &Turn) -> Vec<NodeOp> {
        let deleted: BTreeSet<NodeId> = turn
            .ops
            .iter()
            .filter_map(|op| match op {
                NodeOp::Delete { nodes } => Some(nodes),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        if deleted.is_empty() {
            return Vec::new();
        }
        self.take_out_where(|_, _, parent| deleted.contains(&parent))
    }

    /// The mounts and the cells rekindle writes: the ops to put in front of
    /// the turn and after it.
    fn inject(&mut self, turn: &mut Turn) -> (Vec<NodeOp>, Vec<NodeOp>) {
        let mut front = self.strays();
        let mut back = Vec::new();
        let mut writes = Vec::new();
        for i in 0..self.work.mounts.len() {
            if self.mount(i, turn, &mut front, &mut back) {
                for n in &self.work.mounts[i].nodes {
                    writes.push((n.id, self.cells.get(&n.id).cloned().unwrap_or_default()));
                }
            }
        }
        let mut ruled = self.rule_writes();
        let motion = self.eased_writes(&mut ruled, turn);
        let now: BTreeSet<(NodeId, PropId)> = ruled
            .iter()
            .flat_map(|(n, cells)| cells.iter().map(move |(p, _)| (*n, *p)))
            .collect();
        self.restore.extend(self.ruled.difference(&now));
        self.ruled = now;
        writes.extend(ruled);
        let written: BTreeSet<(NodeId, PropId)> = writes
            .iter()
            .flat_map(|(n, cells)| cells.iter().map(move |(p, _)| (*n, *p)))
            .collect();
        for (node, prop) in std::mem::take(&mut self.restore) {
            if written.contains(&(node, prop)) || self.mirror.node(node).is_none() {
                continue;
            }
            let own = self.guest.props().get(node, prop).cloned();
            writes.push((node, vec![(prop, own.unwrap_or(Value::Null))]));
        }

        for (node, cells) in writes {
            let props: Vec<_> = cells
                .into_iter()
                .filter(|(p, v)| self.mirror.props().get(node, *p).unwrap_or(&Value::Null) != v)
                .collect();
            if !props.is_empty() {
                back.push(NodeOp::Update { node, props });
            }
        }
        let sets = back
            .iter()
            .filter(|op| matches!(op, NodeOp::Update { .. }))
            .cloned()
            .collect();
        self.mirror.apply(&Turn { ops: sets });
        let mut motion = motion;
        motion.append(&mut self.paint_again());
        // After the cells that bind the worklets, which read the values in
        // the engine's next frame.
        if !motion.is_empty() {
            back.push(NodeOp::Motion { words: motion });
        }
        (front, back)
    }

    /// Create mount `i` if it is new and its node is in the host's tree, and
    /// keep it in that node's children, splicing it into the turn's own list
    /// op. False when the node isn't there.
    fn mount(
        &mut self,
        i: usize,
        turn: &mut Turn,
        front: &mut Vec<NodeOp>,
        back: &mut Vec<NodeOp>,
    ) -> bool {
        let mount = &self.work.mounts[i];
        let Some(under) = select::View::new(&self.mirror).first(&mount.under) else {
            return false;
        };
        if !self.created.contains(&mount.root) {
            let mut ops: Vec<NodeOp> = mount.nodes.iter().map(|n| self.create_op(n)).collect();
            for n in mount.nodes.iter().filter(|n| !n.children.is_empty()) {
                ops.push(NodeOp::Children {
                    node: n.id,
                    children: n.children.clone(),
                });
            }
            self.mirror.apply(&Turn { ops: ops.clone() });
            front.append(&mut ops);
            self.created.insert(mount.root);
        }
        let listed = self
            .mirror
            .node(under)
            .map_or_else(Vec::new, |n| n.children.clone());
        if !listed.contains(&mount.root) {
            let mut mounted = listed;
            let at = mount_index(&select::View::new(&self.mirror), &mounted, mount);
            mounted.insert(at, mount.root);
            // In a list the order rules place, the mount takes place 0.
            if mounted.iter().any(|c| self.orders.contains_key(c)) {
                mounted.sort_by_key(|c| self.orders.get(c).copied().unwrap_or(0));
            }
            // Splice into the guest's own op when this turn rewrote the list,
            // so the host diffs the list once and keeps the mount.
            let own = turn.ops.iter_mut().find_map(|op| match op {
                NodeOp::Children { node, children } if *node == under => Some(children),
                _ => None,
            });
            match own {
                Some(c) => c.clone_from(&mounted),
                None => back.push(NodeOp::Children {
                    node: under,
                    children: mounted.clone(),
                }),
            }
            self.mirror.apply(&Turn {
                ops: vec![NodeOp::Children {
                    node: under,
                    children: mounted,
                }],
            });
        }
        true
    }

    /// The `margin` writes that close the room the guest's `hidden` node
    /// kept among its siblings, as [`style::rules`] describes.
    fn closed_gaps(&self, guest: &select::View, hidden: NodeId) -> Writes {
        let name = |n: &str| PropId::from_name(n).expect("a recovered PropId");
        let (width, height) = (name("width"), name("height"));
        let (margin, absolute) = (name("margin"), name("absolute"));
        let props = self.guest.props();
        let length = |node: NodeId, p: PropId| match props.get(node, p) {
            Some(Value::F64(x)) => Some(*x as f32),
            Some(v) => v.as_int().map(|x| x as f32),
            None => None,
        };
        let size = |node: NodeId| (length(node, width), length(node, height));
        let mut gap = style::Gap {
            width: None,
            height: None,
            own: true,
        };
        (gap.width, gap.height) = size(hidden);
        let mut under = hidden;
        while gap.width.is_none() && gap.height.is_none() {
            let [only] = guest.children(under) else {
                return Vec::new();
            };
            under = *only;
            (gap.width, gap.height) = size(under);
            gap.own = false;
        }
        let Some(parent) = guest.parent(hidden) else {
            return Vec::new();
        };
        let siblings = guest.children(parent);
        let Some(at) = siblings.iter().position(|n| *n == hidden) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, &n) in siblings.iter().enumerate() {
            if i == at || self.mirror.node(n).is_none() {
                continue;
            }
            let Some(Value::Quad(m)) = props.get(n, margin) else {
                continue;
            };
            let floats = props.get(n, absolute) == Some(&Value::Bool(true));
            if let Some(closed) = style::closed_margin(gap, i > at, floats, *m) {
                out.push((n, vec![(margin, Value::Quad(closed))]));
            }
        }
        out
    }

    /// The cells the `cells`, `labels` and row rules write this turn, before
    /// the ones the host's tree already holds are left out.
    fn rule_writes(&self) -> Writes {
        let pairs = |cells: &[Cell]| -> Vec<(PropId, Value)> {
            cells.iter().map(|c| (c.prop, c.value.clone())).collect()
        };
        let mut writes = Vec::new();
        let mut pressed = Vec::new();
        let mirror = select::View::new(&self.mirror);
        for w in &self.work.cells {
            for n in mirror.select(&w.select) {
                writes.push((n, pairs(&w.cells)));
            }
        }
        let guest = select::View::new(&self.guest);
        let cell = |node: NodeId, p: PropId| {
            self.guest
                .props()
                .get(node, p)
                .filter(|v| **v != Value::Null)
        };
        for rule in &self.work.labels {
            for n in guest.select(&rule.select) {
                if self.mirror.node(n).is_none() || cell(n, a11y::LABEL).is_some() {
                    continue;
                }
                if let Some(Value::Str(s)) = cell(n, rule.from) {
                    writes.push((
                        n,
                        vec![(a11y::LABEL, Value::Str(format!("{}{s}", rule.prefix)))],
                    ));
                }
            }
        }
        for rule in &self.work.rows {
            match &rule.action {
                RowAction::Cells(cells) => {
                    for n in guest.select(&rule.select) {
                        if self.mirror.node(n).is_some() {
                            writes.push((n, pairs(cells)));
                        }
                    }
                }
                RowAction::Pressed(p) => {
                    for n in guest.select(&rule.select) {
                        if self.mirror.node(n).is_some() && self.press_look(n).is_some() {
                            pressed.push((n, p));
                        }
                    }
                }
                RowAction::Map { prop, to } => {
                    for n in guest.select(&rule.select) {
                        if self.mirror.node(n).is_none() {
                            continue;
                        }
                        if let Some(Value::Str(s)) = self.guest.props().get(n, *prop)
                            && let Some(v) = to.get(s)
                        {
                            writes.push((n, vec![(*prop, Value::Str(v.clone()))]));
                        }
                        // A text's inline images (a message's emoji), with
                        // the theme's span colours kept.
                        if let Some(spans) = self.guest.props().get(n, SPANS)
                            && let Some(mapped) = map_span_images(spans, *prop, to)
                        {
                            let recolors = self.recolor_map();
                            let v = map_spans(&mapped, |c| {
                                recolors
                                    .get(c, ColorRole::Content)
                                    .map(|t| recolored(c >> 24, t))
                            })
                            .unwrap_or(mapped);
                            writes.push((n, vec![(SPANS, v)]));
                        }
                    }
                }
                RowAction::CloseGap => {
                    for n in guest.select(&rule.select) {
                        writes.append(&mut self.closed_gaps(&guest, n));
                    }
                }
                RowAction::Drop
                | RowAction::Replace { .. }
                | RowAction::Order(_)
                | RowAction::Eased(_) => {}
            }
        }
        let ruled: BTreeSet<(NodeId, PropId)> = writes
            .iter()
            .flat_map(|(n, cells)| cells.iter().map(move |(p, _)| (*n, *p)))
            .chain(pressed.iter().map(|(n, _)| (*n, WORKLET)))
            .collect();
        writes.append(&mut self.recolor_writes(&ruled));
        // Last, so a look at rest is the one the other rules draw.
        let to = self.recolor_map();
        for (n, p) in pressed {
            if let Some(w) = self.pressed_worklet(n, p, &to, &writes) {
                writes.push((n, vec![(WORKLET, w)]));
            }
        }
        writes
    }

    /// The cells the [`RowAction::Eased`] rules write this turn, added to
    /// `ruled`, the other rules' writes, and the Motion op words that set
    /// the eased nodes' values: a node's two values when it starts to ease,
    /// its state when a selection changes, a drop of the values of a node
    /// that stopped, and the worklet that eases a radius. The first rule
    /// that finds a node eases it.
    fn eased_writes(&mut self, ruled: &mut Writes, turn: &Turn) -> Vec<u32> {
        use rekindle_wire::motion::op::code;
        let found = self.eased_finds(ruled);
        let mut radii = self.pressed_radii();
        if found.is_empty() && self.eased.is_empty() && radii.is_empty() && self.radii.is_empty() {
            return Vec::new();
        }
        let mut words = Vec::new();
        // Nodes that no longer ease give their values back.
        let gone: Vec<NodeId> = self
            .eased
            .keys()
            .copied()
            .filter(|n| !found.iter().any(|f| f.node == *n))
            .collect();
        for n in gone {
            if let Some(e) = self.eased.remove(&n) {
                words.extend([code::DROP, e.values, code::DROP, e.values + 1]);
                self.eased_free.push(e.values);
            }
        }
        for f in found {
            if let Some((cells, radius)) = self.eased_node(&f, &mut words) {
                radii.extend(radius.map(|r| (f.node, r)));
                // The eased look holds the cells it writes, over another
                // rule's in the state.
                for (_, earlier) in ruled.iter_mut().filter(|(n, _)| *n == f.node) {
                    earlier.retain(|(p, _)| !cells.iter().any(|(q, _)| q == p));
                }
                ruled.push((f.node, cells));
            }
        }
        self.bind_radii(radii, turn, &mut words);
        words
    }

    /// The worklets that ease the radius of the buttons a
    /// [`RowAction::Pressed`] rule gives one, on the value that eases the
    /// button's own looks. A button whose corners differ has none.
    fn pressed_radii(&self) -> BTreeMap<NodeId, Sampled> {
        let mut out = BTreeMap::new();
        let guest = select::View::new(&self.guest);
        let scale = self.work.radius_scale.unwrap_or(1.0);
        for rule in &self.work.rows {
            let RowAction::Pressed(pressed) = &rule.action else {
                continue;
            };
            let Some(to) = pressed.radius else { continue };
            for n in guest.select(&rule.select) {
                let cell = |p| self.guest.props().get(n, p);
                let Some(look) = self.press_look(n) else {
                    continue;
                };
                let value = if look.look == u32::MAX {
                    look.press
                } else {
                    look.look
                };
                let own = || {
                    one_radius(radius_props().map(|p| match cell(p) {
                        Some(Value::F64(r)) => Some(*r as f32 * scale),
                        _ => None,
                    }))
                };
                if value != u32::MAX
                    && self.mirror.node(n).is_some()
                    && let Some(rest) = pressed.radius_rest.or_else(own)
                {
                    out.insert(n, Sampled::radius(value, rest, to.max(0.0)));
                }
            }
        }
        out
    }

    /// The Motion op words that make `radii` the worklets easing the nodes'
    /// radii, added to `words`. A node `turn` deletes or creates lost its
    /// worklet with its view.
    fn bind_radii(&mut self, radii: BTreeMap<NodeId, Sampled>, turn: &Turn, words: &mut Vec<u32>) {
        use rekindle_wire::motion::op::code;
        for op in &turn.ops {
            match op {
                NodeOp::Create { node, .. } => {
                    self.radii.remove(node);
                }
                NodeOp::Delete { nodes } => {
                    self.radii.retain(|n, _| !nodes.contains(n));
                }
                _ => {}
            }
        }
        for n in self.radii.keys().filter(|n| !radii.contains_key(n)) {
            words.extend([code::UNBIND, *n, RADIUS_KIND]);
        }
        for (n, r) in &radii {
            if self.radii.get(n) != Some(r) {
                r.to_worklet().to_op_as(*n, RADIUS_KIND).encode(words);
            }
        }
        self.radii = radii;
    }

    /// The guest's nodes the [`RowAction::Eased`] rules find this turn, the
    /// first rule's for a node two find, with their look outside the rules
    /// (`ruled`, the other rules' writes, over the guest's cells).
    fn eased_finds(&self, ruled: &[(NodeId, Cells)]) -> Vec<EasedFind> {
        use rekindle_wire::ids::{BACKGROUND, BORDER_COLOR, COLOR};
        use rekindle_wire::motion::ids::{OPACITY, VIEW_MOTION};
        let own = |n: NodeId, p: PropId| self.drawn(n, p, ruled);
        let guest = select::View::new(&self.guest);
        let selected = Selector::Cell {
            prop: a11y::SELECTED,
            value: Value::Bool(true),
        };
        let in_selected = Selector::Any(vec![selected.clone(), selected.within()]);
        let mut found: Vec<EasedFind> = Vec::new();
        for rule in &self.work.rows {
            let RowAction::Eased(eased) = rule.action else {
                continue;
            };
            for node in guest.select(&rule.select) {
                if self.mirror.node(node).is_none() || found.iter().any(|f| f.node == node) {
                    continue;
                }
                let text = self
                    .guest
                    .node(node)
                    .is_some_and(|g| g.kind == ElementKind::TEXT);
                // A text colour alone eases only on a text node.
                if !eased.moves_shape() && !text {
                    continue;
                }
                let round = one_radius(radius_props().map(|p| match own(node, p) {
                    Some(Value::F64(r)) => Some(r as f32),
                    _ => None,
                }));
                found.push(EasedFind {
                    node,
                    eased,
                    on: (eased.by == EasedBy::Selected).then(|| guest.matches(node, &in_selected)),
                    own: EasedRest {
                        background: own(node, BACKGROUND).and_then(|v| v.as_color()),
                        border: own(node, BORDER_COLOR).and_then(|v| v.as_color()),
                        radius: round,
                        opacity: own(node, OPACITY).and_then(|v| match v {
                            Value::F64(o) => Some(o as f32),
                            _ => None,
                        }),
                        color: own(node, COLOR).and_then(|v| v.as_color()),
                    },
                    round: round.is_some(),
                    text,
                    view_motion: self
                        .guest
                        .props()
                        .get(node, VIEW_MOTION)
                        .and_then(Value::as_words),
                });
            }
        }
        found
    }

    /// The cells that ease `f`'s node, with the words that set its values
    /// added to `words`, and the worklet that eases its radius. `None` when
    /// every pair of values is in use.
    fn eased_node(
        &mut self,
        f: &EasedFind,
        words: &mut Vec<u32>,
    ) -> Option<(Cells, Option<Sampled>)> {
        use rekindle_wire::motion::ids::VIEW_MOTION;
        use rekindle_wire::motion::op::{code, input};
        let state = f.on.unwrap_or(false);
        let bits = |on: bool| f32::from(u8::from(on)).to_bits();
        if !self.eased.contains_key(&f.node) {
            let values = match self.eased_free.pop() {
                Some(v) => v,
                None if self.eased_next < EASED_VALUES + 2 * EASED_NODES => {
                    self.eased_next += 2;
                    self.eased_next - 2
                }
                None => return None,
            };
            words.extend([
                code::SET,
                values,
                bits(state),
                code::SET,
                values + 1,
                bits(state),
            ]);
            self.eased.insert(
                f.node,
                EasedNode {
                    values,
                    on: state,
                    own: f.own,
                },
            );
        }
        let node = self.eased.get_mut(&f.node)?;
        if f.on.is_some() && node.on != state {
            words.extend([code::SET, node.values, bits(state)]);
            node.on = state;
        }
        // Outside the state, the guest's own look is the look at rest. A
        // node first found in its state keeps the look it had then until it
        // leaves.
        if !state {
            node.own = f.own;
        }
        let mut eased = f.eased;
        let uneven = if f.round { None } else { eased.radius.take() };
        let (look, mut cells) = eased_look(&eased, node.own, f.text);
        // Corners that differ at rest go to the state's radius at once.
        if uneven.is_some() {
            let at_once = style::Style {
                radius: uneven,
                ..style::Style::default()
            };
            let drawn = match (eased.by, state) {
                (EasedBy::Pressed, _) => at_once.pressed_cells(),
                (EasedBy::Selected, true) => at_once.cells(),
                (EasedBy::Selected, false) => Vec::new(),
            };
            cells.extend(drawn.into_iter().map(|c| (c.prop, c.value)));
        }
        let worklet = PressLook {
            press: node.values,
            scale: EASED_SCALE,
            look: node.values + 1,
            ..look
        };
        cells.push((WORKLET, worklet.to_worklet().to_value()));
        if f.eased.by == EasedBy::Pressed {
            let mut program = f.view_motion.clone().unwrap_or_default();
            program.extend([code::FOLLOW, node.values, input::PRESSED, u32::MAX, 0]);
            cells.push((VIEW_MOTION, Value::words(&program)));
        }
        let radius = eased.radius.map(|to| {
            Sampled::radius(node.values + 1, eased_radius(&eased, node.own), to.max(0.0))
        });
        Some((cells, radius))
    }

    /// The cells the recolours write, from the colours in the guest's tree,
    /// except the ones in `ruled`, which a rule writes.
    fn recolor_writes(&self, ruled: &BTreeSet<(NodeId, PropId)>) -> Writes {
        let scale = self
            .work
            .radius_scale
            .filter(|s| (*s - 1.0).abs() > f32::EPSILON);
        if self.work.recolors.is_empty() && self.work.prop_recolors.is_empty() && scale.is_none() {
            return Vec::new();
        }
        let to = self.recolor_map();
        let guest = select::View::new(&self.guest);
        let mut writes = Vec::new();
        for n in self.guest.nodes() {
            if self.mirror.node(n.id).is_none() {
                continue;
            }
            // The prop recolours that apply to this node, latest first.
            let roles: Vec<&PropRecolor> = self
                .work
                .prop_recolors
                .iter()
                .rev()
                .filter(|r| r.select.as_ref().is_none_or(|s| guest.matches(n.id, s)))
                .collect();
            let eased = self.eased_colors(n.id);
            let mut cells: Vec<(PropId, Value)> = COLOR_PROPS
                .iter()
                .filter(|p| !ruled.contains(&(n.id, **p)) && !eased.contains(*p))
                .filter_map(|p| {
                    let v = self.guest.props().get(n.id, *p)?;
                    prop_recolor_cell(*p, v, roles.iter().copied())
                        .or_else(|| recolor_cell(*p, v, &to))
                        .map(|v| (*p, v))
                })
                .collect();
            // A gradient's stops, by its cell's role: a fade from a
            // surface's colour keeps fading from the theme's.
            for p in GRADIENT_PROPS {
                if ruled.contains(&(n.id, *p)) {
                    continue;
                }
                let Some(v) = self.guest.props().get(n.id, *p) else {
                    continue;
                };
                let role = if *p == rekindle_wire::ids::TEXT_GRADIENT {
                    ColorRole::Content
                } else {
                    ColorRole::Fill
                };
                let painted = prop_recolor_gradient(*p, v, &roles);
                let v = painted.as_ref().unwrap_or(v);
                let recolored = map_stops(v, |c| to.get(c, role).map(|t| recolored(c >> 24, t)));
                if let Some(v) = recolored.or(painted) {
                    cells.push((*p, v));
                }
            }
            // The colours of a text's spans, which the renderer reads over
            // its `color` cell.
            if !ruled.contains(&(n.id, SPANS))
                && let Some(v) = self.guest.props().get(n.id, SPANS)
                && let Some(v) = map_spans(v, |c| {
                    to.get(c, ColorRole::Content).map(|t| recolored(c >> 24, t))
                })
            {
                cells.push((SPANS, v));
            }
            if !ruled.contains(&(n.id, WORKLET))
                && let Some(w) = self.recolored_worklet(n.id, &to)
            {
                cells.push((WORKLET, w));
            }
            if let Some(scale) = scale {
                for p in radius_props() {
                    if !ruled.contains(&(n.id, p))
                        && let Some(Value::F64(r)) = self.guest.props().get(n.id, p)
                    {
                        cells.push((p, Value::F64(r * f64::from(scale))));
                    }
                }
            }
            if !cells.is_empty() {
                writes.push((n.id, cells));
            }
        }
        writes
    }

    /// Read the worklets of the guest's turn `original` for the colours
    /// they paint from values.
    fn watch_painted(&mut self, original: &Turn) {
        for op in &original.ops {
            match op {
                NodeOp::Create { node, props, .. } | NodeOp::Update { node, props } => {
                    if let Some((_, v)) = props.iter().rev().find(|(p, _)| *p == WORKLET) {
                        self.painted.watch(*node, Worklet::from_value(v).as_ref());
                    }
                }
                NodeOp::Delete { nodes } => {
                    for n in nodes {
                        self.painted.watch(*n, None);
                    }
                }
                _ => {}
            }
        }
    }

    /// The colour cell `prop` of the guest's `node` shows for its own
    /// `argb`, as [`Engine::recolor_writes`] recolours a cell.
    fn paint(&self, to: &RecolorMap, node: NodeId, prop: PropId, argb: u32) -> u32 {
        let guest = select::View::new(&self.guest);
        let roles = self
            .work
            .prop_recolors
            .iter()
            .rev()
            .filter(|r| r.select.as_ref().is_none_or(|s| guest.matches(node, s)));
        let v = Value::color(argb);
        prop_recolor_cell(prop, &v, roles)
            .or_else(|| recolor_cell(prop, &v, to))
            .and_then(|v| v.as_color())
            .unwrap_or(argb)
    }

    /// The guest's motion ops in `turn` with the colours they set for its
    /// painted colours recoloured.
    fn paint_motion(&mut self, turn: &mut Turn) {
        let mut painted = std::mem::take(&mut self.painted);
        let to = self.recolor_map();
        for op in &mut turn.ops {
            if let NodeOp::Motion { words } = op
                && let Some(new) = painted.rewrite(words, |n, p, c| self.paint(&to, n, p, c))
            {
                *words = new;
            }
        }
        self.painted = painted;
    }

    /// The ops that set the painted colours the recolours show otherwise
    /// now.
    fn paint_again(&mut self) -> Vec<u32> {
        let mut painted = std::mem::take(&mut self.painted);
        let to = self.recolor_map();
        let words = painted.again(
            |n, p, c| self.paint(&to, n, p, c),
            |n| self.mirror.node(n).is_some(),
        );
        self.painted = painted;
        words
    }

    fn recolor_map(&self) -> RecolorMap {
        RecolorMap::new(&self.work.recolors)
    }

    /// The node's `press_look` worklet with the recolours applied and
    /// `pressed`'s colours drawn while it is pressed. `None` for a node
    /// without one, or one whose looks don't ease. `writes` is what the
    /// other rules write.
    fn pressed_worklet(
        &self,
        node: NodeId,
        pressed: &Pressed,
        to: &RecolorMap,
        writes: &[(NodeId, Cells)],
    ) -> Option<Value> {
        use rekindle_wire::motion::Channel;
        let mut look = self.press_look(node)?;
        look.recolor(|c| to.get(c, ColorRole::Fill).map(|t| recolored(c >> 24, t)));
        let own: Vec<u32> = look.looks.iter().map(|l| l.channel).collect();
        // A look of rekindle's eases from the colour the node has at rest,
        // or from the pressed colour made clear.
        let rest = |prop: PropId, c: u32| {
            self.drawn(node, prop, writes)
                .and_then(|v| v.as_color())
                .unwrap_or(c & 0x00ff_ffff)
        };
        // A button that only shrinks has no value to ease its looks with,
        // so the press value drives them and they change at once.
        if look.look == u32::MAX {
            look.look = look.press;
        }
        let mut drawn = false;
        if let Some(c) = pressed.background {
            drawn |= look.set_pressed(
                Channel::Background,
                rest(rekindle_wire::ids::BACKGROUND, c),
                c,
            );
        }
        if let Some(c) = pressed.border {
            drawn |= look.set_pressed(
                Channel::BorderColor,
                rest(rekindle_wire::ids::BORDER_COLOR, c),
                c,
            );
        }
        // Its radius eases on the same value ([`Engine::pressed_radii`]).
        drawn |= pressed.radius.is_some() && look.look != u32::MAX;
        // Written at rest too, since the engine writes nothing more once the
        // press is back at 0 and would leave the last colour of the release.
        // A gradient is the node's own to draw at rest.
        let gradient = matches!(
            self.drawn(node, rekindle_wire::ids::BACKGROUND_GRADIENT, writes),
            Some(v) if v != Value::Null
        );
        for l in &mut look.looks {
            if !own.contains(&l.channel) {
                l.only_pressed = u32::from(gradient && l.channel == Channel::Background.id());
            }
        }
        if let Some(o) = pressed.opacity
            && look.look != u32::MAX
        {
            look.opacity[1] = o.clamp(0.0, 1.0);
            drawn = true;
        }
        if drawn {
            if let Some(e) = pressed.press {
                look.press_transition = e.on(look.press_transition);
            }
            if let Some(e) = pressed.release {
                // A releasing kind of 0 eases back as the press does.
                let base = if look.release_transition.kind == 0 {
                    look.press_transition
                } else {
                    look.release_transition
                };
                look.release_transition = e.on(base);
            }
        }
        drawn.then(|| look.to_worklet().to_value())
    }

    /// The colour cells the guest's `transition_style` worklet eases, such
    /// as a switch's thumb's. It paints over the cell from values of its
    /// own, until the cell is written while they stay as they are.
    fn eased_colors(&self, node: NodeId) -> Vec<PropId> {
        self.guest
            .props()
            .get(node, WORKLET)
            .and_then(Worklet::from_value)
            .map(|w| w.transition_colors())
            .unwrap_or_default()
            .into_iter()
            .filter_map(rekindle_wire::motion::Channel::prop)
            .collect()
    }

    /// The node's `press_look` worklet, if that is the one it has.
    fn press_look(&self, node: NodeId) -> Option<PressLook> {
        let cell = self.guest.props().get(node, WORKLET)?;
        PressLook::from_worklet(&Worklet::from_value(cell)?)
    }

    /// What cell `prop` of `node` holds once `writes` are applied over the
    /// guest's own.
    fn drawn(&self, node: NodeId, prop: PropId, writes: &[(NodeId, Cells)]) -> Option<Value> {
        writes
            .iter()
            .rev()
            .filter(|(n, _)| *n == node)
            .find_map(|(_, cells)| cells.iter().rev().find(|(p, _)| *p == prop))
            .map(|(_, v)| v.clone())
            .or_else(|| self.guest.props().get(node, prop).cloned())
    }

    /// The node's `worklet` cell with the recolours applied to its colours,
    /// if it is a `press_look` and one of them changed. The worklet paints
    /// a button's fill each frame from its own colours, over the
    /// `background` cell.
    fn recolored_worklet(&self, node: NodeId, to: &RecolorMap) -> Option<Value> {
        let mut look = self.press_look(node)?;
        look.recolor(|c| to.get(c, ColorRole::Fill).map(|t| recolored(c >> 24, t)))
            .then(|| look.to_worklet().to_value())
    }
}

/// The `on` cell of a mount's node with a handler: a field reports its
/// edits and its submit, anything else its presses. `None` without one.
/// The `press_look` an [`Eased`] rule draws on a node whose own look
/// outside the state is `own`, without its values, and the cells that hold
/// the node's look at rest. A colour with no look at rest eases from itself
/// made clear. A text node's colour eases, and another node's doesn't.
fn eased_look(e: &Eased, own: EasedRest, text: bool) -> (PressLook, Vec<(PropId, Value)>) {
    use rekindle_wire::ids::{BACKGROUND, BORDER_COLOR, COLOR};
    use rekindle_wire::motion::Channel;
    use rekindle_wire::motion::ids::OPACITY;
    use rekindle_wire::motion::worklet::{Look, Transition};
    let at_once = Transition {
        kind: 0,
        mass: 1.0,
        stiffness: 100.0,
        damping: 10.0,
        clamp: 0,
        rest_displacement: 0.0,
        rest_speed: 0.0,
        ms: 0.0,
        easing: 0,
        bezier: [0.0; 4],
    };
    let mut looks = Vec::new();
    let mut cells = Vec::new();
    let colors = [
        (
            e.background,
            e.rest.background,
            own.background,
            Channel::Background,
            BACKGROUND,
        ),
        (
            e.border,
            e.rest.border,
            own.border,
            Channel::BorderColor,
            BORDER_COLOR,
        ),
        (
            e.color.filter(|_| text),
            e.rest.color,
            own.color,
            Channel::TextColor,
            COLOR,
        ),
    ];
    for (to, rest, own, channel, prop) in colors {
        let Some(to) = to else { continue };
        let rest = rest.or(own).unwrap_or(to & 0x00ff_ffff);
        looks.push(Look {
            channel: channel.id(),
            rest,
            pressed: to,
            only_pressed: 0,
        });
        cells.push((prop, Value::color(rest)));
    }
    if e.radius.is_some() {
        let rest = f64::from(eased_radius(e, own));
        cells.extend(radius_props().map(|p| (p, Value::F64(rest))));
    }
    let mut opacity = [f32::NAN; 2];
    if let Some(to) = e.opacity {
        let rest = e
            .rest
            .opacity
            .or(own.opacity)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        opacity = [rest, to.clamp(0.0, 1.0)];
        cells.push((OPACITY, Value::F64(f64::from(rest))));
    }
    let look = PressLook {
        press: u32::MAX,
        scale: u32::MAX,
        look: u32::MAX,
        portal_slot: u32::MAX,
        shrink: 0.0,
        pressed_scale: 1.0,
        scale_transition: at_once,
        looks,
        opacity,
        press_transition: e.press.on(at_once),
        release_transition: e.release.on(at_once),
        tail: Vec::new(),
    };
    (look, cells)
}

fn on_cell(n: &MountNode) -> Option<Value> {
    n.on_press.as_ref()?;
    let long = tooltip::hint_of(n).map(|_| "longPress");
    let on: &[&str] = if n.kind == ElementKind::INPUT {
        &["changeText", "submit", "focus", "blur"]
    } else if n.kind == ElementKind::SHEET {
        &["dismiss"]
    } else if n.kind == ElementKind::SLIDER {
        &["change"]
    } else {
        &["press"]
    };
    Some(Value::Array(
        on.iter()
            .chain(&long)
            .map(|e| Value::Str((*e).into()))
            .collect(),
    ))
}

/// The value a `change` event carries, as the text a [`PluginText`]
/// reports: a number in decimal, a string as it is.
fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.clone()),
        Value::F64(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Object(fields) => fields.iter().find_map(|(_, v)| value_text(v)),
        v => v.as_int().map(|n| n.to_string()),
    }
}

/// [`Recolor`]s by the colour they replace and their role.
struct RecolorMap(BTreeMap<(u32, ColorRole), u32>);

impl RecolorMap {
    /// `recolors`, by the red, green and blue they replace and the role of
    /// the cells they reach. A later recolour of the same colour and role
    /// wins.
    fn new(recolors: &[Recolor]) -> RecolorMap {
        let by = |r: &Recolor| ((r.from & 0x00ff_ffff, r.role), r.to);
        RecolorMap(recolors.iter().map(by).collect())
    }

    /// The colour a cell of `role` holding `argb` gets, if a recolour names
    /// it: the one for `role` first, then the one for every cell.
    fn get(&self, argb: u32, role: ColorRole) -> Option<u32> {
        let rgb = argb & 0x00ff_ffff;
        self.0
            .get(&(rgb, role))
            .or_else(|| self.0.get(&(rgb, ColorRole::Any)))
            .copied()
    }
}

/// The value a recolour gives cell `prop` holding `value`, if it gives one:
/// `prop` is a colour cell and `value` a colour the map names for the
/// cell's role.
/// The one radius of a node's corners, from its `radius` and each corner's
/// cell ([`radius_props`]), 0 with none. `None` when they differ.
fn one_radius([all, corners @ ..]: [Option<f32>; 5]) -> Option<f32> {
    let of = |c: Option<f32>| c.or(all).unwrap_or(0.0);
    let first = of(corners[0]);
    corners
        .into_iter()
        .all(|c| (of(c) - first).abs() < 0.01)
        .then_some(first)
}

/// The radius at rest of a node an [`Eased`] rule eases, whose own look is
/// `own`.
fn eased_radius(e: &Eased, own: EasedRest) -> f32 {
    e.rest.radius.or(own.radius).unwrap_or(0.0).max(0.0)
}

/// `radius` and each corner's.
fn radius_props() -> [PropId; 5] {
    [
        "radius",
        "radiusTopLeft",
        "radiusTopRight",
        "radiusBottomLeft",
        "radiusBottomRight",
    ]
    .map(|n| PropId::from_name(n).expect("a radius is a PropId"))
}

fn recolor_cell(prop: PropId, value: &Value, to: &RecolorMap) -> Option<Value> {
    let role = ColorRole::of(prop)?;
    let c = value.as_color()?;
    to.get(c, role).map(|t| Value::color(recolored(c >> 24, t)))
}

/// The value the first of `roles` that paints cell `prop` holding `value`
/// gives it. A transparent cell is left as it is.
fn prop_recolor_cell<'w>(
    prop: PropId,
    value: &Value,
    mut roles: impl Iterator<Item = &'w PropRecolor>,
) -> Option<Value> {
    let c = value.as_color().filter(|c| c >> 24 != 0)?;
    roles
        .find(|r| r.paints(prop, c))
        .map(|r| Value::color(recolored(c >> 24, r.to)))
}

/// Gradient cell `prop` holding `value`, a list of colours or an object
/// with a `colors` list, with each stop the first of `roles` paints
/// painted. `None` when no stop changes.
fn prop_recolor_gradient(prop: PropId, value: &Value, roles: &[&PropRecolor]) -> Option<Value> {
    map_stops(value, |c| {
        prop_recolor_cell(prop, &Value::color(c), roles.iter().copied()).and_then(|v| v.as_color())
    })
}

/// Gradient `value`, a list of colours (values, or words) or an object
/// with a `colors` list, with `f` applied to each stop, `0xAARRGGBB`.
/// `None` when no stop changes.
fn map_stops(value: &Value, f: impl Fn(u32) -> Option<u32>) -> Option<Value> {
    let stops = |v: &Value| -> Option<Value> {
        let mut changed = false;
        let mut map = |c: u32| match f(c) {
            Some(new) => {
                changed = true;
                new
            }
            None => c,
        };
        let out = match v {
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|v| match v.as_color() {
                        Some(c) => Value::color(map(c)),
                        None => v.clone(),
                    })
                    .collect(),
            ),
            Value::U32Array(words) => Value::U32Array(words.iter().map(|c| map(*c)).collect()),
            _ => return None,
        };
        changed.then_some(out)
    };
    match value {
        Value::Object(fields) => {
            let mut fields = fields.clone();
            let (_, colors) = fields.iter_mut().find(|(p, _)| *p == COLORS)?;
            *colors = stops(colors)?;
            Some(Value::Object(fields))
        }
        v => stops(v),
    }
}

/// A `spans` cell with `f` applied to each span's `color`. `None` when no
/// span changes.
fn map_spans(value: &Value, f: impl Fn(u32) -> Option<u32>) -> Option<Value> {
    let Value::Array(spans) = value else {
        return None;
    };
    let mut changed = false;
    let out = spans
        .iter()
        .map(|span| {
            let Value::Object(fields) = span else {
                return span.clone();
            };
            let mut fields = fields.clone();
            for (p, v) in &mut fields {
                if *p == rekindle_wire::ids::COLOR
                    && let Some(new) = v.as_color().and_then(&f)
                {
                    *v = Value::color(new);
                    changed = true;
                }
            }
            Value::Object(fields)
        })
        .collect();
    changed.then_some(Value::Array(out))
}

/// A `spans` cell with the `prop` string of each span's `image` record
/// written as `to` maps it. `None` when no image changes.
fn map_span_images(value: &Value, prop: PropId, to: &BTreeMap<String, String>) -> Option<Value> {
    let image = PropId::from_name("image")?;
    let Value::Array(spans) = value else {
        return None;
    };
    let mut changed = false;
    let out = spans
        .iter()
        .map(|span| {
            let Value::Object(fields) = span else {
                return span.clone();
            };
            let mut fields = fields.clone();
            for (p, v) in &mut fields {
                let Value::Object(img) = v else { continue };
                if *p != image {
                    continue;
                }
                for (q, s) in img.iter_mut() {
                    if *q == prop
                        && let Value::Str(old) = s
                        && let Some(new) = to.get(old.as_str())
                    {
                        *s = Value::Str(new.clone());
                        changed = true;
                    }
                }
            }
            Value::Object(fields)
        })
        .collect();
    changed.then_some(Value::Array(out))
}

/// A `spans` cell of the guest's with `recolors` applied, as the engine
/// draws it: what a [`Write`] of spans starts from to keep the theme's
/// colours. `None` when they change no span.
pub fn recolored_spans(spans: &Value, recolors: &[Recolor]) -> Option<Value> {
    let to = RecolorMap::new(recolors);
    map_spans(spans, |c| {
        to.get(c, ColorRole::Content).map(|t| recolored(c >> 24, t))
    })
}

/// `to` (`0xRRGGBBAA`) with its alpha multiplied by `alpha` (0 to 255), as
/// the wire's `0xAARRGGBB`.
fn recolored(alpha: u32, to: u32) -> u32 {
    let a = ((to & 0xff) * alpha + 127) / 255;
    (a << 24) | (to >> 8)
}

/// The node an order rule on `node` places: `node`, or the wrapper it is
/// the only child of, and so on up. A surface the guest wraps, such as a
/// button in a slot of its own, is placed among the slot's siblings.
fn placed(guest: &select::View<'_>, mut node: NodeId) -> NodeId {
    while let Some(p) = guest.parent(node) {
        if guest.children(p).len() != 1 || guest.parent(p).is_none() {
            break;
        }
        node = p;
    }
    node
}

/// The row an event on a list names.
enum Row {
    /// As the host counts it, or the event names none.
    Same,
    /// One of rekindle's own.
    Own,
    /// The event with the row as the guest counts it.
    At(Event),
}

/// Where mount `m` goes in `list`: before the first child its `before`
/// finds, else after the first its `after` finds, else last.
fn mount_index(view: &select::View<'_>, list: &[NodeId], m: &Mount) -> usize {
    let find = |s: &Selector| list.iter().position(|c| view.matches(*c, s));
    m.before
        .as_ref()
        .and_then(find)
        .or_else(|| m.after.as_ref().and_then(find).map(|i| i + 1))
        .unwrap_or(list.len())
}

/// A [`RowAction::Replace`], with the nodes it applies to this turn.
struct Rewrite<'w> {
    nodes: BTreeSet<NodeId>,
    prop: PropId,
    from: &'w str,
    to: &'w str,
}

impl Rewrite<'_> {
    fn apply(&self, node: NodeId, props: &mut [(PropId, Value)]) {
        if !self.nodes.contains(&node) {
            return;
        }
        for (p, v) in props.iter_mut() {
            if let Value::Str(s) = &*v
                && *p == self.prop
                && s.contains(self.from)
            {
                *v = Value::Str(s.replace(self.from, self.to));
            }
        }
    }
}

#[cfg(test)]
mod tests;
