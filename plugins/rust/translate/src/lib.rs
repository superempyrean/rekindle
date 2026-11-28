//! Translate, after Vencord's `Translate`.
//!
//! - "Translate" in a message's menu puts the translation under the
//!   message, with the language it was in. "Translate" again on the same
//!   message takes it away, and so does the translation's cross.
//! - The chat-bar button opens a popout to write in. Its translation goes
//!   into the composer at the caret with "Put in message box", and the user
//!   still sends the message.
//!
//! Text goes to Google's public translation endpoint, the one the client's
//! web build's translate plugins use, and nowhere else.

mod lang;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use lang::LANGUAGES;
use rekindle_sdk::actions;
use rekindle_sdk::clipboard;
use rekindle_sdk::components::{Gap, Node, button, column, input, popout, row, select, text};
use rekindle_sdk::decorations;
use rekindle_sdk::http;
use rekindle_sdk::prelude::*;
use rekindle_sdk::slots::{MenuPredicate, UiError};
use rekindle_sdk::tree;

const MENU_ITEM: &str = "translate";
const BUTTON: &str = "compose";
/// Longest text sent in one request. The endpoint takes the text in the
/// URL.
const MAX_CHARS: usize = 2000;

/// A message's translation, as shown under it.
#[derive(Clone)]
struct Shown {
    text: String,
    /// The language the endpoint detected, by name.
    from: String,
}

struct Translate {
    /// Translations shown under messages, by message id.
    shown: BTreeMap<u64, Shown>,
    /// The popout's draft and its target language (an index into
    /// [`LANGUAGES`]).
    draft: String,
    target: u32,
    result: Option<Result<Shown, String>>,
}

/// The translation of `text` into `to` (a language code), and the code of
/// the language the endpoint detected.
fn translate(text: &str, to: &str) -> Result<(String, String), String> {
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={to}&dt=t&q={}",
        encode(text)
    );
    let res = http::get(&url).map_err(|e| format!("couldn't reach the translator: {e:?}"))?;
    if !res.ok() {
        return Err(format!("the translator answered {}", res.status()));
    }
    parse(&res.text())
}

/// The endpoint's answer: `[[[part, original, ...], ...], null, "<from>", ...]`.
fn parse(body: &str) -> Result<(String, String), String> {
    let v: serde_json::Value = serde_json::from_str(body)
        .map_err(|_| "the translator's answer wasn't JSON".to_string())?;
    let parts = v
        .get(0)
        .and_then(|p| p.as_array())
        .ok_or("the translator's answer had no translation")?;
    let text: String = parts
        .iter()
        .filter_map(|p| p.get(0).and_then(|s| s.as_str()))
        .collect();
    let from = v.get(2).and_then(|s| s.as_str()).unwrap_or("").to_string();
    Ok((text, from))
}

/// Percent-encodes `s` for a query string.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// The text a message's translation is made from: its content, else its
/// embeds' titles and descriptions.
fn message_text(m: &Message) -> String {
    if !m.content.trim().is_empty() {
        return m.content.clone();
    }
    m.embeds
        .iter()
        .flat_map(|e| [e.title.clone(), e.description.clone()])
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}

