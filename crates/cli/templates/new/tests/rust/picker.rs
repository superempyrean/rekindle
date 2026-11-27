// Run with `rekindle test` or `cargo test`. Either starts the simulated client.
use rekindle_test::{Preview, Value, json};

/// Open the picker from the chat bar, on the channel the preview shows, and
/// pick the face on button `i`.
fn pick(p: &Preview, i: usize) {
    let slot = "chat-bar.button";
    let target: Value = p.state()["slots"]["targets"][slot]["target"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    p.click_on("open", Some(slot), target);
    p.ui("picker", &format!("face-{i}"), json!({ "kind": "clicked" }));
}

#[test]
fn picking_a_face_puts_it_in_the_composer() {
    let p = Preview::reset();
    pick(&p, 0);
    assert_eq!(p.state()["client"]["composer"], "(^_^)");
}

#[test]
fn the_face_picked_last_comes_first() {
    let p = Preview::reset();
    pick(&p, 1);
    assert_eq!(p.storage()["recent"], "(T_T)");
    // It survives a restart.
    p.reload();
    pick(&p, 0);
    assert_eq!(p.storage()["recent"], "(T_T)");
}
