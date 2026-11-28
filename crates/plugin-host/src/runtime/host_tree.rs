//! `ui-tree`: the host functions, and delivering tree events to the plugin
//! that owns the node.

use anyhow::Result;

use super::convert::{color_from_wit, color_to_wit, mods_to_wit};
use super::state::PluginState;
use super::{Runtime, Status};
use crate::bindings::{ex, wit};
use crate::capability::Capability;
use crate::model::{
    self, NodeId, OpenRoot, Placement, PropValue, RootKind, TreeError, TreeEvent, TreeOp, TreeRoot,
    TreeValue, TreeView, UiError,
};

use wit::ui_tree as t;

/// Message accessories one plugin may show (design doc §3.5).
const MAX_ACCESSORIES: usize = 200;

fn error_to_wit(e: TreeError) -> t::TreeError {
    match e {
        TreeError::Unavailable => t::TreeError::Unavailable,
        TreeError::Invalid => t::TreeError::Invalid,
        TreeError::Limit => t::TreeError::Limit,
        TreeError::NoGesture => t::TreeError::NoGesture,
        TreeError::NotFound => t::TreeError::NotFound,
    }
}

fn from_ui_error(e: UiError) -> TreeError {
    match e {
        UiError::Invalid => TreeError::Invalid,
        UiError::Limit => TreeError::Limit,
        UiError::NoGesture => TreeError::NoGesture,
        UiError::NotFound => TreeError::NotFound,
        UiError::Unavailable | UiError::NotGranted => TreeError::Unavailable,
    }
}

fn prop_from_wit(v: t::PropValue) -> PropValue {
    match v {
        t::PropValue::Unset => PropValue::Unset,
        t::PropValue::Flag(b) => PropValue::Flag(b),
        t::PropValue::Number(n) => PropValue::Number(n),
        t::PropValue::Text(s) => PropValue::Text(s),
        t::PropValue::Color(c) => PropValue::Color(color_from_wit(c)),
        t::PropValue::Texts(s) => PropValue::Texts(s),
    }
}

fn op_from_wit(op: t::Op) -> TreeOp {
    match op {
        t::Op::Create((node, component)) => TreeOp::Create { node, component },
        t::Op::Set((node, props)) => TreeOp::Set {
            node,
            props: props
                .into_iter()
                .map(|(k, v)| (k, prop_from_wit(v)))
                .collect(),
        },
        t::Op::Text((node, text)) => TreeOp::Text { node, text },
        t::Op::Insert((parent, child, before)) => TreeOp::Insert {
            parent,
            child,
            before,
        },
        t::Op::Remove(node) => TreeOp::Remove { node },
        t::Op::Listen((node, events)) => TreeOp::Listen { node, events },
    }
}

fn kind_from_wit(k: t::RootKind) -> RootKind {
    use wit::elements::Place as P;
    match k {
        t::RootKind::Popout((slot, item, placement)) => RootKind::Popout {
            slot,
            item,
            placement: match placement {
                t::Placement::Above => Placement::Above,
                t::Placement::Below => Placement::Below,
                t::Placement::Start => Placement::Start,
                t::Placement::End => Placement::End,
            },
        },
        t::RootKind::Modal => RootKind::Modal,
        t::RootKind::Page => RootKind::Page,
        t::RootKind::PickerTab(item) => RootKind::PickerTab { item },
        t::RootKind::SettingsExtra => RootKind::SettingsExtra,
        t::RootKind::SettingsField(key) => RootKind::SettingsField { key },
        t::RootKind::Accessory(message) => RootKind::Accessory { message },
        t::RootKind::ProfileSection((section, user)) => RootKind::ProfileSection { section, user },
        t::RootKind::Element((name, place)) => RootKind::Element {
            name,
            place: match place {
                P::Before => model::Place::Before,
                P::After => model::Place::After,
                P::Inside => model::Place::Inside,
            },
        },
    }
}

fn value_to_wit(v: &TreeValue) -> ex::ui_tree_handler::TreeValue {
    use ex::ui_tree_handler::TreeValue as W;
    match v {
        TreeValue::None => W::None,
        TreeValue::Flag(b) => W::Flag(*b),
        TreeValue::Number(n) => W::Number(*n),
        TreeValue::Text(s) => W::Text(s.clone()),
        TreeValue::Index(i) => W::Index(*i),
        TreeValue::Color(c) => W::Color(color_to_wit(*c)),
        TreeValue::Texts(s) => W::Texts(s.clone()),
    }
}

