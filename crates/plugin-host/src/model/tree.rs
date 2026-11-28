//! A plugin's `ui-tree`: the nodes it created, the roots it opened, and the
//! checks every op passes before the host keeps it.
//!
//! The runtime keeps one [`Tree`] per plugin. A backend draws an open root
//! from its [`TreeView`]. A backend that only draws panels gets the root
//! as a list of [`Element`]s from [`lower`], and reports interactions with
//! them as [`UiEvent`]s, which [`event_from_ui`] turns back into tree
//! events.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use super::components::{self, COMMON_PROPS, Children, PropType, TEXT_NODE};
use super::{Color, Element, Icon, Mods, Place, Span, SpanColor, UiValue};

pub type NodeId = u32;

/// Nodes under one open root.
pub const MAX_ROOT_NODES: usize = 2000;
/// Open roots, not counting accessories and profile sections, which have
/// limits of their own.
pub const MAX_ROOTS: usize = 16;
/// Nodes a plugin holds, open or not.
pub const MAX_NODES: usize = 32_000;
/// Ops in one `apply` outside a user gesture.
pub const MAX_OPS_OUTSIDE_GESTURE: usize = 256;
/// The first node id of the host's own trees, such as the generated
/// settings page. A plugin's ids are below it.
pub const HOST_NODES: NodeId = 0xFFF0_0000;
/// Characters in one text value.
const MAX_TEXT: usize = 4000;
/// Strings in one `texts` value.
const MAX_TEXTS: usize = 1000;

/// A prop's value (`ui-tree.prop-value`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum PropValue {
    Unset,
    Flag(bool),
    Number(f64),
    Text(String),
    Color(Color),
    Texts(Vec<String>),
}

impl PropValue {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            PropValue::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            PropValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_flag(&self) -> Option<bool> {
        match self {
            PropValue::Flag(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_texts(&self) -> Option<&[String]> {
        match self {
            PropValue::Texts(t) => Some(t),
            _ => None,
        }
    }
}

/// One op of `ui-tree.apply`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum TreeOp {
    Create {
        node: NodeId,
        component: String,
    },
    Set {
        node: NodeId,
        props: Vec<(String, PropValue)>,
    },
    Text {
        node: NodeId,
        text: String,
    },
    Insert {
        parent: NodeId,
        child: NodeId,
        before: Option<NodeId>,
    },
    Remove {
        node: NodeId,
    },
    Listen {
        node: NodeId,
        events: Vec<String>,
    },
}

/// Where a popout sits beside its slot item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Placement {
    Above,
    Below,
    Start,
    End,
}

/// Where a root is drawn (`ui-tree.root-kind`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RootKind {
    Popout {
        slot: String,
        item: String,
        placement: Placement,
    },
    Modal,
    Page,
    PickerTab {
        item: String,
    },
    SettingsExtra,
    /// A `custom` setting's place in the generated settings page.
    SettingsField {
        key: String,
    },
    Accessory {
        message: crate::api::MessageRef,
    },
    ProfileSection {
        section: String,
        user: u64,
    },
    Element {
        name: String,
        place: Place,
    },
    /// A plugin's generated settings page, which the host builds. A plugin
    /// can't open one.
    Settings,
}

impl RootKind {
    /// Opening it needs a user gesture.
    pub fn needs_gesture(&self) -> bool {
        matches!(self, RootKind::Popout { .. } | RootKind::Modal)
    }

    /// The component its root node must be.
    fn root_component(&self) -> &'static str {
        match self {
            RootKind::Popout { .. } => "popout",
            RootKind::Modal => "modal",
            RootKind::Page => "page",
            _ => "column",
        }
    }

    /// Counted against [`MAX_ROOTS`].
    fn counted(&self) -> bool {
        !matches!(
            self,
            RootKind::Accessory { .. }
                | RootKind::ProfileSection { .. }
                | RootKind::SettingsField { .. }
                | RootKind::Settings
        )
    }
}

/// Errors from `ui-tree` (`ui-tree.tree-error`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TreeError {
    #[error("unavailable on this client build")]
    Unavailable,
    #[error("invalid")]
    Invalid,
    #[error("limit reached")]
    Limit,
    #[error("needs a user gesture")]
    NoGesture,
    #[error("not found")]
    NotFound,
}

/// An event's value (`ui-tree-handler.tree-value`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum TreeValue {
    None,
    Flag(bool),
    Number(f64),
    Text(String),
    Index(u32),
    Color(Color),
    Texts(Vec<String>),
}

/// An interaction with a node (`ui-tree-handler.tree-event`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeEvent {
    pub node: NodeId,
    /// `press`, `input`, `submit`, `change` or `dismiss`.
    pub kind: String,
    pub value: TreeValue,
    pub mods: Mods,
}

impl TreeEvent {
    /// Every `press`, `submit` and `change` is a user gesture.
    pub fn is_gesture(&self) -> bool {
        matches!(self.kind.as_str(), "press" | "submit" | "change")
    }
}

#[derive(Debug, Clone)]
struct Node {
    component: String,
    props: BTreeMap<String, PropValue>,
    text: String,
    children: Vec<NodeId>,
    parent: Option<NodeId>,
    listens: BTreeSet<String>,
    /// How many times the plugin set an `input`'s `value`.
    writes: u32,
}

/// An open root: where it is drawn, and the surface the panel a backend
/// draws for it reports interactions with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpenRoot {
    pub kind: RootKind,
    pub surface: String,
}

/// An open root as a backend draws it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TreeRoot {
    pub root: NodeId,
    pub kind: RootKind,
    pub surface: String,
    pub view: TreeView,
}

impl TreeRoot {
    /// The root's `title` prop.
    pub fn title(&self) -> String {
        self.view.text_prop("title")
    }
}

