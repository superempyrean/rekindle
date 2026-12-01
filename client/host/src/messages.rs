//! Message rows on a client's wire, for the plugins' message renderers.
//!
//! The guest draws each message's content as a node whose
//! `accessibilityId` is a prefix and the message's id, and the content's
//! text as a `text` node under it whose `spans` cell holds the text in
//! runs, each with its own colour. [`shown`] finds the messages in the
//! guest's tree, and [`writes`] turns what the renderers made of one into
//! cells: the spans split where a highlight starts and ends, with the
//! highlight's colour and the rest in the theme's, and the content's
//! background for a tint.
//! Phoenix's rows have no background of their own to tint, so the tint
//! goes on the content.
//!
//! The wire map says where the messages are ([`MessageMap`]). Nothing
//! here names the client.

use rekindle_ui_hook::render::Look;
use rekindle_wire::a11y::ids as a11y;
use rekindle_wire::{ElementKind, NodeId, PropId, Tree, Value};
use rekindle_wire_inject::{Cell, Recolor, Selector, TEXT, Write, recolored_spans};
use serde::Deserialize;

/// Where the messages are on the wire, in the wire map's `messages`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessageMap {
    /// The `accessibilityId` of a message's content, before the message's
    /// id.
    pub(crate) content_prefix: String,
    /// A highlight's colour when its plugin names none the client has,
    /// `0xRRGGBBAA` in hex.
    #[serde(with = "hex")]
    pub(crate) highlight: u32,
    /// The `accessibilityId` of a message's row, the node that holds its
    /// avatar, author and content. Without it ghost rows aren't drawn.
    #[serde(default)]
    pub(crate) row: Option<String>,
    /// How far a message's content is from the row's left edge, in points:
    /// where a ghost row's text starts.
    #[serde(default)]
    pub(crate) indent: f32,
    /// The `accessibilityId` of a message's author's name, before the
    /// message's id. The guest draws it on the first message of each
    /// group. Without it a message read from the screen has no author.
    #[serde(default)]
    pub(crate) author_prefix: Option<String>,
    /// The `accessibilityId`s of a row's other nodes, before the message's
    /// id. A message with no text has no content node.
    #[serde(default)]
    pub(crate) row_prefixes: Vec<String>,
}

impl MessageMap {
    /// The content of message `id`.
    pub(crate) fn content(&self, id: u64) -> Selector {
        Selector::cell(a11y::ID, &format!("{}{id}", self.content_prefix))
    }

    /// Any node the guest gives message `id`'s id.
    pub(crate) fn node_of(&self, id: u64) -> Selector {
        let prefixes = std::iter::once(&self.content_prefix)
            .chain(&self.author_prefix)
            .chain(&self.row_prefixes);
        Selector::Any(
            prefixes
                .map(|p| Selector::cell(a11y::ID, &format!("{p}{id}")))
                .collect(),
        )
    }
}

mod hex {
    use serde::{Deserialize, Deserializer};

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        let s = String::deserialize(d)?;
        u32::from_str_radix(s.trim_start_matches('#'), 16).map_err(serde::de::Error::custom)
    }
}

/// One message the guest shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub(crate) id: u64,
    /// The content as the spans spell it.
    pub(crate) content: String,
    /// The content's `spans` cell, as the guest wrote it.
    pub(crate) spans: Value,
}

use rekindle_wire::ids::COLOR;
use rekindle_wire::turn::SPANS;

/// The messages in `tree`, in node order.
pub(crate) fn shown(tree: &Tree, map: &MessageMap) -> Vec<Shown> {
    let mut out = Vec::new();
    for n in tree.nodes() {
        let Some(Value::Str(aid)) = tree.props().get(n.id, a11y::ID) else {
            continue;
        };
        let Some(id) = aid
            .strip_prefix(&map.content_prefix)
            .and_then(|i| i.parse::<u64>().ok())
        else {
            continue;
        };
        let text = n.children.iter().find_map(|c| {
            let node = tree.node(*c)?;
            (node.kind == ElementKind::TEXT)
                .then(|| tree.props().get(*c, SPANS))
                .flatten()
        });
        if let Some(v @ Value::Array(runs)) = text {
            out.push(Shown {
                id,
                content: runs.iter().filter_map(run_text).collect(),
                spans: v.clone(),
            });
        }
    }
    out
}