/// A root as a backend draws it. A root whose nodes are gone (removed)
/// gets an empty view.
fn tree_root(tree: &model::Tree, root: NodeId, open: OpenRoot) -> TreeRoot {
    let view = tree.view(root).unwrap_or_else(|| TreeView {
        node: root,
        component: String::new(),
        props: std::collections::BTreeMap::default(),
        text: String::new(),
        listens: Vec::new(),
        writes: 0,
        children: Vec::new(),
    });
    TreeRoot {
        root,
        kind: open.kind,
        surface: open.surface,
        view,
    }
}

impl PluginState {
    /// What `kind` names exists for this plugin.
    fn check_root_kind(&self, kind: &RootKind) -> Result<(), TreeError> {
        let owns = |slot: &str, item: &str| {
            self.slot_items
                .contains(&(slot.to_string(), item.to_string()))
        };
        match kind {
            RootKind::Popout { slot, item, .. } if !owns(slot, item) => Err(TreeError::NotFound),
            RootKind::PickerTab { item } if !owns(model::SLOT_EXPRESSION_PICKER_TAB, item) => {
                Err(TreeError::NotFound)
            }
            RootKind::ProfileSection { section, .. }
                if !owns(model::SLOT_PROFILE_SECTION, section) =>
            {
                Err(TreeError::NotFound)
            }
            RootKind::Accessory { message }
                if !self.accessories.contains(&message.id)
                    && self.accessories.len() >= MAX_ACCESSORIES =>
            {
                Err(TreeError::Limit)
            }
            RootKind::Element { name, .. }
                if !self.backend.lock().unwrap().elements().contains(name) =>
            {
                Err(TreeError::Unavailable)
            }
            RootKind::SettingsField { key }
                if !self
                    .manifest
                    .settings
                    .iter()
                    .any(|s| &s.key == key && s.kind == crate::settings::SettingKind::Custom) =>
            {
                Err(TreeError::NotFound)
            }
            _ => Ok(()),
        }
    }

    fn note_closed(&mut self, root: &TreeRoot) {
        if let RootKind::Accessory { message } = &root.kind {
            self.accessories.remove(&message.id);
        }
        self.backend.lock().unwrap().close_tree(&self.id, root);
    }

    fn draw(&mut self, root: NodeId) {
        let Some(open) = self.tree.root(root).cloned() else {
            return;
        };
        let r = tree_root(&self.tree, root, open);
        if let Err(e) = self.backend.lock().unwrap().show_tree(&self.id, &r) {
            self.warn(format!(
                "the client couldn't draw the tree at `{}`: {e}",
                r.surface
            ));
        }
    }
}

impl t::Host for PluginState {
    fn open(
        &mut self,
        root: NodeId,
        kind: t::RootKind,
    ) -> wasmtime::Result<Result<(), t::TreeError>> {
        self.require(Capability::Ui)?;
        self.main_only("ui-tree.open")?;
        let kind = kind_from_wit(kind);
        if let Err(e) = self.check_root_kind(&kind) {
            return Ok(Err(error_to_wit(e)));
        }
        let gesture = self.gesture.is_some();
        let opened = match self.tree.open(root, kind, gesture) {
            Ok(o) => o,
            Err(e) => return Ok(Err(error_to_wit(e))),
        };
        for (n, r) in opened.replaced {
            let r = tree_root(&self.tree, n, r);
            self.note_closed(&r);
        }
        let r = tree_root(&self.tree, root, opened.root);
        if let Err(e) = self.backend.lock().unwrap().show_tree(&self.id, &r) {
            self.tree.close(root);
            return Ok(Err(error_to_wit(from_ui_error(e))));
        }
        if let RootKind::Accessory { message } = &r.kind {
            self.accessories.insert(message.id);
        }
        Ok(Ok(()))
    }

    fn apply(&mut self, ops: Vec<t::Op>) -> wasmtime::Result<Result<(), (u32, t::TreeError)>> {
        self.require(Capability::Ui)?;
        self.main_only("ui-tree.apply")?;
        let gesture = self.gesture.is_some();
        let ops = ops.into_iter().map(op_from_wit).collect();
        let applied = match self.tree.apply(ops, gesture) {
            Ok(a) => a,
            Err((i, e)) => return Ok(Err((i, error_to_wit(e)))),
        };
        for (n, r) in applied.closed {
            let r = tree_root(&self.tree, n, r);
            self.note_closed(&r);
        }
        for root in applied.changed {
            self.draw(root);
        }
        Ok(Ok(()))
    }

