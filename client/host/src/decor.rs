//! Plugins' keyed decorations and message accessories on a client's wire.
//!
//! The shared model (`rekindle_ui_hook::decor`) holds what the plugins set.
//! Here each item becomes a mount of the engine's: a decoration is a `text`
//! at the end of the node its key names, and an accessory a column of
//! `text`s after the message's content, in the content's parent. A ghost
//! row goes in the message list after the row of the message the client
//! stores just before it, since the client takes a deleted message's own
//! row out: its author and its text, in red for a deleted message.
//!
//! The wire map says where each kind's nodes are, as the `accessibilityId`
//! the guest gives them before the key (`navigation.channel:<channel>`), and
//! messages by their content's prefix ([`crate::messages::MessageMap`]).
//! The host offers the plugins the kinds the map names, and accessories when
//! it has the messages, before they start ([`offer`]). Nothing here names
//! the client.

use std::collections::BTreeMap;
use std::sync::Mutex;

use rekindle_ui_hook::decor::{AccessoryItem, DecorationItem, GhostItem};
use rekindle_wire::a11y::ids as a11y;
use rekindle_wire::{ElementKind, NodeId, PropId, Value};
use rekindle_wire_inject::{Cell, Mount, MountNode, RESERVED, Selector, TEXT};
use serde::Deserialize;

use crate::messages::MessageMap;

/// Where one kind's nodes are, in the wire map's `decorations`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KindMap {
    /// The `accessibilityId` of the node a key names, before the key.
    pub(crate) id_prefix: String,
    /// The node under that one the decoration goes at the end of, when it
    /// isn't that node itself: the row that holds the name.
    #[serde(default)]
    pub(crate) inside: Option<Selector>,
}

/// By kind (`channel-list.trailing`).
pub(crate) type DecorMap = BTreeMap<String, KindMap>;

/// The first id of the decorations' nodes, and how many ids one item may
/// take.
const DECOR_IDS: NodeId = RESERVED + 0x0A00_0000;
const ITEM: NodeId = 0x40;
const ITEMS: NodeId = 0x0100_0000 / ITEM;
/// An accessory's lines past this many are left out.
const MAX_LINES: usize = ITEM as usize - 1;

/// Each item's first id, kept while the process runs, so an item keeps its
/// nodes from one publish to the next.
static IDS: Mutex<BTreeMap<String, NodeId>> = Mutex::new(BTreeMap::new());

fn ids_for(key: String) -> Option<NodeId> {
    let mut ids = IDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(id) = ids.get(&key) {
        return Some(*id);
    }
    let n = NodeId::try_from(ids.len()).ok().filter(|n| *n < ITEMS)?;
    let id = DECOR_IDS + n * ITEM;
    ids.insert(key, id);
    Some(id)
}

/// Tell the model which kinds this map draws, and whether accessories and
/// ghost rows are drawn. Call it before the plugins start.
pub(crate) fn offer(map: &DecorMap, messages: Option<&MessageMap>) {
    rekindle_ui_hook::decor::set_decoration_kinds(map.keys().cloned().collect());
    rekindle_ui_hook::decor::set_accessories_drawn(messages.is_some());
    rekindle_ui_hook::decor::set_ghosts_drawn(messages.is_some_and(|m| m.row.is_some()));
}

/// The horizontal padding of a message's row, inside which the guest puts
/// the avatar or its gutter, then the content.
const ROW_PADDING: f32 = 16.0;

/// A deleted message's text colour, as desktop draws it.
const DELETED: u32 = 0xf23f_43ff;

/// A `text` node with `text`, in `color` when it has one.
fn text(id: NodeId, text: &str, color: Option<u32>) -> MountNode {
    let mut cells = vec![Cell::new(TEXT, Value::Str(text.into()))];
    if let Some(c) = color {
        cells.push(Cell::new(
            rekindle_wire::ids::COLOR,
            rekindle_wire_inject::rgba(c),
        ));
    }
    MountNode {
        id,
        kind: ElementKind::TEXT,
        cells,
        children: Vec::new(),
        on_press: None,
    }
}

