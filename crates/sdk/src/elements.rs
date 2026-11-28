//! The client's own elements, by the names the build gives them (requires
//! `ui`).
//!
//! A build names the elements a plugin can reach: `composer.gift`,
//! `guild-search`, `expression-picker.tab`. [`names`] lists them, and
//! [`features`](crate::features) has each as `element:<name>`. A call with
//! a name the build doesn't have returns [`ElementError::Unavailable`].
//!
//! ```no_run
//! # use rekindle_sdk::prelude::*;
//! # use rekindle_sdk::components::{column, text};
//! # use rekindle_sdk::elements::{self, Place, PressMode};
//! # fn f() -> Result<(), elements::ElementError> {
//! elements::hide("composer.gift")?;
//! elements::on_press("guild-search", &PressMode::Observe)?;
//! elements::insert::<()>(
//!     "note",
//!     "guild-search",
//!     Place::After,
//!     column().child(text().muted().content("Searching this server only")),
//! )?;
//! # Ok(())
//! # }
//! ```
//!
//! A press on an element with [`on_press`] reaches
//! [`Plugin::on_ui`](crate::Plugin::on_ui) as `UiValue::Clicked`, with the
//! surface [`surface`] makes for its name and the name as the element. An
//! insert's nodes run their own closures. Everything is undone when the
//! plugin unloads.

use crate::components::Node;
use crate::raw::rekindle::plugin::elements as raw;
pub use raw::{ElementError, ElementStyle, Place, PressMode};

/// The names of the client's elements this build has, sorted.
pub fn names() -> Vec<String> {
    raw::names()
}

/// Takes the element and everything in it off the screen.
pub fn hide(name: &str) -> Result<(), ElementError> {
    raw::hide(name)
}

/// Restyles the element. A field left `None` keeps the client's value,
/// and a style with every field `None` drops the plugin's style.
pub fn style(name: &str, style: ElementStyle) -> Result<(), ElementError> {
    raw::style(name, style)
}

/// What a press on the element does.
pub fn on_press(name: &str, mode: &PressMode) -> Result<(), ElementError> {
    raw::on_press(name, mode)
}

/// Draws `node` next to or inside the client's element `name`. Calling it
/// again with the same `id` replaces it. The node's root is a
/// [`column`](crate::components::column).
pub fn insert<P: 'static>(
    id: &str,
    name: &str,
    at: Place,
    node: impl Into<Node<P>>,
) -> Result<(), ElementError> {
    use crate::tree::TreeError;
    let kind = crate::tree::RootKind::Element((name.into(), at));
    let root = node.into();
    let root = if root.props.iter().any(|(n, _)| n == "id") {
        root
    } else {
        root.id(id)
    };
    crate::tree::show(&insert_surface(id), kind, root)
        .map(|_| ())
        .map_err(|e| match e {
            TreeError::Invalid => ElementError::Invalid,
            TreeError::Limit => ElementError::Limit,
            _ => ElementError::Unavailable,
        })
}

/// Takes down the insert with this id.
pub fn remove(id: &str) {
    crate::tree::close(&insert_surface(id));
}

/// Undoes [`hide`], [`style`] and [`on_press`] for `name`.
pub fn reset(name: &str) {
    raw::reset(name);
}

/// The [`Plugin::on_ui`](crate::Plugin::on_ui) surface of a press on the
/// element `name`: `element:<name>`.
pub fn surface(name: &str) -> String {
    format!("element:{name}")
}

/// The surface of the insert `id`: `insert:<id>`.
pub fn insert_surface(id: &str) -> String {
    format!("insert:{id}")
}
