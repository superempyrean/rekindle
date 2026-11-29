//! The moves of rekindle's named surfaces on this client, and the parents
//! `order` places surfaces in, as element paths.
//!
//! These are data the runtime reads from its own copy of the crate, so a
//! new recipe reaches a running client with the logic DLL. Which moves a
//! build has is resolved with the surfaces (`Surface::moves`).

use crate::image::Image;
use crate::native::LayoutStyle;
use rekindle_ui::GpuiLen;

/// A move of a surface on this client: the parents whose children it
/// sorts, each with the children's places, and the layout it writes on
/// children. A parent is named as a mount's target is, and a child by its
/// own id, or `~` for each child without one. A child's layout is written
/// from its parent's child loop, before the child lays out.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub surface: &'static str,
    /// The theme format's place (`left`, `top`).
    pub place: &'static str,
    pub arrange: &'static [(&'static str, &'static [(&'static str, i32)])],
    pub relayout: &'static [(&'static str, &'static str, LayoutStyle)],
}

/// The chat and the member list are the children of one element in the
/// chat's view, the chat first. The member list is two of them:
/// `side-panel-members`, which keeps its room in the row, and the element
/// after it, which holds the list and is placed over that room from the
/// row's right edge. The two go in front of the chat, and the list is
/// placed from the left edge instead.
const MEMBERS_LEFT: Move = Move {
    surface: "member-list",
    place: "left",
    arrange: &[(MEMBERS_ROW, &[("side-panel-members", -1)])],
    relayout: &[(
        MEMBERS_ROW,
        "~",
        LayoutStyle {
            inset: [None, Some(GpuiLen::Auto), None, Some(GpuiLen::Px(0.0))],
            ..LayoutStyle::NONE
        },
    )],
};

/// The element whose children are the chat and the member list.
const MEMBERS_ROW: &str = "app-body > ~(side-panel-members)";

// The server list (`guild-list` to `top`) has no move here. Its icons are
// a list that lays its items out down its height itself, as it scrolls,
// not a `Div` whose direction a style turns into a row.

/// Every move this table knows, whether the build has its ids or not.
const MOVES: &[Move] = &[MEMBERS_LEFT];

/// The surfaces placed among each other by `order`: their parent, as a
/// mount's target, and the part of each surface's path its parent's own
/// path takes.
const SIBLINGS: &[(&str, &str, &[&str])] = &[(
    "chat-pane > composer-area > ~(emoji-tooltip)",
    "composer-area > ",
    &[
        "chat.gift-button",
        "chat.gif-button",
        "chat.sticker-button",
        "chat.emoji-button",
        "chat.app-launcher",
    ],
)];

/// The places `surface` moves to whose ids `has_ids` finds in `image`.
pub(crate) fn moves_in(
    image: &Image<'_>,
    surface: &str,
    has_ids: fn(&Image<'_>, &str) -> bool,
) -> Vec<String> {
    MOVES
        .iter()
        .filter(|m| m.surface == surface)
        .filter(|m| {
            m.arrange
                .iter()
                .map(|(p, _)| *p)
                .chain(m.relayout.iter().flat_map(|(p, c, _)| [*p, *c]))
                .all(|p| has_ids(image, &p.replace("~(", "").replace(')', "")))
        })
        .map(|m| m.place.to_string())
        .collect()
}

/// The move of `surface` to `place`.
pub fn recipe(surface: &str, place: &str) -> Option<&'static Move> {
    MOVES
        .iter()
        .find(|m| m.surface == surface && m.place == place)
}

/// Every move's surface and place, whether the build has it or not.
pub fn moves() -> impl Iterator<Item = (&'static str, &'static str)> {
    MOVES.iter().map(|m| (m.surface, m.place))
}

/// The parent of the siblings `surface` is placed among by `order`, and
/// its key for the surface: its path under the parent. `None` for a
/// surface `order` doesn't place.
pub fn sibling(surface: &str) -> Option<(&'static str, String)> {
    let (parent, under, _) = SIBLINGS.iter().find(|(_, _, s)| s.contains(&surface))?;
    let (_, path, _) = crate::surfaces::table().find(|(n, _, _)| *n == surface)?;
    Some((parent, path.strip_prefix(under)?.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every move is one of the contract's (`model::style::MOVES`), and
    /// every surface `order` places has a key under its parent.
    #[test]
    fn the_moves_are_the_contracts_and_the_siblings_have_keys() {
        let contract = [("member-list", "left"), ("guild-list", "top")];
        assert!(recipe("member-list", "left").is_some());
        for m in moves() {
            assert!(contract.contains(&m), "{m:?}");
        }
        for (_, _, surfaces) in SIBLINGS {
            for s in *surfaces {
                let (_, key) = sibling(s).unwrap();
                assert!(!key.starts_with("composer-area"), "{key}");
            }
        }
        assert_eq!(sibling("chat.emoji-button").unwrap().1, "emoji-tooltip");
        assert_eq!(
            sibling("chat.sticker-button").unwrap().1,
            "mana_gpui::components::clickable::Clickable > sticker"
        );
        assert!(sibling("member-list").is_none());
    }
}