/// What an `apply` changed.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Applied {
    /// Open roots with a change in their subtree.
    pub changed: BTreeSet<NodeId>,
    /// Open roots the ops removed, which are closed now.
    pub closed: Vec<(NodeId, OpenRoot)>,
}

/// What an `open` did.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub root: OpenRoot,
    /// Roots it replaced: the plugin's other modal, or a root drawn in the
    /// same place.
    pub replaced: Vec<(NodeId, OpenRoot)>,
}

/// One plugin's nodes and open roots.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    nodes: HashMap<NodeId, Node>,
    roots: BTreeMap<NodeId, OpenRoot>,
    /// The last `input` value the host reported per node.
    reported: HashMap<NodeId, String>,
}

fn clean_text(s: &str) -> Option<String> {
    (s.chars().count() <= MAX_TEXT && !s.chars().any(|c| c.is_control() && c != '\n' && c != '\t'))
        .then(|| s.to_string())
}

fn valid_handle(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

impl Tree {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn roots(&self) -> impl Iterator<Item = (NodeId, &OpenRoot)> {
        self.roots.iter().map(|(n, r)| (*n, r))
    }

    pub fn root(&self, node: NodeId) -> Option<&OpenRoot> {
        self.roots.get(&node)
    }

    /// The open root whose panel reports `surface`.
    pub fn root_by_surface(&self, surface: &str) -> Option<NodeId> {
        self.roots
            .iter()
            .find(|(_, r)| r.surface == surface)
            .map(|(n, _)| *n)
    }

    /// The top of `node`'s tree, if that is an open root.
    pub fn open_root_of(&self, node: NodeId) -> Option<NodeId> {
        let mut at = node;
        let mut steps = 0;
        while let Some(p) = self.nodes.get(&at)?.parent {
            at = p;
            steps += 1;
            if steps > MAX_NODES {
                return None;
            }
        }
        self.roots.contains_key(&at).then_some(at)
    }

    fn subtree_len(&self, node: NodeId) -> usize {
        let mut n = 0;
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            n += 1;
            if let Some(x) = self.nodes.get(&at) {
                stack.extend(&x.children);
            }
        }
        n
    }

    /// Apply `ops` in order, all or none. The error carries the index of
    /// the op refused.
    pub fn apply(&mut self, ops: Vec<TreeOp>, gesture: bool) -> Result<Applied, (u32, TreeError)> {
        if !gesture && ops.len() > MAX_OPS_OUTSIDE_GESTURE {
            return Err((MAX_OPS_OUTSIDE_GESTURE as u32, TreeError::Limit));
        }
        let mut next = self.clone();
        let mut applied = Applied::default();
        let last = ops.len().saturating_sub(1) as u32;
        for (i, op) in ops.into_iter().enumerate() {
            next.op(op, &mut applied).map_err(|e| (i as u32, e))?;
            if next.nodes.len() > MAX_NODES {
                return Err((i as u32, TreeError::Limit));
            }
        }
        applied.changed.retain(|r| next.roots.contains_key(r));
        if applied
            .changed
            .iter()
            .any(|r| next.subtree_len(*r) > MAX_ROOT_NODES)
        {
            return Err((last, TreeError::Limit));
        }
        *self = next;
        Ok(applied)
    }

    fn mark(&self, node: NodeId, applied: &mut Applied) {
        if let Some(r) = self.open_root_of(node) {
            applied.changed.insert(r);
        }
    }

    fn op(&mut self, op: TreeOp, applied: &mut Applied) -> Result<(), TreeError> {
        let schema = components::schema();
        match op {
            TreeOp::Create { node, component } => {
                if self.nodes.contains_key(&node) || node >= HOST_NODES {
                    return Err(TreeError::Invalid);
                }
                if component != TEXT_NODE && schema.component(&component).is_none() {
                    return Err(TreeError::Invalid);
                }
                self.nodes.insert(
                    node,
                    Node {
                        component,
                        props: BTreeMap::new(),
                        text: String::new(),
                        children: Vec::new(),
                        parent: None,
                        listens: BTreeSet::new(),
                        writes: 0,
                    },
                );
            }
            TreeOp::Set { node, props } => {
                let n = self.nodes.get(&node).ok_or(TreeError::NotFound)?;
                let c = schema.component(&n.component).ok_or(TreeError::Invalid)?;
                let mut checked = Vec::with_capacity(props.len());
                for (name, value) in props {
                    let value = check_prop(c, &name, value)?;
                    if c.name == "input"
                        && name == "value"
                        && value.as_text() == self.reported.get(&node).map(String::as_str)
                        && value.as_text().is_some()
                    {
                        continue;
                    }
                    checked.push((name, value));
                }
                if checked.is_empty() {
                    return Ok(());
                }
                let n = self.nodes.get_mut(&node).ok_or(TreeError::NotFound)?;
                for (name, value) in checked {
                    if name == "value" && n.component == "input" {
                        n.writes = n.writes.wrapping_add(1);
                    }
                    if value == PropValue::Unset {
                        n.props.remove(&name);
                    } else {
                        n.props.insert(name, value);
                    }
                }
                self.mark(node, applied);
            }
            TreeOp::Text { node, text } => {
                let n = self.nodes.get_mut(&node).ok_or(TreeError::NotFound)?;
                if n.component != TEXT_NODE {
                    return Err(TreeError::Invalid);
                }
                n.text = clean_text(&text).ok_or(TreeError::Invalid)?;
                self.mark(node, applied);
            }
            TreeOp::Insert {
                parent,
                child,
                before,
            } => self.insert(parent, child, before, applied)?,
            TreeOp::Remove { node } => {
                if !self.nodes.contains_key(&node) {
                    return Err(TreeError::NotFound);
                }
                self.mark(node, applied);
                self.detach(node);
                let mut stack = vec![node];
                while let Some(at) = stack.pop() {
                    if let Some(n) = self.nodes.remove(&at) {
                        stack.extend(n.children);
                    }
                    self.reported.remove(&at);
                    if let Some(r) = self.roots.remove(&at) {
                        applied.closed.push((at, r));
                    }
                }
            }
            TreeOp::Listen { node, events } => {
                let n = self.nodes.get_mut(&node).ok_or(TreeError::NotFound)?;
                let c = schema.component(&n.component).ok_or(TreeError::Invalid)?;
                if events.iter().any(|e| !c.events.contains(e)) {
                    return Err(TreeError::Invalid);
                }
                n.listens = events.into_iter().collect();
            }
        }
        Ok(())
    }

    fn insert(
        &mut self,
        parent: NodeId,
        child: NodeId,
        before: Option<NodeId>,
        applied: &mut Applied,
    ) -> Result<(), TreeError> {
        let schema = components::schema();
        let (Some(p), Some(c)) = (self.nodes.get(&parent), self.nodes.get(&child)) else {
            return Err(TreeError::NotFound);
        };
        if parent == child || self.roots.contains_key(&child) {
            return Err(TreeError::Invalid);
        }
        let takes = schema
            .component(&p.component)
            .map_or(Children::None, |x| x.children);
        let fits = match takes {
            Children::None => false,
            Children::Text => c.component == TEXT_NODE,
            Children::Inline => c.component == TEXT_NODE || c.component == "span",
            Children::Nodes => p.component != "tabs" || c.component == "tab",
        };
        if !fits {
            return Err(TreeError::Invalid);
        }
        // `child` may not be above `parent`.
        let mut at = Some(parent);
        while let Some(a) = at {
            if a == child {
                return Err(TreeError::Invalid);
            }
            at = self.nodes.get(&a).and_then(|n| n.parent);
        }
        if let Some(b) = before
            && (b == child || self.nodes.get(&b).and_then(|n| n.parent) != Some(parent))
        {
            return Err(TreeError::NotFound);
        }
        self.mark(child, applied);
        self.detach(child);
        let p = self.nodes.get_mut(&parent).ok_or(TreeError::NotFound)?;
        let at = before
            .and_then(|b| p.children.iter().position(|x| *x == b))
            .unwrap_or(p.children.len());
        p.children.insert(at, child);
        if let Some(c) = self.nodes.get_mut(&child) {
            c.parent = Some(parent);
        }
        self.mark(parent, applied);
        Ok(())
    }

    fn detach(&mut self, node: NodeId) {
        let Some(parent) = self.nodes.get_mut(&node).and_then(|n| n.parent.take()) else {
            return;
        };
        if let Some(p) = self.nodes.get_mut(&parent) {
            p.children.retain(|c| *c != node);
        }
    }

    /// Open `root` as a surface of `kind`. The runtime has checked what
    /// `kind` names (the slot item, the message, the section).
    pub fn open(
        &mut self,
        root: NodeId,
        kind: RootKind,
        gesture: bool,
    ) -> Result<Opened, TreeError> {
        let n = self.nodes.get(&root).ok_or(TreeError::NotFound)?;
        if n.parent.is_some() || n.component != kind.root_component() {
            return Err(TreeError::Invalid);
        }
        if kind.needs_gesture() && !gesture {
            return Err(TreeError::NoGesture);
        }
        if let Some(open) = self.roots.get(&root) {
            if open.kind == kind {
                return Ok(Opened {
                    root: open.clone(),
                    replaced: Vec::new(),
                });
            }
            return Err(TreeError::Invalid);
        }
        if self.subtree_len(root) > MAX_ROOT_NODES {
            return Err(TreeError::Limit);
        }
        let handle = n.props.get("id").and_then(PropValue::as_text);
        let surface = surface_of(&kind, root, handle);
        let replaced: Vec<NodeId> = self
            .roots
            .iter()
            .filter(|(_, r)| {
                r.surface == surface || (kind == RootKind::Modal && r.kind == RootKind::Modal)
            })
            .map(|(n, _)| *n)
            .collect();
        let counted = self
            .roots
            .iter()
            .filter(|(n, r)| r.kind.counted() && !replaced.contains(n))
            .count();
        if kind.counted() && counted >= MAX_ROOTS {
            return Err(TreeError::Limit);
        }
        let replaced = replaced
            .into_iter()
            .filter_map(|n| self.roots.remove(&n).map(|r| (n, r)))
            .collect();
        let open = OpenRoot { kind, surface };
        self.roots.insert(root, open.clone());
        Ok(Opened {
            root: open,
            replaced,
        })
    }

    /// Close `root`. Its nodes stay until the plugin removes them.
    pub fn close(&mut self, root: NodeId) -> Option<OpenRoot> {
        self.roots.remove(&root)
    }

    /// Note the value the host reported for an `input` node.
    pub fn note_reported(&mut self, node: NodeId, text: &str) {
        if self.nodes.contains_key(&node) {
            self.reported.insert(node, text.to_string());
        }
    }

    /// The listens of a node, if it exists.
    pub fn listens(&self, node: NodeId, kind: &str) -> bool {
        self.nodes
            .get(&node)
            .is_some_and(|n| n.listens.contains(kind))
    }

    /// A snapshot of `node` and everything under it.
    pub fn view(&self, node: NodeId) -> Option<TreeView> {
        let n = self.nodes.get(&node)?;
        Some(TreeView {
            node,
            component: n.component.clone(),
            props: n.props.clone(),
            text: n.text.clone(),
            listens: n.listens.iter().cloned().collect(),
            writes: n.writes,
            children: n.children.iter().filter_map(|c| self.view(*c)).collect(),
        })
    }
}

