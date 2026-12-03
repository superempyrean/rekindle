use std::collections::{BTreeMap, BTreeSet};

use rekindle_wire::a11y::ids as a11y;
use rekindle_wire::event::Event;
use rekindle_wire::{
    ChildOp, ElementKind, NodeId, NodeOp, PropId, Tree, Turn, TurnReport, Value, ids,
};

use super::*;

/// The cell this test's guest tags its nodes with.
const TAG: PropId = PropId(539);
/// An item's file name.
const FILE: PropId = PropId(249);

const PAGE: NodeId = 5;
const FEED: NodeId = 6;
const HEAD: NodeId = 20;
const RULE: NodeId = 21;

const BOX: NodeId = RESERVED;
const BOX_TEXT: NodeId = RESERVED + 1;
const BUTTON: NodeId = RESERVED + 2;
const BUTTON_TEXT: NodeId = RESERVED + 3;

const PAGE_BG: u32 = 0x102030ff;
const RULE_COLOR: u32 = 0xaa5500ff;
const MARK_BG: u32 = 0x003300ff;

fn str(s: &str) -> Value {
    Value::Str(s.into())
}

fn tag(t: &str) -> Selector {
    Selector::cell(TAG, t)
}

/// The feed: the `list` holding a `head` or a `post`.
fn feed() -> Selector {
    Selector::All(vec![
        Selector::Kind(ElementKind::LIST),
        Selector::Any(vec![tag("head"), tag("post")]).parent_of(),
    ])
}

fn posts() -> Selector {
    Selector::All(vec![tag("post"), feed().child_of()])
}

/// A post whose body (the `text` of its spans) contains `s`.
fn post_saying(s: &str) -> Selector {
    Selector::All(vec![
        posts(),
        Selector::Text {
            contains: s.into(),
            from: Some(Box::new(tag("body").child_of())),
        },
    ])
}

/// A box with a text and a counting button, under the feed, and the page
/// and rules recoloured.
fn mounts() -> Work {
    Work {
        mounts: vec![Mount {
            under: feed(),
            after: None,
            before: None,
            root: BOX,
            nodes: vec![
                MountNode {
                    id: BOX,
                    kind: ElementKind::VIEW,
                    cells: vec![Cell::new(ids::BACKGROUND, rgba(0x222222ff))],
                    children: vec![BOX_TEXT, BUTTON],
                    on_press: None,
                },
                MountNode {
                    id: BOX_TEXT,
                    kind: ElementKind::TEXT,
                    cells: vec![Cell::new(TEXT, str("hello from rekindle"))],
                    children: vec![],
                    on_press: None,
                },
                MountNode {
                    id: BUTTON,
                    kind: ElementKind::VIEW,
                    cells: vec![Cell::new(a11y::LABEL, str("count"))],
                    children: vec![BUTTON_TEXT],
                    on_press: Some(Handler::Count {
                        node: BUTTON_TEXT,
                        prop: TEXT,
                        one: "1 press".into(),
                        many: "{n} presses".into(),
                    }),
                },
                MountNode {
                    id: BUTTON_TEXT,
                    kind: ElementKind::TEXT,
                    cells: vec![],
                    children: vec![],
                    on_press: None,
                },
            ],
        }],
        cells: vec![
            Write {
                select: feed().parent_of(),
                cells: vec![Cell::new(ids::BACKGROUND, rgba(PAGE_BG))],
            },
            Write {
                select: Selector::All(vec![tag("rule"), feed().child_of()]),
                cells: vec![Cell::new(ids::COLOR, rgba(RULE_COLOR))],
            },
        ],
        ..Work::default()
    }
}

/// [`mounts`], plus a rule of each kind for posts and presses.
fn everything() -> Work {
    let mut w = mounts();
    w.rows = vec![
        RowRule {
            select: post_saying("drop me"),
            action: RowAction::Drop,
        },
        RowRule {
            select: Selector::All(vec![tag("span"), tag("body").child_of()]),
            action: RowAction::Replace {
                prop: TEXT,
                from: "old".into(),
                to: "new".into(),
            },
        },
        RowRule {
            select: post_saying("mark me"),
            action: RowAction::Cells(vec![Cell::new(ids::BACKGROUND, rgba(MARK_BG))]),
        },
    ];
    w.presses = vec![
        PressRule {
            select: Selector::Label("Stop".into()),
            action: PressAction::Drop,
        },
        PressRule {
            select: Selector::Label("Swap".into()),
            action: PressAction::Retarget(Selector::Label("Stop".into())),
        },
    ];
    w.labels = vec![LabelRule {
        select: tag("file"),
        prefix: "File: ".into(),
        from: FILE,
    }];
    w
}

/// The page, its feed, a head, a rule and two empty posts.
fn first() -> Turn {
    let mut t = Turn::new();
    for (node, kind) in [
        (PAGE, ElementKind::VIEW),
        (FEED, ElementKind::LIST),
        (HEAD, ElementKind::VIEW),
        (RULE, ElementKind::VIEW),
        (30, ElementKind::VIEW),
        (31, ElementKind::VIEW),
    ] {
        t.push(NodeOp::Create {
            node,
            kind,
            props: vec![],
        });
    }
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(ids::BACKGROUND, rgba(0x313338ff))],
    });
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(TAG, str("head"))],
    });
    t.push(NodeOp::Update {
        node: RULE,
        props: vec![(TAG, str("rule")), (ids::COLOR, rgba(0x949ba4ff))],
    });
    t.push(NodeOp::Update {
        node: 30,
        props: vec![(TAG, str("post"))],
    });
    t.push(NodeOp::Update {
        node: 31,
        props: vec![(TAG, str("post"))],
    });
    t.push(NodeOp::Children {
        node: PAGE,
        children: vec![FEED],
    });
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, RULE, 30, 31],
    });
    t
}

/// A post with a one-span body: the post is `id`, the body `id + 1` and
/// the span `id + 2`.
fn post(t: &mut Turn, id: NodeId, text: &str) {
    t.push(NodeOp::Create {
        node: id,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    t.push(NodeOp::Create {
        node: id + 1,
        kind: ElementKind::TEXT,
        props: vec![],
    });
    t.push(NodeOp::Create {
        node: id + 2,
        kind: ElementKind::TEXT,
        props: vec![],
    });
    t.push(NodeOp::Update {
        node: id,
        props: vec![(TAG, str("post"))],
    });
    t.push(NodeOp::Update {
        node: id + 1,
        props: vec![(TAG, str("body"))],
    });
    t.push(NodeOp::Update {
        node: id + 2,
        props: vec![(TAG, str("span")), (TEXT, str(text))],
    });
    t.push(NodeOp::Children {
        node: id,
        children: vec![id + 1],
    });
    t.push(NodeOp::Children {
        node: id + 1,
        children: vec![id + 2],
    });
}

const DROPPED: NodeId = 40;
const REPLACED: NodeId = 50;
const MARKED: NodeId = 60;
const PLAIN: NodeId = 70;

fn bodies() -> Turn {
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: PAGE,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    t.push(NodeOp::Create {
        node: FEED,
        kind: ElementKind::LIST,
        props: vec![],
    });
    t.push(NodeOp::Create {
        node: HEAD,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(TAG, str("head"))],
    });
    post(&mut t, DROPPED, "please drop me now");
    post(&mut t, REPLACED, "the old value");
    post(&mut t, MARKED, "mark me green");
    post(&mut t, PLAIN, "nothing to see");
    t.push(NodeOp::Children {
        node: PAGE,
        children: vec![FEED],
    });
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, DROPPED, REPLACED, MARKED, PLAIN],
    });
    t
}

/// Run a guest turn through the engine and apply what comes out, as a host
/// would.
fn send(e: &mut Engine, host: &mut Tree, turn: &Turn) -> (Turn, TurnReport) {
    let bytes = turn.to_bytes();
    let out = e.filter(&bytes).unwrap().unwrap_or(bytes);
    let applied = Turn::from_bytes(&out).unwrap();
    let report = host.apply(&applied);
    (applied, report)
}

fn mentions(turn: &Turn, id: NodeId) -> bool {
    turn.ops.iter().any(|op| match op {
        NodeOp::Create { node, .. } | NodeOp::Update { node, .. } => *node == id,
        NodeOp::Delete { nodes } => nodes.contains(&id),
        NodeOp::Children { node, children } => *node == id || children.contains(&id),
        _ => false,
    })
}

fn creates(turn: &Turn, id: NodeId) -> bool {
    turn.ops
        .iter()
        .any(|op| matches!(op, NodeOp::Create { node, .. } if *node == id))
}

fn engine(work: Work) -> (Engine, Tree) {
    (Engine::new(work).unwrap(), Tree::new())
}

#[test]
fn a_mount_is_created_under_its_node_and_cells_are_written() {
    let (mut e, mut host) = engine(mounts());
    let (applied, _) = send(&mut e, &mut host, &first());
    assert!(creates(&applied, BOX));
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, BOX]
    );
    assert_eq!(host.node(BOX).unwrap().children, vec![BOX_TEXT, BUTTON]);
    assert_eq!(
        host.props().get(BOX_TEXT, TEXT),
        Some(&str("hello from rekindle"))
    );
    assert_eq!(host.props().get(BUTTON_TEXT, TEXT), Some(&str("0 presses")));
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(PAGE_BG))
    );
    assert_eq!(host.props().get(RULE, ids::COLOR), Some(&rgba(RULE_COLOR)));
}

#[test]
fn a_mount_survives_the_guests_next_list() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 32,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    t.push(NodeOp::Update {
        node: 32,
        props: vec![(TAG, str("post"))],
    });
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, RULE, 30, 31, 32],
    });
    let (applied, report) = send(&mut e, &mut host, &t);

    let lists = applied
        .ops
        .iter()
        .filter(|op| matches!(op, NodeOp::Children { node: FEED, .. }))
        .count();
    assert_eq!(lists, 1);
    let diff = &report.child_ops.iter().find(|(n, _)| *n == FEED).unwrap().1;
    assert!(!diff.contains(&ChildOp::Remove { id: BOX }), "{diff:?}");
    assert!(!mentions(&applied, BUTTON));
}

#[test]
fn a_guest_write_is_written_over_and_a_quiet_turn_passes() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    assert_eq!(e.filter(&Turn::new().to_bytes()).unwrap(), None);
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(ids::BACKGROUND, rgba(0xffffffff))],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert_eq!(applied.ops.len(), 2);
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(PAGE_BG))
    );
}

#[test]
fn a_mount_goes_with_its_node_and_comes_back_with_the_next_one() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    let mut t = Turn::new();
    for node in [PAGE, FEED, HEAD, RULE, 30, 31] {
        t.push(NodeOp::Delete { nodes: vec![node] });
    }
    let (applied, _) = send(&mut e, &mut host, &t);
    // Out of its node's list, then deleted, before the guest's own ops.
    assert_eq!(
        applied.ops[0],
        NodeOp::Children {
            node: FEED,
            children: vec![HEAD, RULE, 30, 31],
        }
    );
    assert_eq!(
        applied.ops[1],
        NodeOp::Delete {
            nodes: vec![BOX, BOX_TEXT, BUTTON, BUTTON_TEXT],
        }
    );
    assert!(host.node(FEED).is_none() && host.node(BOX).is_none());
    assert!(e.mirror().node(BOX).is_none());

    let (applied, _) = send(&mut e, &mut host, &first());
    assert!(creates(&applied, BOX));
    assert_eq!(host.node(FEED).unwrap().children.last(), Some(&BOX));
    assert_eq!(host.props().get(BUTTON_TEXT, TEXT), Some(&str("0 presses")));
}

#[test]
fn a_mount_leaves_a_node_that_stops_matching_and_follows_its_selector() {
    let mut work = mounts();
    work.mounts[0].under = tag("target");
    work.cells.clear();
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert!(host.node(BOX).is_none(), "no node is the target yet");
    let tagged = |t: &mut Turn, node: NodeId, value: &str| {
        t.push(NodeOp::Update {
            node,
            props: vec![(TAG, str(value))],
        });
    };
    let mut t = Turn::new();
    tagged(&mut t, 30, "target");
    send(&mut e, &mut host, &t);
    assert_eq!(host.node(30).unwrap().children, vec![BOX]);

    // A list that reuses its rows gives node 30 to another item, and the
    // target is now node 31.
    let mut t = Turn::new();
    tagged(&mut t, 30, "post");
    tagged(&mut t, 31, "target");
    send(&mut e, &mut host, &t);
    assert!(host.node(30).unwrap().children.is_empty());
    assert_eq!(host.node(31).unwrap().children, vec![BOX]);

    // No node is the target: the mount is out of the host's tree.
    let mut t = Turn::new();
    tagged(&mut t, 31, "post");
    send(&mut e, &mut host, &t);
    assert!(host.node(31).unwrap().children.is_empty());
    assert!(host.node(BOX).is_none());
}

#[test]
fn the_mounts_of_one_node_all_leave_it_when_it_stops_matching() {
    const OTHERS: [NodeId; 2] = [RESERVED + 0x40, RESERVED + 0x41];
    let mut work = mounts();
    work.mounts[0].under = tag("target");
    work.cells.clear();
    for root in OTHERS {
        work.mounts.push(Mount {
            under: tag("target"),
            after: None,
            before: None,
            root,
            nodes: vec![MountNode {
                id: root,
                kind: ElementKind::VIEW,
                cells: vec![],
                children: vec![],
                on_press: None,
            }],
        });
    }
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    let tagged = |node: NodeId, value: &str| NodeOp::Update {
        node,
        props: vec![(TAG, str(value))],
    };
    let mut t = Turn::new();
    t.push(tagged(30, "target"));
    send(&mut e, &mut host, &t);
    let all = vec![BOX, OTHERS[0], OTHERS[1]];
    assert_eq!(host.node(30).unwrap().children, all);

    let mut t = Turn::new();
    t.push(tagged(30, "post"));
    t.push(tagged(31, "target"));
    let (applied, _) = send(&mut e, &mut host, &t);
    assert!(host.node(30).unwrap().children.is_empty());
    assert_eq!(host.node(31).unwrap().children, all);
    // No list names a node the host no longer has.
    let mut deleted = BTreeSet::new();
    for op in &applied.ops {
        match op {
            NodeOp::Delete { nodes } => deleted.extend(nodes.iter().copied()),
            NodeOp::Create { node, .. } => {
                deleted.remove(node);
            }
            NodeOp::Children { children, .. } => {
                assert!(
                    children.iter().all(|c| !deleted.contains(c)),
                    "{children:x?}"
                );
            }
            _ => {}
        }
    }
}

#[test]
fn a_mount_stays_when_a_turn_deletes_other_nodes() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    let mut t = Turn::new();
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, RULE, 30],
    });
    t.push(NodeOp::Delete { nodes: vec![31] });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert!(
        !applied
            .ops
            .iter()
            .any(|op| matches!(op, NodeOp::Delete { nodes } if nodes.contains(&BOX)))
    );
    assert_eq!(host.node(FEED).unwrap().children, vec![HEAD, RULE, 30, BOX]);
}

#[test]
fn a_mount_goes_after_the_child_its_selector_finds() {
    let mut work = mounts();
    work.mounts[0].after = Some(tag("rule"));
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, BOX, 30, 31]
    );
    // The guest's next list keeps it there.
    let mut t = Turn::new();
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, RULE, 31],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(host.node(FEED).unwrap().children, vec![HEAD, RULE, BOX, 31]);

    // With no such child, it goes last.
    let mut work = mounts();
    work.mounts[0].after = Some(tag("nothing"));
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(host.node(FEED).unwrap().children.last(), Some(&BOX));
}