    fn close(&mut self, root: NodeId) -> wasmtime::Result<()> {
        self.require(Capability::Ui)?;
        if let Some(open) = self.tree.close(root) {
            let r = tree_root(&self.tree, root, open);
            self.note_closed(&r);
        }
        Ok(())
    }

    fn components(&mut self) -> wasmtime::Result<Vec<(String, Vec<String>)>> {
        self.require(Capability::Ui)?;
        Ok(self.backend.lock().unwrap().tree_components())
    }

    fn icons(&mut self) -> wasmtime::Result<Vec<String>> {
        self.require(Capability::Ui)?;
        Ok(self.backend.lock().unwrap().tree_icons())
    }
}

impl Runtime {
    /// Deliver interactions with `plugin`'s nodes, in order. Events for a
    /// node the plugin doesn't listen to that kind on are dropped. A batch
    /// with a `press`, `submit` or `change` is a gesture.
    pub fn tree_events(&mut self, plugin: &str, events: Vec<TreeEvent>) -> Result<()> {
        let idx = self.active(plugin)?;
        let events = self.settings_events(plugin, events);
        let st = self.plugins[idx].store.data_mut();
        let events: Vec<TreeEvent> = events
            .into_iter()
            .filter(|e| st.tree.listens(e.node, &e.kind))
            .collect();
        for e in &events {
            if let (TreeValue::Text(t), "input") = (&e.value, e.kind.as_str()) {
                st.tree.note_reported(e.node, t);
            }
        }
        if events.is_empty() {
            return Ok(());
        }
        let gesture = events.iter().find(|e| e.is_gesture()).map(|e| e.mods);
        let batch: Vec<ex::ui_tree_handler::TreeEvent> = events
            .iter()
            .map(|e| ex::ui_tree_handler::TreeEvent {
                node: e.node,
                kind: e.kind.clone(),
                value: value_to_wit(&e.value),
                modifiers: mods_to_wit(e.mods),
            })
            .collect();
        let f = |h: &super::Hooks, store: &mut wasmtime::Store<PluginState>| match &h.tree {
            Some(t) => t.call_on_tree_events(store, &batch),
            None => Ok(()),
        };
        match gesture {
            Some(mods) => self.call_gesture(idx, mods, f),
            None => self.call(idx, f),
        };
        Ok(())
    }

    /// A panel event on the surface of one of `plugin`'s open roots, as the
    /// tree events of the node the element was drawn for: none if the node
    /// doesn't listen for it. `None` if no root has that surface.
    pub(super) fn tree_event_from_ui(
        &self,
        idx: usize,
        ev: &model::UiEvent,
        mods: model::Mods,
    ) -> Option<Vec<TreeEvent>> {
        let tree = &self.plugins[idx].store.data().tree;
        let root = tree.root_by_surface(&ev.surface)?;
        let view = tree.view(root)?;
        Some(
            model::event_from_ui(&view, &ev.element, &ev.value)
                .map(|(node, kind, value)| TreeEvent {
                    node,
                    kind,
                    value,
                    mods,
                })
                .into_iter()
                .collect(),
        )
    }

    /// The user closed one of `plugin`'s roots (Escape, a click outside,
    /// Back), by its surface. Returns whether one was open there.
    pub fn close_root(&mut self, plugin: &str, surface: &str) -> Result<bool> {
        let idx = self.active(plugin)?;
        let st = self.plugins[idx].store.data_mut();
        let Some(root) = st.tree.root_by_surface(surface) else {
            return Ok(false);
        };
        if let Some(open) = st.tree.close(root) {
            let r = tree_root(&st.tree, root, open);
            st.note_closed(&r);
        }
        // The user closed it, so the host frees it: the plugin's handler
        // has nothing to clean up.
        let _ = st.tree.apply(vec![TreeOp::Remove { node: root }], true);
        self.call(idx, |h, store| match &h.tree {
            Some(t) => t.call_on_closed(store, root),
            None => Ok(()),
        });
        Ok(true)
    }

    /// `plugin`'s open roots, as a backend draws them.
    pub fn trees(&self, plugin: &str) -> Vec<TreeRoot> {
        let Some(idx) = self.find(plugin) else {
            return Vec::new();
        };
        let p = &self.plugins[idx];
        if p.status != Status::Active {
            return Vec::new();
        }
        let tree = &p.store.data().tree;
        tree.roots()
            .map(|(n, r)| tree_root(tree, n, r.clone()))
            .collect()
    }

    /// The open root of `plugin`'s at `surface`.
    pub fn tree(&self, plugin: &str, surface: &str) -> Option<TreeRoot> {
        self.trees(plugin)
            .into_iter()
            .find(|r| r.surface == surface)
    }
}
