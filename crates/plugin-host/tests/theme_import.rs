//! Discord themes for BetterDiscord and Vencord, imported as rekindle
//! themes. The fixtures are themes written for these tests in the shapes
//! users install (`fixtures/discord-themes/README.md`).

use rekindle_plugin_host::model::style::{Fill, Mode, Support};
use rekindle_plugin_host::model::{Color, ThemeValue};
use rekindle_plugin_host::net::{Method, MockNet};
use rekindle_plugin_host::theme::{self, Layer};
use rekindle_plugin_host::theme_import::{self, Fetched, Imported, Report};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/discord-themes")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn import(name: &str, fetched: &[Fetched]) -> (Imported, Layer) {
    let i =
        theme_import::import(&fixture(name), fetched).unwrap_or_else(|e| panic!("{name}: {e:#}"));
    let t = theme::parse(&i.bytes()).unwrap();
    assert!(t.warnings.is_empty(), "{name}: {:?}", t.warnings);
    (i, t.resolved(None))
}

fn colour(l: &Layer, mode: Mode, token: &str) -> Option<String> {
    match l.for_mode(mode).tokens.get(token)? {
        ThemeValue::Color(c) => Some(c.to_hex()),
        other => panic!("{token} is {other:?}"),
    }
}

fn note<'a>(r: &'a Report, property: &str) -> Option<&'a str> {
    r.notes
        .iter()
        .find(|n| n.property == property)
        .map(|n| n.fallback.as_str())
}

#[test]
fn discords_older_variables_carry_over_in_both_modes() {
    let (i, l) = import("driftwood.theme.css", &[]);
    assert_eq!(i.id(), "local.driftwood");
    assert_eq!(i.json["version"], "3.1.0");
    assert_eq!(i.json["authors"][0], "tester");
    let dark = |t| colour(&l, Mode::Dark, t);
    let light = |t| colour(&l, Mode::Light, t);
    assert_eq!(dark("background-base-low").as_deref(), Some("#2b2420"));
    assert_eq!(dark("chat-background").as_deref(), Some("#2b2420"));
    assert_eq!(light("background-base-low").as_deref(), Some("#fbf6f1"));
    assert_eq!(dark("background-base-lowest").as_deref(), Some("#1a1613"));
    assert_eq!(dark("text-default").as_deref(), Some("#e8dcd2"));
    assert_eq!(light("text-default").as_deref(), Some("#3b2f27"));
    assert_eq!(dark("text-strong").as_deref(), Some("#fff3e8"));
    assert_eq!(dark("interactive-text-hover").as_deref(), Some("#e8dcd2"));
    assert_eq!(
        dark("interactive-background-hover").as_deref(),
        Some("#d6844c14")
    );
    // `rgb(var(--driftwood-accent))`, the same in both modes.
    assert_eq!(dark("background-brand").as_deref(), Some("#d6844c"));
    assert_eq!(light("background-brand").as_deref(), Some("#d6844c"));
    assert_eq!(i.json["tokens"]["background-brand"], "#d6844c");
    assert_eq!(
        dark("control-primary-background-hover").as_deref(),
        Some("#c27038")
    );
    // `!important` is dropped.
    assert_eq!(dark("text-link").as_deref(), Some("#f0a868"));
    assert_eq!(
        l.tokens.get("font-primary"),
        Some(&ThemeValue::Font("Inter".into()))
    );
    assert_eq!(l.tokens.get("radius-md"), Some(&ThemeValue::Length(12.0)));
    // The user panel's background is a style rule on its surface.
    let rules = l.for_mode(Mode::Dark).styles;
    let user = rules
        .iter()
        .find(|r| r.select.surface == "user-area")
        .unwrap();
    assert_eq!(
        user.props.background.map(Fill::solid),
        Some(Color::hex(0x1f1a17))
    );
    assert!(l.for_mode(Mode::Light).styles.is_empty());

    let r = &i.report;
    assert!(r.light);
    assert!(r.tokens > 25, "{}", r.tokens);
    assert!(r.unfetched.is_empty(), "web fonts aren't fetched");
    assert!(
        note(
            r,
            "@import https://fonts.googleapis.com/css2?family=Inter&display=swap"
        )
        .unwrap()
        .contains("web fonts")
    );
    assert!(note(r, "--background-image").unwrap().contains("picture"));
    assert!(note(r, "--elevation-high").is_some());
    assert!(note(r, "rules").unwrap().starts_with("3 rules"));
    let lines = r.lines();
    assert!(lines[0].contains("light theme"), "{lines:?}");
}