#[test]
fn a_mount_goes_before_the_child_its_selector_finds() {
    let mut work = mounts();
    work.mounts[0].before = Some(tag("rule"));
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, BOX, RULE, 30, 31]
    );
    // The guest's next list keeps it there.
    let mut t = Turn::new();
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, RULE, 31],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(host.node(FEED).unwrap().children, vec![HEAD, BOX, RULE, 31]);

    // Before the first child, it goes first.
    let mut work = mounts();
    work.mounts[0].before = Some(tag("head"));
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(host.node(FEED).unwrap().children.first(), Some(&BOX));

    // With no such child, `after` places it, then the end.
    let mut work = mounts();
    work.mounts[0].before = Some(tag("nothing"));
    work.mounts[0].after = Some(tag("head"));
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, BOX, RULE, 30, 31]
    );
}

#[test]
fn a_dropped_node_never_reaches_the_host() {
    let (mut e, mut host) = engine(everything());
    let (applied, _) = send(&mut e, &mut host, &bodies());
    for n in DROPPED..DROPPED + 3 {
        assert!(!mentions(&applied, n), "op on dropped node {n}");
    }
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, REPLACED, MARKED, PLAIN, BOX]
    );
    assert_eq!(
        e.dropped(),
        &BTreeSet::from([DROPPED, DROPPED + 1, DROPPED + 2])
    );

    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: DROPPED,
        props: vec![(ids::BACKGROUND, rgba(0x00000026))],
    });
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, DROPPED, REPLACED, PLAIN, MARKED],
    });
    let (applied, report) = send(&mut e, &mut host, &t);
    assert!(!mentions(&applied, DROPPED));
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, REPLACED, PLAIN, MARKED, BOX]
    );
    let diff = &report.child_ops.iter().find(|(n, _)| *n == FEED).unwrap().1;
    assert!(
        !diff.iter().any(|op| matches!(op, ChildOp::Insert { .. })),
        "{diff:?}"
    );
}

#[test]
fn an_order_rule_sorts_the_guests_list_and_keeps_the_mount() {
    let mut work = mounts();
    work.rows = vec![
        RowRule {
            select: post_saying("mark me"),
            action: RowAction::Order(-1),
        },
        RowRule {
            select: tag("head"),
            action: RowAction::Order(2),
        },
        // The body is its post's only child, so the rule places the post.
        RowRule {
            select: Selector::All(vec![tag("body"), post_saying("old value").child_of()]),
            action: RowAction::Order(1),
        },
    ];
    let (mut e, mut host) = engine(work.clone());
    send(&mut e, &mut host, &bodies());
    // The marked post first, then the posts the rules leave at 0 in the
    // guest's order and the mount, at 0 too, then the replaced post's
    // body's 1 and the head's 2.
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![MARKED, DROPPED, PLAIN, BOX, REPLACED, HEAD]
    );

    // The guest's own rewrite of the list is sorted too.
    let mut t = Turn::new();
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, PLAIN, MARKED, REPLACED],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![MARKED, PLAIN, BOX, REPLACED, HEAD]
    );

    // Without the rules, the next turn gives the list the guest's order,
    // with the mount last, where it goes.
    work.rows.clear();
    e.set_work(work).unwrap();
    let flushed = e.flush().expect("the list goes back to the guest's order");
    host.apply(&Turn::from_bytes(&flushed).unwrap());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, PLAIN, MARKED, REPLACED, BOX]
    );
    assert!(e.flush().is_none());
}

#[test]
fn a_patch_of_a_dropped_nodes_words_still_decodes() {
    let words = PropId(740);
    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &bodies());
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: DROPPED,
        props: vec![(words, Value::U32Array(vec![1, 2, 3, 4]))],
    });
    t.push(NodeOp::Update {
        node: PLAIN,
        props: vec![(
            words,
            Value::Sparse {
                list: 0,
                pairs: vec![(0, 7)],
            },
        )],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert!(!mentions(&applied, DROPPED));
    assert_eq!(
        host.props().get(PLAIN, words),
        Some(&Value::U32Array(vec![7, 2, 3, 4]))
    );
}

#[test]
fn a_node_that_stops_matching_comes_back_and_one_that_starts_is_removed() {
    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &bodies());
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: DROPPED + 2,
        props: vec![(TEXT, str("edited"))],
    });
    t.push(NodeOp::Update {
        node: PLAIN + 2,
        props: vec![(TEXT, str("now drop me"))],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert!(creates(&applied, DROPPED));
    assert_eq!(host.props().get(DROPPED + 2, TEXT), Some(&str("edited")));
    assert_eq!(host.node(DROPPED).unwrap().children, vec![DROPPED + 1]);
    assert!(applied.ops.contains(&NodeOp::Delete {
        nodes: vec![PLAIN, PLAIN + 1, PLAIN + 2]
    }));
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, DROPPED, REPLACED, MARKED, BOX]
    );
}

#[test]
fn replaced_text_is_rewritten_inside_the_guests_own_op() {
    let (mut e, mut host) = engine(everything());
    let (applied, _) = send(&mut e, &mut host, &bodies());
    let sets: Vec<_> = applied
        .ops
        .iter()
        .filter(|op| matches!(op, NodeOp::Update { node, .. } if *node == REPLACED + 2))
        .collect();
    assert_eq!(
        sets,
        vec![&NodeOp::Update {
            node: REPLACED + 2,
            props: vec![(TAG, str("span")), (TEXT, str("the new value"))]
        }]
    );
    // The post's tag isn't a span's, so its cells are left alone.
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: REPLACED,
        props: vec![(TEXT, str("old"))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(host.props().get(REPLACED, TEXT), Some(&str("old")));
}

#[test]
fn a_marked_node_keeps_its_node_and_carries_rekindles_cells() {
    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &bodies());
    assert_eq!(
        host.props().get(MARKED, ids::BACKGROUND),
        Some(&rgba(MARK_BG))
    );
    assert!(host.props().get(PLAIN, ids::BACKGROUND).is_none());
}

#[test]
fn an_unlabelled_node_gets_a_label_and_a_labelled_one_keeps_its_own() {
    let with_file = |label: Option<&str>| {
        let mut t = first();
        t.push(NodeOp::Create {
            node: 32,
            kind: ElementKind::VIEW,
            props: vec![],
        });
        let mut props = vec![(TAG, str("file")), (FILE, str("notes.txt"))];
        if let Some(l) = label {
            props.push((a11y::LABEL, str(l)));
        }
        t.push(NodeOp::Update { node: 32, props });
        t.push(NodeOp::Children {
            node: 30,
            children: vec![32],
        });
        t
    };
    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &with_file(None));
    assert_eq!(
        host.props().get(32, a11y::LABEL),
        Some(&str("File: notes.txt"))
    );
    assert_eq!(e.filter(&Turn::new().to_bytes()).unwrap(), None);

    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &with_file(Some("my notes")));
    assert_eq!(host.props().get(32, a11y::LABEL), Some(&str("my notes")));
}

#[test]
fn a_press_on_a_counting_button_is_consumed_and_the_next_turn_shows_it() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    let press = Event::press(BUTTON).to_bytes();
    assert_eq!(e.event(&press), Ok(Verdict::Consume(Some(Value::I32(1)))));
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert_eq!(
        applied.ops,
        vec![NodeOp::Update {
            node: BUTTON_TEXT,
            props: vec![(TEXT, str("1 press"))]
        }]
    );
    e.event(&press).unwrap();
    send(&mut e, &mut host, &Turn::new());
    assert_eq!(host.props().get(BUTTON_TEXT, TEXT), Some(&str("2 presses")));
    assert_eq!(e.count(BUTTON), 2);
    // A press on any other of rekindle's nodes is consumed with no reply.
    assert_eq!(
        e.event(&Event::press(BOX_TEXT).to_bytes()),
        Ok(Verdict::Consume(None))
    );
}

/// [`first`] with three buttons the press rules of [`everything`] match:
/// 80 is dropped, 81 retargeted at 80, and 82 passes.
fn with_buttons() -> Turn {
    let mut t = first();
    for (node, label) in [(80, "Stop"), (81, "Swap"), (82, "Other")] {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props: vec![],
        });
        t.push(NodeOp::Update {
            node,
            props: vec![(a11y::LABEL, str(label))],
        });
    }
    t.push(NodeOp::Children {
        node: PAGE,
        children: vec![FEED, 80, 81, 82],
    });
    t
}

#[test]
fn presses_on_the_guests_nodes_are_dropped_retargeted_or_passed() {
    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &with_buttons());
    assert_eq!(
        e.event(&Event::press(80).to_bytes()),
        Ok(Verdict::Consume(None))
    );
    assert_eq!(
        e.event(&Event::press(81).to_bytes()),
        Ok(Verdict::Replace(Event::press(80)))
    );
    assert_eq!(e.event(&Event::press(82).to_bytes()), Ok(Verdict::Pass));
    assert_eq!(
        e.event(&[0, 0, 0, 0, 1]),
        Err(rekindle_wire::DecodeError::UnexpectedEof)
    );
    assert_eq!(e.event(&[1, 0, 0, 0]), Ok(Verdict::Pass), "a host frame");
    assert_eq!(
        e.event(&[0, 0, 0, 0, 1, 7]),
        Ok(Verdict::Pass),
        "not an event on a node"
    );

    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &with_buttons());
    for n in [80, 81, 82] {
        assert_eq!(e.event(&Event::press(n).to_bytes()), Ok(Verdict::Pass));
    }
}

fn plugin_rule(forward: bool) -> PressRule {
    PressRule {
        select: Selector::Label("Other".into()),
        action: PressAction::Plugin {
            plugin: "p".into(),
            surface: "s".into(),
            element: "e".into(),
            forward,
        },
    }
}

#[test]
fn a_plugin_rule_keeps_the_press_for_the_host() {
    let kept = vec![PluginPress {
        plugin: "p".into(),
        surface: "s".into(),
        element: "e".into(),
    }];
    let mut w = mounts();
    w.presses = vec![plugin_rule(true)];
    let (mut e, mut host) = engine(w);
    send(&mut e, &mut host, &with_buttons());
    assert_eq!(e.event(&Event::press(82).to_bytes()), Ok(Verdict::Pass));
    assert_eq!(e.event(&Event::press(80).to_bytes()), Ok(Verdict::Pass));
    assert_eq!(e.take_presses(), kept, "forwarded and kept");

    let mut w = mounts();
    w.presses = vec![plugin_rule(false)];
    let (mut e, mut host) = engine(w);
    send(&mut e, &mut host, &with_buttons());
    assert_eq!(
        e.event(&Event::press(82).to_bytes()),
        Ok(Verdict::Consume(None))
    );
    assert_eq!(e.event(&Event::press(80).to_bytes()), Ok(Verdict::Pass));
    assert_eq!(e.take_presses(), kept, "consumed and kept");
}

#[test]
fn not_drops_every_child_but_one() {
    let w = Work {
        rows: vec![RowRule {
            select: Selector::All(vec![
                feed().child_of(),
                Selector::Not(Box::new(tag("head"))),
            ]),
            action: RowAction::Drop,
        }],
        ..Work::default()
    };
    let (mut e, mut host) = engine(w);
    send(&mut e, &mut host, &first());
    assert_eq!(host.node(FEED).unwrap().children, vec![HEAD]);
    assert!(host.node(30).is_none());
}

/// A BATCH of `entries`, with a record the engine has to keep.
fn batch(entries: &[&[u8]]) -> Vec<u8> {
    frame::Frame {
        kind: frame::BATCH,
        module: 2,
        method: 5,
        call: 9,
        record: Value::Bool(true).to_bytes(),
        body: frame::batch_body(entries.iter().copied()),
    }
    .to_bytes()
}

/// A host module's EVENT frame.
fn module_event() -> Vec<u8> {
    frame::Frame {
        kind: frame::EVENT,
        module: 3,
        method: 1,
        call: 0,
        record: Value::I32(4).to_bytes(),
        body: vec![0xaa, 0xbb],
    }
    .to_bytes()
}

#[test]
fn presses_inside_a_batch_are_filtered_and_its_frames_pass() {
    let (mut e, mut host) = engine(everything());
    send(&mut e, &mut host, &with_buttons());
    let press = |n| Event::press(n).to_bytes();
    let event = module_event();

    // 80 is dropped, 81 becomes a press on 80, and 82 and the EVENT frame
    // stay where they were.
    let sent = batch(&[&press(80), &event, &press(81), &press(82)]);
    let Ok(Verdict::Batch(out)) = e.event(&sent) else {
        panic!("the batch wasn't rewritten");
    };
    let out = frame::Frame::from_bytes(&out).unwrap();
    let want = frame::Frame::from_bytes(&batch(&[&event, &press(80), &press(82)])).unwrap();
    assert_eq!(out, want, "the header and record are kept");
    assert_eq!(
        out.batch().unwrap(),
        vec![&event[..], &press(80)[..], &press(82)[..]]
    );

    // Nothing to filter: the batch goes through as sent.
    assert_eq!(e.event(&batch(&[&press(82), &event])), Ok(Verdict::Pass));
    assert_eq!(e.event(&batch(&[])), Ok(Verdict::Pass));
    // Every entry dropped: the guest receives nothing.
    assert_eq!(
        e.event(&batch(&[&press(80), &press(80)])),
        Ok(Verdict::Consume(None))
    );
    // A batch inside a batch goes back through the same entry.
    let inner = batch(&[&press(81)]);
    let Ok(Verdict::Batch(out)) = e.event(&batch(&[&inner, &event])) else {
        panic!("the nested batch wasn't rewritten");
    };
    let out = frame::Frame::from_bytes(&out).unwrap();
    let entries = out.batch().unwrap();
    assert_eq!(entries[1], &event[..]);
    assert_eq!(
        frame::Frame::from_bytes(entries[0])
            .unwrap()
            .batch()
            .unwrap(),
        vec![&press(80)[..]]
    );
    // An entry that runs past the end, and an event in it that doesn't
    // decode, are errors.
    let mut cut = batch(&[&press(82)]);
    cut.pop();
    assert!(e.event(&cut).is_err());
    assert!(e.event(&batch(&[&[0, 0, 0, 0, 1]])).is_err());
}

#[test]
fn a_counting_press_inside_a_batch_counts_without_a_reply() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    let event = module_event();
    let press = Event::press(BUTTON).to_bytes();
    let Ok(Verdict::Batch(out)) = e.event(&batch(&[&press, &event])) else {
        panic!("the batch wasn't rewritten");
    };
    assert_eq!(
        frame::Frame::from_bytes(&out).unwrap().batch().unwrap(),
        vec![&event[..]]
    );
    assert_eq!(e.count(BUTTON), 1);
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert_eq!(
        applied.ops,
        vec![NodeOp::Update {
            node: BUTTON_TEXT,
            props: vec![(TEXT, str("1 press"))]
        }]
    );
}

#[test]
fn a_frame_request_carries_what_the_engine_changed() {
    let (mut e, mut host) = engine(mounts());
    send(&mut e, &mut host, &first());
    let request = Turn {
        ops: vec![NodeOp::RequestFrame],
    };
    assert_eq!(e.filter(&request.to_bytes()), Ok(None));
    e.event(&Event::press(BUTTON).to_bytes()).unwrap();
    let (applied, _) = send(&mut e, &mut host, &request);
    assert_eq!(
        applied.ops,
        vec![
            NodeOp::RequestFrame,
            NodeOp::Update {
                node: BUTTON_TEXT,
                props: vec![(TEXT, str("1 press"))]
            }
        ]
    );
}

