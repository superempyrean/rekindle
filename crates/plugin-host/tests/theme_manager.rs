//! The Themes page of rekindle's manager, end to end against a real home:
//! the catalog of themes in the release channel with their thumbnails,
//! installing and switching, importing a BetterDiscord theme, and the theme
//! editor with its export.

use std::path::Path;

use rekindle_plugin_host::channel::{self, Listing, Location, Source};
use rekindle_plugin_host::home::{Home, TrustContext};
use rekindle_plugin_host::manager::{Effect, Inspected, Manager, PANEL};
use rekindle_plugin_host::model::{Element, UiEvent, UiValue};
use rekindle_plugin_host::signing::{self, Keypair};
use rekindle_plugin_host::theme_import::Fetches;
use rekindle_plugin_host::{store, theme, updates};

#[expect(dead_code, reason = "these tests need no plugin")]
mod common;
use common::scratch;

const NOW: u64 = 1_800_000_000;

fn theme_file(id: &str, name: &str, base: &str) -> Vec<u8> {
    format!(
        r##"{{"rekindle-theme": 2, "id": "{id}", "name": "{name}", "version": "1.0.0",
            "description": "A test theme.",
            "palette": {{"base": "{base}", "accent": "#ff7a00"}},
            "light": {{"palette": {{"base": "#fafafa"}}}}}}"##
    )
    .into_bytes()
}

/// A channel with one of rekindle's themes and one community theme.
fn publish(dir: &Path, project: &Keypair) -> Location {
    let dist = dir.join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    let ours = dist.join("dusk.theme.json");
    let bytes = theme_file("dev.rekindle.dusk", "Dusk", "#1b1530");
    std::fs::write(&ours, &bytes).unwrap();
    project
        .sign_plugin(&bytes)
        .save(&signing::sig_path_for(&ours))
        .unwrap();
    let community = dir.join("community");
    std::fs::create_dir_all(&community).unwrap();
    let theirs = community.join("frost.theme.json");
    std::fs::write(&theirs, theme_file("dev.alice.frost", "Frost", "#0f2433")).unwrap();
    let listing = Listing {
        author: "alice".into(),
        source: Source {
            repo: "https://example.com/alice/frost.git".into(),
            commit: "c".repeat(40),
            path: String::new(),
        },
        any_host: false,
    };
    std::fs::write(
        channel::listing_path_for(&theirs),
        serde_json::to_vec(&listing).unwrap(),
    )
    .unwrap();
    let c = channel::build(&channel::BuildOptions {
        dir: &dist,
        key: project,
        name: "test".into(),
        serial: 1,
        expires: NOW + 14 * 86_400,
        plugin_keys: vec![project.public()],
        blocked: vec![],
        community: Some(&community),
        keep_community: vec![],
        framework: None,
        launcher: None,
        builds: Vec::new(),
        support: std::collections::BTreeMap::default(),
    })
    .unwrap();
    let path = dist.join("channel.json");
    c.write_signed(&path, project).unwrap();
    Location::Path(path)
}

fn home_with(dir: &Path, project: &Keypair, loc: &Location) -> Home {
    let home =
        Home::new(dir.join("home")).with_trust(TrustContext::with_keys(vec![project.public()]));
    let Location::Path(p) = loc else {
        unreachable!()
    };
    home.set_channel(Some(p.display().to_string())).unwrap();
    updates::check(&home, loc, NOW).unwrap();
    home
}

fn ev(m: &mut Manager, element: &str, value: UiValue) -> Vec<Effect> {
    m.handle(&UiEvent {
        surface: PANEL.into(),
        element: element.into(),
        value,
    })
}

fn click(m: &mut Manager, element: &str) -> Vec<Effect> {
    ev(m, element, UiValue::Clicked)
}

fn type_text(m: &mut Manager, element: &str, text: &str) -> Vec<Effect> {
    ev(m, element, UiValue::Text(text.into()))
}

