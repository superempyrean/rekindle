//! UI as a tree of nodes the host keeps (`ui-tree`, requires `ui`).
//!
//! A [`Node`] is a plain description of a component, its props and its
//! children, built with the [`components`](crate::components) builders.
//! [`show`] opens it as a root of a [`RootKind`], or brings an open root in
//! line with it: the SDK compares it with what it sent last and sends only
//! the ops that change the host's tree. Nodes with a [`Node::key`] keep
//! their identity when they move, so a field keeps its focus and caret.
//!
//! ```no_run
//! # use rekindle_sdk::components::*;
//! # use rekindle_sdk::tree::{self, RootKind};
//! let root = column()
//!     .child(text().heading().content("Faces"))
//!     .child(button().label("(^_^)").ghost().listen_press().key("smile"));
//! tree::show("faces", RootKind::SettingsExtra, root).unwrap();
//! ```
//!
//! Events on a node arrive at [`Plugin::on_tree_event`](crate::Plugin::on_tree_event)
//! with the node's id; [`handle_of`] gives the [`Node::id`] it was given.
//! [`Panel`](crate::ui::Panel) is built on this module.

use std::cell::RefCell;
use std::collections::HashMap;

pub use crate::raw::exports::rekindle::plugin::ui_tree_handler::{TreeEvent, TreeValue};
use crate::raw::rekindle::plugin::ui_tree as raw;
pub use raw::{Op, Placement, PropValue, RootKind, TreeError};

/// A node's id, unique within the plugin.
pub type NodeId = u32;

/// The component of a text node.
pub const TEXT: &str = "#text";

/// A description of a node: its component, props, children and the
/// events the plugin listens for. Build one with the
/// [`components`](crate::components) builders.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// `button`, `row`, ..., or [`TEXT`].
    pub component: &'static str,
    /// Matches the node with the one shown before it, among its siblings.
    pub key: Option<String>,
    /// Its props, in the order they were set.
    pub props: Vec<(String, PropValue)>,
    /// The content of a [`TEXT`] node.
    pub text: String,
    /// Its children, in order.
    pub children: Vec<Node>,
    /// The events the plugin listens for on it.
    pub listens: Vec<&'static str>,
}

impl Node {
    /// A node of `component` with nothing set.
    pub fn new(component: &'static str) -> Self {
        Self {
            component,
            key: None,
            props: Vec::new(),
            text: String::new(),
            children: Vec::new(),
            listens: Vec::new(),
        }
    }

    /// A text node.
    pub fn text(text: &str) -> Self {
        Self {
            text: text.into(),
            ..Self::new(TEXT)
        }
    }

    /// Sets a prop, replacing an earlier value.
    pub fn set(mut self, name: &str, value: PropValue) -> Self {
        self.props.retain(|(n, _)| n != name);
        self.props.push((name.into(), value));
        self
    }

    /// The node's `id`: a handle for tests, and the element id a host
    /// that draws the tree as a panel reports.
    pub fn id(self, id: &str) -> Self {
        self.set("id", PropValue::Text(id.into()))
    }

    /// Matches the node with the one with the same key shown before.
    pub fn key(mut self, key: &str) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Adds a child.
    pub fn child(mut self, child: impl Into<Node>) -> Self {
        self.children.push(child.into());
        self
    }

    /// Listens for `event` (`press`, `input`, `submit`, `change`,
    /// `dismiss`).
    pub fn listen(mut self, event: &'static str) -> Self {
        if !self.listens.contains(&event) {
            self.listens.push(event);
        }
        self
    }