#[test]
fn empty_work_leaves_every_turn_alone() {
    let (mut e, _) = engine(Work::default());
    assert!(e.work().is_empty());
    assert_eq!(e.filter(&first().to_bytes()).unwrap(), None);
}

#[test]
fn work_reads_back_from_its_json() {
    let work = everything();
    let json = work.to_json();
    assert!(json.contains("\"background\""), "{json}");
    assert_eq!(Work::from_json(&json).unwrap(), work);
    let colour = Work::from_json(r#"{"cells": [{"select": {"kind": "list"}, "cells": [{"prop": 90, "value": {"rgba": "ff7a18ff"}}]}]}"#).unwrap();
    assert_eq!(
        colour.cells[0].cells[0],
        Cell::new(ids::BACKGROUND, rgba(0xff7a18ff))
    );
}

#[test]
fn work_with_ids_outside_the_reserved_range_is_refused() {
    let mut work = mounts();
    work.mounts[0].nodes[1].id = 7;
    assert!(Engine::new(work).is_err());
    let mut work = mounts();
    work.mounts[0].root = 12;
    assert!(Work::from_json(&work.to_json()).is_err());
    assert!(Work::from_json(r#"{"mount": []}"#).is_err());
}

/// The page's background and the rule's colour as a theme maps them.
fn recolours() -> Work {
    Work {
        recolors: vec![
            Recolor::new(0x31_3338, 0x0b0d_12ff),
            Recolor::new(0x94_9ba4, 0xff00_0080),
        ],
        ..Work::default()
    }
}

#[test]
fn a_recolour_replaces_the_guests_colour_wherever_it_is_written() {
    let (mut e, mut host) = engine(recolours());
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x0b0d_12ff))
    );
    // Half the alpha, from `to`'s.
    assert_eq!(
        host.props().get(RULE, ids::COLOR).and_then(Value::as_color),
        Some(0x80ff_0000)
    );
    // A colour no recolour names is left alone.
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(ids::BACKGROUND, rgba(0x1234_56ff))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND),
        Some(&rgba(0x1234_56ff))
    );
}

#[test]
fn a_recolour_leaves_the_cell_a_transition_paints_over() {
    use rekindle_wire::motion::ids::WORKLET;
    use rekindle_wire::motion::worklet::{self, Worklet};
    let (mut e, mut host) = engine(recolours());
    send(&mut e, &mut host, &first());
    // Two channels: the scale, and a colour.
    let transition = |colour: u32| {
        let channel = |id: u32, colour: u32| [id, colour, 7, 7, 7, 7];
        let worklet = Worklet {
            id: worklet::ids::TRANSITION_STYLE,
            args: [&[2][..], &channel(3, 0), &channel(colour, 1)].concat(),
        };
        (WORKLET, worklet.to_value())
    };
    let mut update = |props| {
        let mut t = Turn::new();
        t.push(NodeOp::Update { node: PAGE, props });
        send(&mut e, &mut host, &t);
        host.props().get(PAGE, ids::BACKGROUND).cloned()
    };
    // The background is the guest's own again, as the transition paints it.
    assert_eq!(update(vec![transition(8)]), Some(rgba(0x3133_38ff)));
    // One that moves the border leaves it to the recolour.
    assert_eq!(update(vec![transition(10)]), Some(rgba(0x0b0d_12ff)));
    let other = Worklet {
        id: worklet::ids::SAMPLED,
        args: vec![1, 8, 1, 7, 7, 7, 7],
    };
    let other = (WORKLET, other.to_value());
    assert_eq!(update(vec![other]), Some(rgba(0x0b0d_12ff)));
}

#[test]
fn a_recolour_with_a_role_reaches_only_its_cells() {
    // The light theme's surface is white, and so is the label on its brand
    // button: the surface token recolours the fill, the text token the text.
    let work = Work {
        recolors: vec![
            Recolor {
                role: ColorRole::Fill,
                ..Recolor::new(0xff_ffff, 0x0b0d_12ff)
            },
            Recolor {
                role: ColorRole::Content,
                ..Recolor::new(0x31_3338, 0xd6dc_e8ff)
            },
        ],
        ..Work::default()
    };
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &themed(0xffff_ffff, 0xffff_ffff));
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x0b0d_12ff))
    );
    assert_eq!(host.props().get(RULE, ids::COLOR), Some(&rgba(0xffff_ffff)));
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: RULE,
        props: vec![(ids::COLOR, rgba(0x3133_38ff))],
    });
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(ids::BACKGROUND, rgba(0x3133_38ff))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(host.props().get(RULE, ids::COLOR), Some(&rgba(0xd6dc_e8ff)));
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND),
        Some(&rgba(0x3133_38ff))
    );
}

#[test]
fn a_recolour_for_the_cells_role_applies_over_one_for_every_cell() {
    let work = Work {
        recolors: vec![
            Recolor {
                role: ColorRole::Fill,
                ..Recolor::new(0x31_3338, 0x0b0d_12ff)
            },
            Recolor::new(0x31_3338, 0xff00_00ff),
        ],
        ..Work::default()
    };
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &themed(0x3133_38ff, 0x3133_38ff));
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x0b0d_12ff))
    );
    assert_eq!(host.props().get(RULE, ids::COLOR), Some(&rgba(0xff00_00ff)));
}

#[test]
fn a_recolour_reaches_gradient_stops_and_text_spans_by_role() {
    let work = Work {
        recolors: vec![
            Recolor {
                role: ColorRole::Fill,
                ..Recolor::new(0xfb_fbfb, 0x0b0d_12ff)
            },
            Recolor {
                role: ColorRole::Content,
                ..Recolor::new(0x28_282d, 0xd6dc_e8ff)
            },
        ],
        ..Work::default()
    };
    let (mut e, mut host) = engine(work);
    let span = |c: u32| {
        Value::Object(vec![
            (PropId(499), Value::Str("type".into())),
            (ids::COLOR, Value::color(c)),
        ])
    };
    let mut t = first();
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(
            ids::BACKGROUND_GRADIENT,
            Value::Array(vec![Value::color(0x00fb_fbfb), Value::color(0xfffb_fbfb)]),
        )],
    });
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(
            ids::BACKGROUND_GRADIENT,
            Value::U32Array(vec![0x00fb_fbfb, 0x8028_282d]),
        )],
    });
    t.push(NodeOp::Update {
        node: RULE,
        props: vec![(
            rekindle_wire::turn::SPANS,
            Value::Array(vec![span(0xff28_282d), span(0xfffb_fbfb)]),
        )],
    });
    send(&mut e, &mut host, &t);
    // The fade keeps its transparent end, in the theme's colour.
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND_GRADIENT),
        Some(&Value::Array(vec![
            Value::color(0x000b_0d12),
            Value::color(0xff0b_0d12)
        ]))
    );
    // A text colour in a fill's gradient is left alone.
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND_GRADIENT),
        Some(&Value::U32Array(vec![0x000b_0d12, 0x8028_282d]))
    );
    // A span's colour is text: the surface colour in a span is kept.
    assert_eq!(
        host.props().get(RULE, rekindle_wire::turn::SPANS),
        Some(&Value::Array(vec![span(0xffd6_dce8), span(0xfffb_fbfb)]))
    );
}

#[test]
fn every_colour_cell_has_a_role() {
    for p in COLOR_PROPS {
        assert!(ColorRole::of(*p).is_some(), "{p:?}");
    }
    assert_eq!(ColorRole::of(PropId(322)), None);
    let json = r#"{"recolors": [{"from": "ffffff", "to": "0b0d12ff", "role": "fill"}, {"from": "313338", "to": "ff0000ff"}]}"#;
    let work = Work::from_json(json).unwrap();
    assert_eq!(work.recolors[0].role, ColorRole::Fill);
    assert_eq!(work.recolors[1].role, ColorRole::Any);
    assert!(!work.to_json().contains("\"any\""));
}

/// Every grey `background` magenta.
fn magenta_surfaces() -> Work {
    Work {
        prop_recolors: vec![PropRecolor {
            props: vec![ids::BACKGROUND],
            select: None,
            max_chroma: Some(24),
            opaque: false,
            to: 0xff00_ffff,
        }],
        ..Work::default()
    }
}

/// [`first`] in a theme: the page's fill and the rule's text colour.
fn themed(page: u32, text: u32) -> Turn {
    let mut t = first();
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(ids::BACKGROUND, rgba(page))],
    });
    t.push(NodeOp::Update {
        node: RULE,
        props: vec![(ids::COLOR, rgba(text))],
    });
    t
}

#[test]
fn a_prop_recolour_paints_the_cell_in_a_light_and_a_dark_theme() {
    // The dark theme's surface is the light theme's text.
    for (page, text) in [(0xffff_ffff, 0x3133_38ff), (0x3133_38ff, 0xffff_ffff)] {
        let (mut e, mut host) = engine(magenta_surfaces());
        send(&mut e, &mut host, &themed(page, text));
        assert_eq!(
            host.props().get(PAGE, ids::BACKGROUND),
            Some(&rgba(0xff00_ffff))
        );
        assert_eq!(host.props().get(RULE, ids::COLOR), Some(&rgba(text)));
    }
}

#[test]
fn a_prop_recolour_keeps_coloured_and_transparent_fills() {
    let (mut e, mut host) = engine(magenta_surfaces());
    let mut t = first();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(ids::BACKGROUND, rgba(0x5865_f2ff))],
    });
    t.push(NodeOp::Update {
        node: 30,
        props: vec![(ids::BACKGROUND, Value::color(0))],
    });
    t.push(NodeOp::Update {
        node: 31,
        props: vec![(ids::BACKGROUND, Value::color(0x8020_2024))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND),
        Some(&rgba(0x5865_f2ff))
    );
    assert_eq!(
        host.props().get(30, ids::BACKGROUND),
        Some(&Value::color(0))
    );
    // A half-transparent grey stays half transparent.
    assert_eq!(
        host.props().get(31, ids::BACKGROUND),
        Some(&Value::color(0x80ff_00ff))
    );

    let mut work = magenta_surfaces();
    work.prop_recolors[0].opaque = true;
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(31, ids::BACKGROUND),
        Some(&Value::color(0x8020_2024))
    );
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0xff00_ffff))
    );
}

#[test]
fn a_prop_recolour_follows_the_guests_writes_and_its_selector() {
    let mut work = magenta_surfaces();
    work.recolors = recolours().recolors;
    work.prop_recolors[0].select = Some(feed().parent_of());
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    // Over the recolour of the same colour.
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0xff00_ffff))
    );
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(ids::BACKGROUND, rgba(0xf2f3_f5ff))],
    });
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(ids::BACKGROUND, rgba(0xf2f3_f5ff))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0xff00_ffff))
    );
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND),
        Some(&rgba(0xf2f3_f5ff))
    );
}

#[test]
fn a_prop_recolour_paints_a_gradients_stops_and_keeps_a_fade() {
    let mut work = magenta_surfaces();
    work.prop_recolors[0].props.push(ids::BACKGROUND_GRADIENT);
    work.prop_recolors[0].opaque = true;
    let (mut e, mut host) = engine(work);
    let fade = Value::Array(vec![Value::color(0xff12_1214), Value::color(0x0012_1214)]);
    let object = |stops: Vec<Value>| {
        Value::Object(vec![
            (PropId(70), Value::F64(180.0)),
            (PropId(577), Value::Array(stops)),
        ])
    };
    let mut t = first();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(ids::BACKGROUND_GRADIENT, fade)],
    });
    t.push(NodeOp::Update {
        node: 30,
        props: vec![(
            ids::BACKGROUND_GRADIENT,
            object(vec![Value::color(0x001a_1a1e), Value::color(0xff1a_1a1e)]),
        )],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND_GRADIENT),
        Some(&Value::Array(vec![
            Value::color(0xffff_00ff),
            Value::color(0x0012_1214)
        ]))
    );
    assert_eq!(
        host.props().get(30, ids::BACKGROUND_GRADIENT),
        Some(&object(vec![
            Value::color(0x001a_1a1e),
            Value::color(0xffff_00ff)
        ]))
    );
}

#[test]
fn a_prop_recolour_reads_back_from_its_json_and_names_colour_cells() {
    let json = r#"{"prop_recolors": [{"props": ["background", 21], "max_chroma": 24, "opaque": true, "to": "ff00ffff"}]}"#;
    let work = Work::from_json(json).unwrap();
    assert_eq!(
        work.prop_recolors[0].props,
        vec![ids::BACKGROUND, ids::ACTIVE_BACKGROUND]
    );
    assert!(work.prop_recolors[0].opaque);
    assert_eq!(Work::from_json(&work.to_json()).unwrap(), work);
    assert!(
        Work::from_json(r#"{"prop_recolors": [{"props": ["text"], "to": "ff00ffff"}]}"#).is_err()
    );
    assert!(
        Work::from_json(
            r#"{"prop_recolors": [{"props": ["backgroundGradient"], "to": "ff00ffff"}]}"#
        )
        .is_ok()
    );
}

#[test]
fn a_recolour_keeps_the_guests_alpha() {
    let (mut e, mut host) = engine(recolours());
    let mut t = first();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(ids::BORDER_COLOR, Value::color(0x4031_3338))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(HEAD, ids::BORDER_COLOR),
        Some(&Value::I32(0x400b_0d12))
    );
}

#[test]
fn new_work_sets_back_what_the_old_work_wrote() {
    let (mut e, mut host) = engine(recolours());
    send(&mut e, &mut host, &first());
    let mut only_rule = recolours();
    only_rule.recolors.remove(0);
    e.set_work(only_rule).unwrap();
    // The next turn, whatever it holds, carries the page's own colour.
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(TAG, str("head"))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x3133_38ff))
    );
    assert_ne!(host.props().get(RULE, ids::COLOR), Some(&rgba(0x949b_a4ff)));
}

/// A quiet turn: the guest writes the head's tag again.
fn quiet() -> Turn {
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![(TAG, str("head"))],
    });
    t
}

#[test]
fn a_rules_cell_keeps_its_value_over_a_recolour_of_the_same_cell() {
    let mut work = recolours();
    work.rows = vec![RowRule {
        select: feed().parent_of(),
        action: RowAction::Cells(vec![Cell::new(ids::BACKGROUND, rgba(MARK_BG))]),
    }];
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(MARK_BG))
    );
    // The rule's value stays, and isn't written again.
    let (applied, _) = send(&mut e, &mut host, &quiet());
    assert!(!mentions(&applied, PAGE));
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(MARK_BG))
    );
    // Without the rule the recolour applies again.
    e.set_work(recolours()).unwrap();
    send(&mut e, &mut host, &quiet());
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x0b0d_12ff))
    );
}

#[test]
fn a_drop_added_to_running_work_takes_the_subtree_out_and_removing_it_brings_it_back() {
    let (mut e, mut host) = engine(Work::default());
    send(&mut e, &mut host, &first());
    e.set_work(Work {
        rows: vec![RowRule {
            select: feed(),
            action: RowAction::Drop,
        }],
        ..Work::default()
    })
    .unwrap();
    send(&mut e, &mut host, &quiet());
    for n in [FEED, HEAD, RULE, 30, 31] {
        assert!(host.node(n).is_none(), "{n} is still in the host's tree");
    }
    assert!(host.node(PAGE).unwrap().children.is_empty());
    e.set_work(Work::default()).unwrap();
    send(&mut e, &mut host, &quiet());
    assert_eq!(host.node(PAGE).unwrap().children, vec![FEED]);
    assert_eq!(host.node(FEED).unwrap().children, vec![HEAD, RULE, 30, 31]);
    assert_eq!(host.props().get(RULE, ids::COLOR), Some(&rgba(0x949b_a4ff)));
}