fn shown(m: &Manager) -> String {
    let lines: Vec<String> = m
        .panel(&[])
        .elements
        .iter()
        .flat_map(|e| match e {
            Element::Heading { text } | Element::Text { text } => vec![text.clone()],
            Element::Button { id, label, .. } => vec![format!("[{id}] {label}")],
            Element::TextInput {
                id, label, value, ..
            } => vec![format!("[{id}] {label} = {value}")],
            Element::Toggle { id, label, value } => vec![format!("[{id}={value}] {label}")],
            Element::Image { image, .. } => vec![format!("<{image}>")],
            Element::Select {
                id,
                options,
                selected,
                ..
            } => vec![format!("[{id}] {}", options[*selected as usize])],
            Element::Cards { cards } => cards
                .iter()
                .flat_map(|c| {
                    let mut lines =
                        vec![format!("[{}] {} | {} | {}", c.id, c.title, c.meta, c.state)];
                    lines.extend(c.action.iter().map(|a| format!("[{}] {}", a.id, a.label)));
                    lines
                })
                .collect(),
            Element::Header {
                title,
                meta,
                toggle,
                action,
                ..
            } => {
                let mut lines = vec![title.clone(), meta.clone()];
                lines.extend(toggle.iter().map(|t| format!("[{}={}]", t.id, t.value)));
                lines.extend(action.iter().map(|a| format!("[{}] {}", a.id, a.label)));
                lines
            }
            other => vec![format!("{other:?}")],
        })
        .collect();
    lines.join("\n")
}

