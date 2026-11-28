use rekindle_plugin_host::backend::ClientBackend;
use rekindle_plugin_host::testing::Harness;

const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/rust/stay-in-calls"
);

fn tweak(h: &Harness) -> String {
    h.backend()
        .tweaks()
        .into_iter()
        .find(|t| t.id == "disable-call-idle")
        .unwrap()
        .value
}

#[test]
fn the_tweak_is_on_while_the_plugin_runs() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    assert_eq!(tweak(&h), "true");
    h.stop().unwrap();
    assert_eq!(tweak(&h), "false");
}