/// A plugin's button: a `div` with a `text`, under the feed.
fn plugin_button(root: NodeId, label: &str) -> Mount {
    Mount {
        under: feed(),
        after: None,
        before: None,
        root,
        nodes: vec![
            MountNode {
                id: root,
                kind: ElementKind::VIEW,
                cells: vec![Cell::new(a11y::LABEL, str(label))],
                children: vec![root + 1],
                on_press: Some(Handler::Plugin {
                    plugin: "dev.example.p".into(),
                    surface: "chat-bar.button".into(),
                    element: label.into(),
                }),
            },
            MountNode {
                id: root + 1,
                kind: ElementKind::TEXT,
                cells: vec![Cell::new(TEXT, str(label))],
                children: vec![],
                on_press: None,
            },
        ],
    }
}

const PLUGIN: NodeId = RESERVED + 0x100;

fn with_mounts(mounts: Vec<Mount>) -> Work {
    Work {
        mounts,
        ..Work::default()
    }
}

#[test]
fn a_press_for_a_plugin_is_consumed_and_kept_once() {
    let (mut e, mut host) = engine(with_mounts(vec![plugin_button(PLUGIN, "open")]));
    send(&mut e, &mut host, &first());
    assert_eq!(
        e.event(&Event::press(PLUGIN).to_bytes()),
        Ok(Verdict::Consume(None))
    );
    // A press on the button's text has no handler of its own.
    assert_eq!(
        e.event(&Event::press(PLUGIN + 1).to_bytes()),
        Ok(Verdict::Consume(None))
    );
    assert_eq!(
        e.take_presses(),
        vec![PluginPress {
            plugin: "dev.example.p".into(),
            surface: "chat-bar.button".into(),
            element: "open".into(),
        }]
    );
    assert!(e.take_presses().is_empty());
    // Nothing reaches the guest's tree or changes the host's.
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert!(applied.ops.is_empty(), "{:?}", applied.ops);
}

#[test]
fn a_mount_added_to_running_work_is_created_in_the_next_turn() {
    let (mut e, mut host) = engine(Work::default());
    send(&mut e, &mut host, &first());
    e.set_work(with_mounts(vec![plugin_button(PLUGIN, "open")]))
        .unwrap();
    send(&mut e, &mut host, &Turn::new());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, PLUGIN]
    );
    assert_eq!(host.props().get(PLUGIN + 1, TEXT), Some(&str("open")));
}

#[test]
fn a_mount_left_out_of_new_work_is_taken_out_of_the_host() {
    let a = plugin_button(PLUGIN, "a");
    let b = plugin_button(PLUGIN + 0x10, "b");
    let (mut e, mut host) = engine(with_mounts(vec![a.clone(), b]));
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, PLUGIN, PLUGIN + 0x10]
    );
    e.set_work(with_mounts(vec![a])).unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, PLUGIN]
    );
    assert!(applied.ops.contains(&NodeOp::Delete {
        nodes: vec![PLUGIN + 0x10, PLUGIN + 0x11]
    }));
    for n in [PLUGIN + 0x10, PLUGIN + 0x11] {
        assert!(host.node(n).is_none());
    }
    // The kept one stays as it was, and a quiet turn after passes.
    assert!(
        !applied
            .ops
            .iter()
            .any(|op| matches!(op, NodeOp::Create { .. }))
    );
    assert_eq!(e.filter(&Turn::new().to_bytes()).unwrap(), None);
    // Empty work takes the last one out too.
    e.set_work(Work::default()).unwrap();
    send(&mut e, &mut host, &Turn::new());
    assert_eq!(host.node(FEED).unwrap().children, vec![HEAD, RULE, 30, 31]);
    assert!(host.node(PLUGIN).is_none());
}

#[test]
fn a_mount_taken_out_while_the_guest_relists_its_node_stays_out() {
    let (mut e, mut host) = engine(with_mounts(vec![plugin_button(PLUGIN, "open")]));
    send(&mut e, &mut host, &first());
    e.set_work(Work::default()).unwrap();
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 32,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    t.push(NodeOp::Update {
        node: 32,
        props: vec![(TAG, str("post"))],
    });
    t.push(NodeOp::Children {
        node: FEED,
        children: vec![HEAD, RULE, 30, 31, 32],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, 32]
    );
    assert!(host.node(PLUGIN).is_none() && host.node(PLUGIN + 1).is_none());
}

#[test]
fn a_kept_mount_changes_only_its_cells() {
    let (mut e, mut host) = engine(with_mounts(vec![plugin_button(PLUGIN, "open")]));
    send(&mut e, &mut host, &first());
    let mut changed = plugin_button(PLUGIN, "open");
    changed.nodes[1].cells = vec![Cell::new(TEXT, str("opened"))];
    changed.nodes[0].cells.clear();
    e.set_work(with_mounts(vec![changed])).unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert!(
        !applied
            .ops
            .iter()
            .any(|op| matches!(op, NodeOp::Create { .. } | NodeOp::Delete { .. })),
        "{:?}",
        applied.ops
    );
    assert_eq!(host.props().get(PLUGIN + 1, TEXT), Some(&str("opened")));
    // A cell is cleared by writing it null, as the guest clears its own.
    assert_eq!(host.props().get(PLUGIN, a11y::LABEL), None);
}

#[test]
fn a_mount_whose_shape_changes_keeps_the_nodes_it_keeps() {
    let (mut e, mut host) = engine(with_mounts(vec![plugin_button(PLUGIN, "open")]));
    send(&mut e, &mut host, &first());
    let mut bare = plugin_button(PLUGIN, "open");
    bare.nodes[0].children.clear();
    bare.nodes.truncate(1);
    e.set_work(with_mounts(vec![bare])).unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    // The root stays, and its list loses the text before the text goes.
    assert!(!creates(&applied, PLUGIN), "{:?}", applied.ops);
    let at = |want: &dyn Fn(&NodeOp) -> bool| applied.ops.iter().position(want).unwrap();
    assert!(
        at(
            &|op| matches!(op, NodeOp::Children { node, children } if *node == PLUGIN && children.is_empty())
        ) < at(&|op| matches!(op, NodeOp::Delete { nodes } if nodes == &[PLUGIN + 1]))
    );
    assert!(host.node(PLUGIN + 1).is_none());
    assert!(host.node(PLUGIN).unwrap().children.is_empty());
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, PLUGIN]
    );
    assert_eq!(e.filter(&Turn::new().to_bytes()).unwrap(), None);
    // Back to two nodes: the text is made again under the same root.
    e.set_work(with_mounts(vec![plugin_button(PLUGIN, "open")]))
        .unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert!(creates(&applied, PLUGIN + 1) && !creates(&applied, PLUGIN));
    assert_eq!(host.node(PLUGIN).unwrap().children, vec![PLUGIN + 1]);
    assert_eq!(host.props().get(PLUGIN + 1, TEXT), Some(&str("open")));
}

/// A column holding a field and `n` labels after it, with ids from
/// `PLUGIN`: the field is `PLUGIN + 1`.
fn search_column(n: u32, kind_of_first: &ElementKind) -> Mount {
    let mut nodes = vec![
        MountNode {
            id: PLUGIN,
            kind: ElementKind::VIEW,
            cells: vec![],
            children: (1..=n + 1).map(|i| PLUGIN + i).collect(),
            on_press: None,
        },
        MountNode {
            id: PLUGIN + 1,
            kind: ElementKind::INPUT,
            cells: vec![Cell::new(VALUE, str(""))],
            children: vec![],
            on_press: Some(Handler::Plugin {
                plugin: "dev.example.p".into(),
                surface: "ui-tree".into(),
                element: "search".into(),
            }),
        },
    ];
    for i in 0..n {
        nodes.push(MountNode {
            id: PLUGIN + 2 + i,
            kind: if i == 0 {
                kind_of_first.clone()
            } else {
                ElementKind::TEXT
            },
            cells: vec![Cell::new(TEXT, str(&format!("face {i}")))],
            children: vec![],
            on_press: None,
        });
    }
    Mount {
        under: feed(),
        after: None,
        before: None,
        root: PLUGIN,
        nodes,
    }
}

#[test]
fn a_field_keeps_its_node_while_the_rest_of_its_mount_changes() {
    let (mut e, mut host) = engine(with_mounts(vec![search_column(3, &ElementKind::TEXT)]));
    send(&mut e, &mut host, &first());
    assert_eq!(
        e.event(&change_text(PLUGIN + 1, "ha", 2)).unwrap(),
        Verdict::Consume(None)
    );
    // Fewer results, and the first is a view now.
    e.set_work(with_mounts(vec![search_column(2, &ElementKind::VIEW)]))
        .unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert!(!creates(&applied, PLUGIN + 1), "{:?}", applied.ops);
    assert!(
        !applied
            .ops
            .iter()
            .any(|op| matches!(op, NodeOp::Delete { nodes } if nodes.contains(&(PLUGIN + 1))))
    );
    assert!(creates(&applied, PLUGIN + 2));
    assert!(host.node(PLUGIN + 4).is_none());
    assert_eq!(host.node(PLUGIN + 2).unwrap().kind, ElementKind::VIEW);
    assert_eq!(
        host.node(PLUGIN).unwrap().children,
        vec![PLUGIN + 1, PLUGIN + 2, PLUGIN + 3]
    );
    // Every node's list names only nodes the host has.
    for n in host.nodes() {
        for c in &n.children {
            assert!(host.node(*c).is_some(), "{} lists {c}", n.id);
        }
    }
    assert_eq!(e.filter(&Turn::new().to_bytes()).unwrap(), None);
}

#[test]
fn a_mounted_field_reports_its_submit_with_its_text() {
    let (mut e, mut host) = engine(with_mounts(vec![search_column(1, &ElementKind::TEXT)]));
    send(&mut e, &mut host, &first());
    let submit = |node| {
        Event {
            node,
            name: rekindle_wire::event::names::SUBMIT,
            value: Value::Null,
        }
        .to_bytes()
    };
    assert_eq!(
        e.event(&submit(PLUGIN + 1)).unwrap(),
        Verdict::Consume(None)
    );
    e.event(&change_text(PLUGIN + 1, "shrug", 5)).unwrap();
    e.event(&submit(PLUGIN + 1)).unwrap();
    let texts: Vec<(String, bool)> = e
        .take_texts()
        .into_iter()
        .map(|t| (t.text, t.submit))
        .collect();
    assert_eq!(
        texts,
        [
            (String::new(), true),
            ("shrug".into(), false),
            ("shrug".into(), true)
        ]
    );
    // A plugin's write of the field's text stands over what was typed.
    let mut cleared = search_column(1, &ElementKind::TEXT);
    cleared.nodes[1].cells = vec![Cell::new(VALUE, str("x"))];
    e.set_work(with_mounts(vec![cleared])).unwrap();
    e.event(&submit(PLUGIN + 1)).unwrap();
    assert_eq!(e.take_texts()[0].text, "x");
}

#[test]
fn a_hardware_enters_second_submit_is_dropped() {
    let (mut e, mut host) = engine(with_mounts(vec![search_column(1, &ElementKind::TEXT)]));
    send(&mut e, &mut host, &first());
    let submit = Event {
        node: PLUGIN + 1,
        name: rekindle_wire::event::names::SUBMIT,
        value: Value::Null,
    }
    .to_bytes();
    e.event(&change_text(PLUGIN + 1, "shrug", 5)).unwrap();
    e.event(&submit).unwrap();
    // The key's release, after the plugin emptied the field.
    let mut cleared = search_column(1, &ElementKind::TEXT);
    cleared.nodes[1].cells = vec![Cell::new(VALUE, str(""))];
    e.set_work(with_mounts(vec![cleared])).unwrap();
    assert_eq!(e.event(&submit).unwrap(), Verdict::Consume(None));
    let submits: Vec<String> = e
        .take_texts()
        .into_iter()
        .filter(|t| t.submit)
        .map(|t| t.text)
        .collect();
    assert_eq!(submits, ["shrug"]);
}

#[test]
fn a_sheets_dismiss_is_its_press_and_a_sliders_change_its_text() {
    let mut m = search_column(1, &ElementKind::TEXT);
    m.nodes[0].kind = ElementKind::SHEET;
    m.nodes[0].on_press = Some(Handler::Plugin {
        plugin: "dev.example.p".into(),
        surface: "ui-tree".into(),
        element: "close".into(),
    });
    m.nodes[2].kind = ElementKind::SLIDER;
    m.nodes[2].on_press = Some(Handler::Plugin {
        plugin: "dev.example.p".into(),
        surface: "ui-tree".into(),
        element: "volume".into(),
    });
    let (mut e, mut host) = engine(with_mounts(vec![m]));
    send(&mut e, &mut host, &first());
    let on = |n| host.props().get(n, rekindle_wire::turn::ON).cloned();
    assert_eq!(on(PLUGIN), Some(Value::Array(vec![str("dismiss")])));
    assert_eq!(on(PLUGIN + 2), Some(Value::Array(vec![str("change")])));
    let dismiss = Event {
        node: PLUGIN,
        name: rekindle_wire::event::names::DISMISS,
        value: Value::Null,
    };
    assert_eq!(
        e.event(&dismiss.to_bytes()).unwrap(),
        Verdict::Consume(None)
    );
    assert_eq!(e.take_presses()[0].element, "close");
    let change = Event {
        node: PLUGIN + 2,
        name: rekindle_wire::event::names::CHANGE,
        value: Value::F64(0.25),
    };
    e.event(&change.to_bytes()).unwrap();
    assert_eq!(e.take_texts()[0].text, "0.25");
}

#[test]
fn the_keyboards_height_is_the_last_insets_events() {
    let (mut e, _) = engine(Work::default());
    let insets = |keyboard| {
        rekindle_wire::event::UiEvent::Insets(rekindle_wire::event::Insets {
            top: 24.0,
            bottom: 16.0,
            left: 0.0,
            right: 0.0,
            keyboard,
        })
        .to_bytes()
    };
    assert_eq!(e.event(&insets(300.0)).unwrap(), Verdict::Pass);
    assert_eq!((e.keyboard(), e.top_inset()), (300.0, 24.0));
    e.event(&insets(0.0)).unwrap();
    assert!(e.keyboard() <= 0.0, "the keyboard is down");
}

#[test]
fn a_focus_goes_out_in_the_next_turn() {
    let (mut e, mut host) = engine(with_mounts(vec![search_column(1, &ElementKind::TEXT)]));
    send(&mut e, &mut host, &first());
    e.focus(PLUGIN + 1);
    let applied = Turn::from_bytes(&e.flush().expect("a flush")).unwrap();
    assert!(applied.ops.contains(&NodeOp::Focus {
        node: Some(PLUGIN + 1)
    }));
    host.apply(&applied);
    assert_eq!(e.flush(), None);
}