fn sync_ids(fx: &[Effect]) -> Vec<String> {
    fx.iter()
        .flat_map(|e| match e {
            Effect::Sync { ids, .. } => ids.clone(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn the_catalog_shows_thumbnails_and_one_theme_is_in_use_at_a_time() {
    let dir = scratch("theme-catalog");
    let project = Keypair::generate("Project").unwrap();
    let loc = publish(&dir, &project);
    let home = home_with(&dir, &project, &loc);
    let c = home.cached_channel().unwrap();
    assert!(
        c.plugins[0].preview.is_some(),
        "the channel carries a preview"
    );
    assert_eq!(
        c.community[0].plugin.preview.as_ref().unwrap().dark.chat,
        rekindle_plugin_host::model::Color::hex(0x0f2433)
    );

    let mut m = Manager::new(home.clone());
    click(&mut m, "list:themes");
    assert!(shown(&m).contains("[themes-browse] Browse themes"));
    click(&mut m, "themes-browse");
    let text = shown(&m);
    assert!(
        text.contains("<theme-preview:dev.alice.frost:dark>"),
        "{text}"
    );
    assert!(text.contains("[get:dev.alice.frost] Install…"), "{text}");
    assert!(text.contains("[add:dev.rekindle.dusk] Install"), "{text}");
    let images = m.images();
    assert_eq!(images.len(), 4, "dark and light for each");
    assert!(images.iter().all(|(_, png)| png.starts_with(b"\x89PNG")));

    // A theme's page from the catalog: both thumbnails; back returns to
    // the catalog.
    click(&mut m, "open:dev.alice.frost");
    let text = shown(&m);
    assert!(
        text.contains("<theme-preview:dev.alice.frost:light>") && text.contains("Frost 1.0.0"),
        "{text}"
    );
    click(&mut m, "back");
    assert!(shown(&m).contains("Browse themes"));

    // Install both: rekindle's turned off, the community one after review.
    m.downloaded(
        "dev.rekindle.dusk",
        store::download(&home, "dev.rekindle.dusk"),
    );
    m.downloaded("dev.alice.frost", store::download(&home, "dev.alice.frost"));
    click(&mut m, "install-reviewed");
    let on = |id: &str| home.get(id).unwrap().unwrap().is_ready();

    // Using one puts the other out of use.
    let fx = click(&mut m, "use:dev.alice.frost");
    assert!(on("dev.alice.frost") && !on("dev.rekindle.dusk"));
    assert!(fx.contains(&Effect::ThemesChanged));
    let fx = click(&mut m, "use:dev.rekindle.dusk");
    assert!(on("dev.rekindle.dusk") && !on("dev.alice.frost"));
    assert_eq!(sync_ids(&fx), ["dev.alice.frost", "dev.rekindle.dusk"]);
    // Turning a theme on from its card does the same.
    click(&mut m, "back");
    click(&mut m, "enable:dev.alice.frost");
    assert!(on("dev.alice.frost") && !on("dev.rekindle.dusk"));
}

fn driftwood() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/discord-themes/driftwood.theme.css"),
    )
    .unwrap()
}

#[test]
fn an_imported_theme_is_the_users_own_and_in_use() {
    let dir = scratch("theme-import");
    let home = Home::new(dir.join("home"));
    let mut m = Manager::new(home.clone());
    click(&mut m, "list:themes");
    click(&mut m, "themes-import");
    assert!(shown(&m).contains("[import-css]"));
    // Nothing typed yet.
    assert!(click(&mut m, "import-run").is_empty());
    type_text(&mut m, "import-css", &driftwood());
    let fx = click(&mut m, "import-run");
    let [Effect::Import { text }] = fx.as_slice() else {
        panic!("{fx:?}")
    };
    let fx = m.imported(text, &Fetches::default());
    assert!(fx.contains(&Effect::ThemesChanged));
    let file = home.themes_dir().join("local.driftwood.theme.json");
    assert!(file.exists());
    assert!(theme::parse(&std::fs::read(&file).unwrap()).is_ok());
    let text = shown(&m);
    assert!(text.contains("What the import carried over"), "{text}");
    assert!(text.contains("[on:local.driftwood=true]"), "{text}");
    assert!(text.contains("--background-image"), "{text}");
    assert!(
        text.contains("<theme-preview:local.driftwood:light>"),
        "{text}"
    );

    // A second theme of the user's: using it turns Driftwood off.
    m.imported(
        ":root { --background-primary: #000000; }",
        &Fetches::default(),
    );
    assert!(
        home.themes_dir()
            .join("local.imported-theme.theme.json")
            .exists()
    );
    assert!(
        home.themes_dir()
            .join("local.driftwood.theme.json.off")
            .exists()
    );
    click(&mut m, "back");
    let text = shown(&m);
    assert!(
        text.contains("[open:local.driftwood] Driftwood | 3.1.0 · yours |"),
        "{text}"
    );
    assert!(text.contains("[enable:local.driftwood] Use"), "{text}");
    click(&mut m, "enable:local.driftwood");
    assert!(
        home.themes_dir()
            .join("local.driftwood.theme.json")
            .exists()
    );
    assert!(
        home.themes_dir()
            .join("local.imported-theme.theme.json.off")
            .exists()
    );

    // Deleting takes the file away.
    click(&mut m, "open:local.imported-theme");
    click(&mut m, "delete-local:local.imported-theme");
    assert!(
        !home
            .themes_dir()
            .join("local.imported-theme.theme.json.off")
            .exists()
    );
}

#[test]
fn the_editor_saves_each_value_as_it_is_typed_and_exports_both_forms() {
    let dir = scratch("theme-editor");
    let home = Home::new(dir.join("home"));
    let mut m = Manager::new(home.clone());
    click(&mut m, "list:themes");
    let fx = click(&mut m, "themes-new");
    assert!(fx.contains(&Effect::ThemesChanged));
    let file = home.themes_dir().join("local.my-theme.theme.json");
    let saved =
        || -> serde_json::Value { serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap() };
    assert_eq!(saved()["name"], "My theme");
    assert!(shown(&m).contains("<theme-preview:local.my-theme:dark>"));
    assert!(m.editor_open());

    // The palette is the first group.
    assert_eq!(
        type_text(&mut m, "pal:accent", "#ff0080"),
        [Effect::ThemesChanged]
    );
    assert_eq!(saved()["palette"]["accent"], "#ff0080");
    // Any CSS colour reads; a half-typed one waits.
    ev(&mut m, "editor-group", UiValue::Selected(1));
    assert!(shown(&m).contains("[tok:background-base-low] background-base-low"));
    assert!(type_text(&mut m, "tok:background-base-low", "rgb(1, 2").is_empty());
    assert!(shown(&m).contains("[tok:background-base-low] background-base-low = rgb(1, 2"));
    assert_eq!(
        type_text(&mut m, "tok:background-base-low", "rgb(1, 2, 3)"),
        [Effect::ThemesChanged]
    );
    assert_eq!(saved()["tokens"]["background-base-low"], "#010203");
    // Dark only.
    ev(&mut m, "editor-mode", UiValue::Selected(1));
    ev(&mut m, "editor-group", UiValue::Selected(2));
    type_text(&mut m, "tok:text-default", "oklch(100% 0 0)");
    assert_eq!(saved()["dark"]["tokens"]["text-default"], "#ffffff");
    // Clearing a field takes the value out.
    type_text(&mut m, "tok:text-default", "");
    assert!(saved().get("dark").is_none());
    // Surfaces.
    ev(&mut m, "editor-mode", UiValue::Selected(0));
    ev(&mut m, "editor-group", UiValue::Selected(13));
    type_text(&mut m, "sbg:channel-list", "#202020");
    type_text(&mut m, "srad:channel-list", "12px");
    ev(&mut m, "shide:member-list", UiValue::Toggled(true));
    let styles = saved()["styles"].clone();
    assert_eq!(styles[0]["select"], "channel-list");
    assert_eq!(styles[0]["radius"], 12.0);
    assert_eq!(styles[1]["hidden"], true);
    type_text(&mut m, "editor-name", "Night shift");
    assert_eq!(saved()["name"], "Night shift");
    assert!(theme::parse(&std::fs::read(&file).unwrap()).is_ok());

    // What the client found under a click shows first.
    m.inspected(Inspected {
        tokens: vec![("background-base-lower".into(), "fill".into())],
        surface: Some("channel-list".into()),
        note: None,
    });
    let text = shown(&m);
    assert!(text.contains("Picked in the client"), "{text}");
    assert!(
        text.contains("[tok:background-base-lower] background-base-lower (fill)"),
        "{text}"
    );
    assert!(
        text.contains("[sbg:channel-list] channel-list background = #202020"),
        "{text}"
    );

    // Export: both files, each loads as the same theme.
    click(&mut m, "editor-export-css");
    click(&mut m, "editor-export-json");
    let exports = home.themes_dir().join("exports");
    let css = theme::parse(&std::fs::read(exports.join("my-theme.theme.css")).unwrap()).unwrap();
    let json = theme::parse(&std::fs::read(exports.join("my-theme.theme.json")).unwrap()).unwrap();
    let own = theme::parse(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(css.resolved(None), own.resolved(None));
    assert_eq!(json.resolved(None), own.resolved(None));
    assert!(shown(&m).contains("[export-text] Exported = {"));
    click(&mut m, "back");
    assert!(shown(&m).contains("Night shift"));
}

#[test]
fn editing_an_installed_theme_edits_a_copy() {
    let dir = scratch("theme-copy");
    let project = Keypair::generate("Project").unwrap();
    let loc = publish(&dir, &project);
    let home = home_with(&dir, &project, &loc);
    let mut m = Manager::new(home.clone());
    m.downloaded(
        "dev.rekindle.dusk",
        store::download(&home, "dev.rekindle.dusk"),
    );
    click(&mut m, "use:dev.rekindle.dusk");
    let fx = click(&mut m, "edit:dev.rekindle.dusk");
    // The copy is in use, and the installed theme isn't.
    assert_eq!(sync_ids(&fx), ["dev.rekindle.dusk"]);
    assert!(!home.get("dev.rekindle.dusk").unwrap().unwrap().is_ready());
    let file = home.themes_dir().join("local.dusk-copy.theme.json");
    let t = theme::parse(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        (t.id.as_str(), t.name.as_str()),
        ("local.dusk-copy", "Dusk (copy)")
    );
    assert!(t.base.tokens.contains_key("background-base-low"));
}

#[test]
fn a_channel_without_thumbnails_gets_them_from_each_theme() {
    let dir = scratch("theme-old-channel");
    let project = Keypair::generate("Project").unwrap();
    let loc = publish(&dir, &project);
    // A channel from before thumbnails, with themes built against an
    // older contract, which any host loads.
    let Location::Path(path) = &loc else {
        unreachable!()
    };
    let mut c: channel::Channel = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for p in c
        .plugins
        .iter_mut()
        .chain(c.community.iter_mut().map(|c| &mut c.plugin))
    {
        p.preview = None;
        p.wit = "0.8.0".into();
    }
    c.write_signed(path, &project).unwrap();
    let home = home_with(&dir, &project, &loc);
    let mut m = Manager::new(home.clone());
    click(&mut m, "list:themes");
    click(&mut m, "themes-browse");
    let text = shown(&m);
    assert!(
        text.contains("[add:dev.rekindle.dusk]") && !text.contains("<theme-preview"),
        "{text}"
    );
    let mut wanted = m.previews_wanted();
    wanted.sort();
    assert_eq!(wanted, ["dev.alice.frost", "dev.rekindle.dusk"]);
    for id in wanted {
        let (bytes, _) = store::download(&home, &id).unwrap();
        m.theme_fetched(&id, &bytes).unwrap();
    }
    assert!(m.previews_wanted().is_empty());
    assert!(shown(&m).contains("<theme-preview:dev.rekindle.dusk:dark>"));
    assert_eq!(m.images().len(), 4);
}
