use rekindle_plugin_host::api::{ClientStatus, Event, Presence};
use rekindle_plugin_host::backend::fixtures::{ALICE, BOT, CAROL};
use rekindle_plugin_host::model::Icon;
use rekindle_plugin_host::settings::SettingValue;
use rekindle_plugin_host::testing::Harness;

const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/rust/platform-indicators"
);

fn presence(user: u64, desktop: &str, mobile: &str, web: &str) -> Presence {
    Presence {
        user,
        status: "online".into(),
        client_status: ClientStatus {
            desktop: desktop.into(),
            mobile: mobile.into(),
            web: web.into(),
            embedded: String::new(),
        },
        activities: vec![],
    }
}

#[test]
fn decorates_everyone_loaded_at_start() {
    let h = Harness::for_crate(PLUGIN).unwrap();
    // Alice: desktop + mobile; the bot: web only.
    let a = h.decoration("user.name-badge", ALICE).expect("alice");
    assert_eq!(
        (a.icon, a.text.as_deref()),
        (Some(Icon::Screen), Some("+1"))
    );
    assert_eq!(a.tooltip.as_deref(), Some("Desktop: Online · Mobile: Idle"));
    // The default setting puts badges on names everywhere, which covers the
    // member list; the bot is on the web, so its icon is the browser.
    assert_eq!(
        h.decoration("user.name-badge", BOT).unwrap().icon,
        Some(Icon::Browser)
    );
    assert!(h.decoration("user.name-badge", CAROL).is_some());
}

#[test]
fn follows_presence_updates() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    h.presence(presence(CAROL, "", "online", ""));
    assert_eq!(
        h.decoration("user.name-badge", CAROL).unwrap().icon,
        Some(Icon::Mobile)
    );
    h.presence(presence(CAROL, "", "", ""));
    assert!(
        h.decoration("user.name-badge", CAROL).is_none(),
        "offline everywhere"
    );
}

/// A reconnect replays presences in one batch, several of each user.
#[test]
fn a_burst_of_presences_badges_everyone() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    let users = 9_000_000u64..9_000_100;
    let rounds = ["online", "idle", "dnd", "", "online"];
    let burst = (0..500)
        .map(|i| {
            let u = users.start + i % 100;
            let mobile = rounds[(i / 100) as usize % rounds.len()];
            Event::Presence(presence(u, "", mobile, ""))
        })
        .chain(
            users
                .clone()
                .map(|u| Event::Presence(presence(u, "online", "", ""))),
        )
        .collect();
    h.events(burst);
    h.assert_active();
    for u in users {
        assert_eq!(
            h.decoration("user.name-badge", u).map(|d| d.icon),
            Some(Some(Icon::Screen)),
            "{u}"
        );
    }
}

#[test]
fn the_setting_picks_where_they_show() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    assert_eq!(
        h.setting("where"),
        Some(SettingValue::Selected(0)),
        "manifest default: By names everywhere"
    );
    h.set_setting("where", SettingValue::Selected(1));
    assert!(h.decorations("user.name-badge").is_empty());
    assert!(!h.decorations("member-list.trailing").is_empty());
}
