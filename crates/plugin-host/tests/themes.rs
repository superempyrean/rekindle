//! Theme files end to end: a `.theme.json` installs, reviews, signs, turns on
//! and off, and loads exactly like a plugin, and runs no code. Trust doesn't
//! change: a third-party theme still needs developer mode, and only a theme
//! file's own bytes make something a theme.

use std::path::Path;
use std::sync::{Arc, Mutex};

use rekindle_plugin_host::capability::{Capability, Trust};
use rekindle_plugin_host::home::{Home, InstallState, TrustContext};
use rekindle_plugin_host::manifest;
use rekindle_plugin_host::model::{Color, LogLevel, ThemeValue};
use rekindle_plugin_host::review;
use rekindle_plugin_host::runtime::Status;
use rekindle_plugin_host::settings::SettingValue;
use rekindle_plugin_host::signing::Keypair;
use rekindle_plugin_host::theme;
use rekindle_plugin_host::{ClientBackend, MockBackend, Runtime, RuntimeConfig, SharedBackend};

mod common;
use common::{midnight, scratch};

const EXAMPLE_ID: &str = "dev.rekindle.midnight-file";
/// The id of the `midnight-theme` plugin, for a theme file standing in for it.
const PLUGIN_ID: &str = "dev.rekindle.midnight-theme";

fn example() -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/themes/midnight.theme.json"),
    )
    .unwrap()
}

/// A minimal theme file.
fn theme_file(id: &str, version: &str, tokens: &str) -> Vec<u8> {
    format!(r#"{{"rekindle-theme": 1, "id": "{id}", "name": "T", "version": "{version}", "tokens": {tokens}}}"#).into_bytes()
}

fn runtime(config: RuntimeConfig) -> (Runtime, Arc<Mutex<MockBackend>>) {
    let backend = Arc::new(Mutex::new(MockBackend::new()));
    let shared: SharedBackend = backend.clone();
    (Runtime::new(shared, config).unwrap(), backend)
}

fn color(hex: u32) -> ThemeValue {
    ThemeValue::Color(Color::hex(hex))
}

fn value(b: &Arc<Mutex<MockBackend>>, token: &str) -> Option<ThemeValue> {
    b.lock().unwrap().get_value(token)
}

fn home_with(dir: &Path, project: &Keypair) -> Home {
    Home::new(dir.join("home")).with_trust(TrustContext::with_keys(vec![project.public()]))
}

#[test]
fn the_example_is_clean() {
    let t = theme::parse(&example()).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    assert_eq!(
        t.variants
            .iter()
            .map(|v| v.name.as_str())
            .collect::<Vec<_>>(),
        ["midnight", "abyss", "dusk"]
    );

    // Every token it sets exists on the mock client, in every variant.
    let (mut rt, _) = runtime(RuntimeConfig::default());
    let id = rt.load(&example(), Trust::FirstParty).unwrap();
    for i in 0..3 {
        rt.set_setting(&id, theme::VARIANT_SETTING, SettingValue::Selected(i))
            .unwrap();
    }
    let warned: Vec<_> = rt
        .logs()
        .snapshot()
        .into_iter()
        .filter(|r| r.level == LogLevel::Warn)
        .map(|r| r.message)
        .collect();
    assert!(warned.is_empty(), "{warned:?}");
}

#[test]
fn applies_switches_variants_and_unloads() {
    let (mut rt, b) = runtime(RuntimeConfig::default());
    let default_low = value(&b, "background-base-low");
    let default_strong = value(&b, "text-strong");

    let id = rt.load(&example(), Trust::FirstParty).unwrap();
    assert_eq!(id, EXAMPLE_ID);

    // Listed like a plugin, but with nothing to call.
    let info = rt.plugin(&id).unwrap();
    assert_eq!(info.status, Status::Active);
    assert!(info.hooks.is_empty());
    assert_eq!(
        info.granted.iter().copied().collect::<Vec<_>>(),
        [Capability::Theming]
    );
    assert!(rt.manifest(&id).unwrap().theme);
    assert_eq!(rt.plugins().len(), 1);

    // The top level, and the default variant over it.
    assert_eq!(value(&b, "text-strong"), Some(color(0xf2f3f5)));
    assert_eq!(value(&b, "background-base-low"), Some(color(0x0b0d12)));
    assert_eq!(
        b.lock().unwrap().override_owner("background-base-low"),
        Some(EXAMPLE_ID)
    );

    // The variant is a setting on its generated page.
    let page = rt.settings_page(&id).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].spec.options, ["Midnight", "Abyss", "Dusk"]);
    assert_eq!(page.entries[0].value, SettingValue::Selected(0));

    rt.set_setting(&id, theme::VARIANT_SETTING, SettingValue::Selected(1))
        .unwrap();
    assert_eq!(value(&b, "background-base-low"), Some(color(0x000000)));
    assert_eq!(
        value(&b, "text-strong"),
        Some(color(0xf2f3f5)),
        "the top level stays"
    );
    rt.reset_setting(&id, theme::VARIANT_SETTING).unwrap();
    assert_eq!(value(&b, "background-base-low"), Some(color(0x0b0d12)));

    // Unloading reveals the client's own values.
    rt.unload(&id).unwrap();
    assert_eq!(value(&b, "background-base-low"), default_low);
    assert_eq!(value(&b, "text-strong"), default_strong);
    assert!(rt.plugin(&id).is_none());
    assert!(rt.unload(&id).is_err());
}

