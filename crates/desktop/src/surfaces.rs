//! rekindle's named surfaces as the client's element paths.
//!
//! Each surface is the element at a path of element ids, matched against
//! the end of the window's id stack. A surface whose element is a child of
//! a `Div` can be taken out of the layout from that parent's child loop;
//! one that is the root of a component (`Clickable`, `GiftIcon`) is drawn
//! invisible instead, since its parent lays out the component before the
//! element exists. A surface is resolved when every id in its path is a
//! string of the image, so a build that renames one loses only that
//! surface.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::image::Image;

/// A surface the build has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surface {
    /// rekindle's name for it (`channel-list`).
    pub name: String,
    /// Element ids, outermost first, `>` between them.
    pub path: String,
    /// Whether its parent is a `Div` that can take it out of the layout.
    pub removable: bool,
    /// For a surface with one element selected at a time, such as a
    /// channel's name: the prefix of the id whose bracketed part names it.
    /// An element is selected while the bracketed part of its own id is
    /// that of the latest id laid out with the prefix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_by: Option<String>,
    /// The places (`move-to`) the surface moves to on this build: each
    /// [`crate::moves::Move`] of it whose ids are all in the image.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<String>,
}

/// The surface names in the table, whether the build has them or not.
pub fn names() -> impl Iterator<Item = &'static str> {
    TABLE.iter().map(|(name, _, _)| *name)
}

/// Each surface's name, path and whether its parent can take it out.
pub(crate) fn table() -> impl Iterator<Item = &'static (&'static str, &'static str, bool)> {
    TABLE.iter()
}

/// (name, path, removable). `*` stands for any text in an id.
const TABLE: &[(&str, &str, bool)] = &[
    ("guild-list", "app-body > rail-nav", true),
    ("channel-list", "app-body > sidebar-nav", true),
    ("user-area", "app-body > user-panels", true),
    ("title-bar", "app-title > title-bar", true),
    ("title-bar.help", "title-bar > help-link", true),
    (
        "title-bar.inbox",
        "title-bar > mana_gpui::components::clickable::Clickable > inbox",
        false,
    ),
    ("channel.header", "app-body > channel-header", true),
    // The panels over the account row: the voice connection's while the
    // user is in a call, and the activity's while a game runs.
    ("voice-panel", "user-panels > rtc-panel", true),
    (
        "activity-panel",
        "user-panels > discord_desktop_voice::features_ui::activity_panel::ActivityPanelCard > activity-panel",
        true,
    ),
    (
        "chat.gift-button",
        "composer-area > discord_desktop_features_ui::features_ui::premium_marketing::gift_icon::GiftIcon > {}-{}[*]",
        false,
    ),
    ("chat.gif-button", "composer-area > gif-favorited-tip", true),
    (
        "chat.sticker-button",
        "composer-area > mana_gpui::components::clickable::Clickable > sticker",
        false,
    ),
    ("chat.emoji-button", "composer-area > emoji-tooltip", true),
    (
        "chat.app-launcher",
        "composer-area > mana_gpui::components::clickable::Clickable > apps",
        false,
    ),
    (
        "nitro-upsell",
        "app-body > discord_desktop_features_ui::features_ui::premium_marketing::nagbar::MarketingNagbar > premium-notice",
        false,
    ),
    // One of each on every message row: the row, its header's name and
    // time, and its text.
    (
        "message",
        "discord_desktop_message_row::chat::tree_row::Lowered > {}/reveal[*] > chat-row-*",
        false,
    ),
    (
        "message.author",
        "chat-row-*.1 > chat-row-*.1.0.0.0.0",
        false,
    ),
    (
        "message.timestamp",
        "chat-row-*.1 > mana_gpui::components::text::OnBaseline > ~",
        false,
    ),
    ("message.content", "chat-row-* > message-content-*", false),
    // The member list and the parts of its rows (the name and the status
    // dot), and a channel row's name in the sidebar.
    ("member-list", "app-body > member-list-aside", true),
    ("member.name", "member[*] > mana-text[*]", false),
    (
        "member.status",
        "member[*] > member-avatar-hover[*] > member-status[*]",
        false,
    ),
    ("channel.name", "ch-name[*]", false),
];

/// The elements a theme's background image is drawn under, by the theme
/// format's `under`: the window's content and the chat pane. Each one's
/// fill is under every surface inside it.
const PLACES: &[(&str, &str)] = &[
    ("app", "root > workspace"),
    ("chat", "app-body > chat-pane"),
];

/// The surfaces the client selects one of, and the prefix of the id that
/// names the selected one: a channel's name is selected while its channel
/// is the one the chat shows, `chat-rows[<channel>]`.
const SELECTED: &[(&str, &str)] = &[("channel.name", "chat-rows[")];

/// The surfaces whose ids are all in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Vec<Surface>> {
    Ok(TABLE
        .iter()
        .filter(|(_, path, _)| has_ids(image, path))
        .map(|(name, path, removable)| Surface {
            name: (*name).to_string(),
            path: (*path).to_string(),
            removable: *removable,
            selected_by: SELECTED
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, prefix)| (*prefix).to_string()),
            moves: crate::moves::moves_in(image, name, has_ids),
        })
        .collect())
}

/// The background's places whose ids are all in `image`, named `app` and
/// `chat`.
pub fn resolve_places(image: &Image<'_>) -> Vec<Surface> {
    PLACES
        .iter()
        .filter(|(_, path)| has_ids(image, path))
        .map(|(name, path)| Surface {
            name: (*name).to_string(),
            path: (*path).to_string(),
            removable: false,
            selected_by: None,
            moves: Vec::new(),
        })
        .collect()
}

/// Every place's name and path, whether the build has it or not.
pub fn places() -> impl Iterator<Item = (&'static str, &'static str)> {
    PLACES.iter().copied()
}

/// Whether every id of `path` is a string of `image`.
pub(crate) fn has_ids(image: &Image<'_>, path: &str) -> bool {
    path.split('>')
        .map(str::trim)
        .flat_map(|id| id.split('*'))
        .map(|part| part.trim_end_matches('[').trim_start_matches(']'))
        .filter(|part| part.len() >= 3 && !part.starts_with(['{', '.', '~']))
        .all(|part| !image.find(part.as_bytes()).is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_one_of_rekindles() {
        // The contract's names (`model::SURFACES`), which this crate doesn't
        // depend on.
        const SURFACES: [&str; 27] = [
            "guild-list",
            "channel-list",
            "member-list",
            "user-area",
            "title-bar",
            "title-bar.help",
            "title-bar.inbox",
            "chat.gift-button",
            "chat.gif-button",
            "chat.sticker-button",
            "chat.emoji-button",
            "chat.app-launcher",
            "channel.header",
            "voice-panel",
            "activity-panel",
            "nitro-upsell",
            "message",
            "message.author",
            "message.timestamp",
            "message.content",
            "message.reply-bar",
            "message.attachments",
            "message.reactions",
            "channel.name",
            "channel.unread",
            "member.name",
            "member.status",
        ];
        for (name, path, _) in TABLE {
            assert!(SURFACES.contains(name), "{name}");
            assert!(!path.contains("root"), "{path}");
        }
        for (name, _) in SELECTED {
            assert!(TABLE.iter().any(|(n, _, _)| n == name), "{name}");
        }
    }

    /// The places are named by the theme format's `under` values.
    #[test]
    fn the_places_are_the_formats_under_values() {
        let names: Vec<&str> = places().map(|p| p.0).collect();
        assert_eq!(names, ["app", "chat"]);
    }
}
