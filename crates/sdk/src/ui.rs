//! Pages, modals, popouts, the settings page's extras, palette commands,
//! keybinds, toasts, notices, images and navigation (requires `ui`).
//!
//! A page, modal or popout is a view: a function from the plugin's state to
//! a [`Node`], built with the [`components`](crate::components) builders.
//! The SDK runs it again after every call into the plugin and sends the
//! host only what changed.
//!
//! ```no_run
//! use rekindle_sdk::components::*;
//! use rekindle_sdk::prelude::*;
//!
//! struct Counter {
//!     n: u32,
//! }
//!
//! impl Counter {
//!     fn page(&self) -> Node<Self> {
//!         page()
//!             .title("Counter")
//!             .child(text().content(&format!("{} clicks", self.n)))
//!             .child(button().label("Add one").on_press(|s: &mut Self, _| s.n += 1))
//!             .into()
//!     }
//! }
//!
//! impl Plugin for Counter {
//!     fn activate(_: &Granted) -> Result<Self, String> {
//!         ui::page("counter", Self::page);
//!         Ok(Counter { n: 0 })
//!     }
//! }
//! # rekindle_sdk::plugin!(Counter);
//! ```

use crate::components::Node;
use crate::raw::rekindle::plugin::types as t;
use crate::raw::rekindle::plugin::ui as raw;
use crate::tree::{self, Placement, RootKind};
use crate::{Color, SlotClick, Span, Target};
pub use raw::{Notice, ProfileArt, ToastKind, UiError};

/// The [`Plugin::on_ui`](crate::Plugin::on_ui) surface of the notice's
/// button.
pub const NOTICE: &str = "notice";

/// The surface of the settings page's extras ([`settings_extra`]).
pub const SETTINGS_EXTRA: &str = "settings-extra";

/// Opens the plugin's page `id`, beside its generated settings in
/// rekindle's settings, drawn by `view`. The view's root is a
/// [`page`](crate::components::page) with a title. Opening it again with
/// the same id gives it a new view.
pub fn page<P: 'static>(id: &str, view: impl Fn(&P) -> Node<P> + 'static) {
    tree::open(id, RootKind::Page, view);
}

/// Opens a modal over the client, drawn by `view`, whose root is a
/// [`modal`](crate::components::modal). A plugin has one modal at a time,
/// and it opens only during a user gesture. `id` is its surface, for
/// [`close`] and tests.
pub fn modal<P: 'static>(id: &str, view: impl Fn(&P) -> Node<P> + 'static) {
    tree::open(id, RootKind::Modal, view);
}

/// Opens a popout beside the slot item that was clicked, drawn by `view`,
/// whose root is a [`popout`](crate::components::popout). It opens only
/// during a user gesture, such as that click. Its surface is the item's id.
/// [`IconButton::popout`](crate::slots::IconButton::popout) opens one on
/// every click.
pub fn popout<P: 'static>(anchor: &SlotClick, view: impl Fn(&P) -> Node<P> + 'static) {
    popout_at(&anchor.slot, &anchor.item, Placement::Above, view);
}

/// [`popout`] beside the item `item` of the plugin's in `slot`, on the
/// side `placement` names.
pub fn popout_at<P: 'static>(
    slot: &str,
    item: &str,
    placement: Placement,
    view: impl Fn(&P) -> Node<P> + 'static,
) {
    tree::open(
        item,
        RootKind::Popout((slot.into(), item.into(), placement)),
        view,
    );
}

/// Draws `view` under the plugin's generated settings page, for what the
/// schema can't express (a preview, a "test" button). Its root is a
/// [`column`](crate::components::column).
pub fn settings_extra<P: 'static>(view: impl Fn(&P) -> Node<P> + 'static) {
    tree::open(SETTINGS_EXTRA, RootKind::SettingsExtra, view);
}

/// Closes the page, modal, popout or settings extra with this id, and
/// stops running its view.
pub fn close(id: &str) {
    tree::close(id);
}

/// A plain text run, for a ghost message, a render transform and the other
/// places that take spans. [`SpanExt`] styles it.
pub fn span(text: &str) -> Span {
    Span {
        text: text.into(),
        bold: false,
        italic: false,
        code: false,
        color: None,
        target: None,
    }
}

