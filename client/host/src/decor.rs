//! Plugins' keyed decorations and message accessories on a client's wire.
//!
//! The shared model (`rekindle_ui_hook::decor`) holds what the plugins set.
//! Here each item becomes a mount of the engine's: a decoration is a `text`
//! at the end of the node its key names, and an accessory a column of
//! `text`s after the message's content, in the content's parent. A ghost
//! row goes at the end of the row of the message the client stores just
//! before it, since the client takes a deleted message's own row out: its
//! author and its text, in red for a deleted message. A row of its own in
//! the list would shift the index the platform counts each later row by.
//!
//! The wire map says where each kind's nodes are, as the `accessibilityId`
//! the guest gives them before the key (`navigation.channel:<channel>`), and
//! messages by their content's prefix ([`crate::messages::MessageMap`]).
//! The host offers the plugins the kinds the map names, and accessories when
//! it has the messages, before they start ([`offer`]). Nothing here names
//! the client.

use std::collections::{BTreeMap, BTreeSet};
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
    /// The node the decoration goes at the end of: that node when it
    /// matches, else the first node under it that does (the row that holds
    /// the name). One build's member row is the row, another's wraps it.
    #[serde(default)]
    pub(crate) inside: Option<Selector>,
    /// The key is a user, and the nodes carry a message's id: the
    /// decoration goes after the name of each shown message the user
    /// wrote, in the name's parent.
    #[serde(default)]
    pub(crate) by_author: bool,
}

/// By kind (`channel-list.trailing`).
pub(crate) type DecorMap = BTreeMap<String, KindMap>;

/// The first id of the decorations' nodes, and how many ids one item may
/// take.
const DECOR_IDS: NodeId = RESERVED + 0x0B00_0000;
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

/// Decoration `d` after the author's name on `message`.
fn after_name(kind: &KindMap, d: &DecorationItem, message: u64) -> Option<Mount> {
    let root = ids_for(format!(
        "d\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{message}",
        d.plugin, d.kind, d.key
    ))?;
    let name = Selector::cell(a11y::ID, &format!("{}{message}", kind.id_prefix));
    Some(Mount {
        under: name.clone().parent_of(),
        after: Some(name),
        before: None,
        root,
        nodes: badge(root, d),
    })
}

/// How big a decoration's icon is drawn, in points.
const ICON: f64 = 14.0;

/// Decoration `d`'s nodes from `root`: its icon, from the client's own icon
/// set, then its text, in its colour. A decoration whose icon the client
/// has no image for shows its glyph.
fn badge(root: NodeId, d: &DecorationItem) -> Vec<MountNode> {
    let color = Some(d.color).filter(|c| *c != 0);
    let Some(uri) = d.icon.as_deref().and_then(crate::icons::icon_uri) else {
        let shown = if d.text.is_empty() { &d.glyph } else { &d.text };
        return vec![text(root, shown, color)];
    };
    let prop = |name| PropId::from_name(name).expect("a PropId of the table");
    let mut image = vec![
        Cell::new(prop("uri"), Value::Str(uri)),
        Cell::new(prop("width"), Value::F64(ICON)),
        Cell::new(prop("height"), Value::F64(ICON)),
    ];
    if let Some(c) = color {
        image.push(Cell::new(prop("tint"), rekindle_wire_inject::rgba(c)));
    }
    let mut nodes = vec![
        MountNode {
            id: root,
            kind: ElementKind::VIEW,
            cells: vec![
                Cell::new(prop("direction"), Value::Str("row".into())),
                Cell::new(prop("align"), Value::Str("center".into())),
                Cell::new(prop("gap"), Value::F64(2.0)),
            ],
            children: vec![root + 1],
            on_press: None,
        },
        MountNode {
            id: root + 1,
            kind: ElementKind::IMAGE,
            cells: image,
            children: Vec::new(),
            on_press: None,
        },
    ];
    if !d.text.is_empty() {
        nodes[0].children.push(root + 2);
        nodes.push(text(root + 2, &d.text, color));
    }
    nodes
}

/// The prefixes of the nodes of the kinds keyed by a message's author.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn author_prefixes(map: &DecorMap) -> Vec<String> {
    map.values()
        .filter(|k| k.by_author)
        .map(|k| k.id_prefix.clone())
        .collect()
}

