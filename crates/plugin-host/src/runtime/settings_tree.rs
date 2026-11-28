//! A plugin's generated settings page as a tree the platforms draw with the
//! plugin's own trees: one control per setting, in the manifest's order,
//! and in the place of each `custom` setting the plugin's `settings-field`
//! root for it.
//!
//! The page's nodes are the host's ([`HOST_NODES`] and up). What the user
//! does to them comes back through the shared model's queue like any tree
//! event, and [`Runtime::tree_events`] sets the setting instead of calling
//! the plugin.

use std::collections::BTreeMap;

use super::Runtime;
use super::stores::SettingEntry;
use crate::model::{
    HOST_NODES, NodeId, PropValue, RootKind, TreeEvent, TreeRoot, TreeValue, TreeView,
};
use crate::settings::{SettingKind, SettingValue};

/// The surface of the generated page's root.
pub const SETTINGS_SURFACE: &str = "settings";

/// Node ids one setting takes.
const STRIDE: NodeId = 8;

/// The parts of one setting's nodes.
const CONTROL: NodeId = 0;
const WRAP: NodeId = 1;
/// A text takes its part and the next, for its `#text`.
const LABEL: NodeId = 2;
const NOTE: NodeId = 4;

fn node(index: usize, part: NodeId) -> NodeId {
    HOST_NODES + 1 + index as NodeId * STRIDE + part
}

/// The setting a node of the page is for, by its index, when it is a
/// setting's control.
fn control_of(node: NodeId) -> Option<usize> {
    let off = node.checked_sub(HOST_NODES + 1)?;
    (off % STRIDE == CONTROL).then_some((off / STRIDE) as usize)
}

fn view(node: NodeId, component: &str, props: Vec<(&str, PropValue)>) -> TreeView {
    TreeView {
        node,
        component: component.into(),
        props: props
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<BTreeMap<_, _>>(),
        text: String::new(),
        listens: Vec::new(),
        writes: 0,
        children: Vec::new(),
    }
}

fn text(node: NodeId, variant: &str, content: &str) -> TreeView {
    let mut t = view(
        node,
        "text",
        vec![("variant", PropValue::Text(variant.into()))],
    );
    let mut run = view(node + 1, "#text", Vec::new());
    run.text = content.into();
    t.children.push(run);
    t
}

fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        n.to_string()
    }
}

/// The control drawn for `e`, listening for what changes it.
#[expect(clippy::too_many_lines, reason = "one arm per kind of setting")]
fn control(e: &SettingEntry, at: NodeId) -> TreeView {
    let s = &e.spec;
    let label = || ("label", PropValue::Text(s.label.clone()));
    let texts = |v: &[String]| PropValue::Texts(v.to_vec());
    let (mut v, event) = match (&s.kind, &e.value) {
        (SettingKind::Toggle, SettingValue::Boolean(on)) => {
            let mut props = vec![label(), ("on", PropValue::Flag(*on))];
            if !s.description.is_empty() {
                props.push(("description", PropValue::Text(s.description.clone())));
            }
            (view(at, "switch", props), "change")
        }
        (SettingKind::Select, SettingValue::Selected(i)) => (
            view(
                at,
                "select",
                vec![
                    label(),
                    ("options", texts(&s.options)),
                    ("selected", PropValue::Number(f64::from(*i))),
                ],
            ),
            "change",
        ),
        (SettingKind::Slider, SettingValue::Number(n)) => {
            let mut props = vec![
                label(),
                ("min", PropValue::Number(s.min.unwrap_or(0.0))),
                ("max", PropValue::Number(s.max.unwrap_or(1.0))),
                ("value", PropValue::Number(*n)),
            ];
            if let Some(step) = s.step {
                props.push(("step", PropValue::Number(step)));
            }
            if !s.markers.is_empty() {
                let m: Vec<String> = s.markers.iter().map(|m| number_text(*m)).collect();
                props.push(("markers", PropValue::Texts(m)));
            }
            (view(at, "slider", props), "change")
        }
        (SettingKind::Color, SettingValue::Color(c)) => (
            view(
                at,
                "color-picker",
                vec![label(), ("value", PropValue::Color(*c))],
            ),
            "change",
        ),
        (SettingKind::StringList, SettingValue::Items(items)) => (
            view(
                at,
                "string-list",
                vec![
                    label(),
                    ("items", texts(items)),
                    ("placeholder", PropValue::Text(s.placeholder.clone())),
                ],
            ),
            "change",
        ),
        (SettingKind::Table, SettingValue::Rows(rows)) => (
            view(
                at,
                "table",
                vec![
                    label(),
                    ("columns", texts(&s.columns)),
                    ("rows", PropValue::Texts(rows.concat())),
                ],
            ),
            "change",
        ),
        (
            SettingKind::Users | SettingKind::Channels | SettingKind::Guilds,
            SettingValue::Ids(ids),
        ) => {
            let items: Vec<String> = ids.iter().map(u64::to_string).collect();
            (
                view(
                    at,
                    "string-list",
                    vec![
                        label(),
                        ("items", PropValue::Texts(items)),
                        ("placeholder", PropValue::Text(s.placeholder.clone())),
                    ],
                ),
                "change",
            )
        }
        (_, value) => {
            let shown = match value {
                SettingValue::Number(n) => number_text(*n),
                SettingValue::Text(t) | SettingValue::Keybind(t) => t.clone(),
                _ => String::new(),
            };
            let mut props = vec![
                label(),
                ("value", PropValue::Text(shown)),
                ("placeholder", PropValue::Text(s.placeholder.clone())),
            ];
            if s.multiline {
                props.push(("variant", PropValue::Text("multiline".into())));
            }
            (view(at, "input", props), "input")
        }
    };
    v.listens.push(event.into());
    v
}

