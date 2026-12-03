//! Collapse Sidebar: a button in the channel header, or in the chat bar
//! where the client has no header slot, and a keybind (Ctrl+Alt+B) that
//! hide the server and channel lists. The settings choose which of the two
//! collapse. Collapsed or not is kept across restarts.
//!
//! On a client with no channel header (the phones), the chat is a screen of
//! its own rather than beside the lists, and the home screen holds nothing
//! but them. There only the server list collapses, which leaves the channel
//! list the width of the screen.

use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::UiError;
use rekindle_sdk::theme::SurfaceStyle;

const BUTTON: &str = "collapse";
const KEYBIND: &str = "toggle";
/// Each list, and the setting that says whether it collapses.
const LISTS: [(&str, &str); 2] = [("guild-list", "servers"), ("channel-list", "channels")];

struct Collapse {
    collapsed: Persisted<bool>,
    /// The slot the button is in, once it is placed.
    slot: Option<&'static str>,
    /// Whether the chat sits beside the lists: the client has a channel
    /// header. Only then does the channel list collapse.
    beside_chat: bool,
}

impl Collapse {
    fn apply(&self) {
        let collapsed = *self.collapsed.get();
        for (surface, key) in LISTS {
            let can = surface != "channel-list" || self.beside_chat;
            if collapsed && can && settings::bool(key) {
                let style = SurfaceStyle {
                    hidden: true,
                    opacity: None,
                    radius: None,
                    background: None,
                };
                if let Err(e) = theme::set_surface(surface, style) {
                    warn!("can't hide {surface}: {e:?}");
                }
            } else {
                theme::reset_surface(surface);
            }
        }
        self.button(collapsed);
    }

    fn button(&self, collapsed: bool) {
        let Some(slot) = self.slot else { return };
        let tip = if collapsed {
            "Show the sidebar"
        } else {
            "Collapse the sidebar"
        };
        let icon = if collapsed { Icon::Eye } else { Icon::EyeOff };
        let b = IconButton::new(BUTTON, icon, tip)
            .active(collapsed)
            .on_click(|s: &mut Self, _| s.flip());
        if let Err(e) = slots::add_button(slot, b) {
            warn!("{slot} button: {e:?}");
        }
    }

    fn flip(&mut self) {
        let collapsed = !*self.collapsed.get();
        if let Err(e) = self.collapsed.set(collapsed) {
            warn!("couldn't keep the sidebar collapsed: {e:?}");
        }
        info!("sidebar collapsed: {collapsed}");
        self.apply();
    }
}

impl Plugin for Collapse {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        // The header first; the chat bar on a client without one.
        let slot = [slots::CHANNEL_TOOLBAR, slots::CHAT_BAR]
            .into_iter()
            .find(|s| slots::is_available(s));
        if slot.is_none() {
            warn!("no header or chat-bar button on this client; use the keybind");
        }
        let s = Collapse {
            collapsed: Persisted::with_default("collapsed", false),
            slot,
            beside_chat: slot == Some(slots::CHANNEL_TOOLBAR),
        };
        match ui::register_keybind(KEYBIND, "Collapse or show the sidebar", Some("Ctrl+Alt+B")) {
            Ok(()) | Err(UiError::Unavailable) => {}
            Err(e) => warn!("no keybind: {e:?}"),
        }
        s.apply();
        Ok(s)
    }

    fn on_keybind(&mut self, id: &str) {
        if id == KEYBIND {
            self.flip();
        }
    }

    fn on_settings_changed(&mut self, _key: &str) {
        self.apply();
    }
}

rekindle_sdk::plugin!(Collapse);