fn check_prop(
    c: &components::Component,
    name: &str,
    value: PropValue,
) -> Result<PropValue, TreeError> {
    if value == PropValue::Unset {
        return if COMMON_PROPS.contains(&name) || c.props.contains_key(name) {
            Ok(value)
        } else {
            Err(TreeError::Invalid)
        };
    }
    let ok = match name {
        "id" => value.as_text().is_some_and(valid_handle),
        "variant" => value
            .as_text()
            .is_some_and(|v| c.variants.iter().any(|x| x == v)),
        _ => {
            let p = c.props.get(name).ok_or(TreeError::Invalid)?;
            match (p.ty, &value) {
                (PropType::Flag, PropValue::Flag(_)) | (PropType::Color, PropValue::Color(_)) => {
                    true
                }
                (PropType::Number, PropValue::Number(n)) => n.is_finite(),
                (PropType::Text, PropValue::Text(t)) => clean_text(t).is_some(),
                (PropType::Texts, PropValue::Texts(ts)) => {
                    ts.len() <= MAX_TEXTS && ts.iter().all(|t| clean_text(t).is_some())
                }
                (PropType::Icon, PropValue::Text(t)) => {
                    components::schema().icons.iter().any(|i| i == t)
                }
                (PropType::Choice, PropValue::Text(t)) => p.values.iter().any(|v| v == t),
                _ => false,
            }
        }
    };
    if ok {
        Ok(value)
    } else {
        Err(TreeError::Invalid)
    }
}

