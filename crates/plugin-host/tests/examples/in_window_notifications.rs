use rekindle_plugin_host::backend::ClientBackend;
use rekindle_plugin_host::settings::SettingValue;
use rekindle_plugin_host::testing::Harness;

const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/rust/in-window-notifications"
);

fn hidden(h: &Harness) -> String {
    h.backend()
        .tweaks()
        .into_iter()
        .find(|t| t.id == "hide-os-notifications")
        .unwrap()
        .value
}

#[test]
fn the_clients_notifications_are_hidden_only_when_asked() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    assert_eq!(hidden(&h), "false");
    h.set_setting("hide-os-notifications", SettingValue::Boolean(true));
    assert_eq!(hidden(&h), "true");
    h.set_setting("hide-os-notifications", SettingValue::Boolean(false));
    assert_eq!(hidden(&h), "false");
    h.set_setting("hide-os-notifications", SettingValue::Boolean(true));
    h.stop().unwrap();
    assert_eq!(hidden(&h), "false");
}