/// Message `id` as `tree` shows it: its content, and its author's name
/// from its row or, for a message grouped under an earlier one, from the
/// nearest row before it that shows a name.
pub(crate) fn on_screen(tree: &Tree, map: &MessageMap, id: u64) -> Option<(String, String)> {
    let content = shown(tree, map).into_iter().find(|m| m.id == id)?.content;
    let author = map
        .author_prefix
        .as_deref()
        .and_then(|prefix| author_of(tree, map, id, prefix))
        .unwrap_or_default();
    Some((content, author))
}

fn author_of(tree: &Tree, map: &MessageMap, id: u64, prefix: &str) -> Option<String> {
    let row = map.row.as_deref()?;
    let aid = |n: NodeId| match tree.props().get(n, a11y::ID) {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    };
    let mut parent = std::collections::BTreeMap::new();
    for n in tree.nodes() {
        for c in &n.children {
            parent.insert(*c, n.id);
        }
    }
    let wanted = format!("{}{id}", map.content_prefix);
    let content = tree
        .nodes()
        .find(|n| aid(n.id) == Some(wanted.as_str()))?
        .id;
    let mut up = content;
    while aid(up) != Some(row) {
        up = *parent.get(&up)?;
    }
    // The name's text under a node, depth first.
    let name_under = |start: NodeId| {
        let mut stack = vec![start];
        while let Some(n) = stack.pop() {
            if aid(n).is_some_and(|a| a.starts_with(prefix))
                && let Some(Value::Str(t)) = tree.props().get(n, TEXT)
            {
                return Some(t.clone());
            }
            stack.extend(
                tree.node(n)
                    .into_iter()
                    .flat_map(|x| x.children.iter().rev()),
            );
        }
        None
    };
    // The row's wrapper is one of the list's children; the rows before it
    // are its earlier siblings.
    let mut item = up;
    while let Some(&p) = parent.get(&item) {
        let siblings = &tree.node(p)?.children;
        if siblings.len() > 1 {
            let at = siblings.iter().position(|c| *c == item)?;
            return siblings[..=at].iter().rev().find_map(|&s| name_under(s));
        }
        item = p;
    }
    name_under(up)
}

fn field(run: &Value, prop: PropId) -> Option<&Value> {
    let Value::Object(fields) = run else {
        return None;
    };
    fields.iter().find(|(p, _)| *p == prop).map(|(_, v)| v)
}

fn run_text(run: &Value) -> Option<&str> {
    match field(run, TEXT)? {
        Value::Str(s) => Some(s),
        _ => None,
    }
}

/// The cells that give message `m` the look the renderers made: its spans
/// with the highlights, and its content's background for a tint. None when
/// the look changes neither. The engine leaves the cells a write holds as
/// they are, so the spans take `recolors` here.
pub(crate) fn writes(map: &MessageMap, m: &Shown, look: &Look, recolors: &[Recolor]) -> Vec<Write> {
    let content = map.content(m.id);
    let mut out = Vec::new();
    if !look.highlights.is_empty() {
        let ranges: Vec<(usize, usize, u32)> = look
            .highlights
            .iter()
            .map(|&(s, e, c)| (s, e, if c == 0 { map.highlight } else { c }))
            .collect();
        let themed = recolored_spans(&m.spans, recolors);
        let spans = highlight(themed.as_ref().unwrap_or(&m.spans), &ranges);
        out.push(Write {
            select: Selector::All(vec![
                Selector::Kind(ElementKind::TEXT),
                content.clone().child_of(),
            ]),
            cells: vec![Cell::new(SPANS, spans)],
        });
    }
    // A tint in a colour the client lacks is 0, and left out.
    if look.tint != 0 {
        out.push(Write {
            select: content,
            cells: vec![Cell::new(
                rekindle_wire::ids::BACKGROUND,
                rekindle_wire_inject::rgba(look.tint),
            )],
        });
    }
    out
}

