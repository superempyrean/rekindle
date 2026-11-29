//! Platform Indicators, after Vencord's `PlatformIndicators`: small icons
//! after names showing which devices someone is on, from presence.
//!
//! Keyed decorations (pushed from `presence` events) plus a setting from the
//! manifest's schema that picks where they appear.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_sdk::decorations::{self, Decoration, MEMBER_LIST_TRAILING, NAME_BADGE};
use rekindle_sdk::prelude::*;
use rekindle_sdk::users::{ClientStatus, Presence};

struct PlatformIndicators {
    /// Where the badges go, from the setting.
    kinds: Vec<&'static str>,
    /// The statuses each user's badge was last set from, so a presence
    /// that changes nothing sets nothing.
    shown: BTreeMap<u64, Shown>,
}

/// "online" -> green, "idle" -> amber, "dnd" -> red.
fn status_color(s: &str) -> Color {
    match s {
        "idle" => Color::rgb(0xf0, 0xb2, 0x32),
        "dnd" => Color::rgb(0xf2, 0x3f, 0x43),
        _ => Color::rgb(0x23, 0xa5, 0x5a),
    }
}

/// The platforms `cs` shows the user on, in the order the icons go:
/// desktop, mobile, web.
fn platforms(cs: &ClientStatus) -> Vec<(&'static str, &str, Icon)> {
    [
        ("Desktop", cs.desktop.as_str(), Icon::Screen),
        ("Mobile", cs.mobile.as_str(), Icon::Mobile),
        ("Web", cs.web.as_str(), Icon::Browser),
    ]
    .into_iter()
    .filter(|(_, s, _)| !s.is_empty() && *s != "offline")
    .collect()
}

fn status_name(s: &str) -> &str {
    match s {
        "online" => "Online",
        "idle" => "Idle",
        "dnd" => "Do Not Disturb",
        other => other,
    }
}

/// One decoration: the first platform's icon in its status's colour, and
/// how many others there are. The tooltip names each.
fn decoration(cs: &ClientStatus) -> Option<Decoration> {
    let on = platforms(cs);
    let (_, first_status, icon) = *on.first()?;
    let tooltip = on
        .iter()
        .map(|(n, s, _)| format!("{n}: {}", status_name(s)))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut d = Decoration::icon(icon)
        .tooltip(&tooltip)
        .color(status_color(first_status));
    if on.len() > 1 {
        d = d.with_text(&format!("+{}", on.len() - 1));
    }
    Some(d)
}

/// Where the icons go. A name badge is after the user's name in messages,
/// the member list and profiles, so it covers the member list too.
fn kinds() -> Vec<&'static str> {
    match settings::selected("where") {
        1 => vec![MEMBER_LIST_TRAILING],
        _ => vec![NAME_BADGE],
    }
}

/// The statuses a badge is made from: desktop, mobile and web.
type Shown = [String; 3];

fn shown(cs: &ClientStatus) -> Shown {
    [cs.desktop.clone(), cs.mobile.clone(), cs.web.clone()]
}

impl PlatformIndicators {
    /// Badge `p`'s user, unless the badge already shows these statuses.
    fn apply(&mut self, p: &Presence) {
        let now = shown(&p.client_status);
        if self.shown.get(&p.user) == Some(&now) {
            return;
        }
        let d = decoration(&p.client_status);
        for k in &self.kinds {
            if let Err(e) = decorations::set(k, p.user, d.clone()) {
                debug!("couldn't decorate user {} in {k}: {e:?}", p.user);
            }
        }
        self.shown.insert(p.user, now);
    }

    fn refresh_all(&mut self) {
        self.kinds = kinds();
        self.shown.clear();
        decorations::clear(NAME_BADGE);
        decorations::clear(MEMBER_LIST_TRAILING);
        // Everyone the client has loaded in any guild.
        let mut seen = BTreeSet::new();
        for g in state::guild_ids() {
            for m in users::loaded_members(g, 1000).0 {
                if seen.insert(m.user)
                    && let Some(p) = users::presence(m.user, None)
                {
                    self.apply(&p);
                }
            }
        }
    }
}

impl Plugin for PlatformIndicators {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        events::subscribe(&[EventKind::Presence]);
        let mut me = PlatformIndicators {
            kinds: Vec::new(),
            shown: BTreeMap::new(),
        };
        me.refresh_all();
        Ok(me)
    }

    /// A reconnect replays a user's presences in one batch: the last one
    /// is the one that counts.
    fn on_events(&mut self, events: Vec<Event>) {
        let mut last = BTreeMap::new();
        for e in events {
            if let Event::Presence(p) = e {
                last.insert(p.user, p);
            }
        }
        for p in last.values() {
            self.apply(p);
        }
    }

    fn on_settings_changed(&mut self, key: &str) {
        if key == "where" {
            self.refresh_all();
        }
    }
}

rekindle_sdk::plugin!(PlatformIndicators);