/// The surface the panel drawn for a root reports: the plugin's `id` for a
/// modal, popout, page or element insert (`tree-<node>` without one), the
/// picker tab's item id, `settings-page`, `setting:<key>`, `message:<id>`,
/// or `profile:<section>:<user>`.
pub fn surface_of(kind: &RootKind, root: NodeId, handle: Option<&str>) -> String {
    let own = || handle.map_or_else(|| format!("tree-{root}"), str::to_string);
    match kind {
        RootKind::Popout { .. } | RootKind::Modal | RootKind::Page => own(),
        RootKind::Element { .. } => format!("insert:{}", own()),
        RootKind::PickerTab { item } => item.clone(),
        RootKind::SettingsExtra => super::SURFACE_SETTINGS_PAGE.to_string(),
        RootKind::SettingsField { key } => format!("setting:{key}"),
        RootKind::Settings => "settings".to_string(),
        RootKind::Accessory { message } => format!("message:{}", message.id),
        RootKind::ProfileSection { section, user } => format!("profile:{section}:{user}"),
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A node and everything under it, as the host keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeView {
    pub node: NodeId,
    pub component: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, PropValue>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listens: Vec<String>,
    /// For an `input`, how many times the plugin set its `value`, a value
    /// equal to the one the host last reported not counted. A platform with
    /// a field of its own sets the field's text when this moves, so a
    /// plugin that clears a field to the value it already held clears it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub writes: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TreeView>,
}

impl TreeView {
    pub fn prop(&self, name: &str) -> Option<&PropValue> {
        self.props.get(name)
    }

    fn text_prop(&self, name: &str) -> String {
        self.prop(name)
            .and_then(PropValue::as_text)
            .unwrap_or_default()
            .to_string()
    }

    fn number_prop(&self, name: &str) -> f64 {
        self.prop(name)
            .and_then(PropValue::as_number)
            .unwrap_or(0.0)
    }

    fn texts_prop(&self, name: &str) -> Vec<String> {
        self.prop(name)
            .and_then(PropValue::as_texts)
            .map(<[String]>::to_vec)
            .unwrap_or_default()
    }

    pub fn variant(&self) -> Option<&str> {
        self.prop("variant").and_then(PropValue::as_text)
    }

    /// The plugin's `id`, if it set one.
    pub fn handle(&self) -> Option<&str> {
        self.prop("id").and_then(PropValue::as_text)
    }

    /// Its text: a `#text` node's, or its descendants' joined.
    pub fn text_content(&self) -> String {
        if self.component == TEXT_NODE {
            return self.text.clone();
        }
        self.children.iter().map(TreeView::text_content).collect()
    }

    /// It and every node under it, depth first.
    pub fn walk(&self) -> Vec<&TreeView> {
        let mut out = vec![self];
        for c in &self.children {
            out.extend(c.walk());
        }
        out
    }

    pub fn find_node(&self, node: NodeId) -> Option<&TreeView> {
        self.walk().into_iter().find(|v| v.node == node)
    }

    /// The first node under it (itself included) that `selector` matches.
    pub fn select(&self, selector: &Selector) -> Option<&TreeView> {
        self.select_all(selector).into_iter().next()
    }

    /// Every node under it (itself included) that `selector` matches, in
    /// document order.
    pub fn select_all(&self, selector: &Selector) -> Vec<&TreeView> {
        let mut out = Vec::new();
        self.collect(&selector.0, &mut Vec::new(), &mut out);
        out
    }

    fn collect<'a>(
        &'a self,
        parts: &[Compound],
        above: &mut Vec<&'a TreeView>,
        out: &mut Vec<&'a TreeView>,
    ) {
        if let Some((last, rest)) = parts.split_last()
            && last.matches(self)
            && ancestors_match(rest, above)
        {
            out.push(self);
        }
        above.push(self);
        for c in &self.children {
            c.collect(parts, above, out);
        }
        above.pop();
    }

    /// The id a panel element drawn for it carries: the plugin's `id`, else
    /// `n<node>`.
    pub fn element_id(&self) -> String {
        self.handle()
            .map_or_else(|| format!("n{}", self.node), str::to_string)
    }
}

/// `rest` matches some chain of `above`, innermost last.
fn ancestors_match(rest: &[Compound], above: &[&TreeView]) -> bool {
    let Some((last, rest)) = rest.split_last() else {
        return true;
    };
    (0..above.len())
        .rev()
        .any(|i| last.matches(above[i]) && ancestors_match(rest, &above[..i]))
}

/// A selector over a tree: compounds separated by spaces, each a node
/// further down than the one before. A compound is a component name (or
/// `*`), then any of `#id`, `[prop=value]`, `[prop]` and `[text=...]`,
/// which matches the node's text. `button[label=Save]`,
/// `#search`, `row[variant=tile] button[text=(^_^)]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector(Vec<Compound>);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Compound {
    component: Option<String>,
    id: Option<String>,
    /// (prop, value): `None` is "has the prop".
    attrs: Vec<(String, Option<String>)>,
}

