//! Plugins' keybinds, for a platform that reads the keys pressed in the
//! client's window.
//!
//! The platform calls [`offer`] with the client's own bindings before the
//! plugins start. Without it, `register-keybind` fails with `unavailable`.
//! A plugin's default is bound unless the client binds the same keys, or
//! another plugin bound them first. Such a keybind is registered but left
//! unbound, and the clash goes to the plugin's log as a warning. The
//! platform reads what is bound with [`bound`], matches each key press
//! against it with [`Combo::matches`], and queues `Click::Keybind` for a
//! press it takes.

use std::fmt;
use std::sync::Mutex;

/// A key with its modifiers. `key` is lowercase: `k`, `4`, `f4`, or a name
/// from the client's notation such as `up` or `/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
    pub key: String,
}

impl Combo {
    /// The host's notation, which `register-keybind` validated:
    /// `Ctrl+Shift+K`, modifiers then one key.
    pub fn parse(text: &str) -> Option<Combo> {
        Self::from_parts(text.split('+'), |m| match m {
            "Ctrl" => Some(Mod::Ctrl),
            "Shift" => Some(Mod::Shift),
            "Alt" => Some(Mod::Alt),
            "Meta" | "Cmd" => Some(Mod::Meta),
            _ => None,
        })
    }

    /// The client's notation: `mod+shift+k` in its keybind table, or GPUI's
    /// `secondary-shift-m`. `mod` and `secondary` are Ctrl on Windows and
    /// Linux.
    pub fn parse_client(text: &str) -> Option<Combo> {
        // The separator is what follows the first modifier's name.
        let first = text
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(text.len());
        let sep = match text[first..].chars().next() {
            Some(c @ ('+' | '-')) if first > 0 => c,
            _ => return Self::from_parts(std::iter::once(text), |_| None),
        };
        // In `mod++` and `ctrl--` the key is the separator.
        let doubled = [sep, sep].iter().collect::<String>();
        let (head, key) = match text.strip_suffix(doubled.as_str()) {
            Some(h) => (h, sep.to_string()),
            None => match text.rsplit_once(sep) {
                Some((h, k)) => (h, k.to_string()),
                None => ("", text.to_string()),
            },
        };
        let parts = head
            .split(sep)
            .filter(|p| !p.is_empty())
            .chain(std::iter::once(key.as_str()));
        Self::from_parts(parts, |m| match m {
            "mod" | "ctrl" | "secondary" | "control" => Some(Mod::Ctrl),
            "shift" => Some(Mod::Shift),
            "alt" | "option" => Some(Mod::Alt),
            "meta" | "cmd" | "super" | "win" => Some(Mod::Meta),
            _ => None,
        })
    }

    fn from_parts<'a>(
        parts: impl Iterator<Item = &'a str>,
        modifier: impl Fn(&str) -> Option<Mod>,
    ) -> Option<Combo> {
        let parts: Vec<&str> = parts.collect();
        let (key, mods) = parts.split_last()?;
        let mut c = Combo {
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
            key: key_name(key)?,
        };
        for m in mods {
            match modifier(m)? {
                Mod::Ctrl => c.ctrl = true,
                Mod::Shift => c.shift = true,
                Mod::Alt => c.alt = true,
                Mod::Meta => c.meta = true,
            }
        }
        Some(c)
    }

    /// Whether a key press is this combo: `key` as [`Combo::key`] names it,
    /// and the modifiers held.
    #[expect(clippy::fn_params_excessive_bools, reason = "the four modifiers")]
    pub fn matches(&self, key: &str, ctrl: bool, shift: bool, alt: bool, meta: bool) -> bool {
        self.key == key
            && self.ctrl == ctrl
            && self.shift == shift
            && self.alt == alt
            && self.meta == meta
    }
}

/// The host's notation.
impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.shift, "Shift"),
            (self.alt, "Alt"),
            (self.meta, "Meta"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        let mut k = self.key.chars();
        match k.next() {
            Some(first) => write!(f, "{}{}", first.to_ascii_uppercase(), k.as_str()),
            None => Ok(()),
        }
    }
}

enum Mod {
    Ctrl,
    Shift,
    Alt,
    Meta,
}

/// A key's name, lowercase, with the client's aliases folded: `return` is
/// `enter`, `escape` is `esc`, `plus` is `=`'s key.
fn key_name(k: &str) -> Option<String> {
    if k.is_empty() || k.len() > 12 {
        return None;
    }
    let k = k.to_ascii_lowercase();
    Some(
        match k.as_str() {
            "return" => "enter",
            "escape" => "esc",
            "plus" => "=",
            "minus" => "-",
            "space" | "spacebar" => " ",
            other => other,
        }
        .to_string(),
    )
}

/// A plugin's keybind as registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keybind {
    pub plugin: String,
    pub id: String,
    pub label: String,
    /// The keys it is bound to, or `None` when it has no default or its
    /// default clashed.
    pub combo: Option<Combo>,
}

#[derive(Default)]
struct State {
    /// The client's bindings, each with the name of what it does.
    client: Option<Vec<(Combo, String)>>,
    keybinds: Vec<Keybind>,
    /// Clashes not yet logged, as (plugin, message).
    reports: Vec<(String, String)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    client: None,
    keybinds: Vec::new(),
    reports: Vec::new(),
});

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// Offer keybinds, with the client's own bindings: each combo and the name
/// of the client's action. Calling it again replaces the client's list.
pub fn offer(client: Vec<(Combo, String)>) {
    with(|s| s.client = Some(client));
}