#[test]
fn a_palette_of_the_themes_own_is_read_without_its_stylesheet() {
    let (i, l) = import("nightfall.theme.css", &[]);
    let r = &i.report;
    assert_eq!(r.vocabulary, Some("midnight, system24 and their flavours"));
    assert_eq!(
        r.unfetched,
        ["https://themes.example.dev/nightfall/build/nightfall.css"]
    );
    assert!(!r.light, "the palette is the same in both modes");
    // `--bg-4`, hsla(220, 15%, 10%).
    assert_eq!(
        colour(&l, Mode::Dark, "background-base-low").as_deref(),
        Some("#16181d")
    );
    assert_eq!(
        colour(&l, Mode::Light, "background-base-low").as_deref(),
        Some("#16181d")
    );
    // `--text-0: var(--bg-4)`, the text on accent buttons.
    assert_eq!(
        colour(&l, Mode::Dark, "control-primary-text-default").as_deref(),
        Some("#16181d")
    );
    // `oklch(70% 0.1 215)`: a cyan.
    let brand = colour(&l, Mode::Dark, "background-brand").unwrap();
    let c = Color::parse(&brand).unwrap();
    assert!(c.g > c.r && c.b > c.r, "{brand}");
    // The mention's gradient is its first stop: the accent at 10%.
    let mention = colour(&l, Mode::Dark, "message-mentioned-background-default").unwrap();
    assert!(mention.ends_with("1a"), "{mention}");
    assert_eq!(
        note(r, "--mention").map(|n| n.contains("gradient")),
        Some(true)
    );
    assert_eq!(
        l.tokens.get("font-primary"),
        Some(&ThemeValue::Font("figtree".into()))
    );
    // `--background-image: off` and an empty URL are no image.
    assert!(note(r, "--background-image").is_none());
    assert!(note(r, "--background-image-url").is_none());
}

#[test]
fn a_fetched_stylesheet_names_discords_tokens_over_the_palettes_guess() {
    let net = MockNet::new();
    net.route(
        Method::Get,
        "https://themes.example.dev/nightfall/build/nightfall.css",
        200,
        fixture("nightfall-build.css"),
    );
    let fetched = theme_import::fetch_imports(&fixture("nightfall.theme.css"), &net);
    assert_eq!(fetched.len(), 1);
    assert!(fetched[0].text.is_ok());
    let (i, l) = import("nightfall.theme.css", &fetched);
    // The stylesheet's `--background-base-lower: var(--bg-3)` wins over the
    // palette's `--bg-4`.
    assert_eq!(
        colour(&l, Mode::Dark, "background-base-lower").as_deref(),
        Some("#1c1f26")
    );
    assert_eq!(
        colour(&l, Mode::Dark, "chat-background").as_deref(),
        Some("#1c1f26")
    );
    assert!(i.report.unfetched.is_empty());
    assert!(
        note(&i.report, "--control-connect-background-default")
            .unwrap()
            .contains("no token")
    );
    assert!(note(&i.report, "rules").unwrap().starts_with("1 rules"));
}

