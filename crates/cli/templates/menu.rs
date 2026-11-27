//! {{TITLE}}: "Copy Message ID" in the message menu.

use rekindle_sdk::prelude::*;

struct Menu;

impl Plugin for Menu {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let item = MenuItem::new("copy-id", "Copy Message ID")
            .icon(Icon::Copy)
            .group("copy")
            .on_click(|_: &mut Self, click| {
                if let Target::Message(m) = &click.target {
                    match clipboard::write_text(&m.id.to_string()) {
                        Ok(()) => ui::toast("Copied the message ID"),
                        Err(e) => ui::toast_kind(&format!("Couldn't copy it: {e:?}"), ToastKind::Error),
                    }
                }
            });
        if let Err(e) = slots::add(slots::MESSAGE_MENU, item) {
            warn!("no message menu on this client: {e:?}");
        }
        Ok(Menu)
    }
}

rekindle_sdk::plugin!(Menu);