/// `spans` with each byte range of the joined text in its colour
/// (`0xRRGGBBAA`): a run a range starts or ends inside is split there, and
/// the part inside gets the colour. A range that isn't on a character
/// boundary is left out.
pub(crate) fn highlight(spans: &Value, ranges: &[(usize, usize, u32)]) -> Value {
    let Value::Array(runs) = spans else {
        return spans.clone();
    };
    let mut out = Vec::new();
    let mut at = 0;
    for run in runs {
        let Some(text) = run_text(run) else {
            out.push(run.clone());
            continue;
        };
        let (start, end) = (at, at + text.len());
        at = end;
        // The points inside this run where the colour changes.
        let mut cuts = vec![start, end];
        for &(s, e, _) in ranges {
            for p in [s, e] {
                if p > start && p < end && text.is_char_boundary(p - start) {
                    cuts.push(p);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let piece = &text[a - start..b - start];
            let lit = ranges
                .iter()
                .rev()
                .find(|&&(s, e, _)| s <= a && b <= e)
                .map(|&(_, _, c)| c);
            let Value::Object(fields) = run else {
                continue;
            };
            let mut fields: Vec<(PropId, Value)> = fields
                .iter()
                .map(|(p, v)| {
                    let v = if *p == TEXT {
                        Value::Str(piece.into())
                    } else {
                        v.clone()
                    };
                    (*p, v)
                })
                .collect();
            if let Some(c) = lit {
                fields.retain(|(p, _)| *p != COLOR);
                fields.push((COLOR, rekindle_wire_inject::rgba(c)));
            }
            out.push(Value::Object(fields));
        }
    }
    Value::Array(out)
}

/// The wire map's messages, for [`read_from_screen`].
#[cfg(any(target_os = "android", target_os = "ios"))]
static MAP: std::sync::OnceLock<MessageMap> = std::sync::OnceLock::new();

/// Answer the plugins' queries for a message the store doesn't hold yet
/// from the guest's tree.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn read_from_screen(map: &MessageMap) {
    if MAP.set(map.clone()).is_ok() {
        rekindle_extension::read_shown(screen);
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn screen(id: u64) -> Option<(String, String)> {
    let map = MAP.get()?;
    crate::app::try_with_engine(|e| on_screen(e.guest(), map, id)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, color: u32) -> Value {
        Value::Object(vec![
            (TEXT, Value::Str(text.into())),
            (COLOR, rekindle_wire_inject::rgba(color)),
        ])
    }

    fn map() -> MessageMap {
        serde_json::from_str(r#"{"content_prefix": "message.content:", "highlight": "f0b232ff"}"#)
            .unwrap()
    }

    #[test]
    fn a_highlight_splits_the_runs_it_crosses() {
        let spans = Value::Array(vec![
            run("the rekin", 0xfbfbfbff),
            run("dle build", 0xaaaaaaff),
        ]);
        let out = highlight(&spans, &[(4, 12, 0xf0b232ff)]);
        let Value::Array(runs) = &out else { panic!() };
        let parts: Vec<(&str, Value)> = runs
            .iter()
            .map(|r| (run_text(r).unwrap(), field(r, COLOR).unwrap().clone()))
            .collect();
        let c = rekindle_wire_inject::rgba;
        assert_eq!(
            parts,
            [
                ("the ", c(0xfbfbfbff)),
                ("rekin", c(0xf0b232ff)),
                ("dle", c(0xf0b232ff)),
                (" build", c(0xaaaaaaff)),
            ]
        );
        // Nothing to highlight, nothing changed.
        assert_eq!(highlight(&spans, &[]), spans);
    }

    #[test]
    fn the_text_around_a_highlight_takes_the_themes_colour() {
        use rekindle_wire_inject::{ColorRole, rgba};
        let m = Shown {
            id: 42,
            content: "hello rekindle".into(),
            spans: Value::Array(vec![run("hello rekindle", 0x28282dff)]),
        };
        let look = Look {
            highlights: vec![(6, 14, 0)],
            ..Look::default()
        };
        let recolor = |from, role| Recolor {
            from,
            to: 0xf2f3f5ff,
            role,
        };
        let spans = |recolors: &[Recolor]| {
            let w = writes(&map(), &m, &look, recolors);
            let Value::Array(runs) = w[0].cells[0].value.clone() else {
                panic!()
            };
            [0, 1].map(|i: usize| field(&runs[i], COLOR).cloned().unwrap())
        };
        let lit = rgba(0xf0b232ff);
        assert_eq!(
            spans(&[recolor(0x28282d, ColorRole::Content)]),
            [rgba(0xf2f3f5ff), lit.clone()]
        );
        // Neither a fill's recolour nor one of the highlight's own colour.
        let others = [
            recolor(0x28282d, ColorRole::Fill),
            recolor(0xf0b232, ColorRole::Content),
        ];
        assert_eq!(spans(&others), [rgba(0x28282dff), lit]);
    }

    #[test]
    fn messages_are_found_by_their_contents_id() {
        use rekindle_wire::{NodeOp, Turn};
        let mut tree = Tree::new();
        let spans = Value::Array(vec![run("hello rekindle", 0xfbfbfbff)]);
        tree.apply(&Turn {
            ops: vec![
                NodeOp::Create {
                    node: 1,
                    kind: ElementKind::VIEW,
                    props: vec![(a11y::ID, Value::Str("message.content:42".into()))],
                },
                NodeOp::Create {
                    node: 2,
                    kind: ElementKind::TEXT,
                    props: vec![(SPANS, spans.clone())],
                },
                NodeOp::Children {
                    node: 1,
                    children: vec![2],
                },
            ],
        });
        let found = shown(&tree, &map());
        assert_eq!(
            found,
            [Shown {
                id: 42,
                content: "hello rekindle".into(),
                spans
            }]
        );
        let look = Look {
            highlights: vec![(6, 14, 0)],
            tint: 0,
            ..Look::default()
        };
        let w = writes(&map(), &found[0], &look, &[]);
        assert_eq!(w.len(), 1, "a highlight without a tint");
        let Value::Array(runs) = &w[0].cells[0].value else {
            panic!()
        };
        assert_eq!(
            field(&runs[1], COLOR),
            Some(&rekindle_wire_inject::rgba(0xf0b232ff)),
            "the map's colour stands in for one the client lacks"
        );
        let tinted = writes(
            &map(),
            &found[0],
            &Look {
                tint: 0x112233ff,
                ..Look::default()
            },
            &[],
        );
        assert_eq!(
            tinted[0].cells[0].value,
            rekindle_wire_inject::rgba(0x112233ff)
        );
    }

    #[test]
    fn a_message_on_screen_takes_its_groups_author() {
        use rekindle_wire::{NodeOp, Turn};
        let map: MessageMap = serde_json::from_str(
            r#"{"content_prefix": "message.content:", "highlight": "f0b232ff",
                "row": "message-row", "author_prefix": "message.author:"}"#,
        )
        .unwrap();
        let view = |node, id: &str| NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props: vec![(a11y::ID, Value::Str(id.into()))],
        };
        let text = |node, props| NodeOp::Create {
            node,
            kind: ElementKind::TEXT,
            props,
        };
        let children = |node, children| NodeOp::Children { node, children };
        let mut tree = Tree::new();
        // A list of two rows in their wrappers: the first with a name, the
        // second grouped under it.
        tree.apply(&Turn {
            ops: vec![
                NodeOp::Create {
                    node: 1,
                    kind: ElementKind::VIEW,
                    props: vec![],
                },
                NodeOp::Create {
                    node: 2,
                    kind: ElementKind::VIEW,
                    props: vec![],
                },
                NodeOp::Create {
                    node: 3,
                    kind: ElementKind::VIEW,
                    props: vec![],
                },
                view(4, "message-row"),
                view(5, "message-row"),
                text(
                    6,
                    vec![
                        (a11y::ID, Value::Str("message.author:7".into())),
                        (TEXT, Value::Str("Ada".into())),
                    ],
                ),
                view(7, "message.content:7"),
                text(8, vec![(SPANS, Value::Array(vec![run("first", 0)]))]),
                view(9, "message.content:9"),
                text(10, vec![(SPANS, Value::Array(vec![run("second", 0)]))]),
                children(1, vec![2, 3]),
                children(2, vec![4]),
                children(3, vec![5]),
                children(4, vec![6, 7]),
                children(7, vec![8]),
                children(5, vec![9]),
                children(9, vec![10]),
                NodeOp::Root { node: 1 },
            ],
        });
        assert_eq!(
            on_screen(&tree, &map, 7),
            Some(("first".into(), "Ada".into()))
        );
        assert_eq!(
            on_screen(&tree, &map, 9),
            Some(("second".into(), "Ada".into()))
        );
        assert_eq!(on_screen(&tree, &map, 11), None);
    }
}
