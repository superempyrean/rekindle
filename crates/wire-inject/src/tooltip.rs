//! Tooltips on rekindle's own nodes. A phone has no hover, so a mounted node
//! whose cells hold an `accessibilityHint` listens for `longPress` as well,
//! and a long press opens the hint in the guest's own `popover` kind, as a
//! child of the node, above it. The popover's `dismiss` (a tap outside it)
//! closes it.

use rekindle_wire::a11y::ids as a11y;
use rekindle_wire::turn::ON;
use rekindle_wire::{ElementKind, NodeId, PropId, Value};

use crate::work::{Cell, MountNode, Work};

/// The open tooltip's popover and its text, at the top of the reserved
/// range, where no mount builder puts ids.
pub const POPOVER: NodeId = 0xFFFF_FF00;
const TEXT: NodeId = POPOVER + 1;

/// The tooltip's fill and text colours, `0xRRGGBBAA`.
const FILL: u32 = 0x1112_14ff;
const INK: u32 = 0xf2f3_f5ff;

/// The cell that gives a mounted node `text` as its tooltip. `None` for no
/// text or an empty one.
pub fn hint(text: Option<String>) -> Option<Cell> {
    text.filter(|t| !t.is_empty())
        .map(|t| Cell::new(a11y::HINT, Value::Str(t)))
}

/// The hint on mounted node `n`, if it has one.
pub(crate) fn hint_of(n: &MountNode) -> Option<&str> {
    n.cells.iter().find_map(|c| match (&c.prop, &c.value) {
        (p, Value::Str(s)) if *p == a11y::HINT => Some(s.as_str()),
        _ => None,
    })
}

/// `work` with the tooltip of node `open` in it, and without any other.
/// Returns whether the node was found with a hint.
pub(crate) fn attach(work: &mut Work, open: Option<NodeId>) -> bool {
    for m in &mut work.mounts {
        m.nodes.retain(|n| n.id != POPOVER && n.id != TEXT);
        for n in &mut m.nodes {
            n.children.retain(|c| *c != POPOVER);
        }
    }
    let Some(open) = open else {
        return false;
    };
    let prop = |name| PropId::from_name(name).expect("a PropId of the table");
    for m in &mut work.mounts {
        let Some(owner) = m.nodes.iter_mut().find(|n| n.id == open) else {
            continue;
        };
        let Some(text) = hint_of(owner).map(str::to_owned) else {
            return false;
        };
        owner.children.push(POPOVER);
        m.nodes.push(MountNode {
            id: POPOVER,
            kind: ElementKind::POPOVER,
            cells: vec![
                Cell::new(prop("placement"), Value::Str("top".into())),
                Cell::new(prop("background"), crate::rgba(FILL)),
                Cell::new(prop("radius"), Value::F64(8.0)),
                Cell::new(prop("padding"), Value::Quad([12.0, 8.0, 12.0, 8.0])),
                Cell::new(ON, Value::Array(vec![Value::Str("dismiss".into())])),
            ],
            children: vec![TEXT],
            on_press: None,
        });
        m.nodes.push(MountNode {
            id: TEXT,
            kind: ElementKind::TEXT,
            cells: vec![
                Cell::new(crate::TEXT, Value::Str(text)),
                Cell::new(prop("color"), crate::rgba(INK)),
                Cell::new(prop("fontSize"), Value::F64(14.0)),
            ],
            children: Vec::new(),
            on_press: None,
        });
        return true;
    }
    false
}