/// Styling for a [`Span`]: `span("x").bold().color_token("text-muted")`.
pub trait SpanExt {
    /// Makes it bold.
    fn bold(self) -> Self;
    /// Makes it italic.
    fn italic(self) -> Self;
    /// Shows it as inline code.
    fn code(self) -> Self;
    /// Colours it with a theme token, such as `"text-muted"`.
    fn color_token(self, token: &str) -> Self;
    /// Colours it with a fixed colour.
    fn color(self, c: Color) -> Self;
    /// Makes clicking it go to `t`. The host handles the click.
    fn target(self, t: Target) -> Self;
}

impl SpanExt for Span {
    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    fn code(mut self) -> Self {
        self.code = true;
        self
    }

    fn color_token(mut self, token: &str) -> Self {
        self.color = Some(t::SpanColor::Token(token.into()));
        self
    }

    fn color(mut self, c: Color) -> Self {
        self.color = Some(t::SpanColor::Rgba(c));
        self
    }

    fn target(mut self, target: Target) -> Self {
        self.target = Some(target);
        self
    }
}

/// Adds a command-palette entry. Picking it calls
/// [`Plugin::on_command`](crate::Plugin::on_command) with `id`.
pub fn register_command(id: &str, title: &str) {
    raw::register_command(id, title);
}

/// Removes a command-palette entry.
pub fn unregister_command(id: &str) {
    raw::unregister_command(id);
}

/// Adds a keybind to the client's keybind settings, where the user can
/// rebind it. It works only while the client window has focus. `default`
/// is written like `"Ctrl+Shift+K"`. Presses call
/// [`Plugin::on_keybind`](crate::Plugin::on_keybind) with `id`.
pub fn register_keybind(id: &str, label: &str, default: Option<&str>) -> Result<(), UiError> {
    raw::register_keybind(id, label, default)
}

/// Removes a keybind.
pub fn unregister_keybind(id: &str) {
    raw::unregister_keybind(id);
}

/// A transient message of kind `info`. The host shows at most 3 per 10 s.
pub fn toast(text: &str) {
    raw::show_toast(text, ToastKind::Info);
}

/// A transient message of another kind: `success`, `warning` or `error`.
pub fn toast_kind(text: &str, kind: ToastKind) {
    raw::show_toast(text, kind);
}

/// A banner across the top of the client, one per plugin, with an optional
/// button. The button's clicks carry the surface [`NOTICE`].
pub fn notice(text: &str, kind: ToastKind, button: Option<&str>) {
    raw::show_notice(&Notice {
        text: text.into(),
        kind,
        button: button.map(Into::into),
    });
}

/// Removes the plugin's notice.
pub fn dismiss_notice() {
    raw::dismiss_notice();
}

/// Registers a PNG of at most 256 KiB and 256x256 under `id`, for icons,
/// badges, panel images and rich-presence assets. Images come with the
/// plugin and are never fetched.
pub fn register_image(id: &str, png: &[u8]) -> Result<(), UiError> {
    raw::register_image(id, png)
}

/// Goes to a channel, message, guild or profile, as clicking it would. Only
/// during a user gesture.
pub fn navigate(to: &Target) -> Result<(), UiError> {
    raw::navigate(to)
}

/// Opens an https URL in the browser, after the client's "leaving Discord"
/// confirmation. Only during a user gesture.
pub fn open_url(url: &str) -> Result<(), UiError> {
    raw::open_url(url)
}

/// Opens the client's media viewer on an image the client has. Only during
/// a user gesture.
pub fn open_media(url: &str) -> Result<(), UiError> {
    raw::open_media(url)
}

/// Shows another avatar, banner or both for `user`, from images registered
/// with [`register_image`]. Only this client shows them; everyone else
/// still sees the user's own.
pub fn set_profile_art(
    user: u64,
    avatar: Option<&str>,
    banner: Option<&str>,
) -> Result<(), UiError> {
    raw::set_profile_art(
        user,
        Some(&ProfileArt {
            avatar: avatar.map(String::from),
            banner: banner.map(String::from),
        }),
    )
}

/// Shows `user`'s own avatar and banner again.
pub fn clear_profile_art(user: u64) -> Result<(), UiError> {
    raw::set_profile_art(user, None)
}

/// Keeps the client window above other windows, until the plugin unloads.
pub fn set_window_on_top(on_top: bool) -> Result<(), UiError> {
    raw::set_window_on_top(on_top)
}

/// Sets the client window's opacity, from 0.3 to 1, until the plugin
/// unloads.
pub fn set_window_opacity(opacity: f32) -> Result<(), UiError> {
    raw::set_window_opacity(opacity)
}