/// The horizontal padding of a message's row, inside which the guest puts
/// the avatar or its gutter, then the content, when the guest's tree has no
/// message row to read it from ([`shape`]).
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
    authors: &BTreeMap<u64, u64>,
) -> Vec<Mount> {
    let mut out = Vec::new();
    for d in decorations {
        let Some(kind) = map.get(&d.kind) else {
            continue;
        };
        if kind.by_author {
            out.extend(
                authors
                    .iter()
                    .filter(|(_, author)| **author == d.key)
                    .filter_map(|(message, _)| after_name(kind, d, *message)),
            );
            continue;
        }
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
                    Some(inside) => Selector::Any(vec![
                        Selector::All(vec![inside.clone(), node.clone()]),
                        Selector::All(vec![inside.clone(), node.within()]),
                    ]),
                    None => node,
                }
            },
            after: None,
            before: None,
            root,
            nodes: badge(root, d),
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
    if let Some(row) = &messages.row
        && !ghosts.is_empty()
    {
        let shape = guest_shape(messages, row).unwrap_or(Shape {
            left: ROW_PADDING,
            right: ROW_PADDING,
            gutter: messages.indent - ROW_PADDING,
        });
        let mut ghosts: Vec<_> = ghosts.iter().collect();
        ghosts.sort_by_key(|(g, _)| g.id);
        out.extend(
            ghosts
                .into_iter()
                .filter_map(|(g, after)| ghost(messages, row, shape, g, *after)),
        );
    }
    out
}