/// The page for `entries`, with `fields` (the plugin's `settings-field`
/// roots, by key) in the places of its custom settings.
pub(crate) fn page(entries: &[SettingEntry], fields: &BTreeMap<String, TreeView>) -> TreeView {
    let mut root = view(
        HOST_NODES,
        "column",
        vec![("gap", PropValue::Text("lg".into()))],
    );
    for (i, e) in entries.iter().enumerate() {
        if !e.visible {
            continue;
        }
        let s = &e.spec;
        let mut wrap = view(
            node(i, WRAP),
            "column",
            vec![("gap", PropValue::Text("xs".into()))],
        );
        if s.kind == SettingKind::Custom {
            let Some(field) = fields.get(&s.key) else {
                continue;
            };
            wrap.children
                .push(text(node(i, LABEL), "subheading", &s.label));
            if !s.description.is_empty() {
                wrap.children
                    .push(text(node(i, NOTE), "muted", &s.description));
            }
            wrap.children.push(field.clone());
        } else {
            wrap.children.push(control(e, node(i, CONTROL)));
            if !s.description.is_empty() && s.kind != SettingKind::Toggle {
                wrap.children
                    .push(text(node(i, NOTE), "muted", &s.description));
            }
        }
        root.children.push(wrap);
    }
    root
}

/// The value a change to the control of `e` sets, if the event carries one
/// the setting takes.
fn value_of(e: &SettingEntry, ev: &TreeEvent) -> Option<SettingValue> {
    let s = &e.spec;
    Some(match (&s.kind, &ev.value) {
        (SettingKind::Toggle, TreeValue::Flag(b)) => SettingValue::Boolean(*b),
        (SettingKind::Select, TreeValue::Index(i)) => SettingValue::Selected(*i),
        (SettingKind::Select, TreeValue::Number(n)) => SettingValue::Selected(*n as u32),
        (SettingKind::Slider, TreeValue::Number(n)) => SettingValue::Number(*n),
        (SettingKind::Number, TreeValue::Text(t)) => SettingValue::Number(t.trim().parse().ok()?),
        (SettingKind::Text | SettingKind::Secret, TreeValue::Text(t)) => {
            SettingValue::Text(t.clone())
        }
        (SettingKind::Keybind, TreeValue::Text(t)) => SettingValue::Keybind(t.clone()),
        (SettingKind::Color, TreeValue::Color(c)) => SettingValue::Color(*c),
        (SettingKind::StringList, TreeValue::Texts(items)) => SettingValue::Items(items.clone()),
        (SettingKind::Table, TreeValue::Texts(cells)) => SettingValue::Rows(
            cells
                .chunks(s.columns.len().max(1))
                .map(<[String]>::to_vec)
                .collect(),
        ),
        (
            SettingKind::Users | SettingKind::Channels | SettingKind::Guilds,
            TreeValue::Texts(items),
        ) => SettingValue::Ids(
            items
                .iter()
                .map(|i| i.trim().parse())
                .collect::<Result<_, _>>()
                .ok()?,
        ),
        _ => return None,
    })
}

