//! UI as a tree of nodes the host keeps (`ui-tree`, requires `ui`).
//!
//! A [`Node`] is a plain description of a component, its props, its
//! children and the closures that run on its events, built with the
//! [`components`](crate::components) builders. A view is a function from
//! the plugin's state to a node. [`open`] opens a root drawn by a view, and
//! after every call into the plugin (a handler, an event, a timer) the SDK
//! runs each open view again, compares the result with what it sent last
//! and sends only the ops that change the host's tree. Nothing crosses to
//! the host when nothing changed.
//!
//! ```no_run
//! use rekindle_sdk::components::*;
//! use rekindle_sdk::prelude::*;
//! use rekindle_sdk::tree::{self, RootKind};
//!
//! struct Counter {
//!     n: u32,
//! }
//!
//! impl Counter {
//!     fn view(&self) -> Node<Self> {
//!         modal()
//!             .title("Counter")
//!             .child(text().content(&format!("{} clicks", self.n)))
//!             .child(button().label("Add one").on_press(|s: &mut Self, _| s.n += 1))
//!             .into()
//!     }
//! }
//!
//! impl Plugin for Counter {
//!     fn activate(_: &Granted) -> Result<Self, String> {
//!         Ok(Counter { n: 0 })
//!     }
//!
//!     fn on_keybind(&mut self, _id: &str) {
//!         tree::open("counter", RootKind::Modal, Self::view);
//!     }
//! }
//! # rekindle_sdk::plugin!(Counter);
//! ```
//!
//! Nodes with a [`Node::key`] keep their identity when they move among
//! their siblings, so a field keeps its focus and caret; the others are
//! matched by position. Give the rows of a list a key.
//!
//! [`show`] sends a node once, without a view, for a tree that changes only
//! when the plugin shows it again. Events on a node without a closure for
//! them arrive at [`Plugin::on_tree_event`](crate::Plugin::on_tree_event)
//! with the node's id; [`handle_of`] gives the [`Node::id`] it was given.
//! [`ui::page`](crate::ui::page), [`ui::modal`](crate::ui::modal),
//! [`ui::popout`](crate::ui::popout) and the other surfaces are built on
//! this module.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;

pub use crate::raw::exports::rekindle::plugin::ui_tree_handler::{TreeEvent, TreeValue};
use crate::raw::rekindle::plugin::ui_tree as raw;
use crate::{Color, Modifiers};
pub use raw::{Op, Placement, PropValue, RootKind, TreeError};

/// A node's id, unique within the plugin.
pub type NodeId = u32;

/// The component of a text node.
pub const TEXT: &str = "#text";

/// A closure on a node's event, on the plugin's state.
type Handler = Rc<dyn Fn(&mut dyn Any, &TreeEvent)>;

/// A press on a button, row, column or avatar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    /// The modifier keys held. Shift+click is how the client's own pickers
    /// pick several things.
    pub modifiers: Modifiers,
}

/// A value a node's event carries, as the closure for it takes it.
pub trait EventValue: Sized {
    /// The value of `ev`, or `None` if it carries another type.
    fn of(ev: &TreeEvent) -> Option<Self>;
}

impl EventValue for () {
    fn of(_: &TreeEvent) -> Option<Self> {
        Some(())
    }
}

impl EventValue for Press {
    fn of(ev: &TreeEvent) -> Option<Self> {
        Some(Press {
            modifiers: ev.modifiers,
        })
    }
}

macro_rules! event_value {
    ($($t:ty => $v:ident),*) => {$(
        impl EventValue for $t {
            fn of(ev: &TreeEvent) -> Option<Self> {
                match &ev.value {
                    TreeValue::$v(v) => Some(v.clone()),
                    _ => None,
                }
            }
        }
    )*};
}
event_value!(bool => Flag, f64 => Number, u32 => Index, String => Text, Color => Color, Vec<String> => Texts);