    fn prop(&self, name: &str) -> Option<&PropValue> {
        self.props.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

/// A node as the host has it.
#[derive(Debug, Clone)]
struct Mounted {
    id: NodeId,
    node: Node,
    children: Vec<Mounted>,
}

#[derive(Debug)]
struct Shown {
    kind: RootKind,
    root: Mounted,
}

#[derive(Default)]
struct State {
    next: NodeId,
    /// By surface key.
    shown: HashMap<String, Shown>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { next: 1, shown: HashMap::new() });
}

fn alloc(st: &mut State) -> NodeId {
    let id = st.next;
    st.next = st.next.wrapping_add(1).max(1);
    id
}

/// The ops that create `node` and everything under it.
fn mount(st: &mut State, node: Node, ops: &mut Vec<Op>) -> Mounted {
    let id = alloc(st);
    ops.push(Op::Create((id, node.component.to_string())));
    if node.component == TEXT {
        ops.push(Op::Text((id, node.text.clone())));
    }
    if !node.props.is_empty() {
        ops.push(Op::Set((id, node.props.clone())));
    }
    if !node.listens.is_empty() {
        ops.push(Op::Listen((
            id,
            node.listens.iter().map(|l| (*l).to_string()).collect(),
        )));
    }
    let mut node = node;
    let children = std::mem::take(&mut node.children);
    let children: Vec<Mounted> = children
        .into_iter()
        .map(|c| {
            let m = mount(st, c, ops);
            ops.push(Op::Insert((id, m.id, None)));
            m
        })
        .collect();
    Mounted { id, node, children }
}

/// The ops that bring `old` in line with `new`.
fn patch(st: &mut State, old: Mounted, new: Node, ops: &mut Vec<Op>) -> Mounted {
    let id = old.id;
    if old.node.component == TEXT && old.node.text != new.text {
        ops.push(Op::Text((id, new.text.clone())));
    }
    let mut set: Vec<(String, PropValue)> = new
        .props
        .iter()
        .filter(|(n, v)| old.node.prop(n) != Some(v))
        .cloned()
        .collect();
    set.extend(
        old.node
            .props
            .iter()
            .filter(|(n, _)| new.prop(n).is_none())
            .map(|(n, _)| (n.clone(), PropValue::Unset)),
    );
    if !set.is_empty() {
        ops.push(Op::Set((id, set)));
    }
    if old.node.listens != new.listens {
        ops.push(Op::Listen((
            id,
            new.listens.iter().map(|l| (*l).to_string()).collect(),
        )));
    }
    let mut new = new;
    let children = patch_children(st, id, old.children, std::mem::take(&mut new.children), ops);
    Mounted {
        id,
        node: new,
        children,
    }
}

fn patch_children(
    st: &mut State,
    parent: NodeId,
    old: Vec<Mounted>,
    new: Vec<Node>,
    ops: &mut Vec<Op>,
) -> Vec<Mounted> {
    let mut old: Vec<Option<Mounted>> = old.into_iter().map(Some).collect();
    let old_order: Vec<NodeId> = old.iter().flatten().map(|m| m.id).collect();
    let same = |m: &Mounted, n: &Node| m.node.component == n.component && m.node.key == n.key;
    let mut out = Vec::with_capacity(new.len());
    let mut fresh = Vec::new();
    for (i, n) in new.into_iter().enumerate() {
        // The same key, else the unkeyed node in the same place.
        let at = match &n.key {
            Some(_) => old
                .iter()
                .position(|m| m.as_ref().is_some_and(|m| same(m, &n))),
            None => old
                .get(i)
                .and_then(|m| m.as_ref())
                .is_some_and(|m| same(m, &n))
                .then_some(i),
        };
        if let Some(m) = at.and_then(|at| old[at].take()) {
            out.push(patch(st, m, n, ops));
        } else {
            let m = mount(st, n, ops);
            fresh.push(m.id);
            out.push(m);
        }
    }
    for m in old.into_iter().flatten() {
        ops.push(Op::Remove(m.id));
    }
    let kept: Vec<NodeId> = out
        .iter()
        .map(|m| m.id)
        .filter(|id| !fresh.contains(id))
        .collect();
    let in_order = old_order
        .iter()
        .filter(|id| kept.contains(id))
        .eq(kept.iter());
    let fresh_last = out
        .iter()
        .skip_while(|m| !fresh.contains(&m.id))
        .all(|m| fresh.contains(&m.id));
    if in_order && fresh_last {
        ops.extend(fresh.iter().map(|id| Op::Insert((parent, *id, None))));
    } else {
        ops.extend(out.iter().map(|m| Op::Insert((parent, m.id, None))));
    }
    out
}

fn apply(ops: &[Op]) -> Result<(), TreeError> {
    if ops.is_empty() {
        return Ok(());
    }
    raw::apply(ops).map_err(|(i, e)| {
        crate::warn!("ui-tree refused op {i} ({e:?}): {:?}", ops.get(i as usize));
        e
    })
}

/// Opens `root` as a surface of `kind`, keyed by `surface`, or brings the
/// one open under that key in line with it. A popout or modal opens only
/// during a user gesture; once open, changes to it don't need one.
pub fn show(surface: &str, kind: RootKind, root: impl Into<Node>) -> Result<NodeId, TreeError> {
    let root = root.into();
    let shown = STATE.with(|s| s.borrow_mut().shown.remove(surface));
    let mut ops = Vec::new();
    let reopen = match shown {
        Some(s) if s.kind == kind && s.root.node.component == root.component => {
            let m = STATE.with(|st| patch(&mut st.borrow_mut(), s.root, root, &mut ops));
            let r = apply(&ops);
            let id = m.id;
            STATE.with(|st| {
                st.borrow_mut()
                    .shown
                    .insert(surface.into(), Shown { kind, root: m })
            });
            return r.map(|()| id);
        }
        Some(s) => Some(s.root.id),
        None => None,
    };
    if let Some(old) = reopen {
        raw::close(old);
        ops.push(Op::Remove(old));
    }
    let m = STATE.with(|st| mount(&mut st.borrow_mut(), root, &mut ops));
    let id = m.id;
    apply(&ops)?;
    if let Err(e) = raw::open(id, &kind) {
        let _ = apply(&[Op::Remove(id)]);
        return Err(e);
    }
    STATE.with(|st| {
        st.borrow_mut()
            .shown
            .insert(surface.into(), Shown { kind, root: m })
    });
    Ok(id)
}

/// Closes the root open under `surface` and frees its nodes.
pub fn close(surface: &str) {
    if let Some(s) = STATE.with(|st| st.borrow_mut().shown.remove(surface)) {
        raw::close(s.root.id);
        let _ = apply(&[Op::Remove(s.root.id)]);
    }
}

/// Closes every open root of `kind`.
pub fn close_kind(kind: &RootKind) {
    let keys: Vec<String> = STATE.with(|st| {
        st.borrow()
            .shown
            .iter()
            .filter(|(_, s)| s.kind == *kind)
            .map(|(k, _)| k.clone())
            .collect()
    });
    for k in keys {
        close(&k);
    }
}

/// The user closed `root`, and the host freed its nodes: forget it. The
/// surface key it was shown under, if the SDK showed it.
pub fn closed(root: NodeId) -> Option<String> {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        let key = st
            .shown
            .iter()
            .find(|(_, s)| s.root.id == root)
            .map(|(k, _)| k.clone())?;
        st.shown.remove(&key);
        Some(key)
    })
}

