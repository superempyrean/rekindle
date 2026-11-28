//! Kaomoji: a picker for text faces, in or beside the client's emoji picker.
//!
//! - Where the client has room for it, a Kaomoji tab in the emoji picker,
//!   beside Emoji, GIFs and Stickers. Picking a face puts it in the
//!   composer at the cursor, and the picker stays open.
//! - Elsewhere, a chat-bar button (and a keybind) opens the same picker as
//!   a popout. Clicking a face puts it in the composer and closes the
//!   popout, as picking an emoji does. Shift+click keeps it open.
//! - A face's star pins it. The user's own faces are added under the grid,
//!   and search finds them too.
//! - `/kaomoji <search>` with autocomplete puts the chosen face in the
//!   composer.
//!
//! The pinned, recently used and added faces are stored on this device.
//! Nothing is sent anywhere: the user still sends the message.

mod faces;

use faces::CATEGORIES;
use rekindle_sdk::actions;
use rekindle_sdk::components::{
    Gap, Node, Press, builders, button, column, input, modal, popout, row, scroll, tab, tabs, text,
};
use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::UiError;
use rekindle_sdk::tree::{self, Placement, RootKind};

/// The picker's surface, and the picker tab's item id.
const ID: &str = "kaomoji";
/// The chat-bar button's id.
const BUTTON: &str = "open";
const MAX_RECENT: usize = 18;
/// Search results shown at once.
const MAX_RESULTS: usize = 40;
const PINNED: &str = "Pinned";
const RECENT: &str = "Recently used";

struct Kaomoji {
    query: String,
    /// The tab picked: [`PINNED`], [`RECENT`] or a category's name.
    tab: String,
    draft: String,
    status: Option<String>,
    pinned: Persisted<Vec<String>>,
    recent: Persisted<Vec<String>>,
    custom: Persisted<Vec<String>>,
    /// The picker is a tab of the client's emoji picker.
    in_picker: bool,
    /// The chat-bar button is there to anchor a popout to.
    button: bool,
}

impl Kaomoji {
    fn shown(&self) -> Vec<String> {
        if !self.query.trim().is_empty() {
            return faces::search(&self.query, &self.custom.get())
                .into_iter()
                .take(MAX_RESULTS)
                .collect();
        }
        match self.tab.as_str() {
            PINNED => self.pinned.get().clone(),
            RECENT => self.recent.get().clone(),
            name => CATEGORIES
                .iter()
                .find(|c| c.name == name)
                .map(|c| c.faces.iter().map(|(f, _)| f.to_string()).collect())
                .unwrap_or_default(),
        }
    }

    fn picker(&self) -> Node<Self> {
        let search = input()
            .search()
            .id("search")
            .placeholder("happy, shrug, cat…")
            .value(&self.query)
            .autofocus(true)
            .on_input(|s: &mut Self, q| s.query = q);
        let names = [PINNED, RECENT]
            .into_iter()
            .chain(CATEGORIES.iter().map(|c| c.name));
        let tabs = tabs()
            .id("category")
            .value(&self.tab)
            .children(names.map(|t| tab().value(t).content(t)))
            .on_change(|s: &mut Self, t| s.tab = t);
        let shown = self.shown();
        let empty = match self.tab.as_str() {
            _ if !self.query.trim().is_empty() => "No kaomoji match that search.",
            PINNED => "Pin a face with its star.",
            _ => "Faces you pick show up here.",
        };
        let grid = scroll()
            .max_height(240.0)
            .columns(2.0)
            .children(shown.iter().map(|f| self.tile(f)))
            .child_opt(shown.is_empty().then(|| text().muted().content(empty)));
        let add = row()
            .gap(Gap::Xs)
            .child(
                input()
                    .id("draft")
                    .placeholder("Add your own…")
                    .value(&self.draft)
                    .on_input(|s: &mut Self, d| s.draft = d)
                    .on_submit(|s: &mut Self, _| s.add_custom()),
            )
            .child(
                button()
                    .icon_only()
                    .id("add")
                    .icon("check")
                    .label("Add kaomoji")
                    .on_press(|s: &mut Self, _| s.add_custom()),
            );
        let body: Vec<Node<Self>> = [
            Some(search.into()),
            self.query.trim().is_empty().then(|| tabs.into()),
            Some(grid.into()),
            Some(add.into()),
            self.status
                .as_deref()
                .map(|t| text().muted().content(t).into()),
        ]
        .into_iter()
        .flatten()
        .collect();
        // The picker tab's body is a column. Without the chat-bar button
        // there is nothing to anchor a popout to, so it is a modal.
        match (self.in_picker, self.button) {
            (true, _) => column().children(body).into(),
            (false, true) => popout().title("Kaomoji").children(body).into(),
            (false, false) => modal().title("Kaomoji").children(body).into(),
        }
    }