impl Compound {
    fn matches(&self, v: &TreeView) -> bool {
        self.component.as_ref().is_none_or(|c| *c == v.component)
            && self.id.as_ref().is_none_or(|i| v.handle() == Some(i))
            && self.attrs.iter().all(|(k, want)| {
                let got = if k == "text" {
                    Some(v.text_content())
                } else {
                    v.prop(k).map(|p| match p {
                        PropValue::Text(t) => t.clone(),
                        PropValue::Number(n) => n.to_string(),
                        PropValue::Flag(b) => b.to_string(),
                        PropValue::Color(c) => c.to_hex(),
                        PropValue::Texts(t) => t.join(","),
                        PropValue::Unset => String::new(),
                    })
                };
                match (want, got) {
                    (None, got) => got.is_some(),
                    (Some(w), Some(g)) => *w == g,
                    (Some(_), None) => false,
                }
            })
    }
}

impl Selector {
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut chars = s.trim().chars().peekable();
        let mut cur = Compound::default();
        let mut any = false;
        let word = |chars: &mut std::iter::Peekable<std::str::Chars>| {
            let mut w = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':') {
                    w.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            w
        };
        while let Some(&c) = chars.peek() {
            match c {
                ' ' => {
                    chars.next();
                    if any {
                        parts.push(std::mem::take(&mut cur));
                        any = false;
                    }
                }
                '#' => {
                    chars.next();
                    let w = word(&mut chars);
                    if w.is_empty() {
                        return Err(format!("`{s}`: `#` needs an id after it"));
                    }
                    cur.id = Some(w);
                    any = true;
                }
                '[' => {
                    chars.next();
                    let mut inner = String::new();
                    loop {
                        match chars.next() {
                            Some(']') => break,
                            Some(c) => inner.push(c),
                            None => return Err(format!("`{s}`: a `[` isn't closed")),
                        }
                    }
                    let (k, v) = match inner.split_once('=') {
                        Some((k, v)) => (k.trim(), Some(v.trim().trim_matches('"').to_string())),
                        None => (inner.trim(), None),
                    };
                    if k.is_empty() {
                        return Err(format!("`{s}`: `[{inner}]` names no prop"));
                    }
                    cur.attrs.push((k.to_string(), v));
                    any = true;
                }
                '*' => {
                    chars.next();
                    any = true;
                }
                _ => {
                    let w = word(&mut chars);
                    if w.is_empty() {
                        return Err(format!("`{s}`: unexpected `{c}`"));
                    }
                    cur.component = Some(w);
                    any = true;
                }
            }
        }
        if any {
            parts.push(cur);
        }
        if parts.is_empty() {
            return Err("an empty selector".into());
        }
        Ok(Self(parts))
    }
}

/// The components and variants a backend that draws trees as panels
/// ([`lower`]) draws. The others fall back: a `pill` button is drawn as a
/// `secondary` one.
pub fn lowered_components() -> Vec<(String, Vec<String>)> {
    let drawn: &[(&str, &[&str])] = &[
        ("text", &["body", "muted", "heading", "code", "danger"]),
        ("button", &["secondary", "danger"]),
        ("input", &["default", "multiline"]),
        ("tabs", &["underline"]),
        ("row", &["plain"]),
        ("column", &["plain"]),
        ("avatar", &["md"]),
    ];
    components::schema()
        .components
        .iter()
        .filter(|c| !matches!(c.name.as_str(), "icon"))
        .map(|c| {
            let variants = drawn
                .iter()
                .find(|(n, _)| *n == c.name)
                .map(|(_, v)| v.iter().map(|s| (*s).to_string()).collect())
                .unwrap_or_default();
            (c.name.clone(), variants)
        })
        .collect()
}

/// A root as the panel elements a backend without a tree renderer draws.
/// Layout falls away: rows, columns and scroll regions become their
/// children in order. Each interactive element's id is
/// [`TreeView::element_id`].
pub fn lower(root: &TreeView) -> Vec<Element> {
    let mut out = Vec::new();
    for c in &root.children {
        lower_into(c, &mut out);
    }
    out
}

fn colored(text: String, token: &str) -> Element {
    Element::RichText {
        spans: vec![Span {
            color: Some(SpanColor::Token(token.into())),
            ..Span::plain(text)
        }],
    }
}