#[test]
fn a_variant_switch_resets_what_only_the_old_variant_set() {
    let (mut rt, b) = runtime(RuntimeConfig::default());
    let default_radius = value(&b, "radius-md");
    let file = br#"{"rekindle-theme": 1, "id": "dev.test.radius", "name": "R", "version": "1",
        "variants": [{"name": "square", "tokens": {"radius-md": 0}}, {"name": "plain"}]}"#;
    let id = rt.load(file, Trust::FirstParty).unwrap();
    assert_eq!(value(&b, "radius-md"), Some(ThemeValue::Length(0.0)));
    rt.set_setting(&id, theme::VARIANT_SETTING, SettingValue::Selected(1))
        .unwrap();
    assert_eq!(value(&b, "radius-md"), default_radius);
}

#[test]
fn reload_updates_a_theme_in_place() {
    let (mut rt, b) = runtime(RuntimeConfig::default());
    let default_muted = value(&b, "text-muted");
    let v1 = theme_file(
        "dev.test.reload",
        "1.0.0",
        r##"{"text-muted": "#111111", "text-strong": "#222222"}"##,
    );
    let v2 = theme_file(
        "dev.test.reload",
        "1.1.0",
        r##"{"text-strong": "#333333"}"##,
    );
    let id = rt.load(&v1, Trust::FirstParty).unwrap();
    assert!(rt.load(&v1, Trust::FirstParty).is_err(), "already loaded");

    rt.reload(&v2, Trust::FirstParty).unwrap();
    assert_eq!(rt.plugins().len(), 1);
    assert_eq!(rt.plugin(&id).unwrap().version, "1.1.0");
    assert_eq!(value(&b, "text-strong"), Some(color(0x333333)));
    assert_eq!(
        value(&b, "text-muted"),
        default_muted,
        "dropped by v2, so reset"
    );

    // A broken file is refused before anything running is touched.
    assert!(
        rt.reload(
            b"{\"rekindle-theme\": 1, \"id\": \"dev.test.reload\"}",
            Trust::FirstParty
        )
        .is_err()
    );
    assert_eq!(value(&b, "text-strong"), Some(color(0x333333)));
}

#[test]
fn a_theme_and_a_component_replace_each_other() {
    let (mut rt, b) = runtime(RuntimeConfig::default());
    let wasm = midnight();
    let file = theme_file(
        PLUGIN_ID,
        "2.0.0",
        r##"{"background-base-low": "#123456"}"##,
    );

    rt.load(&wasm, Trust::FirstParty).unwrap();
    assert!(!rt.plugin(PLUGIN_ID).unwrap().hooks.is_empty());
    assert!(
        rt.load(&file, Trust::FirstParty).is_err(),
        "the id is taken"
    );

    rt.reload(&file, Trust::FirstParty).unwrap();
    assert!(
        rt.plugin(PLUGIN_ID).unwrap().hooks.is_empty(),
        "now the theme"
    );
    assert_eq!(rt.plugins().len(), 1);
    assert_eq!(value(&b, "background-base-low"), Some(color(0x123456)));

    rt.reload(&wasm, Trust::FirstParty).unwrap();
    assert!(
        !rt.plugin(PLUGIN_ID).unwrap().hooks.is_empty(),
        "the component again"
    );
    assert_eq!(rt.plugins().len(), 1);
    assert_eq!(
        value(&b, "background-base-low"),
        Some(color(0x0b0d12)),
        "midnight's own value"
    );
}

