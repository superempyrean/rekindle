use rekindle_plugin_host::MockBackend;
use rekindle_plugin_host::api::{CommandReply, OptionValue, Target};
use rekindle_plugin_host::model::{
    Mods, PropValue, SLOT_CHAT_BAR_BUTTON, SLOT_EXPRESSION_PICKER_TAB, Selector, SlotItem,
    TreeValue, TreeView,
};
use rekindle_plugin_host::testing::Harness;

const PLUGIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/rust/kaomoji");
const FACE: &str = "row[variant=tile] button[variant=ghost]";
const STAR: &str = "row[variant=tile] button[icon=star]";

fn picker(h: &Harness) -> TreeView {
    h.tree("kaomoji").expect("the picker is open")
}

fn all<'a>(v: &'a TreeView, selector: &str) -> Vec<&'a TreeView> {
    v.select_all(&Selector::parse(selector).unwrap())
}

/// The faces in the grid, in order.
fn faces(h: &Harness) -> Vec<String> {
    all(&picker(h), FACE)
        .iter()
        .map(|b| b.text_content())
        .collect()
}

/// The tab picked.
fn tab(h: &Harness) -> Option<String> {
    let p = picker(h);
    let tabs = p.select(&Selector::parse("tabs#category").unwrap())?;
    tabs.prop("value")
        .and_then(PropValue::as_text)
        .map(String::from)
}

fn texts(h: &Harness) -> Vec<String> {
    all(&picker(h), "text")
        .iter()
        .map(|t| t.text_content())
        .collect()
}

fn composer(h: &Harness) -> String {
    h.backend().world.composer.clone()
}

fn open(h: &mut Harness) {
    let here = h.current_channel();
    h.click_slot("open", here);
}

#[test]
fn registers_a_button_a_keybind_and_a_command() {
    let h = Harness::for_crate(PLUGIN).unwrap();
    assert!(
        matches!(&h.slot_items(SLOT_CHAT_BAR_BUTTON)[..], [SlotItem::IconButton { id, tooltip, .. }] if id == "open" && tooltip == "Kaomoji")
    );
    assert_eq!(h.keybinds().len(), 1);
    assert_eq!(h.slash_commands()[0].name, "kaomoji");
}

#[test]
fn the_button_opens_a_popout_with_a_search_field() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    let p = picker(&h);
    assert_eq!(p.component, "popout");
    let search = p.select(&Selector::parse("input#search").unwrap()).unwrap();
    assert!(search.listens.iter().any(|l| l == "input"));
    assert_eq!(search.prop("autofocus"), Some(&PropValue::Flag(true)));
    // Backends without popouts draw it as a modal.
    assert_eq!(h.modal().unwrap().title, "Kaomoji");
}

#[test]
fn picking_a_face_inserts_it_and_closes_the_picker() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    // Nothing used yet: the first category, not the empty recent list.
    assert_eq!(tab(&h).as_deref(), Some("Happy"));
    let first = faces(&h)[0].clone();
    h.press(FACE);
    assert_eq!(composer(&h), first);
    assert!(h.tree("kaomoji").is_none());
    assert!(h.modal().is_none());

    // Next time it opens on the recently used faces.
    open(&mut h);
    assert_eq!(tab(&h).as_deref(), Some("Recently used"));
    assert_eq!(faces(&h), vec![first.clone()]);

    // And they survive a restart.
    h.restart().unwrap();
    open(&mut h);
    assert_eq!(faces(&h), vec![first]);
}

#[test]
fn shift_click_keeps_the_picker_open() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    let first = faces(&h)[0].clone();
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    h.press_with(FACE, shift);
    h.press_with(FACE, shift);
    assert_eq!(composer(&h), format!("{first}{first}"));
    assert!(h.tree("kaomoji").is_some());
}

#[test]
fn categories_and_search() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    h.change("#category", TreeValue::Text("Shrug".into()));
    assert!(faces(&h).contains(&r"¯\_(ツ)_/¯".to_string()));

    // Searching hides the categories and searches all of them.
    h.type_into("#search", "table flip");
    assert!(tab(&h).is_none());
    let found = faces(&h);
    assert!(
        !found.is_empty() && found.iter().all(|f| f.contains('┻')),
        "{found:?}"
    );
    // A category name matches too.
    h.type_into("#search", "anim");
    assert!(faces(&h).contains(&"ʕ •ᴥ•ʔ".to_string()));

    h.type_into("#search", "zzzzzz");
    assert!(faces(&h).is_empty());
    assert!(texts(&h).iter().any(|t| t.contains("No kaomoji")));
}