/// A control: an element a node of its own stands for, with its id.
fn lower_control(v: &TreeView) -> Option<Element> {
    let id = v.element_id();
    let label = || v.text_prop("label");
    Some(match v.component.as_str() {
        "input" => Element::TextInput {
            id,
            label: label(),
            value: v.text_prop("value"),
            placeholder: v.text_prop("placeholder"),
            multiline: v.variant() == Some("multiline"),
        },
        "switch" => Element::Toggle {
            id,
            label: label(),
            value: v.prop("on").and_then(PropValue::as_flag).unwrap_or(false),
        },
        "select" => Element::Select {
            id,
            label: label(),
            options: v.texts_prop("options"),
            selected: v.number_prop("selected").max(0.0) as u32,
        },
        "slider" => Element::Slider {
            id,
            label: label(),
            min: v.number_prop("min"),
            max: v.number_prop("max"),
            step: v.number_prop("step"),
            value: v.number_prop("value"),
        },
        "color-picker" => Element::ColorPicker {
            id,
            label: label(),
            value: match v.prop("value") {
                Some(PropValue::Color(c)) => *c,
                _ => Color::rgb(0, 0, 0),
            },
        },
        "table" => {
            let columns = v.texts_prop("columns");
            let width = columns.len().max(1);
            let rows = v
                .texts_prop("rows")
                .chunks(width)
                .map(<[String]>::to_vec)
                .collect();
            Element::Table {
                id,
                label: label(),
                columns,
                rows,
            }
        }
        "string-list" => Element::StringList {
            id,
            label: label(),
            items: v.texts_prop("items"),
            placeholder: v.text_prop("placeholder"),
        },
        _ => return None,
    })
}

fn lower_into(v: &TreeView, out: &mut Vec<Element>) {
    if let Some(e) = lower_control(v) {
        out.push(e);
        return;
    }
    let id = v.element_id();
    let label = || v.text_prop("label");
    match v.component.as_str() {
        TEXT_NODE => out.push(Element::Text {
            text: v.text.clone(),
        }),
        "text" if v.children.iter().any(|c| c.component == "span") => {
            out.push(Element::RichText { spans: spans(v) });
        }
        "text" | "badge" => {
            let text = v.text_content();
            out.push(match v.variant() {
                Some("heading" | "subheading") => Element::Heading { text },
                Some("muted") => colored(text, "text-muted"),
                Some("danger") => colored(text, "text-feedback-critical"),
                Some("code") => Element::RichText {
                    spans: vec![Span {
                        code: true,
                        ..Span::plain(text)
                    }],
                },
                _ => Element::Text { text },
            });
        }
        "button" => {
            let mut label = label();
            if label.is_empty() {
                label = v.text_content();
            }
            let icon = v
                .prop("icon")
                .and_then(PropValue::as_text)
                .and_then(|i| serde_json::from_value::<Icon>(serde_json::json!(i)).ok());
            out.push(Element::Button {
                id,
                label,
                icon,
                danger: v.variant() == Some("danger"),
            });
        }
        "tabs" => {
            let value = v.text_prop("value");
            let tabs: Vec<&TreeView> = v.children.iter().filter(|c| c.component == "tab").collect();
            out.push(Element::Tabs {
                id,
                tabs: tabs.iter().map(|t| t.text_content()).collect(),
                selected: tabs.iter().position(|t| tab_value(t) == value).unwrap_or(0) as u32,
            });
        }
        "separator" => out.push(Element::Separator),
        "avatar" => {
            if let Ok(user) = v.text_prop("user").parse() {
                out.push(Element::User { id: user });
            }
        }
        "image" => out.push(Element::Image {
            image: v.text_prop("asset"),
            width: v.number_prop("width").clamp(0.0, 1024.0) as u32,
            height: v.number_prop("height").clamp(0.0, 1024.0) as u32,
        }),
        "field" => out.push(Element::Field {
            key: label(),
            value: v.text_prop("value"),
        }),
        // `icon` and `tab` (outside `tabs`) have nothing to draw as a row.
        "icon" | "tab" => {}
        _ => {
            for c in &v.children {
                lower_into(c, out);
            }
        }
    }
}

/// A `text` node's children as rich-text spans, each styled by its `span`
/// props over the style of the text's variant.
fn spans(v: &TreeView) -> Vec<Span> {
    let token = match v.variant() {
        Some("muted") => Some("text-muted"),
        Some("danger") => Some("text-feedback-critical"),
        _ => None,
    };
    let base = Span {
        bold: matches!(v.variant(), Some("heading" | "subheading")),
        code: v.variant() == Some("code"),
        color: token.map(|t| SpanColor::Token(t.into())),
        ..Span::plain("")
    };
    let flag = |c: &TreeView, name: &str| c.prop(name).and_then(PropValue::as_flag);
    v.children
        .iter()
        .map(|c| {
            let mut s = Span {
                text: c.text_content(),
                ..base.clone()
            };
            if c.component == "span" {
                s.bold = flag(c, "bold").unwrap_or(s.bold);
                s.italic = flag(c, "italic").unwrap_or(s.italic);
                s.code = flag(c, "code").unwrap_or(s.code);
                if let Some(t) = c.prop("token").and_then(PropValue::as_text) {
                    s.color = Some(SpanColor::Token(t.into()));
                } else if let Some(PropValue::Color(rgba)) = c.prop("color") {
                    s.color = Some(SpanColor::Rgba(*rgba));
                }
            }
            s
        })
        .collect()
}

fn tab_value(t: &TreeView) -> String {
    t.prop("value")
        .and_then(PropValue::as_text)
        .map_or_else(|| t.text_content(), str::to_string)
}

