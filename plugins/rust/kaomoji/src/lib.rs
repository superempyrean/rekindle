//! Kaomoji: a picker for text faces, in or beside the client's emoji picker.
//!
//! - Where the client has room for it, a Kaomoji tab in the emoji picker,
//!   beside Emoji, GIFs and Stickers: the categories, with the recently used
//!   faces first, and a button per face. Picking a face puts it in the
//!   composer at the cursor, and the picker stays open.
//! - Elsewhere, a chat-bar button (and a keybind) opens a modal with a
//!   search field as well. Clicking a face puts it in the composer and
//!   closes the modal, as picking an emoji does.
//! - `/kaomoji <search>` with autocomplete puts the chosen face in the
//!   composer.
//!
//! The recently used faces are stored on this device. Nothing is sent
//! anywhere: the user still sends the message.

mod faces;

use faces::CATEGORIES;
use rekindle_sdk::actions;
use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::UiError;

/// The modal's id, and the picker tab's and its panel's.
const MODAL: &str = "kaomoji";
const MAX_RECENT: usize = 18;
/// Search results shown at once.
const MAX_RESULTS: usize = 40;
/// The category list's first entry, before [`CATEGORIES`].
const RECENT: &str = "Recently used";

struct Kaomoji {
    query: String,
    /// Index into the category list: 0 is recently used, then [`CATEGORIES`].
    category: u32,
    recent: Persisted<Vec<String>>,
    /// The faces are in a tab of the client's emoji picker, not a modal.
    in_picker: bool,
}

impl Kaomoji {
    fn used(&mut self, face: &str) {
        let saved = self.recent.update(|r| {
            r.retain(|f| f != face);
            r.insert(0, face.to_string());
            r.truncate(MAX_RECENT);
        });
        if let Err(e) = saved {
            warn!("couldn't save recently used kaomoji: {e:?}");
        }
    }

    fn open(&mut self) {
        self.query.clear();
        self.category = u32::from(self.recent.get().is_empty());
        self.show();
    }

    fn shown(&self) -> Vec<String> {
        if !self.query.trim().is_empty() {
            return faces::search(&self.query)
                .into_iter()
                .take(MAX_RESULTS)
                .map(String::from)
                .collect();
        }
        match self.category {
            0 => self.recent.get().clone(),
            i => CATEGORIES
                .get(i as usize - 1)
                .map(|c| c.faces.iter().map(|(f, _)| f.to_string()).collect())
                .unwrap_or_default(),
        }
    }

    fn show(&self) {
        let mut p = Panel::new(MODAL, "Kaomoji")
            .text_input("search", "Search", &self.query, "happy, shrug, cat, table…")
            .on_text(|s: &mut Self, q| {
                s.query = q;
                s.show();
            });
        if self.query.trim().is_empty() {
            let mut options = vec![RECENT];
            options.extend(CATEGORIES.iter().map(|c| c.name));
            p = p
                .select("category", "Category", &options, self.category)
                .on_select(|s: &mut Self, i| {
                    s.category = i;
                    s.show();
                });
        }
        let shown = self.shown();
        if shown.is_empty() {
            p = p.text(if self.query.trim().is_empty() {
                "Faces you pick show up here."
            } else {
                "No kaomoji match that search."
            });
        }
        for (i, face) in shown.into_iter().enumerate() {
            p = p
                .button(&format!("face-{i}"), &face)
                .on_click(move |s: &mut Self| s.pick(&face));
        }
        if self.in_picker {
            p.show();
        } else {
            p.show_modal();
        }
    }

    fn pick(&mut self, face: &str) {
        match actions::insert_text(face) {
            Ok(()) => {
                self.used(face);
                if self.in_picker {
                    // The picker stays open, with the face first in
                    // Recently used.
                    self.show();
                } else {
                    ui::close_modal();
                }
            }
            Err(e) => ui::toast_kind(
                &format!("Couldn't put the kaomoji in the composer: {e:?}"),
                ToastKind::Error,
            ),
        }
    }
}

impl Plugin for Kaomoji {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let in_picker = match slots::picker_tab(MODAL, "Kaomoji") {
            Ok(()) => true,
            Err(UiError::Unavailable) => false,
            Err(e) => {
                error!("emoji picker tab: {e:?}");
                false
            }
        };
        if in_picker {
            slots::on_click(slots::EXPRESSION_PICKER_TAB, MODAL, |s: &mut Self, _| {
                s.open();
            });
        } else {
            let open = IconButton::new("open", Icon::Smile, "Kaomoji")
                .on_click(|s: &mut Self, _| s.open());
            match slots::add_button(slots::CHAT_BAR, open) {
                Err(UiError::Unavailable) => {
                    warn!("no chat-bar button on this client build; use /kaomoji or the keybind");
                }
                Err(e) => error!("chat-bar button: {e:?}"),
                Ok(()) => {}
            }
        }
        if let Err(e) =
            ui::register_keybind("open", "Open the kaomoji picker", Some("Ctrl+Shift+K"))
        {
            warn!("no keybind: {e:?}");
        }
        let cmd = SlashCommand::new("kaomoji", "Put a kaomoji in the composer")
            .text("search", "A mood or a name: happy, shrug, cat…", true)
            .autocomplete();
        if let Err(e) = commands::register(cmd) {
            warn!("no slash command: {e:?}");
        }
        let mut k = Kaomoji {
            query: String::new(),
            category: 1,
            recent: Persisted::new("recent"),
            in_picker,
        };
        if in_picker {
            // The tab's body is there before the user first picks it.
            k.open();
        }
        Ok(k)
    }

    fn on_keybind(&mut self, id: &str) {
        if id == "open" {
            self.open();
        }
    }

    fn on_autocomplete(
        &mut self,
        command: &str,
        _option: &str,
        partial: &str,
    ) -> Vec<(String, String)> {
        if command != "kaomoji" {
            return Vec::new();
        }
        let found = if partial.trim().is_empty() {
            self.recent.get().clone()
        } else {
            faces::search(partial)
                .into_iter()
                .map(String::from)
                .collect()
        };
        found.into_iter().take(25).map(|f| (f.clone(), f)).collect()
    }

    fn on_slash_command(&mut self, inv: Invocation) -> CommandReply {
        let search = commands::text(&inv, "search").unwrap_or_default();
        // A face picked from autocomplete arrives as itself.
        let face = faces::all()
            .map(|(_, f, _)| f)
            .find(|f| *f == search.trim())
            .or_else(|| faces::search(&search).into_iter().next());
        match face {
            Some(f) => {
                self.used(f);
                CommandReply::Insert(f.to_string())
            }
            None => commands::local(&format!("No kaomoji match \"{search}\".")),
        }
    }
}

rekindle_sdk::plugin!(Kaomoji);