#[test]
fn fetching_stays_on_https_and_follows_a_redirect() {
    let net = MockNet::new();
    let css = r#"@import url("http://plain.example.com/a.css");
@import url("https://127.0.0.1/b.css");
@import url("https://fonts.googleapis.com/css2?family=X");
@import "https://example.com/c.css";
:root { --background-primary: #000; }"#;
    net.route(Method::Get, "https://example.com/c.css", 404, "");
    let fetched = theme_import::fetch_imports(css, &net);
    assert_eq!(fetched.len(), 1, "{fetched:?}");
    assert_eq!(fetched[0].text, Err("the host answered 404".into()));
    assert_eq!(net.requests().len(), 1);
    let i = theme_import::import(css, &fetched).unwrap();
    assert_eq!(
        i.report
            .notes
            .iter()
            .filter(|n| n.property.starts_with("@import"))
            .count(),
        4
    );
}

#[test]
fn an_accent_over_an_image_keeps_its_colours_and_says_what_it_drops() {
    let (i, l) = import("clearsky.theme.css", &[]);
    assert_eq!(i.id(), "local.clearsky-for-betterdiscord");
    assert_eq!(i.report.vocabulary, Some("ClearVision"));
    assert_eq!(i.json["tokens"]["background-brand"], "#2780e6");
    assert_eq!(
        colour(&l, Mode::Dark, "control-primary-background-hover").as_deref(),
        Some("#1e63b3")
    );
    assert_eq!(
        colour(&l, Mode::Dark, "text-default").as_deref(),
        Some("#d8d8db")
    );
    assert_eq!(
        colour(&l, Mode::Light, "text-default").as_deref(),
        Some("#36363c")
    );
    assert_eq!(
        l.tokens.get("font-primary"),
        Some(&ThemeValue::Font("gg sans".into()))
    );
    let r = &i.report;
    assert!(note(r, "--background-image").is_some());
    assert!(note(r, ".theme-darker, .theme-midnight").is_some());
    assert_eq!(
        r.notes
            .iter()
            .find(|n| n.property == "the theme's own colours")
            .map(|n| n.level),
        Some(Support::None)
    );
}

#[test]
fn bare_channels_become_colours() {
    let (i, l) = import("quarry.theme.css", &[]);
    assert_eq!(i.report.vocabulary, Some("Slate and DiscordRecolor"));
    assert_eq!(i.json["tokens"]["background-brand"], "#0366d6");
    assert_eq!(
        colour(&l, Mode::Dark, "text-link").as_deref(),
        Some("#3090ff")
    );
    assert_eq!(i.report.unfetched.len(), 1);
}

#[test]
fn a_theme_that_is_only_an_import_needs_its_file() {
    let (i, l) = import("pastel.theme.css", &[]);
    assert_eq!(i.report.tokens, 0);
    assert!(l.tokens.is_empty());
    assert_eq!(i.report.unfetched.len(), 1);

    let fetched = [Fetched {
        url: "https://themes.example.dev/pastel/dist/pastel-night.theme.css".into(),
        text: Ok(fixture("pastel-dist.css")),
    }];
    let (i, l) = import("pastel.theme.css", &fetched);
    assert!(i.report.unfetched.is_empty());
    assert!(i.report.light);
    assert_eq!(
        colour(&l, Mode::Dark, "background-base-low").as_deref(),
        Some("#1e1e2e")
    );
    assert_eq!(
        colour(&l, Mode::Light, "background-base-low").as_deref(),
        Some("#eff1f5")
    );
    assert_eq!(
        colour(&l, Mode::Dark, "control-primary-background-hover").as_deref(),
        Some("#b48ef0")
    );
    assert_eq!(
        colour(&l, Mode::Light, "background-brand").as_deref(),
        Some("#8839ef")
    );
    // The same values under `.theme-darker` and `.theme-midnight` aren't
    // worth a note.
    assert!(note(&i.report, ".theme-darker, .theme-midnight").is_none());
}

#[test]
fn a_discord_theme_loads_as_a_theme_file_and_a_rekindle_css_theme_doesnt_import() {
    let css = fixture("driftwood.theme.css");
    assert!(theme::is_theme(css.as_bytes()));
    assert!(theme_import::is_discord_theme(css.as_bytes()));
    let t = theme::parse(css.as_bytes()).unwrap();
    assert_eq!(t.id, "local.driftwood");
    // The report's notes are the theme file's warnings.
    assert!(t.warnings.iter().any(|w| w.contains("--background-image")));

    let ours = "/* @id dev.test.x\n@name X\n@version 1 */\n:root { --palette-base: #000000; }";
    assert!(!theme_import::is_discord_theme(ours.as_bytes()));
    // A rekindle CSS theme without its `@id` is still one, and its error
    // says so.
    let no_id = "/* @name X */\nchannel-list { opacity: 0.9; }";
    assert!(!theme_import::is_discord_theme(no_id.as_bytes()));
    assert!(format!("{:#}", theme::parse(no_id.as_bytes()).unwrap_err()).contains("@id"));
    assert!(!theme_import::is_discord_theme(b"\0asm\x01\0\0\0"));
    assert!(!theme_import::is_discord_theme(b"{\"rekindle-theme\": 2}"));
}

#[test]
fn a_fetched_background_picture_is_in_the_theme() {
    let net = MockNet::new();
    let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F'];
    net.route(
        Method::Get,
        "https://example.com/wood.jpg",
        200,
        jpeg.to_vec(),
    );
    let css = fixture("driftwood.theme.css");
    let fetches = theme_import::fetch_all(&css, &net);
    assert_eq!(fetches.pictures.len(), 1);
    let i = theme_import::import_with(&css, &fetches).unwrap();
    assert_eq!(i.json["background"]["image"], "images/background.jpg");
    assert_eq!(i.json["background"]["under"], "chat");
    assert!(i.json["assets"]["images/background.jpg"].is_string());
    assert!(
        note(&i.report, "--background-image")
            .unwrap()
            .contains("under the messages")
    );
    let t = theme::parse(&i.bytes()).unwrap();
    assert!(t.resolved(None).background.is_some());

    // Something that isn't a picture isn't taken.
    let net = MockNet::new();
    net.route(Method::Get, "https://example.com/wood.jpg", 200, "<html>");
    let fetches = theme_import::fetch_all(&css, &net);
    let i = theme_import::import_with(&css, &fetches).unwrap();
    assert!(i.json.get("background").is_none());
    assert!(
        note(&i.report, "--background-image")
            .unwrap()
            .contains("couldn't be fetched")
    );
}