    /// A face and its pin.
    fn tile(&self, face: &str) -> builders::Row<Self> {
        let pinned = self.pinned.get().iter().any(|f| f == face);
        let (f, p) = (face.to_string(), face.to_string());
        row()
            .tile()
            .key(face)
            .child(
                button()
                    .ghost()
                    .content(face)
                    .on_press(move |s: &mut Self, ev| s.insert(&f, ev)),
            )
            .child(
                button()
                    .icon_only()
                    .icon("star")
                    .label(if pinned { "Unpin" } else { "Pin" })
                    .active(pinned)
                    .on_press(move |s: &mut Self, _| s.toggle_pin(&p)),
            )
    }

    /// Opens the picker, or starts the picker tab's body afresh.
    fn open(&mut self) {
        self.query.clear();
        self.status = None;
        self.tab = if self.recent.get().is_empty() {
            CATEGORIES[0].name.to_string()
        } else {
            RECENT.to_string()
        };
        let kind = match (self.in_picker, self.button) {
            (true, _) => RootKind::PickerTab(ID.into()),
            (false, true) => {
                RootKind::Popout((slots::CHAT_BAR.into(), BUTTON.into(), Placement::Above))
            }
            (false, false) => RootKind::Modal,
        };
        tree::open(ID, kind, Self::picker);
    }

    fn insert(&mut self, face: &str, ev: Press) {
        match actions::insert_text(face) {
            Ok(()) => {
                self.used(face);
                if !ev.modifiers.shift {
                    tree::close_current();
                }
            }
            Err(e) => ui::toast_kind(
                &format!("Couldn't put the kaomoji in the composer: {e:?}"),
                ToastKind::Error,
            ),
        }
    }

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

    fn toggle_pin(&mut self, face: &str) {
        let saved = self
            .pinned
            .update(|p| match p.iter().position(|f| f == face) {
                Some(i) => {
                    p.remove(i);
                }
                None => p.push(face.to_string()),
            });
        if let Err(e) = saved {
            warn!("couldn't save pinned kaomoji: {e:?}");
        }
    }

    fn add_custom(&mut self) {
        let face = self.draft.trim().to_string();
        if face.is_empty() {
            return;
        }
        if let Err(e) = self.custom.update(|c| c.push(face.clone())) {
            self.status = Some(format!("Couldn't add {face}: {e:?}"));
            return;
        }
        self.draft.clear();
        self.status = Some(format!("Added {face}"));
    }
}

impl Plugin for Kaomoji {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let in_picker = match slots::picker_tab(ID, "Kaomoji", Self::picker) {
            Ok(()) => true,
            Err(UiError::Unavailable) => false,
            Err(e) => {
                error!("emoji picker tab: {e:?}");
                false
            }
        };
        let mut button = false;
        if in_picker {
            slots::on_click(slots::EXPRESSION_PICKER_TAB, ID, |s: &mut Self, _| {
                s.open();
            });
        } else {
            let open = IconButton::new(BUTTON, Icon::Smile, "Kaomoji")
                .on_click(|s: &mut Self, _| s.open());
            match slots::add_button(slots::CHAT_BAR, open) {
                Ok(()) => button = true,
                Err(UiError::Unavailable) => {
                    warn!("no chat-bar button on this client build; use /kaomoji or the keybind");
                }
                Err(e) => error!("chat-bar button: {e:?}"),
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
            tab: String::new(),
            draft: String::new(),
            status: None,
            pinned: Persisted::new("pinned"),
            recent: Persisted::new("recent"),
            custom: Persisted::new("custom"),
            in_picker,
            button,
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
            faces::search(partial, &self.custom.get())
        };
        found.into_iter().take(25).map(|f| (f.clone(), f)).collect()
    }

    fn on_slash_command(&mut self, inv: Invocation) -> CommandReply {
        let search = commands::text(&inv, "search").unwrap_or_default();
        let custom = self.custom.get().clone();
        // A face picked from autocomplete arrives as itself.
        let face = faces::all()
            .map(|(_, f, _)| f.to_string())
            .chain(custom.iter().cloned())
            .find(|f| f == search.trim())
            .or_else(|| faces::search(&search, &custom).into_iter().next());
        match face {
            Some(f) => {
                self.used(&f);
                CommandReply::Insert(f)
            }
            None => commands::local(&format!("No kaomoji match \"{search}\".")),
        }
    }
}

rekindle_sdk::plugin!(Kaomoji);
