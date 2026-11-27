//! {{TITLE}}: a chat-bar button opens a picker of text faces. Picking one
//! puts it in the composer, and the faces picked last come first next time.

use rekindle_sdk::actions;
use rekindle_sdk::prelude::*;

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
    fn show(&self) {
        let mut p = Panel::new("picker", "{{TITLE}}")
            .text_input("search", "Search", &self.query, "happy, shrug, ...")
            .on_text(|s: &mut Self, q| {
                s.query = q;
                s.show();
            });
        let query = self.query.trim().to_lowercase();
        let recent = self.recent.get().clone();
        let rest: Vec<String> = FACES
            .iter()
            .filter(|(f, words)| !recent.iter().any(|r| r == f) && words.contains(&query))
            .map(|(f, _)| (*f).to_string())
            .collect();
        let faces = if query.is_empty() {
            [recent, rest].concat()
        } else {
            rest
        };
        for (i, face) in faces.into_iter().enumerate() {
            p = p
                .button(&format!("face-{i}"), &face)
                .on_click(move |s: &mut Self| s.pick(&face));
        }
        p.show_modal();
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
        ui::close_modal();
    }
}

impl Plugin for Picker {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let open = IconButton::new("open", Icon::Smile, "{{TITLE}}").on_click(|s: &mut Self, _| {
            s.query.clear();
            s.show();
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
