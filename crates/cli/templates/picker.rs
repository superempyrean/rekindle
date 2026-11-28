//! {{TITLE}}: a chat-bar button opens a picker of text faces. Picking one
//! puts it in the composer, and the faces picked last come first next time.
//!
//! The picker is a view: `picker` draws it from the plugin's state, and the
//! SDK draws it again after every closure, sending the host only what
//! changed.

use rekindle_sdk::actions;
use rekindle_sdk::components::{Node, button, input, popout, scroll};
use rekindle_sdk::prelude::*;
use rekindle_sdk::tree::{self, Placement, RootKind};

/// Each face, and the words a search matches.
const FACES: &[(&str, &str)] = &[
    ("(^_^)", "happy smile"),
    ("(T_T)", "sad cry"),
    ("(>_<)", "annoyed ugh"),
    ("(o_O)", "surprised what"),
    ("¯\\_(ツ)_/¯", "shrug dunno"),
    ("(╯°□°)╯︵ ┻━┻", "table flip angry"),
];

struct Picker {
    query: String,
    recent: Persisted<Vec<String>>,
}

impl Picker {
    fn faces(&self) -> Vec<String> {
        let query = self.query.trim().to_lowercase();
        let recent = self.recent.get().clone();
        let rest: Vec<String> = FACES
            .iter()
            .filter(|(f, words)| !recent.iter().any(|r| r == f) && words.contains(&query))
            .map(|(f, _)| (*f).to_string())
            .collect();
        if query.is_empty() {
            [recent, rest].concat()
        } else {
            rest
        }
    }

    fn picker(&self) -> Node<Self> {
        let faces = self.faces().into_iter().enumerate().map(|(i, face)| {
            button()
                .ghost()
                .id(&format!("face-{i}"))
                .key(&face)
                .label(&face)
                .on_press(move |s: &mut Self, _| s.pick(&face))
        });
        popout()
            .title("{{TITLE}}")
            .child(
                input()
                    .search()
                    .id("search")
                    .placeholder("happy, shrug, ...")
                    .value(&self.query)
                    .autofocus(true)
                    .on_input(|s: &mut Self, q| s.query = q),
            )
            .child(scroll().max_height(240.0).columns(2.0).children(faces))
            .into()
    }

    fn pick(&mut self, face: &str) {
        if let Err(e) = actions::insert_text(face) {
            ui::toast_kind(&format!("Couldn't insert it: {e:?}"), ToastKind::Error);
            return;
        }
        let _ = self.recent.update(|r| {
            r.retain(|f| f != face);
            r.insert(0, face.to_string());
            r.truncate(3);
        });
        tree::close_current();
    }
}

impl Plugin for Picker {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let open = IconButton::new("open", Icon::Smile, "{{TITLE}}").on_click(|s: &mut Self, _| {
            s.query.clear();
            let beside = (slots::CHAT_BAR.into(), "open".into(), Placement::Above);
            tree::open("picker", RootKind::Popout(beside), Self::picker);
        });
        if let Err(e) = slots::add_button(slots::CHAT_BAR, open) {
            warn!("no chat-bar button on this client: {e:?}");
        }
        Ok(Picker {
            query: String::new(),
            recent: Persisted::new("recent"),
        })
    }
}

rekindle_sdk::plugin!(Picker);