/// The mounts of `decorations` the map has a kind for, and of
/// `accessories` and `ghosts` when `messages` says where the messages are.
/// Each ghost comes with the id of the message it follows. An accessory's
/// text is in `accessory`, the colour of
/// `rekindle_ui_hook::decor::ACCESSORY_TOKEN`.
pub(crate) fn mounts(
    map: &DecorMap,
    messages: Option<&MessageMap>,
    decorations: &[DecorationItem],
    (accessories, accessory): (&[AccessoryItem], Option<u32>),
    ghosts: &[(GhostItem, u64)],
) -> Vec<Mount> {
    let mut out = Vec::new();
    for d in decorations {
        let Some(kind) = map.get(&d.kind) else {
            continue;
        };
        let Some(root) = ids_for(format!(
            "d\u{1f}{}\u{1f}{}\u{1f}{}",
            d.plugin, d.kind, d.key
        )) else {
            continue;
        };
        out.push(Mount {
            under: {
                let node = Selector::cell(a11y::ID, &format!("{}{}", kind.id_prefix, d.key));
                match &kind.inside {
                    Some(inside) => Selector::All(vec![inside.clone(), node.within()]),
                    None => node,
                }
            },
            after: None,
            before: None,
            root,
            nodes: vec![text(root, &d.text, Some(d.color).filter(|c| *c != 0))],
        });
    }
    let Some(messages) = messages else {
        return out;
    };
    for a in accessories {
        if a.lines.is_empty() {
            continue;
        }
        let Some(root) = ids_for(format!("a\u{1f}{}\u{1f}{}", a.plugin, a.message)) else {
            continue;
        };
        let content = messages.content(a.message);
        let lines: Vec<MountNode> = (1..)
            .zip(a.lines.iter().take(MAX_LINES))
            .map(|(n, line)| text(root + n, line, accessory))
            .collect();
        let mut nodes = vec![MountNode {
            id: root,
            kind: ElementKind::VIEW,
            cells: vec![Cell::new(
                a11y::ID,
                Value::Str(format!("rekindle.accessory.{}:{}", a.plugin, a.message)),
            )],
            children: lines.iter().map(|l| l.id).collect(),
            on_press: None,
        }];
        nodes.extend(lines);
        out.push(Mount {
            under: content.clone().parent_of(),
            after: Some(content),
            before: None,
            root,
            nodes,
        });
    }
    if let Some(row) = &messages.row {
        out.extend(
            ghosts
                .iter()
                .filter_map(|(g, after)| ghost(messages, row, g, *after)),
        );
    }
    out
}