#[test]
fn recolours_read_back_from_their_json() {
    let work = recolours();
    let json = work.to_json();
    assert!(
        json.contains("\"313338\"") && json.contains("\"0b0d12ff\""),
        "{json}"
    );
    assert_eq!(Work::from_json(&json).unwrap(), work);
    assert!(Work::from_json(r#"{"recolors": [{"from": "31333", "to": "0b0d12ff"}]}"#).is_err());
}

#[test]
fn a_guests_child_edits_are_read_as_its_list() {
    let (mut e, mut host) = engine(mounts());
    let (applied, _) = send(&mut e, &mut host, &first());
    let button = applied.ops.iter().find_map(|op| match op {
        NodeOp::Create { node, props, .. } if *node == BUTTON => Some(props),
        _ => None,
    });
    assert_eq!(
        button.and_then(|p| p.last()),
        Some(&(rekindle_wire::turn::ON, Value::Array(vec![str("press")]))),
        "a node with a handler listens for presses"
    );
    let old = [HEAD, RULE, 30, 31];
    let new = [HEAD, RULE, 30, 31, 32];
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 32,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    t.push(NodeOp::ChildEdits {
        node: FEED,
        edits: rekindle_wire::turn::child_edits(&old, &new).unwrap(),
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.node(FEED).unwrap().children,
        vec![HEAD, RULE, 30, 31, 32, BOX]
    );
    assert_eq!(e.guest().node(FEED).unwrap().children, new);
}

/// The `worklet` (733) cell of the Register button on the real guest's
/// welcome screen, led by its `PropId`: a `press_look` whose fill goes from
/// white to `0xffc2c2c7` when pressed.
const REGISTER_WORKLET: &str = concat!(
    "dd02073500000003cca19f3b0309000000030a000000030b000000030f0000700300000041030000803f030100000003",
    "0000803f0300009643030000d8410301000000030ad7233c030000004003000000000300000000030000000003000000",
    "00030000000003000000000301000000030800000004ffffffff0000000004c7c2c2ff000000000300000000030000c0",
    "7f030000c07f0302000000030000803f030000c84203000020410300000000030ad7233c030000004003000000000300",
    "00000003000000000300000000030000000003000000000300000000030000803f030000c84203000020410300000000",
    "030ad7233c0300000040030000000003000000000300000000030000000003000000000300000000",
);

#[test]
fn a_recolour_reaches_a_buttons_press_look() {
    use rekindle_wire::motion::ids::WORKLET;
    use rekindle_wire::motion::worklet::{PressLook, Worklet};
    let bytes: Vec<u8> = (0..REGISTER_WORKLET.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&REGISTER_WORKLET[i..i + 2], 16).unwrap())
        .collect();
    let cell = rekindle_wire::decode(&bytes[2..]).unwrap();
    let work = Work {
        recolors: vec![Recolor::new(0xff_ffff, 0x1e1f_22ff)],
        ..Work::default()
    };
    let (mut e, mut host) = engine(work);
    let mut t = first();
    t.push(NodeOp::Update {
        node: HEAD,
        props: vec![
            (ids::BACKGROUND, rgba(0xffff_ffff)),
            (WORKLET, cell.clone()),
        ],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(HEAD, ids::BACKGROUND),
        Some(&rgba(0x1e1f_22ff))
    );
    let look = |v: &Value| PressLook::from_worklet(&Worklet::from_value(v).unwrap()).unwrap();
    let written = host.props().get(HEAD, WORKLET).unwrap();
    // The rest colour follows the recolour, the pressed one isn't named.
    assert_eq!(look(written).looks[0].rest, 0xff1e_1f22);
    assert_eq!(look(written).looks[0].pressed, 0xffc2_c2c7);
    // Only that word of the guest's cell changed.
    let (a, b) = (
        Worklet::from_value(&cell).unwrap().to_words(),
        Worklet::from_value(written).unwrap().to_words(),
    );
    assert_eq!(a.len(), b.len());
    assert_eq!(
        (0..a.len()).filter(|&i| a[i] != b[i]).collect::<Vec<_>>(),
        [22]
    );
}

#[test]
fn a_flush_carries_new_work_with_no_turn_from_the_guest() {
    let (mut e, mut host) = engine(with_mounts(vec![plugin_button(PLUGIN, "open")]));
    send(&mut e, &mut host, &first());
    assert_eq!(e.flush(), None);
    let mut changed = plugin_button(PLUGIN, "open");
    changed.nodes[1].cells = vec![Cell::new(TEXT, str("opened"))];
    e.set_work(with_mounts(vec![changed])).unwrap();
    let flushed = Turn::from_bytes(&e.flush().unwrap()).unwrap();
    assert_eq!(
        flushed.ops,
        vec![NodeOp::Update {
            node: PLUGIN + 1,
            props: vec![(TEXT, str("opened"))]
        }]
    );
    host.apply(&flushed);
    assert_eq!(host.props().get(PLUGIN + 1, TEXT), Some(&str("opened")));
    // The guest's next turn doesn't write it again.
    assert_eq!(e.flush(), None);
    let (applied, _) = send(&mut e, &mut host, &quiet());
    assert!(!mentions(&applied, PLUGIN + 1));
}

#[test]
fn a_recolour_reaches_a_mounts_cells() {
    let mut work = with_mounts(vec![plugin_button(PLUGIN, "open")]);
    work.mounts[0].nodes[0]
        .cells
        .push(Cell::new(ids::BACKGROUND, rgba(0x3133_3880)));
    let themed = Work {
        recolors: recolours().recolors,
        ..work.clone()
    };
    let (mut e, mut host) = engine(themed);
    send(&mut e, &mut host, &first());
    // The mount's alpha, times `to`'s.
    assert_eq!(
        host.props().get(PLUGIN, ids::BACKGROUND),
        Some(&rgba(0x0b0d_1280))
    );
    // Without the theme the mount's own colour comes back.
    e.set_work(work).unwrap();
    host.apply(&Turn::from_bytes(&e.flush().unwrap()).unwrap());
    assert_eq!(
        host.props().get(PLUGIN, ids::BACKGROUND),
        Some(&rgba(0x3133_3880))
    );
}

#[test]
fn a_recolour_leaves_a_mounts_fixed_cell() {
    let mut work = with_mounts(vec![plugin_button(PLUGIN, "open")]);
    let mut cell = Cell::new(ids::BACKGROUND, rgba(0x3133_38ff));
    cell.fixed = true;
    let json = serde_json::to_string(&cell).unwrap();
    assert_eq!(serde_json::from_str::<Cell>(&json).unwrap(), cell);
    work.mounts[0].nodes[0].cells.push(cell);
    work.recolors = recolours().recolors;
    let (mut e, mut host) = engine(work);
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.props().get(PLUGIN, ids::BACKGROUND),
        Some(&rgba(0x3133_38ff))
    );
}

/// A switch on [`plugin_button`]'s "open": its text says the state, a label
/// is written only while off, and a recolour applies only while on.
fn open_switch() -> Switches {
    Switches::from_json(
        r#"{"switches": [{
            "element": "open",
            "on": true,
            "when_on": {
                "cells": [{"node": 4026532097, "cells": [{"prop": "text", "value": {"str": "on"}}]}],
                "recolors": [{"from": "313338", "to": "0b0d12ff"}]
            },
            "when_off": {
                "cells": [{"node": 4026532097, "cells": [
                    {"prop": "text", "value": {"str": "off"}},
                    {"prop": "accessibilityLabel", "value": {"str": "switched off"}}
                ]}]
            }
        }]}"#,
    )
    .unwrap()
}

#[test]
fn a_switch_writes_its_states_cells_and_recolours() {
    assert_eq!(PLUGIN + 1, 4_026_532_097);
    let base = with_mounts(vec![plugin_button(PLUGIN, "open")]);
    let switches = open_switch();
    let on = switches.apply(&base, &BTreeMap::new());
    assert_eq!(
        on.mounts[0].nodes[1].cells,
        vec![Cell::new(TEXT, str("on"))]
    );
    assert_eq!(on.recolors.len(), 1);
    let off = switches.apply(&base, &BTreeMap::from([("open".to_string(), false)]));
    assert_eq!(
        off.mounts[0].nodes[1].cells,
        vec![
            Cell::new(TEXT, str("off")),
            Cell::new(a11y::LABEL, str("switched off"))
        ]
    );
    assert!(off.recolors.is_empty());

    // Flipped while running, the mount keeps its nodes and only its cells
    // change, the label cleared.
    let (mut e, mut host) = engine(off);
    send(&mut e, &mut host, &first());
    e.set_work(on).unwrap();
    let flushed = Turn::from_bytes(&e.flush().unwrap()).unwrap();
    assert!(
        !flushed
            .ops
            .iter()
            .any(|op| matches!(op, NodeOp::Create { .. } | NodeOp::Delete { .. }))
    );
    host.apply(&flushed);
    assert_eq!(host.props().get(PLUGIN + 1, TEXT), Some(&str("on")));
    assert_eq!(host.props().get(PLUGIN + 1, a11y::LABEL), None);
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x0b0d_12ff))
    );
}

/// The system back, as the host raises it: UI event op 2.
fn back_event() -> Vec<u8> {
    let mut b = rekindle_wire::event::UI.to_le_bytes().to_vec();
    b.extend([
        rekindle_wire::event::VERSION,
        rekindle_wire::event::ops::BACK,
    ]);
    b
}

#[test]
fn the_system_back_reaches_a_back_handler_instead_of_the_guest() {
    let (mut e, mut host) = engine(with_mounts(vec![plugin_button(PLUGIN, "open")]));
    send(&mut e, &mut host, &first());
    // Without a handler, the guest receives it.
    assert_eq!(e.event(&back_event()), Ok(Verdict::Pass));
    let back = Handler::Plugin {
        plugin: "rekindle".into(),
        surface: "page".into(),
        element: "back".into(),
    };
    e.set_work(Work {
        back: Some(back),
        ..with_mounts(vec![plugin_button(PLUGIN, "open")])
    })
    .unwrap();
    assert_eq!(e.event(&back_event()), Ok(Verdict::Consume(None)));
    // In a batch, only the back is taken out.
    let pressed = Event::press(80).to_bytes();
    let sent = batch(&[&back_event(), &pressed]);
    let Ok(Verdict::Batch(out)) = e.event(&sent) else {
        panic!("the batch wasn't rewritten");
    };
    let out = frame::Frame::from_bytes(&out).unwrap();
    assert_eq!(out.batch().unwrap(), vec![pressed.as_slice()]);
    let want = PluginPress {
        plugin: "rekindle".into(),
        surface: "page".into(),
        element: "back".into(),
    };
    assert_eq!(e.take_presses(), vec![want.clone(), want]);
    // A count handler can't be the back's.
    let counting = Work {
        back: Some(Handler::Count {
            node: PLUGIN,
            prop: TEXT,
            one: "1".into(),
            many: "{n}".into(),
        }),
        ..with_mounts(vec![plugin_button(PLUGIN, "open")])
    };
    assert!(counting.check().is_err());
}

/// A page with a search field and a composer, and the window's root on it.
fn fields() -> Turn {
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: PAGE,
        kind: ElementKind::VIEW,
        props: vec![],
    });
    for (node, id) in [(40, "search"), (41, "composer")] {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::INPUT,
            props: vec![(a11y::ID, str(id)), (VALUE, str(""))],
        });
    }
    t.push(NodeOp::Children {
        node: PAGE,
        children: vec![40, 41],
    });
    t.push(NodeOp::Root { node: PAGE });
    t
}

fn change_text(node: NodeId, text: &str, count: i64) -> Vec<u8> {
    let id = |n: &str| PropId::from_name(n).unwrap();
    Event {
        node,
        name: CHANGE_TEXT,
        value: Value::Object(vec![
            (id("text"), str(text)),
            (id("eventCount"), Value::int(count)),
        ]),
    }
    .to_bytes()
}

fn force_value(turn: &Turn, id: NodeId) -> Option<rekindle_wire::text::ForceValue> {
    turn.ops.iter().find_map(|op| match op {
        NodeOp::Update { node, props } if *node == id => props
            .iter()
            .find(|(p, _)| *p == FORCE_VALUE)
            .and_then(|(_, v)| rekindle_wire::text::ForceValue::from_value(v)),
        _ => None,
    })
}

#[test]
fn inserted_text_goes_after_what_the_user_typed_in_the_field_they_used() {
    let (mut e, mut host) = engine(Work::default());
    send(&mut e, &mut host, &fields());
    assert_eq!(e.insert_text("x"), None, "two fields and none used");
    assert_eq!(
        e.event(&change_text(41, "hi ", 3)).unwrap(),
        Verdict::Pass,
        "the platform's edit reaches the guest"
    );
    let ins = e.insert_text("(^_^)").unwrap();
    assert_eq!(
        (ins.node, ins.found, ins.force.text.as_str()),
        (41, Found::Used, "hi (^_^)")
    );
    let flushed = Turn::from_bytes(&e.flush().unwrap()).unwrap();
    let force = force_value(&flushed, 41).unwrap();
    assert_eq!(force.text, "hi (^_^)");
    assert_eq!((force.start, force.end), (8, 8));
    assert_eq!(
        force.event_count,
        Some(3),
        "the platform's count: no rebase"
    );
    assert_eq!(e.flush(), None, "written once");

    // The guest writes the field back, then deletes it.
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: 41,
        props: vec![(VALUE, str(""))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(e.fields()[&41].text, "");
    let mut t = Turn::new();
    t.push(NodeOp::Children {
        node: PAGE,
        children: vec![40],
    });
    t.push(NodeOp::Delete { nodes: vec![41] });
    send(&mut e, &mut host, &t);
    let ins = e.insert_text("!").unwrap();
    assert_eq!((ins.node, ins.found), (40, Found::Only));
}

#[test]
fn a_composer_selector_finds_the_field_when_none_was_used() {
    let (mut e, mut host) = engine(Work::default());
    send(&mut e, &mut host, &fields());
    e.set_composer(Composer {
        field: Some(Selector::cell(a11y::ID, "composer")),
        ..Composer::default()
    });
    let ins = e.insert_text("hey").unwrap();
    assert_eq!(
        (ins.node, ins.found, ins.force.text.as_str()),
        (41, Found::Selector, "hey")
    );
    // The guest's own next turn carries it.
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert_eq!(force_value(&applied, 41).unwrap().text, "hey");
}

fn selection(node: NodeId, start: i64, end: i64) -> Vec<u8> {
    let id = |n: &str| PropId::from_name(n).unwrap();
    Event {
        node,
        name: SELECTION_CHANGE,
        value: Value::Object(vec![
            (id("start"), Value::int(start)),
            (id("end"), Value::int(end)),
        ]),
    }
    .to_bytes()
}

#[test]
fn inserted_text_replaces_the_selection_in_utf16_units() {
    let (mut e, mut host) = engine(Work::default());
    send(&mut e, &mut host, &fields());
    e.event(&change_text(41, "a😀b", 2)).unwrap();
    // The caret after the emoji: 3 UTF-16 units in.
    e.event(&selection(41, 3, 3)).unwrap();
    let ins = e.insert_text("(^_^)").unwrap();
    assert_eq!(ins.force.text, "a😀(^_^)b");
    assert_eq!((ins.force.start, ins.force.end), (8, 8));
    // "😀(" selected, backwards.
    e.event(&selection(41, 4, 1)).unwrap();
    let ins = e.insert_text("x").unwrap();
    assert_eq!(ins.force.text, "ax^_^)b");
    assert_eq!((ins.force.start, ins.force.end), (2, 2));
}

#[test]
fn a_slash_command_the_host_runs_is_kept_and_its_reply_replaces_the_text() {
    let (mut e, mut host) = engine(Work::default());
    let mut t = fields();
    t.push(NodeOp::Create {
        node: 42,
        kind: ElementKind::VIEW,
        props: vec![(a11y::ID, str("send"))],
    });
    t.push(NodeOp::Children {
        node: PAGE,
        children: vec![40, 41, 42],
    });
    send(&mut e, &mut host, &t);
    e.set_composer(Composer {
        field: Some(Selector::cell(a11y::ID, "composer")),
        send: Some(Selector::cell(a11y::ID, "send")),
        commands: ["kaomoji".to_string()].into(),
    });
    let press = Event::press(42).to_bytes();
    // Plain text and the guest's own commands go to the guest.
    e.event(&change_text(41, "hello", 1)).unwrap();
    assert_eq!(e.event(&press).unwrap(), Verdict::Pass);
    e.event(&change_text(41, "/giphy cat", 2)).unwrap();
    assert_eq!(e.event(&press).unwrap(), Verdict::Pass);
    e.event(&change_text(41, " /kaomoji happy ", 3)).unwrap();
    assert_eq!(e.event(&press).unwrap(), Verdict::Consume(None));
    let submit = Event {
        node: 41,
        name: rekindle_wire::event::names::SUBMIT,
        value: Value::Null,
    };
    assert_eq!(e.event(&submit.to_bytes()).unwrap(), Verdict::Consume(None));
    let typed = e.take_typed();
    assert_eq!(typed.len(), 2);
    assert_eq!(
        e.last_event(rekindle_wire::event::names::SUBMIT),
        Some(&submit),
        "a consumed event is still the last of its name"
    );
    assert_eq!(
        typed[0],
        Typed {
            field: 41,
            text: "/kaomoji happy".into()
        }
    );
    let force = e.set_text(41, "(^_^)");
    assert_eq!(
        (force.text.as_str(), force.start, force.event_count),
        ("(^_^)", 5, Some(3))
    );
    let flushed = Turn::from_bytes(&e.flush().unwrap()).unwrap();
    assert_eq!(force_value(&flushed, 41).unwrap().text, "(^_^)");
}

#[test]
fn a_prefix_selector_finds_every_node_whose_cell_starts_with_it() {
    let width = PropId::from_name("width").unwrap();
    let (mut e, mut host) = engine(Work {
        rows: vec![RowRule {
            select: Selector::Prefix {
                prop: a11y::ID,
                prefix: "avatar:".into(),
            },
            action: RowAction::Cells(vec![Cell::new(width, Value::F64(24.0))]),
        }],
        ..Work::default()
    });
    let mut t = Turn::new();
    for (node, id) in [(50, "avatar:1"), (51, "avatar:2"), (52, "author:1")] {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props: vec![(a11y::ID, str(id))],
        });
    }
    let (applied, _) = send(&mut e, &mut host, &t);
    let widths: Vec<NodeId> = [50, 51, 52]
        .into_iter()
        .filter(|n| host.props().get(*n, width) == Some(&Value::F64(24.0)))
        .collect();
    assert_eq!(widths, [50, 51], "{applied:?}");
}