#[test]
fn a_first_party_theme_installs_off_and_turns_on() {
    let dir = scratch("first-party");
    let project = Keypair::generate("Project").unwrap();
    let home = home_with(&dir, &project);
    let bytes = example();

    let (path, record) = home
        .install(&bytes, Some(&project.sign_plugin(&bytes)))
        .unwrap();
    assert_eq!(path.file_name().unwrap(), theme::FILE_NAME);
    assert_eq!((record.trust, record.enabled), (Trust::FirstParty, false));
    assert_eq!(
        record.capabilities.iter().copied().collect::<Vec<_>>(),
        [Capability::Theming]
    );
    assert_eq!(
        home.get(EXAMPLE_ID).unwrap().unwrap().state,
        InstallState::Off
    );

    home.set_enabled(EXAMPLE_ID, true).unwrap();
    let inst = home.get(EXAMPLE_ID).unwrap().unwrap();
    assert_eq!(inst.state, InstallState::Ready);
    assert_eq!(inst.file, path);

    let (mut rt, b) = runtime(home.runtime_config());
    let reports = home.load_into(&mut rt).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].result, Ok(()));
    assert_eq!(value(&b, "background-base-low"), Some(color(0x0b0d12)));

    // The variant choice is kept in the home, like any plugin's settings.
    rt.set_setting(
        EXAMPLE_ID,
        theme::VARIANT_SETTING,
        SettingValue::Selected(2),
    )
    .unwrap();
    let (mut rt2, b2) = runtime(home.runtime_config());
    home.load_into(&mut rt2).unwrap();
    assert_eq!(value(&b2, "background-base-low"), Some(color(0x1d1826)));
}

#[test]
fn a_third_party_theme_still_needs_developer_mode_and_review() {
    let dir = scratch("third-party");
    let project = Keypair::generate("Project").unwrap();
    let home = home_with(&dir, &project);
    let bytes = example();

    let err = format!("{:#}", home.install(&bytes, None).unwrap_err());
    assert!(err.contains("developer mode"), "{err}");

    home.set_developer_mode(true).unwrap();
    let (path, record) = home.install(&bytes, None).unwrap();
    assert_eq!((record.trust, record.enabled), (Trust::ThirdParty, true));
    assert_eq!(
        home.get(EXAMPLE_ID).unwrap().unwrap().state,
        InstallState::Ready
    );

    // A changed file isn't what the user reviewed.
    let changed = String::from_utf8(bytes)
        .unwrap()
        .replace("#0b0d12", "#0b0d13");
    std::fs::write(&path, changed).unwrap();
    assert!(matches!(
        home.get(EXAMPLE_ID).unwrap().unwrap().state,
        InstallState::NeedsReview(_)
    ));

    // And with developer mode off again it doesn't load.
    home.install(&example(), None).unwrap();
    home.set_developer_mode(false).unwrap();
    assert_eq!(
        home.get(EXAMPLE_ID).unwrap().unwrap().state,
        InstallState::DeveloperModeOff
    );
}

#[test]
fn the_review_screen_says_it_runs_no_code() {
    let bytes = example();
    let m = manifest::extract(&bytes).unwrap().unwrap();
    let trust = Home::new(scratch("review").to_path_buf())
        .trust_of(&bytes, None)
        .unwrap();
    let screen = review::screen(&m, &trust, None);
    assert!(screen.theme);
    assert!(screen.headline.is_empty(), "nothing serious to lead with");
    assert!(review::render(&screen).contains(review::THEME_NOTE));
    assert_eq!(screen.abilities.len(), 1);
    assert_eq!(screen.abilities[0].cap, Capability::Theming);
    assert!(screen.hosts.is_empty());
}