/// Where the guest puts a message's content in its row: the padding of the
/// view that lays the avatar and the content out in a row, and the room
/// the avatar column takes before the content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    left: f32,
    right: f32,
    gutter: f32,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn guest_shape(messages: &MessageMap, row: &str) -> Option<Shape> {
    crate::app::with_engine(|e| shape(e.guest(), messages, row)).flatten()
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn guest_shape(_: &MessageMap, _: &str) -> Option<Shape> {
    None
}

/// [`Shape`] as the first message row in `tree` has it: from the content,
/// up to the view with `direction: row` it sits in, whose padding is the
/// row's and whose children before the content's are the gutter, each its
/// width and its horizontal margins.
pub(crate) fn shape(tree: &rekindle_wire::Tree, messages: &MessageMap, row: &str) -> Option<Shape> {
    let prop = |name| PropId::from_name(name).expect("a PropId of the table");
    let (direction, padding, width, margin) = (
        prop("direction"),
        prop("padding"),
        prop("width"),
        prop("margin"),
    );
    let id_of = |n: NodeId| match tree.props().get(n, a11y::ID) {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    };
    let quad = |n: NodeId, p: PropId| match tree.props().get(n, p) {
        Some(Value::Quad(q)) => *q,
        _ => [0.0; 4],
    };
    let mut parent = BTreeMap::new();
    for n in tree.nodes() {
        for c in &n.children {
            parent.insert(*c, n.id);
        }
    }
    let content = tree.nodes().map(|n| n.id).find(|&n| {
        id_of(n).is_some_and(|s| s.starts_with(&messages.content_prefix)) && {
            let mut up = parent.get(&n).copied();
            while let Some(p) = up {
                if id_of(p) == Some(row) {
                    return true;
                }
                up = parent.get(&p).copied();
            }
            false
        }
    })?;
    let mut child = content;
    while let Some(&p) = parent.get(&child) {
        if id_of(p) == Some(row) {
            return None;
        }
        if matches!(tree.props().get(p, direction), Some(Value::Str(d)) if d == "row") {
            let pad = quad(p, padding);
            let kids = &tree.node(p)?.children;
            let gutter = kids
                .iter()
                .take_while(|k| **k != child)
                .map(|&k| {
                    let w = match tree.props().get(k, width) {
                        Some(Value::F64(w)) => *w as f32,
                        _ => 0.0,
                    };
                    let m = quad(k, margin);
                    w + m[0] + m[2]
                })
                .sum();
            return Some(Shape {
                left: pad[0],
                right: pad[2],
                gutter,
            });
        }
        child = p;
    }
    None
}

/// The messages `ghosts` show as deleted.
pub(crate) fn deleted(ghosts: &[GhostItem]) -> BTreeSet<u64> {
    ghosts
        .iter()
        .filter(|g| g.style == "deleted")
        .map(|g| g.id)
        .collect()
}

/// The message of `stored` the ghost row of message `id` follows: the last
/// one before it that isn't `deleted`. The client may store a message for a
/// moment after its delete, and its row is gone.
pub(crate) fn followed(
    stored: impl IntoIterator<Item = u64>,
    deleted: &BTreeSet<u64>,
    id: u64,
) -> Option<u64> {
    stored
        .into_iter()
        .filter(|m| *m < id && !deleted.contains(m))
        .max()
}

/// Ghost row `g`, at the end of the row whose `accessibilityId` is `row` and
/// that holds message `after`.
fn ghost(
    messages: &MessageMap,
    row: &str,
    shape: Shape,
    g: &GhostItem,
    after: u64,
) -> Option<Mount> {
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
                    Value::Quad([shape.left, 4.0, shape.right, 4.0]),
                ),
            ],
            vec![root + 2, root + 3],
        ),
        view(
            root + 2,
            vec![Cell::new(
                prop("width"),
                Value::F64(f64::from(shape.gutter)),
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
    Some(Mount {
        under: Selector::All(vec![
            Selector::cell(a11y::ID, row),
            Selector::Has(Box::new(messages.node_of(after))),
        ]),
        after: None,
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
            icon: None,
            glyph: String::new(),
            color: 0x23a55aff,
        }
    }

    #[test]
    fn a_decoration_goes_at_the_end_of_its_keys_node() {
        let d = [
            decoration("channel-list.trailing", 42, "3"),
            decoration("user.name-badge", 7, "x"),
        ];
        let m = mounts(&map(), None, &d, (&[], None), &[], &BTreeMap::new());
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
        let again = mounts(&map(), None, &d, (&[], None), &[], &BTreeMap::new());
        assert_eq!(again[0].root, m[0].root, "an item keeps its ids");
        let inside: DecorMap = serde_json::from_str(
            r#"{"channel-list.trailing": {"id_prefix": "navigation.channel:",
                "inside": {"kind": "text"}}}"#,
        )
        .unwrap();
        let m = mounts(&inside, None, &d, (&[], None), &[], &BTreeMap::new());
        let node = Selector::cell(a11y::ID, "navigation.channel:42");
        let text = Selector::Kind(ElementKind::TEXT);
        assert_eq!(
            m[0].under,
            Selector::Any(vec![
                Selector::All(vec![text.clone(), node.clone()]),
                Selector::All(vec![text, node.within()]),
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
            &BTreeMap::new(),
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
        assert!(mounts(&map(), None, &[], (&[a], None), &[], &BTreeMap::new()).is_empty());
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
    fn a_ghost_follows_no_deleted_message() {
        let ghost = |id, style: &str| GhostItem {
            plugin: "dev.test.log".into(),
            channel: 5,
            id,
            author: "someone".into(),
            text: "gone".into(),
            style: style.into(),
        };
        let gone = deleted(&[
            ghost(30, "deleted"),
            ghost(40, "deleted"),
            ghost(20, "note"),
        ]);
        assert_eq!(followed([10, 20, 30, 40, 50], &gone, 40), Some(20));
        assert_eq!(followed([10, 20, 30, 40, 50], &gone, 30), Some(20));
        assert_eq!(followed([30, 40], &gone, 40), None);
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
        let m = mounts(
            &map(),
            Some(&messages()),
            &[],
            (&[], None),
            &[(g, 20)],
            &BTreeMap::new(),
        );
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
        assert_eq!(e.mirror().node(1).unwrap().children, [2, 4, 6]);
        assert_eq!(e.mirror().node(4).unwrap().children, [5, mount.root]);
    }

    /// An image with no text has no content node, so its row is found by
    /// another of the message's ids.
    #[test]
    fn a_ghost_follows_the_row_of_a_message_without_text() {
        use rekindle_wire::{NodeOp, Turn};
        let g = GhostItem {
            plugin: "dev.test.log".into(),
            channel: 5,
            id: 30,
            author: "someone".into(),
            text: "gone".into(),
            style: "deleted".into(),
        };
        for id in ["message.author:20", "message.avatar:20"] {
            let messages: MessageMap = serde_json::from_str(
                r#"{"content_prefix": "message.content:", "highlight": "f0b232ff",
                    "row": "message-row", "indent": 68,
                    "author_prefix": "message.author:",
                    "row_prefixes": ["message.avatar:"]}"#,
            )
            .unwrap();
            let later = GhostItem {
                id: 35,
                ..g.clone()
            };
            let m = mounts(
                &map(),
                Some(&messages),
                &[],
                (&[], None),
                &[(g.clone(), 20), (later, 20)],
                &BTreeMap::new(),
            );
            let [first, second] = &m[..] else {
                panic!("{m:?}")
            };
            let mut t = Turn::new();
            for (node, aid) in [(1, ""), (2, "message-row"), (3, id), (4, "message-row")] {
                t.push(NodeOp::Create {
                    node,
                    kind: ElementKind::VIEW,
                    props: vec![(a11y::ID, Value::Str(aid.into()))],
                });
            }
            t.push(NodeOp::Children {
                node: 2,
                children: vec![3],
            });
            t.push(NodeOp::Children {
                node: 1,
                children: vec![2, 4],
            });
            t.push(NodeOp::Root { node: 1 });
            let mut e = rekindle_wire_inject::Engine::new(rekindle_wire_inject::Work {
                mounts: m.clone(),
                ..Default::default()
            })
            .unwrap();
            e.filter(&t.to_bytes()).unwrap();
            assert_eq!(
                e.mirror().node(2).unwrap().children,
                [3, first.root, second.root],
                "{id}, the older ghost first"
            );
        }
    }

    #[test]
    fn the_shape_is_read_from_the_guests_row() {
        use rekindle_wire::{NodeOp, Turn};
        let prop = |name| PropId::from_name(name).unwrap();
        let mut t = Turn::new();
        let view = |node, props| NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props,
        };
        t.push(view(1, vec![(a11y::ID, Value::Str("message-row".into()))]));
        t.push(view(
            2,
            vec![
                (prop("direction"), Value::Str("row".into())),
                (prop("padding"), Value::Quad([12.0, 2.0, 12.0, 2.0])),
            ],
        ));
        t.push(view(
            3,
            vec![
                (prop("width"), Value::F64(40.0)),
                (prop("margin"), Value::Quad([0.0, 0.0, 12.0, 0.0])),
            ],
        ));
        t.push(view(
            4,
            vec![(prop("direction"), Value::Str("column".into()))],
        ));
        t.push(view(
            5,
            vec![(a11y::ID, Value::Str("message.content:9".into()))],
        ));
        for (node, children) in [(1, vec![2]), (2, vec![3, 4]), (4, vec![5])] {
            t.push(NodeOp::Children { node, children });
        }
        t.push(NodeOp::Root { node: 1 });
        let mut tree = rekindle_wire::Tree::new();
        tree.apply(&t);
        assert_eq!(
            shape(&tree, &messages(), "message-row"),
            Some(Shape {
                left: 12.0,
                right: 12.0,
                gutter: 52.0
            })
        );
    }

    fn messages() -> MessageMap {
        serde_json::from_str(
            r#"{"content_prefix": "message.content:", "highlight": "f0b232ff",
                "row": "message-row", "indent": 68}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_badge_keyed_by_author_follows_each_of_their_names() {
        let map: DecorMap = serde_json::from_str(
            r#"{"user.name-badge": {"id_prefix": "message.author:", "by_author": true}}"#,
        )
        .unwrap();
        let d = [decoration("user.name-badge", 7, "desktop")];
        let authors = BTreeMap::from([(100, 7), (101, 8), (102, 7)]);
        let m = mounts(&map, None, &d, (&[], None), &[], &authors);
        assert_eq!(m.len(), 2, "one after each name of user 7");
        let name = Selector::cell(a11y::ID, "message.author:100");
        assert_eq!(m[0].after, Some(name.clone()));
        assert_eq!(m[0].under, name.parent_of());
        assert_ne!(m[0].root, m[1].root);
    }

    #[test]
    fn an_icon_decoration_draws_the_clients_icon_then_its_text() {
        let d = DecorationItem {
            icon: Some("screen".into()),
            glyph: "S".into(),
            ..decoration("member-list.trailing", 7, "+1")
        };
        let m = mounts(&map(), None, &[d], (&[], None), &[], &BTreeMap::new());
        let nodes = &m[0].nodes;
        assert_eq!(nodes.len(), 3, "a row, the icon and the text");
        assert_eq!(nodes[1].kind, ElementKind::IMAGE);
        let uri = PropId::from_name("uri").unwrap();
        assert!(
            nodes[1]
                .cells
                .iter()
                .any(|c| c.prop == uri && c.value == Value::Str("res://ic_mana_screen".into()))
        );
        let unknown = DecorationItem {
            icon: Some("no-such-icon".into()),
            glyph: "?".into(),
            ..decoration("member-list.trailing", 8, "")
        };
        let m = mounts(&map(), None, &[unknown], (&[], None), &[], &BTreeMap::new());
        assert_eq!(m[0].nodes.len(), 1, "the glyph alone");
    }
}