/// A settings sheet and a list of DM rows, as an iOS guest names them.
fn picker_tree() -> Turn {
    let mut t = Turn::new();
    let node = |t: &mut Turn, node: NodeId, kind: ElementKind, cells: Vec<(PropId, Value)>| {
        t.push(NodeOp::Create {
            node,
            kind,
            props: vec![],
        });
        if !cells.is_empty() {
            t.push(NodeOp::Update { node, props: cells });
        }
    };
    let id = |s: &str| (a11y::ID, str(s));
    let text = |s: &str| (TEXT, str(s));
    node(&mut t, 1, ElementKind::VIEW, vec![id("settings-phone")]);
    node(&mut t, 2, ElementKind::SCROLL, vec![]);
    node(
        &mut t,
        3,
        ElementKind::VIEW,
        vec![id("settings.row.account"), (a11y::ROLE, str("button"))],
    );
    node(&mut t, 4, ElementKind::TEXT, vec![text("Account")]);
    node(
        &mut t,
        7,
        ElementKind::VIEW,
        vec![(a11y::LABEL, str("Mute"))],
    );
    node(&mut t, 8, ElementKind::TEXT, vec![text("Mute")]);
    node(&mut t, 9, ElementKind::VIEW, vec![]);
    node(&mut t, 10, ElementKind::TEXT, vec![text("Help")]);
    node(&mut t, 20, ElementKind::LIST, vec![id("dms")]);
    node(
        &mut t,
        21,
        ElementKind::VIEW,
        vec![id("dm_row_1531461354488201407")],
    );
    node(&mut t, 22, ElementKind::TEXT, vec![text("alice")]);
    node(
        &mut t,
        23,
        ElementKind::VIEW,
        vec![id("dm_row_1531461354488201999")],
    );
    node(&mut t, 24, ElementKind::TEXT, vec![text("bob")]);
    node(&mut t, 25, ElementKind::VIEW, vec![]);
    node(&mut t, 26, ElementKind::IMAGE, vec![id("dm-avatar")]);
    node(&mut t, 27, ElementKind::VIEW, vec![]);
    node(&mut t, 28, ElementKind::TEXT, vec![text("Help")]);
    node(&mut t, 30, ElementKind::VIEW, vec![]);
    for (n, children) in [
        (30, vec![1, 20]),
        (1, vec![2]),
        (2, vec![3, 7, 9]),
        (3, vec![4]),
        (7, vec![8]),
        (9, vec![10]),
        (20, vec![21, 23, 25, 27]),
        (21, vec![22]),
        (23, vec![24]),
        (25, vec![26]),
        (27, vec![28]),
    ] {
        t.push(NodeOp::Children { node: n, children });
    }
    t.push(NodeOp::Root { node: 30 });
    t
}

fn picker() -> Tree {
    let mut tree = Tree::new();
    tree.apply(&picker_tree());
    tree
}

#[test]
fn a_pick_prefers_the_nodes_own_id() {
    let p = pick::pick(&picker(), 3).unwrap();
    assert_eq!(
        p.best.selector,
        Selector::cell(a11y::ID, "settings.row.account")
    );
    assert_eq!(p.best.basis, Basis::Id);
    assert_eq!((p.best.score, p.best.matches), (100, 1));
    assert_eq!(p.name, "settings-row-account");
    assert!(p.fallbacks.iter().all(|c| c.score < 100));
    assert!(
        p.fallbacks.iter().any(|c| c.basis == Basis::TextUnder),
        "{:#?}",
        p.fallbacks
    );
}

#[test]
fn an_entity_id_is_offered_whole_and_as_a_prefix() {
    let p = pick::pick(&picker(), 21).unwrap();
    assert_eq!(p.best.basis, Basis::IdEntity);
    assert!(p.best.unique());
    assert_eq!(p.name, "dm-row");
    let prefix = p
        .fallbacks
        .iter()
        .find(|c| c.basis == Basis::IdPrefix)
        .unwrap();
    assert_eq!(
        prefix.selector,
        Selector::Prefix {
            prop: a11y::ID,
            prefix: "dm_row_".into()
        }
    );
    assert_eq!(prefix.matches, 2, "both rows");
}

#[test]
fn a_node_without_an_id_is_found_under_the_nearest_one() {
    let tree = picker();
    let p = pick::pick(&tree, 7).unwrap();
    assert_eq!(p.best.basis, Basis::LabelUnder);
    assert!(p.best.unique());
    assert_eq!(p.name, "settings-phone-mute-view");
    let sheet = serde_json::json!({ "cell": { "prop": "accessibilityId", "value": { "str": "settings-phone" } } });
    assert_eq!(
        serde_json::to_value(&p.best.selector).unwrap(),
        serde_json::json!({ "all": [{ "kind": "view" }, { "label": "Mute" }, { "within": sheet }] })
    );
    // The chain through the scroll matches the same one node, and costs
    // more than `within` at depth 2, so it isn't offered.
    assert!(p.fallbacks.iter().all(|c| c.basis != Basis::LabelUnder));

    // "Help" is under the list too, and every view above either row holds
    // it, so the text alone matches four nodes.
    let p = pick::pick(&tree, 9).unwrap();
    assert_eq!(p.best.basis, Basis::TextUnder);
    assert!(p.best.unique());
    let text = p.fallbacks.iter().find(|c| c.basis == Basis::Text).unwrap();
    assert_eq!(text.matches, 4);
}

#[test]
fn a_childs_id_finds_its_parent() {
    let p = pick::pick(&picker(), 25).unwrap();
    assert_eq!(p.best.basis, Basis::ChildId);
    assert!(p.best.unique());
    assert_eq!(p.name, "dm-avatar-view");
}

#[test]
fn every_candidate_matches_the_picked_node() {
    let tree = picker();
    let view = select::View::new(&tree);
    for n in tree.nodes().map(|n| n.id) {
        let Some(p) = pick::pick(&tree, n) else {
            continue;
        };
        for c in std::iter::once(&p.best).chain(&p.fallbacks) {
            assert!(view.matches(n, &c.selector), "#{n}: {c:?}");
            assert_eq!(view.select(&c.selector).len(), c.matches);
        }
    }
    assert!(pick::pick(&tree, 999).is_none());
}

#[test]
fn a_pick_consumes_the_next_press_only() {
    let (mut e, mut host) = engine(Work::default());
    send(&mut e, &mut host, &picker_tree());
    assert!(e.take_pick().is_none());
    e.pick();
    assert!(e.picking());
    assert_eq!(
        e.event(&Event::press(3).to_bytes()),
        Ok(Verdict::Consume(None))
    );
    assert!(!e.picking());
    let p = e.take_pick().unwrap();
    assert_eq!(p.node, 3);
    assert_eq!(
        p.best.selector,
        Selector::cell(a11y::ID, "settings.row.account")
    );
    assert!(e.take_pick().is_none());
    assert_eq!(e.event(&Event::press(3).to_bytes()), Ok(Verdict::Pass));
    assert_eq!(e.pick_node(21).unwrap().name, "dm-row");

    e.pick();
    e.cancel_pick();
    assert_eq!(e.event(&Event::press(3).to_bytes()), Ok(Verdict::Pass));
}

#[test]
fn within_matches_an_ancestor_at_any_depth() {
    let tree = picker();
    let view = select::View::new(&tree);
    let sheet = Selector::cell(a11y::ID, "settings-phone").within();
    let help = Selector::All(vec![Selector::Kind(ElementKind::TEXT), sheet]);
    assert_eq!(view.select(&help), vec![4, 8, 10]);
    assert!(!view.matches(1, &Selector::cell(a11y::ID, "settings-phone").within()));
}

#[test]
fn has_matches_a_descendant_at_any_depth() {
    let tree = picker();
    let view = select::View::new(&tree);
    let holds_sheet = Selector::Has(Box::new(Selector::cell(a11y::ID, "settings-phone")));
    let found = view.select(&holds_sheet);
    assert!(!found.is_empty());
    // A node holds its descendants, not itself.
    let sheet = view.select(&Selector::cell(a11y::ID, "settings-phone"));
    assert!(sheet.iter().all(|n| !found.contains(n)));
    let json = serde_json::to_string(&holds_sheet).unwrap();
    assert!(json.starts_with(r#"{"has":"#), "{json}");
}

/// A list of rows 17 to 19, with one of rekindle's own after the first. The
/// host counts it, and the guest doesn't.
#[test]
fn a_list_event_names_the_guests_row() {
    let prop = |n| PropId::from_name(n).unwrap();
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 1,
        kind: ElementKind::LIST,
        props: vec![(prop("first"), Value::I32(17))],
    });
    for node in [2, 3, 4] {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props: vec![(a11y::ID, str(&format!("row:{node}")))],
        });
    }
    t.push(NodeOp::Children {
        node: 1,
        children: vec![2, 3, 4],
    });
    t.push(NodeOp::Root { node: 1 });
    let own = RESERVED + 1;
    let mut e = Engine::new(Work {
        mounts: vec![Mount {
            under: Selector::Kind(ElementKind::LIST),
            after: Some(Selector::cell(a11y::ID, "row:2")),
            before: None,
            root: own,
            nodes: vec![MountNode {
                id: own,
                kind: ElementKind::VIEW,
                cells: vec![],
                children: vec![],
                on_press: None,
            }],
        }],
        ..Default::default()
    })
    .unwrap();
    e.filter(&t.to_bytes()).unwrap();
    assert_eq!(e.mirror().node(1).unwrap().children, [2, own, 3, 4]);
    let at = |index| Event {
        node: 1,
        name: prop("rowLongPress"),
        value: Value::Object(vec![
            (prop("index"), Value::I32(index)),
            (prop("epoch"), Value::I64(1)),
        ]),
    };
    let mut event = |index| e.event(&at(index).to_bytes()).unwrap();
    assert_eq!(event(17), Verdict::Pass);
    assert_eq!(event(18), Verdict::Consume(None), "rekindle's own row");
    assert_eq!(event(19), Verdict::Replace(at(18)));
    assert_eq!(event(20), Verdict::Replace(at(19)));
    assert_eq!(event(21), Verdict::Pass, "past the rows the host holds");
    assert_eq!(e.last_event(prop("rowLongPress")), Some(&at(21)));
}

#[test]
fn last_of_is_the_latest_of_the_names() {
    let mut e = Engine::new(Work::default()).unwrap();
    let long = PropId::from_name("longPress").unwrap();
    let row = PropId::from_name("rowLongPress").unwrap();
    for (node, name) in [(3, row), (4, long)] {
        let ev = rekindle_wire::event::Event {
            node,
            name,
            value: Value::Null,
        };
        let _ = e.event(&ev.to_bytes());
    }
    let (at, ev) = e.last_of(&[row, long]).unwrap();
    assert_eq!((ev.node, ev.name), (4, long));
    let (earlier, _) = e.last_of(&[row]).unwrap();
    assert!(earlier < at);
}

/// A channel list drawn twice, as Phoenix draws a server's: two copies of
/// `guild-search` with the same id and subtree. The second copy's nodes
/// have the lower ids, so tree order and id order differ.
fn twice_tree() -> Turn {
    let mut t = Turn::new();
    let mut node = |node: NodeId, kind, cells: Vec<(PropId, Value)>| {
        t.push(NodeOp::Create {
            node,
            kind,
            props: vec![],
        });
        if !cells.is_empty() {
            t.push(NodeOp::Update { node, props: cells });
        }
    };
    node(50, ElementKind::VIEW, vec![]);
    node(60, ElementKind::VIEW, vec![]);
    node(61, ElementKind::VIEW, vec![(a11y::ID, str("guild-search"))]);
    node(62, ElementKind::TEXT, vec![(TEXT, str("Search"))]);
    node(40, ElementKind::VIEW, vec![]);
    node(41, ElementKind::VIEW, vec![(a11y::ID, str("guild-search"))]);
    node(42, ElementKind::TEXT, vec![(TEXT, str("Search"))]);
    for (n, children) in [
        (50, vec![60, 40]),
        (60, vec![61]),
        (61, vec![62]),
        (40, vec![41]),
        (41, vec![42]),
    ] {
        t.push(NodeOp::Children { node: n, children });
    }
    t.push(NodeOp::Root { node: 50 });
    t
}

#[test]
fn nth_counts_matches_in_tree_order() {
    let mut tree = Tree::new();
    tree.apply(&twice_tree());
    let view = select::View::new(&tree);
    let search = Selector::cell(a11y::ID, "guild-search");
    assert_eq!(view.select(&search), vec![41, 61]);
    assert_eq!(view.select(&search.clone().nth(0)), vec![61], "drawn first");
    assert_eq!(view.select(&search.clone().nth(1)), vec![41]);
    assert!(view.select(&search.clone().nth(2)).is_empty());
    let text = Selector::All(vec![
        Selector::Kind(ElementKind::TEXT),
        search.clone().nth(1).within(),
    ]);
    assert_eq!(view.select(&text), vec![42]);
    let json = serde_json::to_value(search.nth(1)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "nth": { "of": { "cell": { "prop": "accessibilityId", "value": { "str": "guild-search" } } }, "n": 1 } })
    );
    assert_eq!(
        serde_json::from_value::<Selector>(json.clone()).unwrap(),
        Selector::cell(a11y::ID, "guild-search").nth(1)
    );
}

