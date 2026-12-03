use rekindle_plugin_host::MockBackend;
use rekindle_plugin_host::settings::SettingValue;
use rekindle_plugin_host::testing::Harness;

const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/rust/collapse-sidebar"
);

fn hidden(h: &Harness, surface: &str) -> bool {
    h.backend()
        .surface_style(surface)
        .is_some_and(|(_, s)| s.hidden)
}

#[test]
fn the_header_button_collapses_both_lists_and_shows_them_again() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    assert!(!hidden(&h, "guild-list"));
    let items = h.slot_items("channel.toolbar");
    assert_eq!(items.len(), 1);
    let here = h.current_channel();
    h.click_slot("collapse", here.clone());
    assert!(hidden(&h, "guild-list") && hidden(&h, "channel-list"));
    h.click_slot("collapse", here);
    assert!(!hidden(&h, "guild-list") && !hidden(&h, "channel-list"));
}

#[test]
fn the_keybind_collapses_and_the_state_survives_a_restart() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    h.keybind("toggle");
    assert_eq!(h.stored("collapsed").as_deref(), Some("true"));
    h.restart().unwrap();
    assert!(hidden(&h, "guild-list") && hidden(&h, "channel-list"));
}

#[test]
fn only_the_lists_the_settings_name_collapse() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    h.set_setting("servers", SettingValue::Boolean(false));
    h.keybind("toggle");
    assert!(!hidden(&h, "guild-list"));
    assert!(hidden(&h, "channel-list"));
}

#[test]
fn unloading_shows_the_lists() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    h.keybind("toggle");
    h.stop().unwrap();
    assert!(!hidden(&h, "guild-list") && !hidden(&h, "channel-list"));
}

#[test]
fn without_a_channel_header_only_the_server_list_collapses() {
    let mut b = MockBackend::new();
    b.set_slot_available("channel.toolbar", false);
    let mut h = Harness::builder(PLUGIN).backend(b).start().unwrap();
    h.click_slot("collapse", h.current_channel());
    assert!(hidden(&h, "guild-list"));
    assert!(!hidden(&h, "channel-list"));
}