/// A node the SDK showed, as [`handle_of`] finds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Handle {
    /// The surface key of its root.
    pub surface: String,
    /// Its [`Node::id`].
    pub id: Option<String>,
    /// Its component.
    pub component: &'static str,
    /// Its props as last shown.
    pub props: Vec<(String, PropValue)>,
}

impl Handle {
    /// One of its props.
    pub fn prop(&self, name: &str) -> Option<&PropValue> {
        self.props.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

/// Where `node` is and what it is, if the SDK showed it.
pub fn handle_of(node: NodeId) -> Option<Handle> {
    fn find(m: &Mounted, node: NodeId) -> Option<&Mounted> {
        if m.id == node {
            return Some(m);
        }
        m.children.iter().find_map(|c| find(c, node))
    }
    STATE.with(|st| {
        st.borrow().shown.iter().find_map(|(k, s)| {
            let m = find(&s.root, node)?;
            let id = match m.node.prop("id") {
                Some(PropValue::Text(t)) => Some(t.clone()),
                _ => None,
            };
            Some(Handle {
                surface: k.clone(),
                id,
                component: m.node.component,
                props: m.node.props.clone(),
            })
        })
    })
}

/// The root open under `surface`, if any.
pub fn root_of(surface: &str) -> Option<NodeId> {
    STATE.with(|st| st.borrow().shown.get(surface).map(|s| s.root.id))
}

/// Forget every root, as when the plugin deactivates. The host frees the
/// nodes itself.
pub(crate) fn reset() {
    STATE.with(|st| st.borrow_mut().shown.clear());
}

/// The components this host draws, each with the variants it draws.
pub fn components() -> Vec<(String, Vec<String>)> {
    raw::components()
}

/// The icon names this host draws.
pub fn icons() -> Vec<String> {
    raw::icons()
}