/// An interaction a panel backend reported on the elements [`lower`] drew
/// for `root`, as the tree event of the node it was drawn for. `None` if no
/// node has that element id, or the node doesn't listen for that kind.
pub fn event_from_ui(
    root: &TreeView,
    element: &str,
    value: &UiValue,
) -> Option<(NodeId, String, TreeValue)> {
    let v = root
        .walk()
        .into_iter()
        .find(|v| v.element_id() == element)?;
    let (kind, value) = match (v.component.as_str(), value) {
        (_, UiValue::Clicked) => ("press", TreeValue::None),
        (_, UiValue::Toggled(b)) => ("change", TreeValue::Flag(*b)),
        (_, UiValue::Number(n)) => ("change", TreeValue::Number(*n)),
        (_, UiValue::Color(c)) => ("change", TreeValue::Color(*c)),
        ("input", UiValue::Text(t)) => ("input", TreeValue::Text(t.clone())),
        ("tabs", UiValue::Selected(i)) => {
            let tab = v
                .children
                .iter()
                .filter(|c| c.component == "tab")
                .nth(*i as usize)?;
            ("change", TreeValue::Text(tab_value(tab)))
        }
        (_, UiValue::Selected(i)) => ("change", TreeValue::Index(*i)),
        (_, UiValue::Rows(rows)) => ("change", TreeValue::Texts(rows.concat())),
        (_, UiValue::Items(items)) => ("change", TreeValue::Texts(items.clone())),
        (_, UiValue::Text(_)) => return None,
    };
    v.listens
        .iter()
        .any(|l| l == kind)
        .then(|| (v.node, kind.to_string(), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(node: NodeId, component: &str) -> TreeOp {
        TreeOp::Create {
            node,
            component: component.into(),
        }
    }
    fn set(node: NodeId, name: &str, value: PropValue) -> TreeOp {
        TreeOp::Set {
            node,
            props: vec![(name.into(), value)],
        }
    }
    fn insert(parent: NodeId, child: NodeId) -> TreeOp {
        TreeOp::Insert {
            parent,
            child,
            before: None,
        }
    }
    fn text(s: &str) -> PropValue {
        PropValue::Text(s.into())
    }

    /// A modal with a heading, a search field and a button.
    fn picker() -> Tree {
        let mut t = Tree::default();
        t.apply(
            vec![
                create(1, "modal"),
                set(1, "id", text("kaomoji")),
                set(1, "title", text("Kaomoji")),
                create(2, "text"),
                set(2, "variant", text("heading")),
                create(3, TEXT_NODE),
                TreeOp::Text {
                    node: 3,
                    text: "Faces".into(),
                },
                insert(2, 3),
                insert(1, 2),
                create(4, "input"),
                set(4, "id", text("search")),
                TreeOp::Listen {
                    node: 4,
                    events: vec!["input".into(), "submit".into()],
                },
                insert(1, 4),
                create(5, "row"),
                create(6, "button"),
                set(6, "label", text("(^_^)")),
                set(6, "variant", text("ghost")),
                TreeOp::Listen {
                    node: 6,
                    events: vec!["press".into()],
                },
                insert(5, 6),
                insert(1, 5),
            ],
            false,
        )
        .unwrap();
        t
    }

    #[test]
    fn ops_build_a_tree_and_lowering_flattens_it() {
        let mut t = picker();
        let opened = t.open(1, RootKind::Modal, true).unwrap();
        assert_eq!(opened.root.surface, "kaomoji");
        let v = t.view(1).unwrap();
        assert_eq!(v.children.len(), 3);
        let els = lower(&v);
        assert_eq!(
            els,
            vec![
                Element::Heading {
                    text: "Faces".into()
                },
                Element::TextInput {
                    id: "search".into(),
                    label: String::new(),
                    value: String::new(),
                    placeholder: String::new(),
                    multiline: false
                },
                Element::Button {
                    id: "n6".into(),
                    label: "(^_^)".into(),
                    icon: None,
                    danger: false
                },
            ]
        );
        assert_eq!(
            event_from_ui(&v, "n6", &UiValue::Clicked),
            Some((6, "press".into(), TreeValue::None))
        );
        assert_eq!(
            event_from_ui(&v, "search", &UiValue::Text("cat".into())),
            Some((4, "input".into(), TreeValue::Text("cat".into())))
        );
        // The heading doesn't listen.
        assert_eq!(event_from_ui(&v, "n2", &UiValue::Clicked), None);
    }

    #[test]
    fn spans_lower_to_rich_text() {
        let mut t = Tree::default();
        let word = |node: NodeId, s: &str| {
            [
                create(node, TEXT_NODE),
                TreeOp::Text {
                    node,
                    text: s.into(),
                },
            ]
        };
        let mut ops = vec![create(1, "page"), create(2, "text")];
        ops.push(set(2, "variant", text("muted")));
        ops.extend(word(3, "Seen by "));
        ops.push(create(4, "span"));
        ops.push(set(4, "bold", PropValue::Flag(true)));
        ops.push(set(4, "token", text("text-link")));
        ops.extend(word(5, "Ada"));
        ops.extend([insert(4, 5), insert(2, 3), insert(2, 4), insert(1, 2)]);
        t.apply(ops, false).unwrap();
        assert_eq!(
            t.apply(vec![create(6, "button"), insert(4, 6)], false)
                .unwrap_err()
                .1,
            TreeError::Invalid,
            "a span takes only text"
        );
        let muted = Some(SpanColor::Token("text-muted".into()));
        assert_eq!(
            lower(&t.view(1).unwrap()),
            vec![Element::RichText {
                spans: vec![
                    Span {
                        color: muted,
                        ..Span::plain("Seen by ")
                    },
                    Span {
                        bold: true,
                        color: Some(SpanColor::Token("text-link".into())),
                        ..Span::plain("Ada")
                    },
                ]
            }]
        );
    }

    #[test]
    fn a_refused_op_leaves_the_tree_as_it_was_and_names_its_index() {
        let mut t = picker();
        let before = t.len();
        let e = t
            .apply(vec![create(10, "text"), create(11, "no-such-thing")], false)
            .unwrap_err();
        assert_eq!(e, (1, TreeError::Invalid));
        assert_eq!(t.len(), before);
        for (op, why) in [
            (set(6, "variant", text("pil")), "an unknown variant"),
            (set(6, "colour", text("x")), "an unknown prop"),
            (set(6, "active", text("yes")), "a prop of the wrong type"),
            (set(6, "icon", text("plus-circle")), "an unknown icon"),
            (insert(6, 4), "a button takes only text"),
            (insert(5, 1), "a cycle"),
            (
                TreeOp::Listen {
                    node: 6,
                    events: vec!["input".into()],
                },
                "an event the button doesn't send",
            ),
        ] {
            assert_eq!(
                t.apply(vec![op], false).unwrap_err().1,
                TreeError::Invalid,
                "{why}"
            );
        }
        assert_eq!(
            t.apply(vec![set(99, "label", text("x"))], false)
                .unwrap_err()
                .1,
            TreeError::NotFound
        );
    }

    #[test]
    fn limits_hold_outside_and_inside_gestures() {
        let mut t = Tree::default();
        let many: Vec<TreeOp> = (0..300).map(|i| create(100 + i, "text")).collect();
        assert_eq!(
            t.apply(many.clone(), false).unwrap_err(),
            (256, TreeError::Limit)
        );
        t.apply(many, true).unwrap();

        // 2000 nodes under one root.
        let mut t = Tree::default();
        let mut ops = vec![create(1, "column")];
        for i in 0..MAX_ROOT_NODES as u32 {
            ops.push(create(2 + i, "separator"));
            ops.push(insert(1, 2 + i));
        }
        t.apply(ops, true).unwrap();
        assert_eq!(
            t.open(1, RootKind::Page, false).unwrap_err(),
            TreeError::Invalid
        );
        assert_eq!(
            t.open(1, RootKind::SettingsExtra, false).unwrap_err(),
            TreeError::Limit
        );

        // 16 open roots.
        let mut t = Tree::default();
        for r in 0..=MAX_ROOTS as u32 {
            t.apply(
                vec![create(r, "page"), set(r, "id", text(&format!("p{r}")))],
                false,
            )
            .unwrap();
            let got = t.open(r, RootKind::Page, false);
            if (r as usize) < MAX_ROOTS {
                got.unwrap();
            } else {
                assert_eq!(got.unwrap_err(), TreeError::Limit);
            }
        }
    }

    #[test]
    fn modals_need_a_gesture_and_replace_each_other() {
        let mut t = picker();
        assert_eq!(
            t.open(1, RootKind::Modal, false).unwrap_err(),
            TreeError::NoGesture
        );
        t.open(1, RootKind::Modal, true).unwrap();
        t.apply(vec![create(20, "modal")], false).unwrap();
        let o = t.open(20, RootKind::Modal, true).unwrap();
        assert_eq!(o.replaced.len(), 1);
        assert_eq!(o.replaced[0].0, 1);
        assert_eq!(o.root.surface, "tree-20");
    }

    #[test]
    fn changes_mark_their_root_and_removing_a_root_closes_it() {
        let mut t = picker();
        t.open(1, RootKind::Modal, true).unwrap();
        let a = t
            .apply(vec![set(6, "label", text("(o_o)"))], false)
            .unwrap();
        assert_eq!(a.changed, BTreeSet::from([1]));
        let a = t.apply(vec![TreeOp::Remove { node: 1 }], false).unwrap();
        assert_eq!(a.closed.len(), 1);
        assert!(t.is_empty());
    }

    #[test]
    fn a_value_equal_to_the_reported_one_is_ignored() {
        let mut t = picker();
        t.open(1, RootKind::Modal, true).unwrap();
        t.note_reported(4, "ca");
        let a = t.apply(vec![set(4, "value", text("ca"))], false).unwrap();
        assert!(a.changed.is_empty());
        let a = t.apply(vec![set(4, "value", text(""))], false).unwrap();
        assert_eq!(a.changed, BTreeSet::from([1]));
    }

    #[test]
    fn selectors_find_nodes() {
        let t = picker();
        let v = t.view(1).unwrap();
        let find = |s: &str| v.select(&Selector::parse(s).unwrap()).map(|n| n.node);
        assert_eq!(find("#search"), Some(4));
        assert_eq!(find("button"), Some(6));
        assert_eq!(find("button[label=(^_^)]"), Some(6));
        assert_eq!(find("row button[variant=ghost]"), Some(6));
        assert_eq!(find("text[text=Faces]"), Some(2));
        assert_eq!(find("row #search"), None);
        assert_eq!(find("modal[title]"), Some(1));
        assert!(Selector::parse("button[label").is_err());
    }

    #[test]
    fn tabs_lower_to_a_tab_row_and_report_the_tab_value() {
        let mut t = Tree::default();
        let mut ops = vec![
            create(1, "column"),
            create(2, "tabs"),
            set(2, "value", text("b")),
            TreeOp::Listen {
                node: 2,
                events: vec!["change".into()],
            },
            insert(1, 2),
        ];
        for (i, v) in ["a", "b"].into_iter().enumerate() {
            let n = 10 + i as u32 * 2;
            ops.extend([
                create(n, "tab"),
                set(n, "value", text(v)),
                create(n + 1, TEXT_NODE),
                TreeOp::Text {
                    node: n + 1,
                    text: v.to_uppercase(),
                },
                insert(n, n + 1),
                insert(2, n),
            ]);
        }
        t.apply(ops, false).unwrap();
        let v = t.view(1).unwrap();
        assert_eq!(
            lower(&v),
            vec![Element::Tabs {
                id: "n2".into(),
                tabs: vec!["A".into(), "B".into()],
                selected: 1
            }]
        );
        assert_eq!(
            event_from_ui(&v, "n2", &UiValue::Selected(0)),
            Some((2, "change".into(), TreeValue::Text("a".into())))
        );
        // `tabs` takes only `tab`s.
        let e = t
            .apply(vec![create(30, "text"), insert(2, 30)], false)
            .unwrap_err();
        assert_eq!(e, (1, TreeError::Invalid));
    }
}
