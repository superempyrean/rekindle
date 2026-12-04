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
/// own id, `~` for each child without one, or `@root` for the cached view
/// that lays out `root`. A child's layout is written from its parent's
/// child loop, before the child lays out.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub surface: &'static str,
    /// The theme format's place (`left`, `top`).
    pub place: &'static str,
    pub arrange: &'static [(&'static str, &'static [(&'static str, i32)])],
    pub relayout: &'static [(&'static str, &'static str, LayoutStyle)],
    /// A bar the host draws in the surface's place, across the top of
    /// this element, [`BAR_HEIGHT`] tall.
    pub bar: Option<&'static str>,
}

/// The height of a move's bar, which the relayouts make room for.
pub const BAR_HEIGHT: f32 = 54.0;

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
    bar: None,
};

/// The element whose children are the chat and the member list.
const MEMBERS_ROW: &str = "app-body > ~(side-panel-members)";

/// The server list is a view the client caches (`rail-nav` is its root),
/// and its icons a list that places them down its height itself, so no
/// style turns it into a row. `app-body` holds that view, the column of
/// the channel list and the chat (the one child without an id), and the
/// view of the user panels, which lies over the bottom of the server and
/// channel lists and is as wide as both. The move takes the server list's
/// view out of the layout, narrows `user-panels` by its width, and moves
/// the column down by the bar, which the host draws across the top of
/// `app-body`.
const GUILDS_TOP: Move = Move {
    surface: "guild-list",
    place: "top",
    arrange: &[],
    relayout: &[
        (
            "app-body",
            "@rail-nav",
            LayoutStyle {
                hidden: true,
                gives_room: true,
                ..LayoutStyle::NONE
            },
        ),
        (
            "app-body > ~(user-panels)",
            "user-panels",
            LayoutStyle {
                narrow_by_room: true,
                ..LayoutStyle::NONE
            },
        ),
        (
            "app-body",
            "~",
            LayoutStyle {
                margin: [Some(GpuiLen::Px(BAR_HEIGHT)), None, None, None],
                ..LayoutStyle::NONE
            },
        ),
    ],
    bar: Some("app-body"),
};

/// Every move this table knows, whether the build has its ids or not.
const MOVES: &[Move] = &[MEMBERS_LEFT, GUILDS_TOP];

/// Where a surface's `width` is laid out: relayouts written from the
/// parents' child loops, `true` for each one the theme's width is written
/// into. The server list is a view the client caches with a style its
/// `AnyView` element holds, so the width goes there, and on `rail-nav`,
/// which the view lays out inside that box. The user panels are as wide as
/// the server and channel lists and narrow with them.
///
/// The channel list's is the width the client keeps for its sidebar, which
/// the resize handle sets ([`crate::sidebar`]), so its relayout names
/// [`SIDEBAR`] for a child. The client then sizes the list, the column
/// beside it and the user panels itself.
///
/// The member list's is the width one function of the client's gives
/// every render that lays the list out ([`crate::members`]), so its
/// relayout names [`MEMBER_LIST`] for a child.
pub struct Width {
    pub surface: &'static str,
    pub relayout: &'static [(&'static str, &'static str, bool, LayoutStyle)],
}

/// The child of a relayout whose width goes where the client keeps its
/// sidebar's ([`crate::sidebar`]). No element has the id.
pub const SIDEBAR: &str = "#sidebar";

/// The child of a relayout whose width the client's member list width
/// function returns ([`crate::members`]). No element has the id.
pub const MEMBER_LIST: &str = "#member-list";

/// A relayout that takes the theme's width and gives room.
const ROOM: LayoutStyle = LayoutStyle {
    gives_room: true,
    ..LayoutStyle::NONE
};

const WIDTHS: &[Width] = &[
    Width {
        surface: "channel-list",
        relayout: &[("app-body", SIDEBAR, true, LayoutStyle::NONE)],
    },
    Width {
        surface: "member-list",
        relayout: &[("app-body", MEMBER_LIST, true, LayoutStyle::NONE)],
    },
    Width {
        surface: "guild-list",
        relayout: &[
            ("app-body", "@rail-nav", true, ROOM),
            (
                "app-body > ~(rail-nav)",
                "rail-nav",
                true,
                LayoutStyle::NONE,
            ),
            (
                "app-body > ~(user-panels)",
                "user-panels",
                false,
                LayoutStyle {
                    narrow_by_room: true,
                    ..LayoutStyle::NONE
                },
            ),
        ],
    },
];

/// Where `surface`'s `width` is laid out, if this table knows.
pub fn width(surface: &str) -> Option<&'static Width> {
    WIDTHS.iter().find(|w| w.surface == surface)
}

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
                .chain(m.bar)
                .filter(|p| *p != "~")
                .all(|p| has_ids(image, &p.replace("~(", "").replace([')', '@'], "")))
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
        let top = recipe("guild-list", "top").unwrap();
        assert_eq!(top.bar, Some("app-body"));
        assert!(top.relayout[0].2.hidden);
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