#[test]
fn a_pick_tells_copies_apart_by_their_place() {
    let mut tree = Tree::new();
    tree.apply(&twice_tree());
    let view = select::View::new(&tree);
    for (node, n) in [(61, 0), (41, 1)] {
        let p = pick::pick(&tree, node).unwrap();
        assert_eq!(p.best.basis, Basis::Nth);
        assert_eq!(
            p.best.selector,
            Selector::cell(a11y::ID, "guild-search").nth(n)
        );
        assert!(p.best.unique());
        assert_eq!(p.best.score, 90);
        assert_eq!(view.select(&p.best.selector), vec![node]);
        assert_eq!(p.name, "guild-search");
        let id = &p.fallbacks[0];
        assert_eq!((id.basis, id.matches), (Basis::Id, 2));
    }
}

#[test]
fn a_hidden_copy_is_one_rule() {
    let w = Work {
        rows: vec![RowRule {
            select: Selector::cell(a11y::ID, "guild-search").nth(1),
            action: RowAction::Drop,
        }],
        ..Work::default()
    };
    let (mut e, mut host) = engine(w);
    send(&mut e, &mut host, &twice_tree());
    assert!(host.node(61).is_some() && host.node(62).is_some());
    assert!(host.node(41).is_none() && host.node(42).is_none());
}

#[test]
fn a_flush_repaints_the_guests_cells_for_a_new_recolour() {
    let (mut e, mut host) = engine(recolours());
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x0b0d_12ff))
    );
    e.set_work(Work {
        recolors: vec![Recolor::new(0x31_3338, 0x2233_44ff)],
        ..Work::default()
    })
    .unwrap();
    let flushed = Turn::from_bytes(&e.flush().expect("a flush")).unwrap();
    host.apply(&flushed);
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x2233_44ff))
    );
    // The recolour the new work dropped goes back to the guest's colour.
    assert_eq!(
        host.props().get(RULE, ids::COLOR).and_then(Value::as_color),
        Some(0xff94_9ba4)
    );
    // Back to no recolour at all.
    e.set_work(Work::default()).unwrap();
    host.apply(&Turn::from_bytes(&e.flush().expect("a flush")).unwrap());
    assert_eq!(
        host.props().get(PAGE, ids::BACKGROUND),
        Some(&rgba(0x31_3338ff))
    );
}

#[test]
fn a_mounted_field_reports_its_text_to_the_host() {
    let field = Mount {
        under: feed(),
        after: None,
        before: None,
        root: PLUGIN,
        nodes: vec![MountNode {
            id: PLUGIN,
            kind: ElementKind::INPUT,
            cells: vec![Cell::new(VALUE, str("old"))],
            children: vec![],
            on_press: Some(Handler::Plugin {
                plugin: "dev.example.p".into(),
                surface: "page.panel".into(),
                element: "name".into(),
            }),
        }],
    };
    let (mut e, mut host) = engine(with_mounts(vec![field]));
    let (applied, _) = send(&mut e, &mut host, &first());
    // The field asks for its edits and its submit, not for presses.
    let on = applied.ops.iter().find_map(|op| match op {
        NodeOp::Create { node, props, .. } if *node == PLUGIN => {
            props.iter().find(|(p, _)| *p == ON).map(|(_, v)| v.clone())
        }
        _ => None,
    });
    assert_eq!(
        on,
        Some(Value::Array(vec![
            str("changeText"),
            str("submit"),
            str("focus"),
            str("blur")
        ]))
    );
    // Its focus is kept until its blur.
    let on_field = |name| {
        Event {
            node: PLUGIN,
            name,
            value: Value::Object(vec![]),
        }
        .to_bytes()
    };
    assert_eq!(e.own_focus(), None);
    e.event(&on_field(rekindle_wire::event::names::FOCUS))
        .unwrap();
    assert_eq!(e.own_focus(), Some(PLUGIN));
    e.event(&on_field(rekindle_wire::event::names::BLUR))
        .unwrap();
    assert_eq!(e.own_focus(), None);
    // An edit is the host's, and the guest never sees it.
    assert!(matches!(
        e.event(&change_text(PLUGIN, "new name", 3)).unwrap(),
        Verdict::Consume(None)
    ));
    let texts = e.take_texts();
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].text, "new name");
    assert_eq!(texts[0].press.element, "name");
    assert!(e.take_presses().is_empty());
    assert!(e.take_texts().is_empty());
}

#[test]
fn a_long_press_opens_a_hint_in_a_popover_and_its_dismiss_closes_it() {
    let mut m = search_column(1, &ElementKind::TEXT);
    m.nodes[0].on_press = Some(Handler::Plugin {
        plugin: "dev.example.p".into(),
        surface: "ui-tree".into(),
        element: "b".into(),
    });
    m.nodes[0]
        .cells
        .extend(crate::tooltip::hint(Some("Shows the faces".into())));
    let (mut e, mut host) = engine(with_mounts(vec![m]));
    send(&mut e, &mut host, &first());
    assert_eq!(
        host.props().get(PLUGIN, rekindle_wire::turn::ON).cloned(),
        Some(Value::Array(vec![str("press"), str("longPress")]))
    );
    let on = |name| Event {
        node: PLUGIN,
        name,
        value: Value::Null,
    };
    let long = on(rekindle_wire::event::names::LONG_PRESS);
    assert_eq!(e.event(&long.to_bytes()).unwrap(), Verdict::Consume(None));
    assert!(e.take_presses().is_empty());
    assert!(e.take_redraw());
    assert!(!e.take_redraw());
    host.apply(&Turn::from_bytes(&e.flush().unwrap()).unwrap());
    let pop = crate::tooltip::POPOVER;
    assert_eq!(host.node(pop).unwrap().kind, ElementKind::POPOVER);
    assert!(host.node(PLUGIN).unwrap().children.contains(&pop));
    let text = host.node(pop).unwrap().children[0];
    assert_eq!(
        host.props().get(text, TEXT).cloned(),
        Some(str("Shows the faces"))
    );
    // The work set again keeps the open tooltip.
    let w = e.work().clone();
    e.set_work(w).unwrap();
    assert!(e.flush().is_none_or(|b| {
        host.apply(&Turn::from_bytes(&b).unwrap());
        host.node(pop).is_some()
    }));
    let dismiss = Event {
        node: pop,
        name: rekindle_wire::event::names::DISMISS,
        value: Value::Null,
    };
    assert_eq!(
        e.event(&dismiss.to_bytes()).unwrap(),
        Verdict::Consume(None)
    );
    host.apply(&Turn::from_bytes(&e.flush().unwrap()).unwrap());
    assert!(host.node(pop).is_none());
    assert!(!host.node(PLUGIN).unwrap().children.contains(&pop));
}

#[test]
fn a_radius_scale_multiplies_the_guests_radii() {
    let radius = PropId::from_name("radius").unwrap();
    let corner = PropId::from_name("radiusTopLeft").unwrap();
    let (mut e, mut host) = engine(Work {
        radius_scale: Some(1.5),
        ..Work::default()
    });
    let mut t = first();
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(radius, Value::F64(8.0)), (corner, Value::F64(4.0))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(host.props().get(PAGE, radius), Some(&Value::F64(12.0)));
    assert_eq!(host.props().get(PAGE, corner), Some(&Value::F64(6.0)));
    assert_eq!(e.guest().props().get(PAGE, radius), Some(&Value::F64(8.0)));
}

/// A list of three rows, the second one selected, each with the guest's
/// pressed look, and a button with a `press_look` worklet.
fn rows_with_states() -> Turn {
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 1,
        kind: ElementKind::VIEW,
        props: vec![(a11y::ID, str("list"))],
    });
    for (node, selected) in [(2, false), (3, true), (4, false)] {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props: vec![
                (a11y::SELECTED, Value::Bool(selected)),
                (
                    PropId::from_name("activeBackground").unwrap(),
                    Value::color(0x12ff_ffff),
                ),
            ],
        });
    }
    // Register's worklet from the real guest: a fill look and a look value.
    let words = [
        0x3b9f_a1cc,
        9,
        10,
        11,
        0x7000_000f,
        8.0f32.to_bits(),
        1.0f32.to_bits(),
        1,
        1.0f32.to_bits(),
        300.0f32.to_bits(),
        27.0f32.to_bits(),
        1,
        0.01f32.to_bits(),
        2.0f32.to_bits(),
        0,
        0,
        0,
        0,
        0,
        0,
        1,
        8,
        0xffff_ffff,
        0xffc2_c2c7,
        0,
        f32::NAN.to_bits(),
        f32::NAN.to_bits(),
    ];
    let transition = [2u32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut cell: Vec<u32> = words.to_vec();
    cell.extend(transition);
    cell.extend([0u32; 13]);
    t.push(NodeOp::Create {
        node: 5,
        kind: ElementKind::VIEW,
        props: vec![
            (a11y::ROLE, str("button")),
            (rekindle_wire::motion::ids::WORKLET, Value::words(&cell)),
        ],
    });
    t.push(NodeOp::Children {
        node: 1,
        children: vec![2, 3, 4, 5],
    });
    t
}

#[test]
fn a_selected_style_follows_the_selection() {
    let list = Selector::Label("x".into());
    let list = Selector::Any(vec![list, Selector::cell(a11y::ID, "list")]);
    let style = style::Style {
        background: Some(style::Fill::Solid(0xff8a_6dff)),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            list,
            style::State::Selected,
            &style,
            style::Motion::default(),
        ),
        ..Work::default()
    });
    send(&mut e, &mut host, &rows_with_states());
    let fill = |host: &Tree, n: NodeId| host.props().get(n, ids::BACKGROUND).cloned();
    assert_eq!(fill(&host, 3), Some(Value::color(0xff8a_6dff)));
    assert_eq!(fill(&host, 2), None);
    // The selection moves to the first row: the third loses the fill.
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: 3,
        props: vec![(a11y::SELECTED, Value::Bool(false))],
    });
    t.push(NodeOp::Update {
        node: 2,
        props: vec![(a11y::SELECTED, Value::Bool(true))],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(fill(&host, 2), Some(Value::color(0xff8a_6dff)));
    assert!(matches!(fill(&host, 3), None | Some(Value::Null)));
}

#[test]
fn a_pressed_style_writes_the_active_cells_and_the_press_look() {
    use rekindle_wire::motion::worklet::{PressLook, Worklet};
    let list = Selector::cell(a11y::ID, "list");
    let style = style::Style {
        background: Some(style::Fill::Solid(0xff8a_6dff)),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            list,
            style::State::Pressed,
            &style,
            style::Motion {
                press: Some(Ease::Curve {
                    ms: 1500.0,
                    easing: 0,
                    bezier: [0.0; 4],
                }),
                release: None,
                ..style::Motion::default()
            },
        ),
        ..Work::default()
    });
    send(&mut e, &mut host, &rows_with_states());
    let active = PropId::from_name("activeBackground").unwrap();
    for n in [2, 3, 4, 5] {
        assert_eq!(
            host.props().get(n, active),
            Some(&Value::color(0xff8a_6dff)),
            "{n}"
        );
    }
    let w = host
        .props()
        .get(5, rekindle_wire::motion::ids::WORKLET)
        .and_then(Worklet::from_value)
        .and_then(|w| PressLook::from_worklet(&w))
        .unwrap();
    assert_eq!(
        (w.looks[0].rest, w.looks[0].pressed),
        (0xffff_ffff, 0xff8a_6dff)
    );
    // The theme's transition is the worklet's press, and its release eases
    // the same way.
    assert_eq!(
        (w.press_transition.kind, w.press_transition.ms),
        (2, 1500.0)
    );
    assert_eq!(w.release_transition.kind, 0);
}

fn eased_motion(eases: style::Eases) -> style::Motion {
    style::Motion {
        press: Some(Ease::Curve {
            ms: 300.0,
            easing: 3,
            bezier: [0.0; 4],
        }),
        release: Some(Ease::Spring {
            mass: 1.0,
            stiffness: 180.0,
            damping: 12.0,
        }),
        eases,
        rest: EasedRest::default(),
    }
}

fn motion_words(turn: &Turn) -> Vec<u32> {
    turn.ops
        .iter()
        .filter_map(|op| match op {
            NodeOp::Motion { words } => Some(words.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn press_look(host: &Tree, n: NodeId) -> Option<rekindle_wire::motion::worklet::PressLook> {
    use rekindle_wire::motion::worklet::{PressLook, Worklet};
    host.props()
        .get(n, rekindle_wire::motion::ids::WORKLET)
        .and_then(Worklet::from_value)
        .and_then(|w| PressLook::from_worklet(&w))
}

#[test]
fn a_selection_eases_on_a_worklet_of_rekindles_and_a_motion_op_moves_it() {
    let list = Selector::cell(a11y::ID, "list");
    let style = style::Style {
        background: Some(style::Fill::Solid(0x33ff_cc66)),
        radius: Some(6.0),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            list,
            style::State::Selected,
            &style,
            eased_motion(style::Eases {
                background: true,
                ..style::Eases::default()
            }),
        ),
        ..Work::default()
    });
    let (applied, _) = send(&mut e, &mut host, &rows_with_states());
    // Rows 2 to 4 carry the guest's mark: each eases, from its value pair.
    let looks: Vec<_> = [2, 3, 4].map(|n| press_look(&host, n).unwrap()).into();
    let first = EASED_VALUES;
    assert_eq!((looks[0].press, looks[0].look), (first, first + 1));
    assert_eq!(looks[1].press, first + 2);
    // From the colour made clear, as the rows have no fill of their own.
    assert_eq!(
        (looks[1].looks[0].rest, looks[1].looks[0].pressed),
        (0x00ff_cc66, 0x33ff_cc66)
    );
    assert_eq!(
        (looks[1].press_transition.kind, looks[1].press_transition.ms),
        (2, 300.0)
    );
    assert_eq!(looks[1].release_transition.kind, 1);
    // The fill at rest is the cell, and the radius changes at once.
    let fill = |host: &Tree, n: NodeId| host.props().get(n, ids::BACKGROUND).cloned();
    assert_eq!(fill(&host, 3), Some(Value::color(0x00ff_cc66)));
    let radius = PropId::from_name("radius").unwrap();
    assert_eq!(host.props().get(3, radius), Some(&Value::F64(6.0)));
    assert_eq!(host.props().get(2, radius), None);
    // Each row's values start at its state, the selected row's at 1.
    let one = 1.0f32.to_bits();
    let words = motion_words(&applied);
    assert!(
        words
            .windows(6)
            .any(|w| w == [1, first + 2, one, 1, first + 3, one]),
        "{words:?}"
    );
    // The selection moves: one op each, and the fills stay at rest.
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: 3,
        props: vec![(a11y::SELECTED, Value::Bool(false))],
    });
    t.push(NodeOp::Update {
        node: 2,
        props: vec![(a11y::SELECTED, Value::Bool(true))],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert_eq!(
        motion_words(&applied),
        [1, first, one, 1, first + 2, 0.0f32.to_bits()]
    );
    assert_eq!(fill(&host, 2), Some(Value::color(0x00ff_cc66)));
    // A row the guest deletes gives its values back.
    let mut t = Turn::new();
    t.push(NodeOp::Delete { nodes: vec![4] });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert_eq!(motion_words(&applied), [9, first + 4, 9, first + 5]);
}

#[test]
fn a_pressed_row_eases_on_its_pressed_input_and_a_button_keeps_its_own() {
    let list = Selector::cell(a11y::ID, "list");
    let style = style::Style {
        background: Some(style::Fill::Solid(0xff3a_2c70)),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            list,
            style::State::Pressed,
            &style,
            eased_motion(style::Eases {
                background: true,
                ..style::Eases::default()
            }),
        ),
        ..Work::default()
    });
    send(&mut e, &mut host, &rows_with_states());
    let active = PropId::from_name("activeBackground").unwrap();
    // The rows ease on worklets of rekindle's, bound to the pressed input.
    let row = press_look(&host, 2).unwrap();
    assert_eq!(
        (row.looks[0].rest, row.looks[0].pressed),
        (0x003a_2c70, 0xff3a_2c70)
    );
    let program = host
        .props()
        .get(2, rekindle_wire::motion::ids::VIEW_MOTION)
        .and_then(Value::as_words)
        .unwrap();
    assert_eq!(program, [21, row.press, 5, u32::MAX, 0]);
    // A row keeps the guest's own pressed fill; the button's is the theme's.
    assert_eq!(
        host.props().get(2, active),
        Some(&Value::color(0x12ff_ffff))
    );
    assert_eq!(
        host.props().get(5, active),
        Some(&Value::color(0xff3a_2c70))
    );
    let button = press_look(&host, 5).unwrap();
    assert_eq!(button.press, 9);
    assert_eq!(button.looks[0].pressed, 0xff3a_2c70);
}

