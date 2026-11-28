//! Text Replace: a `compose` plugin, after Vencord's `TextReplace`.
//!
//! You keep a list of find/replace rules in its settings panel. Each rule is a
//! plain string or a regex (`$1`-style capture references in the
//! replacement). Rules run in order on every message *you* send, just before
//! it goes out: the host hands this plugin your draft through `on-compose`
//! and sends whatever comes back. It never sees anyone else's messages, and
//! it can't send anything on its own.

use regex_lite::Regex;
use rekindle_sdk::components::{Node, button, input, page, separator, switch, text};
use rekindle_sdk::prelude::*;

const PANEL: &str = "settings";
const MAX_RULES: usize = 32;
const KEY: &str = "rules";
/// Field and record separators for storage (stripped from typed values).
const FS: char = '\u{1f}';
const RS: char = '\u{1e}';

#[derive(Clone, Debug, Default, PartialEq)]
struct Rule {
    find: String,
    replace: String,
    regex: bool,
}

/// A rule plus, for a regex rule, its compiled pattern or compile error.
struct Compiled {
    rule: Rule,
    re: Option<Result<Regex, String>>,
}

impl Compiled {
    fn new(rule: Rule) -> Self {
        let re = (rule.regex && !rule.find.is_empty())
            .then(|| Regex::new(&rule.find).map_err(|e| e.to_string()));
        Self { rule, re }
    }

    fn apply(&self, text: &str) -> String {
        if self.rule.find.is_empty() {
            return text.to_string();
        }
        match &self.re {
            Some(Ok(re)) => re
                .replace_all(text, self.rule.replace.as_str())
                .into_owned(),
            Some(Err(_)) => text.to_string(),
            None => text.replace(&self.rule.find, &self.rule.replace),
        }
    }

    fn error(&self) -> Option<&str> {
        match &self.re {
            Some(Err(e)) => Some(e),
            _ => None,
        }
    }
}

struct TextReplace {
    rules: Vec<Compiled>,
}

fn decode(s: &str) -> Vec<Rule> {
    s.split(RS)
        .filter(|r| !r.is_empty())
        .filter_map(|r| {
            let mut f = r.split(FS);
            Some(Rule {
                find: f.next()?.into(),
                replace: f.next()?.into(),
                regex: f.next()? == "1",
            })
        })
        .take(MAX_RULES)
        .collect()
}

fn encode(rules: &[Rule]) -> String {
    rules
        .iter()
        .map(|r| {
            format!(
                "{}{FS}{}{FS}{}",
                r.find,
                r.replace,
                if r.regex { "1" } else { "0" }
            )
        })
        .collect::<Vec<_>>()
        .join(&RS.to_string())
}

/// Strip the separators so a typed value can't corrupt storage.
fn clean(s: &str) -> String {
    s.chars().filter(|&c| c != FS && c != RS).collect()
}

impl TextReplace {
    fn save(&self) {
        let rules: Vec<Rule> = self.rules.iter().map(|c| c.rule.clone()).collect();
        if let Err(e) = storage::set(KEY, encode(&rules)) {
            ui::toast_kind(&format!("Couldn't save rules: {e:?}"), ToastKind::Error);
        }
    }

    fn page(&self) -> Node<Self> {
        let mut p = page().title("Text Replace").child(text().content(
            "Rules run top to bottom on messages you send. Regex rules use $1, $2, ... for capture groups.",
        ));
        for (i, c) in self.rules.iter().enumerate() {
            p = p
                .child(text().heading().content(&format!("Rule {}", i + 1)))
                .child(
                    input()
                        .id(&format!("find-{i}"))
                        .label("Find")
                        .value(&c.rule.find)
                        .placeholder("text or pattern")
                        .on_input(move |s: &mut Self, t| s.edit(i, |r| r.find = clean(&t))),
                )
                .child(
                    input()
                        .id(&format!("replace-{i}"))
                        .label("Replace")
                        .value(&c.rule.replace)
                        .placeholder("replacement")
                        .on_input(move |s: &mut Self, t| s.edit(i, |r| r.replace = clean(&t))),
                )
                .child(
                    switch()
                        .id(&format!("regex-{i}"))
                        .label("Regex")
                        .on(c.rule.regex)
                        .on_change(move |s: &mut Self, on| s.edit(i, |r| r.regex = on)),
                );
            if let Some(e) = c.error() {
                p = p.child(
                    text()
                        .danger()
                        .content(&format!("Invalid regex, rule skipped: {e}")),
                );
            }
            p = p.child(
                button()
                    .id(&format!("delete-{i}"))
                    .label("Delete rule")
                    .on_press(move |s: &mut Self, _| {
                        if i < s.rules.len() {
                            s.rules.remove(i);
                            s.save();
                        }
                    }),
            );
        }
        if self.rules.len() < MAX_RULES {
            p = p
                .child(separator())
                .child(
                    button()
                        .id("add")
                        .label("Add rule")
                        .on_press(|s: &mut Self, _| {
                            if s.rules.len() < MAX_RULES {
                                s.rules.push(Compiled::new(Rule::default()));
                                s.save();
                            }
                        }),
                );
        }
        p.into()
    }

    /// Changes rule `i` and saves the rules.
    fn edit(&mut self, i: usize, f: impl FnOnce(&mut Rule)) {
        if i < self.rules.len() {
            self.set(i, f);
            self.save();
        }
    }

    fn set(&mut self, i: usize, f: impl FnOnce(&mut Rule)) {
        let mut rule = self.rules[i].rule.clone();
        f(&mut rule);
        self.rules[i] = Compiled::new(rule);
    }
}

impl Plugin for TextReplace {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let rules = decode(&storage::get(KEY).unwrap_or_default())
            .into_iter()
            .map(Compiled::new)
            .collect();
        let me = Self { rules };
        ui::page(PANEL, Self::page);
        Ok(me)
    }

    fn on_compose(&mut self, draft: &Draft) -> ComposeResult {
        let out = self
            .rules
            .iter()
            .fold(draft.text.clone(), |t, c| c.apply(&t));
        if out == draft.text {
            ComposeResult::Keep
        } else {
            compose::replace(out)
        }
    }
}

rekindle_sdk::plugin!(TextReplace);