impl Runtime {
    /// `plugin`'s generated settings page as a tree, with its open
    /// `settings-field` roots in their places. `None` without a schema, or
    /// when the plugin isn't loaded.
    pub fn settings_root(&self, plugin: &str) -> Option<TreeRoot> {
        let settings = self.settings_page(plugin)?;
        if settings.entries.is_empty() {
            return None;
        }
        let fields: BTreeMap<String, TreeView> = self
            .trees(plugin)
            .into_iter()
            .filter_map(|r| match r.kind {
                RootKind::SettingsField { key } => Some((key, r.view)),
                _ => None,
            })
            .collect();
        Some(TreeRoot {
            root: HOST_NODES,
            kind: RootKind::Settings,
            surface: SETTINGS_SURFACE.into(),
            view: page(&settings.entries, &fields),
        })
    }

    /// Set the settings the events on the generated page's controls change,
    /// and drop the rest of the host's events. The events on the plugin's
    /// own nodes are returned.
    pub(super) fn settings_events(
        &mut self,
        plugin: &str,
        events: Vec<TreeEvent>,
    ) -> Vec<TreeEvent> {
        let (host, own): (Vec<TreeEvent>, Vec<TreeEvent>) =
            events.into_iter().partition(|e| e.node >= HOST_NODES);
        if host.is_empty() {
            return own;
        }
        let Some(page) = self.settings_page(plugin) else {
            return own;
        };
        for ev in host {
            let Some(e) = control_of(ev.node).and_then(|i| page.entries.get(i)) else {
                continue;
            };
            if !e.enabled {
                continue;
            }
            let Some(value) = value_of(e, &ev) else {
                continue;
            };
            if let Err(err) = self.set_setting(plugin, &e.spec.key, value) {
                tracing::debug!("settings page: `{}`: {err:#}", e.spec.key);
            }
        }
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mods;
    use crate::settings::parse_schema;
    use serde_json::json;

    fn entries() -> Vec<SettingEntry> {
        parse_schema(&json!([
            {"key": "on", "type": "toggle", "label": "On", "default": true},
            {"key": "preview", "type": "custom", "label": "Preview", "description": "How it looks"},
            {"key": "size", "type": "slider", "label": "Size", "min": 1, "max": 10, "default": 4},
            {"key": "words", "type": "string-list", "label": "Words"},
        ]))
        .unwrap()
        .into_iter()
        .map(|spec| SettingEntry {
            value: crate::settings::default_value(&spec),
            spec,
            visible: true,
            enabled: true,
        })
        .collect()
    }

    #[test]
    fn a_custom_setting_holds_the_plugins_field_under_its_label() {
        let e = entries();
        let field = TreeView {
            node: 7,
            ..view(7, "column", Vec::new())
        };
        let fields = BTreeMap::from([("preview".to_string(), field)]);
        let p = page(&e, &fields);
        assert_eq!(p.node, HOST_NODES);
        let kinds: Vec<&str> = p
            .children
            .iter()
            .map(|w| w.children.last().unwrap().component.as_str())
            .collect();
        assert_eq!(kinds, ["switch", "column", "slider", "string-list"]);
        let preview = &p.children[1];
        assert_eq!(preview.children[0].children[0].text, "Preview");
        assert_eq!(preview.children[2].node, 7);
        // Without the plugin's root, the custom setting isn't drawn.
        assert_eq!(page(&e, &BTreeMap::new()).children.len(), 3);
    }

    #[test]
    fn a_change_on_a_control_is_the_settings_value() {
        let e = entries();
        let ev = |node, value| TreeEvent {
            node,
            kind: "change".into(),
            value,
            mods: Mods::default(),
        };
        let size = node(2, CONTROL);
        assert_eq!(control_of(size), Some(2));
        assert_eq!(control_of(node(2, WRAP)), None);
        assert_eq!(
            value_of(&e[2], &ev(size, TreeValue::Number(6.0))),
            Some(SettingValue::Number(6.0))
        );
        assert_eq!(
            value_of(&e[0], &ev(node(0, CONTROL), TreeValue::Flag(false))),
            Some(SettingValue::Boolean(false))
        );
        assert_eq!(
            value_of(&e[0], &ev(node(0, CONTROL), TreeValue::None)),
            None
        );
    }
}