/// Register a plugin's keybind, or update its label and default. Returns
/// false when keybinds aren't offered.
pub(crate) fn register(plugin: &str, id: &str, label: &str, default: Option<&str>) -> bool {
    with(|s| {
        let Some(client) = &s.client else {
            return false;
        };
        s.keybinds.retain(|k| !(k.plugin == plugin && k.id == id));
        let wanted = default.and_then(Combo::parse);
        let clash = wanted.as_ref().and_then(|c| {
            client
                .iter()
                .find(|(k, _)| k == c)
                .map(|(_, name)| format!("the client's {name}"))
                .or_else(|| {
                    s.keybinds
                        .iter()
                        .find(|k| k.combo.as_ref() == Some(c))
                        .map(|k| format!("{}'s keybind `{}`", k.plugin, k.id))
                })
        });
        let combo = match (wanted, clash) {
            (Some(c), Some(owner)) => {
                s.reports.push((
                    plugin.to_string(),
                    format!("keybind `{id}` left unbound: {c} is already {owner}"),
                ));
                None
            }
            (c, None) => c,
            (None, Some(_)) => None,
        };
        s.keybinds.push(Keybind {
            plugin: plugin.to_string(),
            id: id.to_string(),
            label: label.to_string(),
            combo,
        });
        true
    })
}

pub(crate) fn unregister(plugin: &str, id: &str) {
    with(|s| s.keybinds.retain(|k| !(k.plugin == plugin && k.id == id)));
}

pub(crate) fn plugin_unloaded(plugin: &str) {
    with(|s| s.keybinds.retain(|k| k.plugin != plugin));
}

/// The clashes found since the last call, as (plugin, message).
pub(crate) fn take_reports() -> Vec<(String, String)> {
    with(|s| std::mem::take(&mut s.reports))
}

/// Every plugin keybind, bound or not, in the order they were registered.
pub fn all() -> Vec<Keybind> {
    with(|s| s.keybinds.clone())
}

/// The plugin keybind bound to a key press, as (plugin, id).
#[expect(clippy::fn_params_excessive_bools, reason = "the four modifiers")]
pub fn bound(
    key: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    meta: bool,
) -> Option<(String, String)> {
    with(|s| {
        s.keybinds
            .iter()
            .find(|k| {
                k.combo
                    .as_ref()
                    .is_some_and(|c| c.matches(key, ctrl, shift, alt, meta))
            })
            .map(|k| (k.plugin.clone(), k.id.clone()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_notations_parse_to_the_same_combo() {
        let host = Combo::parse("Ctrl+Shift+T").unwrap();
        assert_eq!(Combo::parse_client("mod+shift+t"), Some(host.clone()));
        assert_eq!(Combo::parse_client("secondary-shift-t"), Some(host.clone()));
        assert_eq!(host.to_string(), "Ctrl+Shift+T");
        assert_eq!(Combo::parse_client("alt+up").unwrap().to_string(), "Alt+Up");
        assert_eq!(Combo::parse_client("mod+plus").unwrap().key, "=");
        assert_eq!(Combo::parse_client("ctrl-+").unwrap().key, "+");
        assert_eq!(Combo::parse_client("f1").unwrap().key, "f1");
        assert_eq!(Combo::parse_client("hyper+k"), None);
    }

    /// One test, since the state is the process's.
    #[test]
    fn a_default_the_client_or_another_plugin_binds_is_left_unbound() {
        assert!(!register("a", "x", "X", Some("Ctrl+K")));
        offer(vec![(
            Combo::parse_client("mod+k").unwrap(),
            "QUICKSWITCHER_SHOW".into(),
        )]);
        assert!(register("a", "switch", "Switch", Some("Ctrl+K")));
        assert!(register("a", "one", "One", Some("Ctrl+Shift+Y")));
        assert!(register("b", "two", "Two", Some("Ctrl+Shift+Y")));
        assert!(register("b", "none", "None", None));
        let registered = all();
        assert_eq!(registered.len(), 4);
        assert_eq!(registered[0].combo, None);
        assert_eq!(registered[1].combo, Combo::parse("Ctrl+Shift+Y"));
        assert_eq!(registered[2].combo, None);
        let reports = take_reports();
        assert_eq!(
            reports,
            vec![
                (
                    "a".to_string(),
                    "keybind `switch` left unbound: Ctrl+K is already the client's QUICKSWITCHER_SHOW"
                        .to_string()
                ),
                (
                    "b".to_string(),
                    "keybind `two` left unbound: Ctrl+Shift+Y is already a's keybind `one`"
                        .to_string()
                ),
            ]
        );
        assert!(take_reports().is_empty());
        assert_eq!(
            bound("y", true, true, false, false),
            Some(("a".to_string(), "one".to_string()))
        );
        assert_eq!(bound("y", true, false, false, false), None);
        plugin_unloaded("a");
        assert_eq!(bound("y", true, true, false, false), None);
        unregister("b", "none");
        assert_eq!(all().len(), 1);
    }
}