fn clip(s: &str) -> &str {
    match s.char_indices().nth(MAX_CHARS) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

impl Translate {
    fn target_code(i: u32) -> &'static str {
        LANGUAGES.get(i as usize).map_or("en", |l| l.0)
    }

    fn run(text: &str, to: u32) -> Result<Shown, String> {
        let (text, from) = translate(clip(text), Self::target_code(to))?;
        Ok(Shown {
            text,
            from: lang::name(&from).unwrap_or(&from).to_string(),
        })
    }

    fn toggle_message(&mut self, m: &MessageRef) {
        if self.shown.remove(&m.id).is_some() {
            self.redraw(m);
            return;
        }
        let Some(msg) = messages::get(m.channel, m.id) else {
            ui::toast_kind("This message isn't loaded any more.", ToastKind::Warning);
            return;
        };
        let source = message_text(&msg);
        if source.trim().is_empty() {
            ui::toast_kind("This message has no text to translate.", ToastKind::Info);
            return;
        }
        match Self::run(&source, settings::selected("target")) {
            Ok(s) => {
                self.shown.insert(m.id, s);
                self.redraw(m);
            }
            Err(e) => ui::toast_kind(&format!("Translate: {e}"), ToastKind::Error),
        }
    }

    fn redraw(&self, m: &MessageRef) {
        let node = self.shown.get(&m.id).map(|s| accessory(*m, s));
        if let Err(e) = decorations::set_accessory(m, node) {
            warn!("couldn't show a translation: {e:?}");
        }
    }

    fn compose_view(&self) -> Node<Self> {
        let names = LANGUAGES.iter().map(|l| l.1);
        let result: Option<Node<Self>> = match &self.result {
            None => None,
            Some(Err(e)) => Some(text().danger().content(e).into()),
            Some(Ok(s)) => Some(
                column()
                    .gap(Gap::Xs)
                    .child(text().muted().content(&format!("From {}", s.from)))
                    .child(text().content(&s.text))
                    .child(
                        row()
                            .gap(Gap::Xs)
                            .child(
                                button()
                                    .primary()
                                    .id("insert")
                                    .content("Put in message box")
                                    .on_press(|s: &mut Self, _| s.insert()),
                            )
                            .child(
                                button()
                                    .secondary()
                                    .id("copy")
                                    .content("Copy")
                                    .on_press(|s: &mut Self, _| s.copy()),
                            ),
                    )
                    .into(),
            ),
        };
        popout()
            .title("Translate")
            .child(
                input()
                    .multiline()
                    .id("draft")
                    .placeholder("Write something to translate")
                    .value(&self.draft)
                    .autofocus(true)
                    .on_input(|s: &mut Self, t| s.draft = t)
                    .on_submit(|s: &mut Self, _| s.translate_draft()),
            )
            .child(
                row()
                    .gap(Gap::Xs)
                    .child(
                        select()
                            .id("to")
                            .label("Into")
                            .options(names)
                            .selected(f64::from(self.target))
                            .on_change(|s: &mut Self, i| s.target = i),
                    )
                    .child(
                        button()
                            .primary()
                            .id("go")
                            .icon("translate")
                            .content("Translate")
                            .disabled(self.draft.trim().is_empty())
                            .on_press(|s: &mut Self, _| s.translate_draft()),
                    ),
            )
            .child_opt(result)
            .into()
    }

    fn translate_draft(&mut self) {
        if self.draft.trim().is_empty() {
            return;
        }
        self.result = Some(Self::run(&self.draft, self.target));
    }

    fn insert(&mut self) {
        let Some(Ok(s)) = &self.result else { return };
        match actions::insert_text(&s.text) {
            Ok(()) => {
                self.draft.clear();
                self.result = None;
                tree::close_current();
            }
            Err(e) => ui::toast_kind(
                &format!("Couldn't put the translation in the message box: {e:?}"),
                ToastKind::Error,
            ),
        }
    }

    fn copy(&mut self) {
        let Some(Ok(s)) = &self.result else { return };
        match clipboard::write_text(&s.text) {
            Ok(()) => ui::toast_kind("Translation copied", ToastKind::Success),
            Err(e) => ui::toast_kind(&format!("Couldn't copy: {e:?}"), ToastKind::Error),
        }
    }
}

/// What goes under a translated message.
fn accessory(m: MessageRef, s: &Shown) -> Node<Translate> {
    let label = if settings::bool("show-source") && !s.from.is_empty() {
        format!("Translated from {}", s.from)
    } else {
        "Translated".to_string()
    };
    column()
        .gap(Gap::Xs)
        .child(
            row()
                .gap(Gap::Xs)
                .child(text().muted().content(&label))
                .child(
                    button()
                        .icon_only()
                        .id("dismiss")
                        .icon("cross")
                        .label("Hide translation")
                        .on_press(move |t: &mut Translate, _| {
                            t.shown.remove(&m.id);
                            t.redraw(&m);
                        }),
                ),
        )
        .child(text().content(&s.text))
        .into()
}

impl Plugin for Translate {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let item = MenuItem::new(MENU_ITEM, "Translate")
            .icon(Icon::Translate)
            .when(MenuPredicate::HasContent)
            .on_click(|t: &mut Self, click| {
                if let Target::Message(m) = &click.target {
                    t.toggle_message(m);
                }
            });
        if let Err(e) = slots::add(slots::MESSAGE_MENU, item) {
            warn!("no message menu on this client build: {e:?}");
        }
        let open = IconButton::new(BUTTON, Icon::Translate, "Translate").popout(Self::compose_view);
        match slots::add_button(slots::CHAT_BAR, open) {
            Ok(()) | Err(UiError::Unavailable) => {}
            Err(e) => warn!("chat-bar button: {e:?}"),
        }
        Ok(Translate {
            shown: BTreeMap::new(),
            draft: String::new(),
            target: settings::selected("target"),
            result: None,
        })
    }

    fn on_settings_changed(&mut self, key: &str) {
        if key == "target" {
            self.target = settings::selected("target");
        }
        if key == "show-source" {
            let shown: Vec<u64> = self.shown.keys().copied().collect();
            for id in shown {
                if let Some(m) = messages::visible().into_iter().find(|m| m.id == id) {
                    self.redraw(&m);
                }
            }
        }
    }
}

rekindle_sdk::plugin!(Translate);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_endpoints_answer() {
        let body = r#"[[["Hello ","Hola ",null,null,10],["world","mundo",null,null,10]],null,"es",null,null,null,1]"#;
        assert_eq!(parse(body).unwrap(), ("Hello world".into(), "es".into()));
    }

    #[test]
    fn encodes_a_query() {
        assert_eq!(encode("a b&é"), "a%20b%26%C3%A9");
    }
}