#[test]
fn a_component_cannot_claim_to_be_a_theme() {
    let wasm = midnight();
    let mut m = manifest::extract(&wasm).unwrap().unwrap();
    assert!(!m.theme);
    m.theme = true;
    m.capabilities = vec![Capability::Theming];
    let disguised = manifest::replace(&wasm, &m).unwrap();

    let err = format!("{:#}", manifest::extract(&disguised).unwrap_err());
    assert!(err.contains("can't say it is a theme"), "{err}");
    let (mut rt, _) = runtime(RuntimeConfig::default());
    assert!(rt.load(&disguised, Trust::FirstParty).is_err());
    let dir = scratch("disguised");
    let home = Home::new(dir.join("home"));
    home.set_developer_mode(true).unwrap();
    assert!(home.install(&disguised, None).is_err());
}

#[test]
fn changing_kind_on_install_leaves_no_stale_file() {
    let dir = scratch("kinds");
    let project = Keypair::generate("Project").unwrap();
    let home = home_with(&dir, &project);
    let wasm = midnight();
    let file = theme_file(
        PLUGIN_ID,
        "2.0.0",
        r##"{"background-base-low": "#123456"}"##,
    );
    let plugin_dir = home.plugin_dir(PLUGIN_ID);

    home.install(&wasm, Some(&project.sign_plugin(&wasm)))
        .unwrap();
    assert!(plugin_dir.join("plugin.wasm").exists());

    home.install(&file, Some(&project.sign_plugin(&file)))
        .unwrap();
    assert!(
        !plugin_dir.join("plugin.wasm").exists() && !plugin_dir.join("plugin.wasm.sig").exists()
    );
    let inst = home.get(PLUGIN_ID).unwrap().unwrap();
    assert!(inst.manifest.unwrap().theme);
    assert_eq!(inst.trust.unwrap().trust, Trust::FirstParty);

    home.install(&wasm, Some(&project.sign_plugin(&wasm)))
        .unwrap();
    assert!(!plugin_dir.join(theme::FILE_NAME).exists());
    assert!(
        !home
            .get(PLUGIN_ID)
            .unwrap()
            .unwrap()
            .manifest
            .unwrap()
            .theme
    );
}

