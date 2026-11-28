//! Game Activity Toggle, after Vencord's `GameActivityToggle`: a button in
//! the user area, beside mute and deafen, that turns the user's "Share my
//! activity" setting on and off. The button is lit while the user shares
//! it.
//!
//! The setting is the user's own, the one in the client's Activity
//! Privacy settings, so it syncs to their other devices. The plugin keeps
//! no copy of it: it reads the client's every few seconds, and draws the
//! button again when the user changes it in the client's settings.

use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::UiError;

const BUTTON: &str = "toggle";
const POLL: &str = "poll";

struct Toggle {
    /// What the button shows: the client's value when it was last read.
    shown: Option<bool>,
}

fn tooltip(sharing: Option<bool>) -> &'static str {
    match sharing {
        Some(true) => "Stop sharing your game activity",
        Some(false) => "Share your game activity",
        None => "Game activity",
    }
}

impl Toggle {
    fn draw(&mut self, sharing: Option<bool>) {
        self.shown = sharing;
        let button = IconButton::new(BUTTON, Icon::Controller, tooltip(sharing))
            .active(sharing == Some(true))
            .on_click(|t: &mut Self, _| t.flip());
        match slots::add_button(slots::USER_AREA, button) {
            Ok(()) => {}
            Err(UiError::Unavailable) => {
                warn!("no user-area buttons on this client build; use the command instead");
            }
            Err(e) => warn!("user-area button: {e:?}"),
        }
    }

    fn flip(&mut self) {
        let Some(now) = presence::activity_sharing() else {
            ui::toast_kind(
                "The client hasn't said whether you share your activity yet.",
                ToastKind::Warning,
            );
            return;
        };
        match presence::set_activity_sharing(!now) {
            Ok(()) => {
                self.draw(Some(!now));
                if settings::bool("toast") {
                    let text = if now {
                        "Your game activity is hidden"
                    } else {
                        "Your game activity is shared"
                    };
                    ui::toast_kind(text, ToastKind::Success);
                }
            }
            Err(e) => ui::toast_kind(
                &format!("Couldn't change activity sharing: {e:?}"),
                ToastKind::Error,
            ),
        }
    }
}

/// The host feature of a client where the plugin can change the setting.
/// The phones' clients send the change with a request of their own, so
/// they draw no button.
const CAN_SET: &str = "presence.set-activity-sharing";

impl Plugin for Toggle {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let mut t = Toggle { shown: None };
        if !rekindle_sdk::has_feature(CAN_SET) {
            info!("this client can't change Share my activity, so there's no button");
            return Ok(t);
        }
        t.draw(presence::activity_sharing());
        ui::register_command(
            BUTTON,
            "Game Activity Toggle: share or hide your game activity",
        );
        if let Err(e) = timer::repeat(POLL, 3000) {
            warn!("no timer, the button won't follow the client's settings: {e:?}");
        }
        Ok(t)
    }

    fn on_timer(&mut self, id: &str) {
        if id == POLL {
            let now = presence::activity_sharing();
            if now != self.shown {
                self.draw(now);
            }
        }
    }

    fn on_command(&mut self, id: &str) {
        if id == BUTTON {
            self.flip();
        }
    }
}

rekindle_sdk::plugin!(Toggle);