/// A description of a node: its component, props, children, the events
/// the plugin listens for and the closures that run on them. Build one with
/// the [`components`](crate::components) builders.
///
/// `P` is the plugin's state, which the closures take as `&mut P`. A node
/// without closures is a `Node<()>`, and [`Node::forget`] turns any node
/// into one.
pub struct Node<P = ()> {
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
    handlers: Vec<(&'static str, Handler)>,
    state: PhantomData<fn(&mut P)>,
}

impl<P> Clone for Node<P> {
    fn clone(&self) -> Self {
        Self {
            component: self.component,
            key: self.key.clone(),
            props: self.props.clone(),
            text: self.text.clone(),
            children: self.children.clone(),
            listens: self.listens.clone(),
            handlers: self.handlers.clone(),
            state: PhantomData,
        }
    }
}

/// Two nodes are equal when they draw the same. Closures don't count.
impl<P> PartialEq for Node<P> {
    fn eq(&self, other: &Self) -> bool {
        self.component == other.component
            && self.key == other.key
            && self.props == other.props
            && self.text == other.text
            && self.children == other.children
            && self.listens == other.listens
    }
}

impl<P> std::fmt::Debug for Node<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Node");
        d.field("component", &self.component);
        if let Some(k) = &self.key {
            d.field("key", k);
        }
        if self.component == TEXT {
            d.field("text", &self.text);
        }
        let on: Vec<&str> = self.handlers.iter().map(|(e, _)| *e).collect();
        d.field("props", &self.props)
            .field("listens", &self.listens)
            .field("on", &on)
            .field("children", &self.children)
            .finish_non_exhaustive()
    }
}

impl<P> Node<P> {
    /// A node of `component` with nothing set.
    pub fn new(component: &'static str) -> Self {
        Self {
            component,
            key: None,
            props: Vec::new(),
            text: String::new(),
            children: Vec::new(),
            listens: Vec::new(),
            handlers: Vec::new(),
            state: PhantomData,
        }
    }

    /// A text node.
    pub fn text(text: &str) -> Self {
        Self {
            text: text.into(),
            ..Self::new(TEXT)
        }
    }

