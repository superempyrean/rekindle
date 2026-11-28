//! View Raw, after Vencord's `ViewRaw`: right-click a message, user or server
//! to see what the client holds about it as JSON, with a button to copy it.
//!
//! `state::raw_json` is the host's own view with secrets stripped, and is
//! **unstable by design** (owner decision 2026-11-07): its shape can change
//! in any build, so this plugin shows it and never parses it.

use rekindle_sdk::components::{Gap, Node, button, modal, row, text};
use rekindle_sdk::prelude::*;
use rekindle_sdk::tree;

const MODAL: &str = "view-raw";

struct ViewRaw {
    last: Option<String>,
}

impl Plugin for ViewRaw {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        for slot in [
            slots::MESSAGE_MENU,
            slots::USER_MENU,
            slots::GUILD_MENU,
            slots::CHANNEL_MENU,
        ] {
            let item = MenuItem::new("view-raw", "View raw")
                .icon(Icon::Code)
                .group("developer");
            if let Err(e) = slots::add(slot, item) {
                debug!("{slot}: {e:?}");
            }
        }
        Ok(ViewRaw { last: None })
    }

    fn on_slot(&mut self, ev: SlotEvent) {
        let SlotEvent::Clicked(c) = ev else { return };
        if c.item != "view-raw" {
            return;
        }
        let Some(json) = state::raw_json(&c.target) else {
            ui::toast("Nothing to show for that");
            return;
        };
        self.last = Some(json);
        ui::modal(MODAL, Self::modal);
    }
}

impl ViewRaw {
    fn modal(&self) -> Node<Self> {
        let json = self.last.clone().unwrap_or_default();
        modal()
            .title("Raw data")
            .child(text().content(
                "What the client holds, secrets removed. The shape changes between builds.",
            ))
            .child(text().code().content(&json))
            .child(
                row()
                    .gap(Gap::Sm)
                    .child(
                        button()
                            .id("copy")
                            .label("Copy")
                            .on_press(|s: &mut Self, _| s.copy()),
                    )
                    .child(
                        button()
                            .id("close")
                            .label("Close")
                            .on_press(|_: &mut Self, _| tree::close_current()),
                    ),
            )
            .into()
    }

    fn copy(&self) {
        if let Some(j) = &self.last {
            match clipboard::write_text(j) {
                Ok(()) => ui::toast_kind("Copied", ToastKind::Success),
                Err(e) => ui::toast_kind(&format!("Couldn't copy: {e:?}"), ToastKind::Error),
            }
        }
    }
}

rekindle_sdk::plugin!(ViewRaw);
