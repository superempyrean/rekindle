//! The menu on screen, from the event that opened it to the turn it goes
//! in.

use rekindle_wire::{ElementKind, NodeId, PropId, Tree};
use rekindle_wire_inject::{Engine, Selector};

/// The menu on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    /// Its place among `wire.json`'s menus, as its mount's root counts it.
    pub(crate) nth: u32,
    pub(crate) slot: String,
    /// The id after its target prefix.
    pub(crate) id: u64,
    /// The place among all events of the one that opened it, or of the last
    /// press before it closed.
    at: u64,
    /// Whether its rows' node has been in the guest's tree.
    seen: bool,
    /// The button its popover is under, if it is in one: the profile's
    /// More.
    button: Option<NodeId>,
    /// Whether it has closed, and its button may raise it again.
    closed: bool,
}

/// What a turn did to the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turned {
    Same,
    /// It has closed, and its button may raise it again.
    Closed,
    /// It is over.
    Gone,
}

impl Shown {
    pub(crate) fn new(nth: u32, slot: &str, id: u64, at: u64) -> Self {
        Self {
            nth,
            slot: slot.to_string(),
            id,
            at,
            seen: false,
            button: None,
            closed: false,
        }
    }

    /// Whether it is on screen, or about to be.
    pub(crate) fn up(&self) -> bool {
        !self.closed
    }

    /// After an event that opened no menu: whether it is a press on the
    /// button, which raises the closed menu again.
    pub(crate) fn raised_again(&mut self, e: &Engine) -> bool {
        if !self.closed {
            return false;
        }
        match pressed(e) {
            Some((at, node)) if at > self.at && self.button == Some(node) => {
                (self.seen, self.closed) = (false, false);
                true
            }
            _ => false,
        }
    }

    /// After a turn. `under` is the node its rows go under, which is in the
    /// guest's tree while the menu is open.
    pub(crate) fn after_turn(&mut self, e: &Engine, under: &Selector) -> Turned {
        let button = self.button.filter(|b| e.guest().node(*b).is_some());
        if self.closed {
            // The button went with what it was on.
            return match button {
                Some(_) => Turned::Same,
                None => Turned::Gone,
            };
        }
        if let Some(rows) = e.find(under) {
            if !self.seen {
                self.button = popovers_parent(e.guest(), rows);
            }
            self.seen = true;
            return Turned::Same;
        }
        if !self.seen {
            return Turned::Same;
        }
        if button.is_none() {
            return Turned::Gone;
        }
        self.at = pressed(e).map_or(self.at, |(at, _)| at);
        self.closed = true;
        Turned::Closed
    }
}

/// The latest press: its place among all events and its node.
fn pressed(e: &Engine) -> Option<(u64, NodeId)> {
    let names: Vec<PropId> = ["pressIn", "press", "accessibilityAction"]
        .into_iter()
        .filter_map(PropId::from_name)
        .collect();
    e.last_of(&names).map(|(at, ev)| (at, ev.node))
}

/// The parent of the popover `node` is in.
fn popovers_parent(tree: &Tree, mut node: NodeId) -> Option<NodeId> {
    let parent = |n| tree.nodes().find(|p| p.children.contains(&n)).map(|p| p.id);
    loop {
        let popover = tree.node(node)?.kind == ElementKind::POPOVER;
        node = parent(node)?;
        if popover {
            return Some(node);
        }
    }
}

#[cfg(test)]
mod tests {
    use rekindle_wire::event::Event;
    use rekindle_wire::{NodeOp, Turn, Value};
    use rekindle_wire_inject::Work;

    use super::*;

    /// A name and a profile's button, under node 1. The menu is a popover,
    /// node 4, that holds the rows' node.
    const NAME: NodeId = 2;
    const MORE: NodeId = 3;

    fn engine() -> Engine {
        let mut e = Engine::new(Work::default()).unwrap();
        let mut ops: Vec<NodeOp> = [1, NAME, MORE]
            .into_iter()
            .map(|node| NodeOp::Create {
                node,
                kind: ElementKind::VIEW,
                props: vec![],
            })
            .collect();
        ops.push(children(1, vec![NAME, MORE]));
        ops.push(NodeOp::Root { node: 1 });
        turn(&mut e, ops);
        e
    }

    fn turn(e: &mut Engine, ops: Vec<NodeOp>) {
        e.filter(&Turn { ops }.to_bytes()).unwrap();
    }

    fn children(node: NodeId, children: Vec<NodeId>) -> NodeOp {
        NodeOp::Children { node, children }
    }

    /// The event's place among all events.
    fn event(e: &mut Engine, node: NodeId, name: &str) -> u64 {
        let name = PropId::from_name(name).unwrap();
        let value = Value::Null;
        e.event(&Event { node, name, value }.to_bytes()).unwrap();
        e.last_of(&[name]).unwrap().0
    }

    const ROWS: Selector = Selector::Kind(ElementKind::SCROLL);

    fn open(e: &mut Engine, s: &mut Shown, kind: ElementKind) -> Turned {
        let create = |node, kind| NodeOp::Create {
            node,
            kind,
            props: vec![],
        };
        let ops = vec![
            create(4, kind),
            create(5, ElementKind::SCROLL),
            children(4, vec![5]),
            children(MORE, vec![4]),
        ];
        turn(e, ops);
        s.after_turn(e, &ROWS)
    }

    fn dismiss(e: &mut Engine, s: &mut Shown) -> Turned {
        let delete = NodeOp::Delete { nodes: vec![4, 5] };
        turn(e, vec![children(MORE, vec![]), delete]);
        s.after_turn(e, &ROWS)
    }

    #[test]
    fn a_popovers_menu_its_button_raises_again_is_shown_again() {
        let mut e = engine();
        let mut s = Shown::new(0, "user", 7, event(&mut e, NAME, "longPress"));
        for _ in 0..2 {
            // The guest opens the popover on the way down.
            event(&mut e, MORE, "pressIn");
            s.raised_again(&e);
            assert_eq!(open(&mut e, &mut s, ElementKind::POPOVER), Turned::Same);
            event(&mut e, MORE, "press");
            assert!(s.up() && !s.raised_again(&e));
            assert_eq!(dismiss(&mut e, &mut s), Turned::Closed);
            assert!(!s.up() && !s.raised_again(&e), "no press since");
            event(&mut e, NAME, "pressIn");
            assert!(!s.raised_again(&e), "a press elsewhere");
        }
        // The profile goes, and its button with it.
        let delete = NodeOp::Delete { nodes: vec![MORE] };
        turn(&mut e, vec![children(1, vec![NAME]), delete]);
        assert_eq!(s.after_turn(&e, &ROWS), Turned::Gone);
    }

    #[test]
    fn a_sheets_menu_goes_when_it_closes() {
        let mut e = engine();
        let mut s = Shown::new(0, "message", 7, event(&mut e, NAME, "longPress"));
        assert_eq!(open(&mut e, &mut s, ElementKind::SHEET), Turned::Same);
        assert_eq!(dismiss(&mut e, &mut s), Turned::Gone);
    }
}
