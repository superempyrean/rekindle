// Run with `rekindle test` or `cargo test`. Either starts the simulated client.
use rekindle_test::Preview;

#[test]
fn the_item_is_in_the_message_menu() {
    let p = Preview::reset();
    let slots = p.state()["slots"].to_string();
    assert!(slots.contains("copy-id"), "{slots}");
}