#[test]
fn a_first_party_theme_updates_through_the_release_channel() {
    use rekindle_plugin_host::channel::{self, Location};
    use rekindle_plugin_host::signing;
    use rekindle_plugin_host::updates::{self, Outcome};
    const NOW: u64 = 1_800_000_000;

    let dir = scratch("channel");
    let project = Keypair::generate("Project").unwrap();
    let home = home_with(&dir, &project);
    let id = "dev.test.channel";
    let v1 = theme_file(
        id,
        "1.0.0",
        r##"{"text-strong": "#111111", "text-muted": "#222222"}"##,
    );
    let v2 = theme_file(id, "1.1.0", r##"{"text-strong": "#333333"}"##);
    home.install(&v1, Some(&project.sign_plugin(&v1))).unwrap();
    home.set_enabled(id, true).unwrap();
    let (mut rt, b) = runtime(home.runtime_config());
    let default_muted = value(&b, "text-muted");
    assert!(home.load_into(&mut rt).unwrap()[0].result.is_ok());

    // The project publishes 1.1.0 next to a channel listing it.
    let dist = dir.join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    let path = dist.join("channel-test.theme.json");
    std::fs::write(&path, &v2).unwrap();
    project
        .sign_plugin(&v2)
        .save(&signing::sig_path_for(&path))
        .unwrap();
    let c = channel::build(&channel::BuildOptions {
        dir: &dist,
        key: &project,
        name: "test".into(),
        serial: 1,
        expires: NOW + 14 * 86_400,
        plugin_keys: vec![project.public()],
        community: None,
        keep_community: vec![],
        blocked: vec![],
        framework: None,
        launcher: None,
        builds: Vec::new(),
        support: std::collections::BTreeMap::default(),
    })
    .unwrap();
    assert_eq!(c.plugins.len(), 1, "the theme file is listed");
    c.write_signed(&dist.join("channel.json"), &project)
        .unwrap();

    let r = updates::check(&home, &Location::Path(dist.join("channel.json")), NOW).unwrap();
    assert_eq!(r.updated.len(), 1, "{r:?}");
    let inst = home.get(id).unwrap().unwrap();
    assert_eq!(
        (inst.state, inst.manifest.unwrap().version.as_str()),
        (InstallState::Ready, "1.1.0")
    );
    assert_eq!(inst.file.file_name().unwrap(), theme::FILE_NAME);

    // Swapped into the running client: only what 1.1.0 dropped is reset.
    assert_eq!(
        updates::apply(&home, &mut rt, &r),
        vec![Outcome::Updated {
            id: id.into(),
            to: "1.1.0".into()
        }]
    );
    assert_eq!(value(&b, "text-strong"), Some(color(0x333333)));
    assert_eq!(value(&b, "text-muted"), default_muted);
}

/// The background example: a still variant, and a video variant that keeps
/// the image for the platforms that draw no video.
#[test]
fn the_backdrop_demo_has_a_still_and_a_video() {
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/themes/backdrop-demo.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let still = t.resolved(Some(0)).theme_assets().background.unwrap();
    assert!(still.image.is_some());
    assert!(still.video.is_none());
    let video = t.resolved(Some(1)).theme_assets().background.unwrap();
    assert!(video.image.is_some());
    // An MP4: its first box is `ftyp`.
    assert!(video.video.as_ref().is_some_and(|v| &v[4..8] == b"ftyp"));
    assert!(bytes.len() < 300 * 1024, "{} bytes", bytes.len());
}

/// The emoji example: a pack of six, each named by its codepoints.
#[test]
fn the_emoji_demo_replaces_six_emoji() {
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/themes/emoji-pack-demo.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let emoji = t.resolved(None).theme_assets().emoji;
    let names: Vec<&str> = emoji.keys().map(String::as_str).collect();
    assert_eq!(names, ["1f3af", "1f44d", "1f44f", "1f525", "1f639", "2764"]);
    assert!(emoji.values().all(|svg| svg.starts_with(b"<svg")));
}

/// The URL emoji example: no files, a pack URL the host fetches from.
#[test]
fn the_emoji_url_demo_names_a_url_the_host_fetches_from() {
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/themes/emoji-url-demo.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let assets = t.resolved(None).theme_assets();
    assert!(assets.emoji.is_empty());
    let url = assets.emoji_url.unwrap();
    assert!(rekindle_plugin_host::emoji_fetch::check_url(&url).is_ok());
    // Noto's file for the keycap 1.
    assert!(
        rekindle_plugin_host::model::assets::emoji_url(&url, "31-20e3")
            .ends_with("/svg/emoji_u0031_20e3.svg")
    );
}

/// The format 2 example: style rules using every property of a surface's
/// look on several surfaces, a palette, light values, effects and a window
/// backdrop. The Layout Demo has the properties that move a surface.
#[test]
fn nebula_uses_every_style_property() {
    use rekindle_plugin_host::model::style::{Mode, Property};
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/themes/nebula.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let layer = t.resolved(None);
    let mut used: Vec<Property> = layer
        .styles
        .iter()
        .flat_map(|r| r.props.properties())
        .collect();
    used.sort();
    used.dedup();
    let look: Vec<Property> = Property::ALL
        .into_iter()
        .filter(|p| !p.is_layout())
        .collect();
    assert_eq!(used, look);
    let surfaces: std::collections::BTreeSet<&str> = layer
        .styles
        .iter()
        .map(|r| r.select.surface.as_str())
        .collect();
    assert!(surfaces.len() >= 5, "{surfaces:?}");
    assert_ne!(
        layer.for_mode(Mode::Dark).tokens["background-base-low"],
        layer.for_mode(Mode::Light).tokens["background-base-low"]
    );
}

/// The states and transitions example: a rule in each state desktop draws,
/// and curves of both kinds.
#[test]
fn motion_demo_has_states_and_transitions() {
    use rekindle_plugin_host::model::motion::Timing;
    use rekindle_plugin_host::model::style::{Platform, Property, State, for_platform};
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/themes/motion-demo.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let layer = t.resolved(None);
    for state in [State::Hover, State::Pressed, State::Selected] {
        assert!(
            layer.styles.iter().any(|r| r.select.state == Some(state)),
            "{state:?}"
        );
    }
    let timings: Vec<Timing> = layer
        .styles
        .iter()
        .filter_map(|r| r.transition.as_ref().map(|t| t.timing))
        .collect();
    assert!(timings.iter().any(|t| matches!(t, Timing::Spring { .. })));
    assert!(timings.iter().any(|t| matches!(t, Timing::Curve { .. })));
    // Desktop keeps every rule; the phones keep all but hover, and ease a
    // fill, a border, a radius, a text colour and opacity only.
    let (desktop, _) = for_platform(Some(Platform::Desktop), &layer.styles);
    assert_eq!(desktop.len(), layer.styles.len());
    let (android, _) = for_platform(Some(Platform::Android), &layer.styles);
    assert!(android.iter().all(|r| r.select.state != Some(State::Hover)));
    assert!(
        android
            .iter()
            .filter_map(|r| r.transition.as_ref())
            .all(|t| {
                t.properties.iter().all(|p| {
                    matches!(
                        p,
                        Property::Background
                            | Property::Border
                            | Property::Radius
                            | Property::Color
                            | Property::Opacity
                    )
                })
            })
    );
    assert!(
        android
            .iter()
            .any(|r| r.select.state == Some(State::Selected))
    );
}

/// The layout example: a move, orders and a width, and what each client
/// keeps of them.
#[test]
fn layout_demo_moves_and_orders() {
    use rekindle_plugin_host::model::style::{Place, Platform, for_platform};
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/themes/layout-demo.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let layer = t.resolved(None);
    let (desktop, notes) = for_platform(Some(Platform::Desktop), &layer.styles);
    let members = desktop
        .iter()
        .find(|r| r.select.surface == "member-list")
        .unwrap();
    assert_eq!(members.props.move_to, Some(Place::Left));
    assert_eq!(
        desktop.iter().filter(|r| r.props.order.is_some()).count(),
        2
    );
    // Both draw the width; the phones move nothing.
    assert!(desktop.iter().any(|r| r.props.width == Some(60.0)));
    assert!(!notes.is_empty());
    let (android, _) = for_platform(Some(Platform::Android), &layer.styles);
    assert!(android.iter().all(|r| r.props.move_to.is_none()));
    assert!(android.iter().any(|r| r.props.width == Some(60.0)));
}

/// The server list moved to a row across the top: desktop draws it as a
/// bar of its own, and the phones keep their drawer and say so.
#[test]
fn server_bar_demo_moves_the_server_list_on_desktop_only() {
    use rekindle_plugin_host::model::style::{Place, Platform, for_platform};
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/themes/server-bar-demo.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let layer = t.resolved(None);
    let (desktop, _) = for_platform(Some(Platform::Desktop), &layer.styles);
    assert_eq!(desktop[0].props.move_to, Some(Place::Top));
    for phone in [Platform::Android, Platform::Ios] {
        let (rules, notes) = for_platform(Some(phone), &layer.styles);
        assert!(rules.iter().all(|r| r.props.move_to.is_none()));
        assert!(notes.iter().any(|n| n.contains("side drawer")), "{notes:?}");
    }
}

/// Retrowave: a picture under the messages, and the states desktop draws
/// with a transition into each.
#[test]
fn retrowave_has_a_picture_states_and_a_text_shader() {
    use rekindle_plugin_host::model::assets::Under;
    use rekindle_plugin_host::model::effects::Effect;
    use rekindle_plugin_host::model::style::{Platform, State, for_platform};
    let bytes = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/themes/retrowave.theme.json"),
    )
    .unwrap();
    let t = theme::parse(&bytes).unwrap();
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
    let layer = t.resolved(None);
    let background = layer.theme_assets().background.unwrap();
    assert!(background.image.is_some());
    assert_eq!(background.under, Under::Chat);
    for state in [State::Hover, State::Selected, State::Focused] {
        assert!(
            layer.styles.iter().any(|r| r.select.state == Some(state)),
            "{state:?}"
        );
    }
    let (desktop, notes) = for_platform(Some(Platform::Desktop), &layer.styles);
    assert_eq!(desktop.len(), layer.styles.len(), "{notes:?}");
    assert!(layer.effects.as_ref().unwrap().iter().any(|e| matches!(
        e,
        Effect::Shader {
            target: Some(_),
            ..
        }
    )));
    assert!(bytes.len() < 300 * 1024, "{} bytes", bytes.len());
}