/// The worklets a turn's Motion ops bind beside the `worklet` cells', and
/// the nodes they unbind.
fn bound_radii(turn: &Turn) -> (Vec<(NodeId, Vec<u32>)>, Vec<NodeId>) {
    use rekindle_wire::motion::op::{Field, Program, code};
    let (mut bound, mut unbound) = (Vec::new(), Vec::new());
    for op in Program::decode(&motion_words(turn)).ops {
        let node = op.word(0).unwrap();
        match (op.opcode, op.word(1)) {
            (code::BIND, Some(RADIUS_KIND)) => {
                assert_eq!(
                    op.word(2),
                    Some(rekindle_wire::motion::worklet::ids::SAMPLED)
                );
                let Some(Field::Words(args)) = op.fields.get(3) else {
                    panic!("{op:?}");
                };
                bound.push((node, args.clone()));
            }
            (code::UNBIND, Some(RADIUS_KIND)) => unbound.push(node),
            _ => {}
        }
    }
    (bound, unbound)
}

fn radius_args(value: u32, rest: f32, to: f32) -> Vec<u32> {
    let one = 1.0f32.to_bits();
    vec![value, 2, 0, one, 1, 9, 2, rest.to_bits(), to.to_bits()]
}

#[test]
fn a_selections_radius_eases_on_a_second_worklet() {
    let list = Selector::cell(a11y::ID, "list");
    let style = style::Style {
        radius: Some(6.0),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            list,
            style::State::Selected,
            &style,
            eased_motion(style::Eases {
                radius: true,
                ..style::Eases::default()
            }),
        ),
        ..Work::default()
    });
    let radius = PropId::from_name("radius").unwrap();
    let corner = PropId::from_name("radiusTopLeft").unwrap();
    let mut t = rows_with_states();
    t.push(NodeOp::Update {
        node: 2,
        props: vec![(radius, Value::F64(12.0))],
    });
    // Row 4's corners differ.
    t.push(NodeOp::Update {
        node: 4,
        props: vec![(corner, Value::F64(20.0))],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    let first = EASED_VALUES;
    // Rows 2 and 3 ease on the value their `press_look` moves, from the
    // row's own radius or square.
    assert!(press_look(&host, 2).unwrap().looks.is_empty());
    assert_eq!(
        bound_radii(&applied).0,
        [
            (2, radius_args(first + 1, 12.0, 6.0)),
            (3, radius_args(first + 3, 0.0, 6.0)),
        ]
    );
    // Their cells hold the radius at rest, the selected row's too.
    let get = |host: &Tree, n: NodeId, p: PropId| host.props().get(n, p).cloned();
    assert_eq!(get(&host, 3, radius), Some(Value::F64(0.0)));
    assert_eq!(get(&host, 2, corner), Some(Value::F64(12.0)));
    // Row 4 isn't selected and keeps its corners, and takes the radius at
    // once when it is.
    assert_eq!(get(&host, 4, corner), Some(Value::F64(20.0)));
    let mut t = Turn::new();
    for (node, on) in [(3, false), (4, true)] {
        t.push(NodeOp::Update {
            node,
            props: vec![(a11y::SELECTED, Value::Bool(on))],
        });
    }
    let (applied, _) = send(&mut e, &mut host, &t);
    assert_eq!(get(&host, 4, corner), Some(Value::F64(6.0)));
    assert_eq!(get(&host, 4, radius), Some(Value::F64(6.0)));
    // A bound worklet isn't bound again.
    assert_eq!(bound_radii(&applied), (vec![], vec![]));
    // A row created again has a new view, which is bound.
    let mut t = Turn::new();
    t.push(NodeOp::Delete { nodes: vec![2] });
    t.push(NodeOp::Create {
        node: 2,
        kind: ElementKind::VIEW,
        props: vec![(a11y::SELECTED, Value::Bool(false))],
    });
    t.push(NodeOp::Children {
        node: 1,
        children: vec![2, 3, 4, 5],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    let bound = bound_radii(&applied).0;
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].0, 2);
    assert_eq!(bound[0].1[7..], radius_args(0, 0.0, 6.0)[7..]);
    // With the rules gone, they are unbound.
    e.set_work(Work::default()).unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert_eq!(bound_radii(&applied), (vec![], vec![2, 3]));
}

#[test]
fn a_pressed_buttons_radius_eases_on_its_own_value() {
    let list = Selector::cell(a11y::ID, "list");
    let style = style::Style {
        radius: Some(16.0),
        border: Some((1.0, 0xffff_0000)),
        ..style::Style::default()
    };
    let eases = |radius| style::Eases {
        radius,
        ..style::Eases::default()
    };
    let rules = |radius| {
        style::state_rules(
            list.clone(),
            style::State::Pressed,
            &style,
            eased_motion(eases(radius)),
        )
    };
    let (mut e, mut host) = engine(Work {
        rows: rules(true),
        radius_scale: Some(2.0),
        ..Work::default()
    });
    let mut t = rows_with_states();
    t.push(NodeOp::Update {
        node: 5,
        props: vec![(PropId::from_name("radius").unwrap(), Value::F64(4.0))],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    let bound = bound_radii(&applied).0;
    // The rows, on their own values, and the button on its look's.
    assert_eq!(bound.len(), 4);
    assert_eq!(bound[3], (5, radius_args(11, 8.0, 16.0)));
    let button = press_look(&host, 5).unwrap();
    assert_eq!(
        (button.press_transition.kind, button.press_transition.ms),
        (2, 300.0)
    );
    // Its border is drawn at rest too, so no colour of the release stays.
    let border = button.looks.iter().find(|l| l.channel == 10).unwrap();
    assert_eq!((border.rest, border.only_pressed), (0x00ff_0000, 0));
    // A transition that names no radius leaves it to change at once.
    e.set_work(Work {
        rows: rules(false),
        ..Work::default()
    })
    .unwrap();
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert_eq!(bound_radii(&applied), (vec![], vec![2, 3, 4, 5]));
    assert_eq!(
        host.props()
            .get(2, PropId::from_name("activeRadius").unwrap()),
        Some(&Value::F64(16.0))
    );
}

#[test]
fn an_eased_text_colour_holds_its_cell_over_the_selected_rule() {
    // The text in a selected row: its colour eases, so the rule that
    // writes the selected colour at once leaves the text's cell to it.
    let row = Selector::Prefix {
        prop: a11y::ID,
        prefix: "row:".into(),
    };
    let name = Selector::All(vec![Selector::Kind(ElementKind::TEXT), row.within()]);
    let style = style::Style {
        color: Some(0xffff_cc66),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            name,
            style::State::Selected,
            &style,
            eased_motion(style::Eases {
                color: true,
                ..style::Eases::default()
            }),
        ),
        ..Work::default()
    });
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 1,
        kind: ElementKind::VIEW,
        props: vec![
            (a11y::ID, str("row:1")),
            (a11y::SELECTED, Value::Bool(true)),
        ],
    });
    t.push(NodeOp::Create {
        node: 2,
        kind: ElementKind::TEXT,
        props: vec![(ids::COLOR, Value::color(0xffdd_dddd))],
    });
    t.push(NodeOp::Children {
        node: 1,
        children: vec![2],
    });
    send(&mut e, &mut host, &t);
    let look = press_look(&host, 2).unwrap();
    assert_eq!(
        (look.looks[0].rest, look.looks[0].pressed),
        (0xffdd_dddd, 0xffff_cc66)
    );
    // The cell holds the look at rest, turn after turn.
    let rest = Some(Value::color(look.looks[0].rest));
    assert_eq!(host.props().get(2, ids::COLOR).cloned(), rest);
    let (applied, _) = send(&mut e, &mut host, &Turn::new());
    assert!(!mentions(&applied, 2));
    assert_eq!(host.props().get(2, ids::COLOR).cloned(), rest);
}

#[test]
fn a_selected_node_with_the_guests_worklet_keeps_it() {
    let list = Selector::cell(a11y::ID, "list");
    let style = style::Style {
        background: Some(style::Fill::Solid(0x33ff_cc66)),
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::state_rules(
            list,
            style::State::Selected,
            &style,
            eased_motion(style::Eases {
                background: true,
                ..style::Eases::default()
            }),
        ),
        ..Work::default()
    });
    let mut t = rows_with_states();
    let words = Value::words(&[0x3753_2b2c, 183, 184]);
    t.push(NodeOp::Update {
        node: 3,
        props: vec![(rekindle_wire::motion::ids::WORKLET, words.clone())],
    });
    send(&mut e, &mut host, &t);
    // The selected row has a worklet of the guest's: its fill changes at
    // once, and the other rows ease.
    assert_eq!(
        host.props().get(3, rekindle_wire::motion::ids::WORKLET),
        Some(&words)
    );
    assert_eq!(
        host.props().get(3, ids::BACKGROUND),
        Some(&Value::color(0x33ff_cc66))
    );
    assert!(press_look(&host, 2).is_some());
}

#[test]
fn a_map_rewrites_a_string_cell_by_its_value() {
    let uri = PropId::from_name("uri").unwrap();
    let (mut e, mut host) = engine(Work {
        rows: vec![RowRule {
            select: Selector::Prefix {
                prop: uri,
                prefix: "emoji://".into(),
            },
            action: RowAction::Map {
                prop: uri,
                to: [(
                    "emoji://1f525".to_string(),
                    "data:image/png;base64,AA".to_string(),
                )]
                .into_iter()
                .collect(),
            },
        }],
        ..Work::default()
    });
    let mut t = Turn::new();
    for (node, u) in [(50, "emoji://1f525"), (51, "emoji://2764-fe0f")] {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::IMAGE,
            props: vec![(uri, str(u))],
        });
    }
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(50, uri),
        Some(&str("data:image/png;base64,AA"))
    );
    assert_eq!(host.props().get(51, uri), Some(&str("emoji://2764-fe0f")));
}

#[test]
fn a_map_rewrites_the_images_in_a_texts_spans() {
    let uri = PropId::from_name("uri").unwrap();
    let image = PropId::from_name("image").unwrap();
    let text = PropId::from_name("text").unwrap();
    let (mut e, mut host) = engine(Work {
        rows: vec![RowRule {
            select: Selector::HasCell(SPANS),
            action: RowAction::Map {
                prop: uri,
                to: [("emoji://1f7e8".to_string(), "data:x".to_string())]
                    .into_iter()
                    .collect(),
            },
        }],
        ..Work::default()
    });
    let span = |u: &str| {
        Value::Object(vec![
            (text, str("\u{1f7e8}")),
            (
                image,
                Value::Object(vec![(uri, str(u)), (PropId(463), Value::F64(20.0))]),
            ),
        ])
    };
    let mut t = Turn::new();
    t.push(NodeOp::Create {
        node: 60,
        kind: ElementKind::TEXT,
        props: vec![(
            SPANS,
            Value::Array(vec![span("emoji://1f7e8"), span("emoji://1f7e6")]),
        )],
    });
    send(&mut e, &mut host, &t);
    assert_eq!(
        host.props().get(60, SPANS),
        Some(&Value::Array(vec![span("data:x"), span("emoji://1f7e6")]))
    );
}

#[test]
fn a_colour_a_worklet_paints_from_values_takes_the_recolour() {
    use rekindle_wire::motion::ids::WORKLET;
    use rekindle_wire::motion::worklet::{self, Worklet};
    let (mut e, mut host) = engine(recolours());
    send(&mut e, &mut host, &first());
    let worklet = Worklet {
        id: worklet::ids::TRANSITION_STYLE,
        args: vec![1, 8, 2, 50, 51, 52, 53],
    };
    let set = |c: u32| {
        let mut w = Vec::new();
        for (i, id) in (50..54).enumerate() {
            w.extend([8, id, ((c >> (24 - 8 * i) & 0xff) as f32).to_bits()]);
        }
        w
    };
    let mut t = Turn::new();
    t.push(NodeOp::Update {
        node: PAGE,
        props: vec![(WORKLET, worklet.to_value())],
    });
    t.push(NodeOp::Motion {
        words: set(0xff31_3338),
    });
    let (out, _) = send(&mut e, &mut host, &t);
    let words: Vec<u32> = out
        .ops
        .iter()
        .filter_map(|op| match op {
            NodeOp::Motion { words } => Some(words.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(words, set(0xff0b_0d12), "the guest's own op, recoloured");
    // A colour no recolour names is the guest's.
    let mut t = Turn::new();
    t.push(NodeOp::Motion {
        words: set(0xff12_3456),
    });
    let (out, _) = send(&mut e, &mut host, &t);
    assert!(
        out.ops
            .iter()
            .any(|op| matches!(op, NodeOp::Motion { words } if *words == set(0xff12_3456)))
    );
}

#[test]
fn a_hidden_rail_closes_the_margin_its_siblings_kept_for_it() {
    let p = |n: &str| PropId::from_name(n).unwrap();
    let hidden = style::Style {
        hidden: true,
        ..style::Style::default()
    };
    let (mut e, mut host) = engine(Work {
        rows: style::rules(tag("rail"), &hidden),
        ..Work::default()
    });
    let mut t = Turn::new();
    let cells: [(NodeId, Vec<(PropId, Value)>); 4] = [
        (1, vec![(a11y::ID, str("home-shell"))]),
        (
            2,
            vec![
                (TAG, str("rail")),
                (p("absolute"), Value::Bool(true)),
                (p("width"), Value::I32(72)),
            ],
        ),
        (
            3,
            vec![
                (p("absolute"), Value::Bool(true)),
                (p("margin"), Value::Quad([72.0, 0.0, 0.0, 0.0])),
            ],
        ),
        (4, vec![(p("margin"), Value::Quad([8.0; 4]))]),
    ];
    for (node, props) in cells {
        t.push(NodeOp::Create {
            node,
            kind: ElementKind::VIEW,
            props,
        });
    }
    t.push(NodeOp::Children {
        node: 1,
        children: vec![2, 3, 4],
    });
    let (applied, _) = send(&mut e, &mut host, &t);
    assert!(!mentions(&applied, 2));
    assert_eq!(
        host.props().get(3, p("margin")),
        Some(&Value::Quad([0.0; 4]))
    );
    assert_eq!(
        host.props().get(4, p("margin")),
        Some(&Value::Quad([8.0; 4]))
    );
}