/// Ghost row `g`, after the row whose `accessibilityId` is `row` and that
/// holds message `after`.
fn ghost(messages: &MessageMap, row: &str, g: &GhostItem, after: u64) -> Option<Mount> {
    let root = ids_for(format!(
        "g\u{1f}{}\u{1f}{}\u{1f}{}",
        g.plugin, g.channel, g.id
    ))?;
    let label = match g.style.as_str() {
        s @ ("deleted" | "edited") => s,
        _ => "note",
    };
    let color = (g.style == "deleted").then_some(DELETED);
    let prop = |name| PropId::from_name(name).expect("a PropId of the table");
    let view = |id, cells, children| MountNode {
        id,
        kind: ElementKind::VIEW,
        cells,
        children,
        on_press: None,
    };
    // Laid out as the guest lays out a message without its avatar: a row
    // padded as a message's row is, a gutter, then a column of text. The
    // platform places the text where it places a message's content.
    let nodes = vec![
        view(
            root,
            vec![Cell::new(
                a11y::ID,
                Value::Str(format!("rekindle.ghost.{}:{}", g.plugin, g.id)),
            )],
            vec![root + 1],
        ),
        view(
            root + 1,
            vec![
                Cell::new(prop("direction"), Value::Str("row".into())),
                Cell::new(
                    prop("padding"),
                    Value::Quad([ROW_PADDING, 4.0, ROW_PADDING, 4.0]),
                ),
            ],
            vec![root + 2, root + 3],
        ),
        view(
            root + 2,
            vec![Cell::new(
                prop("width"),
                Value::F64(f64::from(messages.indent - ROW_PADDING)),
            )],
            Vec::new(),
        ),
        view(
            root + 3,
            vec![
                Cell::new(prop("direction"), Value::Str("column".into())),
                Cell::new(prop("flex"), Value::F64(1.0)),
            ],
            vec![root + 4, root + 5],
        ),
        text(root + 4, &format!("{} ({label})", g.author), color),
        text(root + 5, &g.text, color),
    ];
    let row = Selector::All(vec![
        Selector::cell(a11y::ID, row),
        Selector::Has(Box::new(messages.content(after))),
    ]);
    Some(Mount {
        under: row.clone().parent_of(),
        after: Some(row),
        before: None,
        root,
        nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> DecorMap {
        serde_json::from_str(
            r#"{"channel-list.trailing": {"id_prefix": "navigation.channel:"},
                "member-list.trailing": {"id_prefix": "channel.details.member:"}}"#,
        )
        .unwrap()
    }

    fn decoration(kind: &str, key: u64, text: &str) -> DecorationItem {
        DecorationItem {
            plugin: "dev.test.decor".into(),
            kind: kind.into(),
            key,
            text: text.into(),
            tooltip: String::new(),
            color: 0x23a55aff,
        }
    }

    #[test]
    fn a_decoration_goes_at_the_end_of_its_keys_node() {
        let d = [
            decoration("channel-list.trailing", 42, "3"),
            decoration("user.name-badge", 7, "x"),
        ];
        let m = mounts(&map(), None, &d, (&[], None), &[]);
        assert_eq!(m.len(), 1, "a kind the map lacks is left out");
        assert_eq!(
            m[0].under,
            Selector::cell(a11y::ID, "navigation.channel:42")
        );
        assert_eq!(m[0].nodes.len(), 1);
        assert_eq!(m[0].nodes[0].kind, ElementKind::TEXT);
        assert_eq!(
            m[0].nodes[0].cells[0],
            Cell::new(TEXT, Value::Str("3".into()))
        );
        assert_eq!(m[0].nodes[0].cells.len(), 2);
        let again = mounts(&map(), None, &d, (&[], None), &[]);
        assert_eq!(again[0].root, m[0].root, "an item keeps its ids");
        let inside: DecorMap = serde_json::from_str(
            r#"{"channel-list.trailing": {"id_prefix": "navigation.channel:",
                "inside": {"kind": "text"}}}"#,
        )
        .unwrap();
        let m = mounts(&inside, None, &d, (&[], None), &[]);
        assert_eq!(
            m[0].under,
            Selector::All(vec![
                Selector::Kind(ElementKind::TEXT),
                Selector::cell(a11y::ID, "navigation.channel:42").within()
            ])
        );
    }

    #[test]
    fn an_accessory_follows_its_messages_content() {
        let a = AccessoryItem {
            plugin: "dev.test.log".into(),
            message: 99,
            channel: 5,
            lines: vec!["Edited 1 time(s). Before:".into(), "hello".into()],
        };
        let m = mounts(
            &map(),
            Some(&messages()),
            &[],
            (std::slice::from_ref(&a), Some(0x8182_8aff)),
            &[],
        );
        let [mount] = &m[..] else { panic!("{m:?}") };
        let content = Selector::cell(a11y::ID, "message.content:99");
        assert_eq!(mount.after.as_ref(), Some(&content));
        assert_eq!(mount.under, content.parent_of());
        assert_eq!(mount.nodes.len(), 3);
        assert_eq!(mount.nodes[0].children, [mount.root + 1, mount.root + 2]);
        assert_eq!(
            mount.nodes[1].cells[1],
            Cell::new(
                rekindle_wire::ids::COLOR,
                rekindle_wire_inject::rgba(0x8182_8aff)
            ),
            "an accessory's text takes the token's colour"
        );
        assert!(mounts(&map(), None, &[], (&[a], None), &[]).is_empty());
    }

    #[test]
    fn offered_kinds_are_the_maps() {
        offer(&map(), Some(&messages()));
        assert_eq!(
            rekindle_ui_hook::decor::decoration_kinds(),
            ["channel-list.trailing", "member-list.trailing"]
        );
        assert!(rekindle_ui_hook::decor::accessories_drawn());
        assert!(rekindle_ui_hook::decor::ghosts_drawn());
    }

    #[test]
    fn a_ghost_follows_the_row_of_the_message_before_it() {
        use rekindle_wire::{NodeOp, Turn};
        let g = GhostItem {
            plugin: "dev.test.log".into(),
            channel: 5,
            id: 30,
            author: "someone".into(),
            text: "gone".into(),
            style: "deleted".into(),
        };
        let m = mounts(&map(), Some(&messages()), &[], (&[], None), &[(g, 20)]);
        let [mount] = &m[..] else { panic!("{m:?}") };
        let author = &mount.nodes[4];
        assert_eq!(author.kind, ElementKind::TEXT);
        assert_eq!(
            author.cells[1],
            Cell::new(
                rekindle_wire::ids::COLOR,
                rekindle_wire_inject::rgba(DELETED)
            )
        );
        assert_eq!(
            mount.nodes[2].cells[0].value,
            Value::F64(52.0),
            "the gutter is the content's inset less the row's padding"
        );
        // A list of three rows, each holding its message's content one
        // view down: messages 10, 20 and 40.
        let mut t = Turn::new();
        t.push(NodeOp::Create {
            node: 1,
            kind: ElementKind::VIEW,
            props: Vec::new(),
        });
        for (row, id) in [(2, 10), (4, 20), (6, 40)] {
            t.push(NodeOp::Create {
                node: row,
                kind: ElementKind::VIEW,
                props: vec![(a11y::ID, Value::Str("message-row".into()))],
            });
            t.push(NodeOp::Create {
                node: row + 1,
                kind: ElementKind::VIEW,
                props: vec![(a11y::ID, Value::Str(format!("message.content:{id}")))],
            });
            t.push(NodeOp::Children {
                node: row,
                children: vec![row + 1],
            });
        }
        t.push(NodeOp::Children {
            node: 1,
            children: vec![2, 4, 6],
        });
        t.push(NodeOp::Root { node: 1 });
        let mut e = rekindle_wire_inject::Engine::new(rekindle_wire_inject::Work {
            mounts: m.clone(),
            ..Default::default()
        })
        .unwrap();
        e.filter(&t.to_bytes()).unwrap();
        assert_eq!(e.mirror().node(1).unwrap().children, [2, 4, mount.root, 6]);
    }

    fn messages() -> MessageMap {
        serde_json::from_str(
            r#"{"content_prefix": "message.content:", "highlight": "f0b232ff",
                "row": "message-row", "indent": 68}"#,
        )
        .unwrap()
    }
}