#[test]
fn a_star_pins_a_face() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    let first = faces(&h)[0].clone();
    h.press(STAR);
    let star = picker(&h);
    let star = all(&star, STAR)[0];
    assert_eq!(star.prop("active"), Some(&PropValue::Flag(true)));
    assert_eq!(star.prop("label"), Some(&PropValue::Text("Unpin".into())));
    h.change("#category", TreeValue::Text("Pinned".into()));
    assert_eq!(faces(&h), vec![first.clone()]);
    assert_eq!(h.stored("pinned").as_deref(), Some(first.as_str()));

    // Unpinned, the tab is empty again.
    h.press(STAR);
    assert!(faces(&h).is_empty());
    assert!(texts(&h).iter().any(|t| t.contains("star")));
}

#[test]
fn the_users_own_faces_are_added_and_found() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    // Enter adds it.
    h.type_into("#draft", "(=^･ω･^=)\n");
    assert!(texts(&h).iter().any(|t| t == "Added (=^･ω･^=)"));
    let draft = picker(&h);
    let draft = draft.select(&Selector::parse("#draft").unwrap()).unwrap();
    assert_eq!(draft.prop("value"), Some(&PropValue::Text(String::new())));
    // So does the button, with what was typed before it.
    h.type_into("#draft", "(o_O)");
    h.press("#add");
    assert_eq!(h.stored("custom").as_deref(), Some("(=^･ω･^=)\n(o_O)"));
    h.type_into("#search", "=^");
    assert_eq!(faces(&h)[0], "(=^･ω･^=)");
}

#[test]
fn only_what_changed_is_sent() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    let before = picker(&h);
    h.change("#category", TreeValue::Text("Shrug".into()));
    let after = picker(&h);
    // The search field is the same node, so it keeps its focus and caret.
    let node = |v: &TreeView| v.select(&Selector::parse("#search").unwrap()).unwrap().node;
    assert_eq!(node(&before), node(&after));
}

#[test]
fn dismissing_the_picker_frees_it() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    open(&mut h);
    h.dismiss("kaomoji");
    assert!(h.tree("kaomoji").is_none());
    assert!(h.modal().is_none());
    // It opens again from the button.
    open(&mut h);
    assert!(h.tree("kaomoji").is_some());
}

#[test]
fn the_keybind_opens_the_picker() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    h.keybind("open");
    assert_eq!(h.modal().unwrap().title, "Kaomoji");
}

#[test]
fn slash_command_with_autocomplete() {
    let mut h = Harness::for_crate(PLUGIN).unwrap();
    let suggested = h.autocomplete("kaomoji", "search", "shrug");
    assert!(suggested.iter().any(|(_, v)| v == r"¯\_(ツ)_/¯"));
    // A picked suggestion arrives as the face itself.
    let reply = h.slash(
        "kaomoji",
        vec![("search", OptionValue::Text(suggested[1].1.clone()))],
    );
    assert!(matches!(reply, CommandReply::Insert(ref f) if *f == suggested[1].1));
    // A word inserts the first match.
    assert!(
        matches!(h.slash("kaomoji", vec![("search", OptionValue::Text("bear".into()))]), CommandReply::Insert(f) if f.contains('ᴥ'))
    );
    assert!(matches!(
        h.slash("kaomoji", vec![("search", OptionValue::Text("qqq".into()))]),
        CommandReply::Local(_)
    ));
    // Both count as used.
    open(&mut h);
    assert_eq!(faces(&h).len(), 2);
}

/// A harness on a client with an emoji picker that takes tabs.
fn with_picker() -> Harness {
    let mut b = MockBackend::new();
    b.set_slot_available(SLOT_EXPRESSION_PICKER_TAB, true);
    Harness::builder(PLUGIN).backend(b).start().unwrap()
}

#[test]
fn a_tab_in_the_emoji_picker_replaces_the_chat_bar_button() {
    let mut h = with_picker();
    eprintln!("LOG: {}", h.log_text());
    assert!(
        matches!(&h.slot_items(SLOT_EXPRESSION_PICKER_TAB)[..], [SlotItem::ListItem { id, title }] if id == "kaomoji" && title == "Kaomoji")
    );
    assert!(h.slot_items(SLOT_CHAT_BAR_BUTTON).is_empty());
    // The body is there before the tab is first picked.
    assert_eq!(picker(&h).component, "column");
    assert!(h.panel("kaomoji").is_some());
    let first = faces(&h)[0].clone();
    h.click_slot("kaomoji", Target::None);
    assert_eq!(faces(&h)[0], first);

    // A face goes in the composer, and the tab stays, with the face under
    // Recently used.
    h.press(FACE);
    assert_eq!(composer(&h), first);
    assert!(h.modal().is_none());
    h.change("#category", TreeValue::Text("Recently used".into()));
    assert_eq!(faces(&h), vec![first]);
}

#[test]
fn works_without_the_chat_bar_button() {
    let mut b = MockBackend::new();
    b.set_slot_available(SLOT_CHAT_BAR_BUTTON, false);
    let mut h = Harness::builder(PLUGIN).backend(b).start().unwrap();
    h.assert_active();
    assert!(h.log_text().contains("no chat-bar button"));
    h.keybind("open");
    assert_eq!(picker(&h).component, "modal");
}