    /// The same node as a `Node<()>`. Its closures stay, and still take the
    /// state they were written for.
    pub fn forget(self) -> Node {
        Node {
            component: self.component,
            key: self.key,
            props: self.props,
            text: self.text,
            children: self.children,
            listens: self.listens,
            handlers: self.handlers,
            state: PhantomData,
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
    pub fn child(mut self, child: impl Into<Node<P>>) -> Self {
        self.children.push(child.into().forget());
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

    /// Listens for `event` and runs `f` on it with the plugin's state and
    /// the event's value, replacing an earlier closure for `event`. An
    /// event whose value isn't a `T` is dropped.
    pub fn on<T: EventValue>(mut self, event: &'static str, f: impl Fn(&mut P, T) + 'static) -> Self
    where
        P: 'static,
    {
        self.handlers.retain(|(e, _)| *e != event);
        self.handlers.push((
            event,
            Rc::new(move |p, ev| {
                if let (Some(p), Some(v)) = (p.downcast_mut::<P>(), T::of(ev)) {
                    f(p, v);
                }
            }),
        ));
        self.listen(event)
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

impl Mounted {
    fn find(&self, node: NodeId) -> Option<&Mounted> {
        if self.id == node {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(node))
    }
}

#[derive(Debug)]
struct Shown {
    kind: RootKind,
    root: Mounted,
}

/// A view, on the plugin's state. `None` when the state isn't the type it
/// was written for.
type View = Rc<dyn Fn(&dyn Any) -> Option<Node>>;

#[derive(Default)]
struct State {
    next: NodeId,
    /// By surface key.
    shown: HashMap<String, Shown>,
    /// The views [`open`] opened, by surface key.
    views: Vec<(String, RootKind, View)>,
    /// The surface of the root whose closure is running.
    current: Option<String>,
    /// What runs the views, once there are any.
    render: Option<fn(&dyn Any)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { next: 1, ..State::default() });
}

fn alloc(st: &mut State) -> NodeId {
    let id = st.next;
    st.next = st.next.wrapping_add(1).max(1);
    id
}

/// The ops that create `node` and everything under it, last under
/// `parent`. Each node goes under its parent right after it is created, so
/// the ops can be sent in parts ([`apply`]) without leaving a node that
/// nothing holds.
fn mount(st: &mut State, node: Node, parent: Option<NodeId>, ops: &mut Vec<Op>) -> Mounted {
    let id = alloc(st);
    ops.push(Op::Create((id, node.component.to_string())));
    if let Some(p) = parent {
        ops.push(Op::Insert((p, id, None)));
    }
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
        .map(|c| mount(st, c, Some(id), ops))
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
            let m = mount(st, n, Some(parent), ops);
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
    // The fresh nodes went in last, in order, as they were mounted.
    if !(in_order && fresh_last) {
        ops.extend(out.iter().map(|m| Op::Insert((parent, m.id, None))));
    }
    out
}

/// Ops in one `apply`: the host refuses more outside a user gesture.
const MAX_OPS: usize = 256;

/// `ops` in parts of at most [`MAX_OPS`], never splitting a node's
/// `create` from the `insert` that puts it under its parent.
fn parts(ops: &[Op]) -> Vec<&[Op]> {
    let mut out = Vec::new();
    let mut rest = ops;
    while rest.len() > MAX_OPS {
        let mut at = MAX_OPS;
        if let (Op::Create((id, _)), Op::Insert((_, child, _))) = (&rest[at - 1], &rest[at])
            && id == child
        {
            at -= 1;
        }
        let (part, tail) = rest.split_at(at);
        out.push(part);
        rest = tail;
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

fn apply(ops: &[Op]) -> Result<(), TreeError> {
    let mut sent = 0;
    for part in parts(ops) {
        raw::apply(part).map_err(|(i, e)| {
            let i = sent + i as usize;
            crate::warn!("ui-tree refused op {i} ({e:?}): {:?}", ops.get(i));
            e
        })?;
        sent += part.len();
    }
    Ok(())
}

/// Opens `root` as a surface of `kind`, keyed by `surface`, or brings the
/// one open under that key in line with it. A popout or modal opens only
/// during a user gesture; once open, changes to it don't need one.
pub fn show<P>(
    surface: &str,
    kind: RootKind,
    root: impl Into<Node<P>>,
) -> Result<NodeId, TreeError> {
    let root = root.into().forget();
    let shown = STATE.with(|s| s.borrow_mut().shown.remove(surface));
    let mut ops = Vec::new();
    let reopen = match shown {
        Some(s) if s.kind == kind && s.root.node.component == root.component => {
            let m = STATE.with(|st| patch(&mut st.borrow_mut(), s.root, root, &mut ops));
            let id = m.id;
            if let Err(e) = apply(&ops) {
                // Part of the change may have gone through: start again
                // next time.
                raw::close(id);
                let _ = apply(&[Op::Remove(id)]);
                return Err(e);
            }
            STATE.with(|st| {
                st.borrow_mut()
                    .shown
                    .insert(surface.into(), Shown { kind, root: m })
            });
            return Ok(id);
        }
        Some(s) => Some(s.root.id),
        None => None,
    };
    if let Some(old) = reopen {
        raw::close(old);
        ops.push(Op::Remove(old));
    }
    let m = STATE.with(|st| mount(&mut st.borrow_mut(), root, None, &mut ops));
    let id = m.id;
    if let Err(e) = apply(&ops) {
        let _ = apply(&[Op::Remove(id)]);
        return Err(e);
    }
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

/// Opens a root of `kind` under `surface`, drawn by `view` from the
/// plugin's state, or gives the root open there a new view. The view runs
/// when the current call into the plugin returns, and again after every
/// later one while the root is open, and the host gets only what changed.
/// A popout or modal opens only during a user gesture; a refusal is logged.
///
/// `view` is usually a method: `tree::open("picker", RootKind::Modal, Self::picker)`.
/// A root without an [`id`](Node::id) gets `surface` as its id, which is
/// the surface the host reports for a popout, modal or page.
pub fn open<P: 'static>(surface: &str, kind: RootKind, view: impl Fn(&P) -> Node<P> + 'static) {
    let handle = (!surface.is_empty()
        && surface.len() <= 64
        && surface
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')))
    .then(|| surface.to_string());
    let view: View = Rc::new(move |p| {
        let root = view(p.downcast_ref::<P>()?).forget();
        Some(match &handle {
            Some(id) if root.prop("id").is_none() => root.id(id),
            _ => root,
        })
    });
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        st.views.retain(|(s, _, _)| s != surface);
        st.views.push((surface.to_string(), kind, view));
        st.render = Some(render_views);
    });
}

/// Whether a view is open under `surface`.
pub fn is_open(surface: &str) -> bool {
    STATE.with(|st| st.borrow().views.iter().any(|(s, _, _)| s == surface))
}

/// Runs every open view on `state` and sends what changed. A view whose
/// root the host refuses is closed. It does nothing until the plugin first
/// opens a view, so a plugin without one doesn't link `ui-tree`.
pub(crate) fn render(state: &dyn Any) {
    if let Some(f) = STATE.with(|st| st.borrow().render) {
        f(state);
    }
}

fn render_views(state: &dyn Any) {
    let views: Vec<(String, RootKind, View)> = STATE.with(|st| st.borrow().views.clone());
    for (surface, kind, view) in views {
        let Some(node) = view(state) else { continue };
        if let Err(e) = show(&surface, kind, node) {
            crate::warn!("the view `{surface}` wasn't shown: {e:?}");
            close(&surface);
        }
    }
}

/// Closes the root open under `surface`, with its view, and frees its
/// nodes.
pub fn close(surface: &str) {
    STATE.with(|st| st.borrow_mut().views.retain(|(s, _, _)| s != surface));
    if let Some(s) = STATE.with(|st| st.borrow_mut().shown.remove(surface)) {
        raw::close(s.root.id);
        let _ = apply(&[Op::Remove(s.root.id)]);
    }
}

/// Closes the popout or modal whose node's closure is running. It does
/// nothing in other roots, so a closure shared by a popout and a picker
/// tab closes only the popout.
pub fn close_current() {
    let current = STATE.with(|st| {
        let st = st.borrow();
        let s = st.current.clone()?;
        let kind = &st.shown.get(&s)?.kind;
        matches!(kind, RootKind::Popout(_) | RootKind::Modal).then_some(s)
    });
    if let Some(s) = current {
        close(&s);
    }
}

/// The closure on `node` for `ev`'s kind, with the surface of its root.
fn handler(ev: &TreeEvent) -> Option<(String, Handler)> {
    STATE.with(|st| {
        st.borrow().shown.iter().find_map(|(k, s)| {
            let m = s.root.find(ev.node)?;
            let h = m.node.handlers.iter().find(|(e, _)| *e == ev.kind)?;
            Some((k.clone(), h.1.clone()))
        })
    })
}

/// Runs the closure on the node `ev` is for, if it has one for `ev`'s
/// kind. Whether one ran.
pub(crate) fn dispatch(ev: &TreeEvent, state: &mut dyn Any) -> bool {
    let Some((surface, h)) = handler(ev) else {
        return false;
    };
    let before = STATE.with(|st| st.borrow_mut().current.replace(surface));
    h(state, ev);
    STATE.with(|st| st.borrow_mut().current = before);
    true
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
        st.views.retain(|(s, _, _)| *s != key);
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
    STATE.with(|st| {
        st.borrow().shown.iter().find_map(|(k, s)| {
            let m = s.root.find(node)?;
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
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        st.shown.clear();
        st.views.clear();
    });
}

/// The `ui-error` a tree error stands for, for the surfaces whose calls
/// return one.
pub(crate) fn ui_error(e: TreeError) -> crate::ui::UiError {
    use crate::ui::UiError;
    match e {
        TreeError::Unavailable => UiError::Unavailable,
        TreeError::Invalid => UiError::Invalid,
        TreeError::Limit => UiError::Limit,
        TreeError::NoGesture => UiError::NoGesture,
        TreeError::NotFound => UiError::NotFound,
    }
}

/// The components this host draws, each with the variants it draws.
pub fn components() -> Vec<(String, Vec<String>)> {
    raw::components()
}

/// The icon names this host draws.
pub fn icons() -> Vec<String> {
    raw::icons()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::*;

    struct Faces {
        picked: Vec<String>,
    }

    fn view(faces: &[&str], query: &str) -> Node {
        column()
            .child(
                input()
                    .search()
                    .value(query)
                    .on_input(|s: &mut Faces, q| s.picked.push(q)),
            )
            .children(faces.iter().map(|f| {
                let face = (*f).to_string();
                button()
                    .ghost()
                    .key(f)
                    .content(f)
                    .on_press(move |s: &mut Faces, _| s.picked.push(face.clone()))
            }))
            .0
            .forget()
    }

    fn diff(old: &Mounted, new: Node) -> (Mounted, Vec<Op>) {
        let mut st = State {
            next: 100,
            ..State::default()
        };
        let mut ops = Vec::new();
        let m = patch(&mut st, old.clone(), new, &mut ops);
        (m, ops)
    }

    fn first_mount(node: Node) -> (Mounted, Vec<Op>) {
        let mut st = State {
            next: 1,
            ..State::default()
        };
        let mut ops = Vec::new();
        let m = mount(&mut st, node, None, &mut ops);
        (m, ops)
    }

    #[test]
    fn a_long_list_goes_in_parts_that_keep_each_node_under_its_parent() {
        let faces: Vec<String> = (0..200).map(|i| format!("face {i}")).collect();
        let faces: Vec<&str> = faces.iter().map(String::as_str).collect();
        let (_, ops) = first_mount(view(&faces, ""));
        assert!(ops.len() > 3 * MAX_OPS);
        let parts = parts(&ops);
        assert_eq!(parts.concat(), ops);
        for p in &parts {
            assert!(p.len() <= MAX_OPS);
            // Every node a part creates is under a parent by its end.
            for (i, op) in p.iter().enumerate() {
                if let Op::Create((id, _)) = op
                    && *id != 1
                {
                    assert!(
                        matches!(p.get(i + 1), Some(Op::Insert((_, c, _))) if c == id),
                        "{op:?} at the end of a part"
                    );
                }
            }
        }
    }

    #[test]
    fn the_same_view_sends_nothing() {
        let (m, ops) = first_mount(view(&["(^_^)", "(T_T)"], ""));
        assert!(ops.len() > 5);
        let (_, ops) = diff(&m, view(&["(^_^)", "(T_T)"], ""));
        assert!(ops.is_empty(), "{ops:?}");
    }

    #[test]
    fn a_changed_prop_sends_one_set() {
        let (m, _) = first_mount(view(&["(^_^)"], ""));
        let (_, ops) = diff(&m, view(&["(^_^)"], "ca"));
        let input = m.children[0].id;
        assert_eq!(
            ops,
            [Op::Set((
                input,
                vec![("value".into(), PropValue::Text("ca".into()))]
            ))]
        );
    }

    #[test]
    fn keyed_rows_keep_their_nodes_when_one_goes() {
        let (m, _) = first_mount(view(&["a", "b", "c"], ""));
        let (b, c) = (m.children[2].id, m.children[3].id);
        let (m2, ops) = diff(&m, view(&["b", "c"], ""));
        assert_eq!(ops, [Op::Remove(m.children[1].id)]);
        assert_eq!((m2.children[1].id, m2.children[2].id), (b, c));
    }

    #[test]
    fn closures_take_the_plugin_state_and_the_value() {
        let (m, _) = first_mount(view(&["(^_^)"], ""));
        let mut faces = Faces { picked: Vec::new() };
        let ev = |node, kind: &str, value| TreeEvent {
            node,
            kind: kind.into(),
            value,
            modifiers: crate::slots::NO_MODS,
        };
        let run = |m: &Mounted, ev: TreeEvent, s: &mut Faces| {
            let n = m.find(ev.node).unwrap();
            let (_, h) = n.node.handlers.iter().find(|(e, _)| *e == ev.kind).unwrap();
            h(s, &ev);
        };
        run(
            &m,
            ev(m.children[1].id, "press", TreeValue::None),
            &mut faces,
        );
        run(
            &m,
            ev(m.children[0].id, "input", TreeValue::Text("cat".into())),
            &mut faces,
        );
        assert_eq!(faces.picked, ["(^_^)", "cat"]);
        // Listening comes with the closure.
        assert_eq!(m.children[1].node.listens, ["press"]);
    }
}
