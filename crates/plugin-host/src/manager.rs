//! rekindle's own settings panel: what a user does without a terminal.
//!
//! A grid of plugin cards under four tabs: the installed plugins,
//! rekindle's own plugins and the community index (both from the release
//! channel), and settings. A card opens the plugin's page: what it is, on
//! and off, removing it, and, drawn under it by the client, the plugin's
//! own settings. Also here: installing from a file or a link (with the
//! review screen for a community or third-party plugin), browsing the
//! plugins the release channel lists, reviewing a changed file or an
//! update that asks for more, automatic updates, and the developer-mode
//! switch behind its warning and a typed confirmation.
//!
//! UI-agnostic: [`Manager::panel`] is an ordinary [`Panel`] the client
//! draws like any plugin's, owned by [`OWNER`] (not a valid plugin id, so
//! no plugin can draw or answer it), and the client hands its interactions
//! to [`Manager::handle`]. What the manager can't do itself (the runtime,
//! the OS file picker, the update thread) comes back as [`Effect`]s; bring
//! the runtime in line with [`sync`].
//!
//! Only the user reaches this: plugins have no import that calls it, and
//! the client routes only its own panel's interactions here.
//!
//! With developer mode on, a Developer tab adds a Reload button for each
//! plugin, the plugins' log, and a [`console`].
//!
//! A client with room for one page at a time (a phone's settings screen)
//! starts from [`Manager::menu`] instead of the grid: a row for the plugins,
//! one for the themes, and the developer-mode switch. Each row opens a
//! [`List`] of installed plugins, whose cards open the plugin's page, and
//! `back` goes from the page to its list and from the list to the menu.
//!
//! A platform that can tell a first launch asks for the first-run page
//! with [`Manager::first_run`]: it says rekindle loaded, and offers to
//! start the client with rekindle when the user signs in where the
//! platform can ([`Manager::offer_start_on_login`]). The platform shows it
//! as a dialog, as it shows the page offering a newer rekindle, and
//! reports that it drew it with [`Manager::welcome_drawn`].
//!
//! The platform reports what it found of the client build with
//! [`Manager::set_health`]. The Client build page lists each integration
//! point, found or not, and says when the release channel doesn't list the
//! build as supported. A critical point not found opens a page offering to
//! fetch a newer rekindle ([`Manager::wants_attention`]), which a platform
//! shows as a dialog.

pub mod console;
pub mod themes;

pub use themes::{Inspected, import_link};

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::capability::{Capability, Trust};
use crate::channel::ChannelPlugin;
use crate::health::Health;
use crate::home::{DEVELOPER_MODE_WARNING, Home, InstallRecord, InstallState, Installed};
use crate::manifest::{self, Manifest};
use crate::model::{
    Card, CardAction, Element, LogLevel, LogRecord, Panel, Switch, UiEvent, UiValue,
};
use crate::review::{self, Screen};
use crate::runtime::Runtime;
use crate::signing::{self, Signature};
use crate::store;

/// The owner of the panel: not a valid plugin id (no dot).
pub const OWNER: &str = "rekindle";
/// The panel's id.
pub const PANEL: &str = "rekindle";
/// What the user types to turn developer mode on.
pub const CONFIRM_PHRASE: &str = "I understand";

/// A plugin loaded from a file for this session (`--plugin`, `rekindle
/// dev`), listed so it can be turned off and on.
#[derive(Debug, Clone)]
pub struct DevPlugin {
    pub id: String,
    pub name: String,
    pub path: String,
    pub on: bool,
}

/// Something for the client to do after an interaction.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// These installed plugins changed: [`sync`] each (`reload`: swap a
    /// running one for the file now installed).
    Sync { ids: Vec<String>, reload: bool },
    /// Developer mode changed: [`sync`] every installed plugin.
    SyncAll,
    /// Show the OS file picker for a `.wasm`; pass the choice to
    /// [`Manager::open_file`].
    PickFile,
    /// Turn a session plugin on or off.
    Dev { id: String, on: bool },
    /// Check for updates now.
    CheckUpdates,
    /// Download plugin `id` from the release channel ([`store::download`],
    /// off the UI thread) and pass the result to [`Manager::downloaded`].
    Download { id: String },
    /// Download the plugin or theme at the link `url`
    /// ([`store::fetch_link`], off the UI thread) and pass the result to
    /// [`Manager::fetched_link`].
    FetchLink { url: String },
    /// Reload plugin `id`: a dev plugin from its file, an installed one
    /// from the installed file.
    Reload { id: String },
    /// Start the client with rekindle when the user signs in, or stop: the
    /// platform asks the installed launcher (`rekindle.exe
    /// --start-on-login on|off`).
    StartOnLogin { on: bool },
    /// Run a console action ([`console::run`]) against the client's runtime
    /// and pass the result to [`Manager::set_console_result`].
    Eval { command: String },
    /// Check the release channel for a newer rekindle now, off the UI
    /// thread, and pass the result to [`Manager::rekindle_checked`].
    UpdateRekindle,
    /// Import a Discord theme: fetch `text` first if it is a link
    /// ([`import_link`]), then the stylesheets it imports
    /// and its background picture ([`crate::theme_import::fetch_all`]), off
    /// the UI thread, and
    /// pass the CSS and what was fetched to [`Manager::imported`].
    Import { text: String },
    /// The user's own themes in the home's `themes` folder changed: load
    /// them again now.
    ThemesChanged,
    /// Find what drew the element the user clicks next, and pass it to
    /// [`Manager::inspected`]. `on: false` stops looking.
    Inspect { on: bool },
}

/// What [`sync`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synced {
    Started,
    Restarted,
    Stopped,
    Unchanged,
}

/// A file on the review screen, waiting for the user's yes.
struct Pending {
    screen: Screen,
    wasm: Vec<u8>,
    sig: Option<Signature>,
    /// A downloaded update (dropped once installed or declined).
    update: bool,
    /// The link it was downloaded from.
    from: Option<String>,
}

/// The tabs of the grid, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Installed,
    Rekindle,
    Community,
    Developer,
    Settings,
}

/// The tabs everyone sees. The Developer tab goes before Settings while
/// developer mode is on ([`Manager::tabs`]).
const TABS: [(Tab, &str); 4] = [
    (Tab::Installed, "Installed"),
    (Tab::Rekindle, "rekindle"),
    (Tab::Community, "Community"),
    (Tab::Settings, "Settings"),
];

/// How many log records the Developer tab shows.
const CONSOLE_ROWS: usize = 200;

/// The installed plugins, split the way a client with one page at a time
/// lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Plugins,
    /// Theme files, and plugins that change how the client looks.
    Themes,
}

impl List {
    pub const ALL: [List; 2] = [List::Plugins, List::Themes];

    /// The list an installed plugin is in.
    pub fn of(inst: &Installed) -> List {
        let theme = inst
            .manifest
            .as_ref()
            .is_some_and(|m| m.theme || m.requests(Capability::Theming));
        if theme { List::Themes } else { List::Plugins }
    }

    /// Its id in the `list:<id>` control.
    pub fn id(self) -> &'static str {
        match self {
            List::Plugins => "plugins",
            List::Themes => "themes",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            List::Plugins => "Plugins",
            List::Themes => "Themes",
        }
    }

    fn parse(id: &str) -> Option<List> {
        List::ALL.into_iter().find(|l| l.id() == id)
    }
}

enum View {
    /// The cards of the current tab.
    Grid,
    /// The installed plugins of one list.
    List(List),
    /// One plugin's page, by id: installed, loaded from a file, or listed
    /// in the channel.
    Detail(String),
    DeveloperMode,
    /// What the platform found of the client build.
    Health,
    /// A critical integration point wasn't found: fetch a newer rekindle?
    Outdated,
    /// The first-run page.
    Welcome,
    Review(Box<Pending>),
    Remove {
        id: String,
        name: String,
    },
    /// The themes the release channel lists.
    Catalog,
    /// The plugins the release channel lists.
    Store,
    /// Importing a BetterDiscord or Vencord theme.
    Import,
    /// The theme editor.
    Editor,
}

/// The panel's state.
pub struct Manager {
    home: Home,
    view: View,
    tab: Tab,
    /// The list the open page was reached from, which `back` returns to.
    list: Option<List>,
    notice: Option<String>,
    /// Bumped each time the confirmation field is shown, so it starts empty.
    field: u32,
    typed: String,
    /// (id, version) of downloaded updates waiting for review.
    reviews: Vec<(String, String)>,
    /// Running plugins with features this client build can't show: (id,
    /// slots), from the runtime ([`Manager::set_missing`]).
    missing: Vec<(String, Vec<String>)>,
    /// Running themes and plugins whose style rules this client draws
    /// approximately: (id, a line each), from the runtime
    /// ([`Manager::set_approximated`]).
    approximated: Vec<(String, Vec<String>)>,
    /// Recent plugin log records, oldest first ([`Manager::set_logs`]).
    logs: Vec<LogRecord>,
    /// The Developer tab: the plugin its log is filtered to, what is typed
    /// in the console, and the last result.
    console_filter: Option<String>,
    console_input: String,
    /// The quick theme as the user is editing it, read from its file the
    /// first time the Themes page shows.
    quick: Option<String>,
    console_result: Option<String>,
    /// What the platform found of the client build ([`Manager::set_health`]).
    health: Option<Health>,
    /// What is typed in the import field.
    import_text: String,
    /// The last import's report, by the theme it made.
    import_report: Option<(String, Vec<String>)>,
    /// The theme being edited.
    editor: Option<themes::Editor>,
    /// Whether the client finds what drew an element the user clicks.
    inspect_supported: bool,
    /// The client's value of each token, for the editor's placeholders.
    client_tokens: std::collections::BTreeMap<String, String>,
    /// The page open was opened from the catalog, which `back` returns to.
    from_catalog: bool,
    /// The page open was opened from the plugins the channel lists.
    from_store: bool,
    /// What is typed in the link field.
    link: String,
    /// The platform can start the client with rekindle at sign-in.
    login: bool,
}

/// What a slot is, as the user would say it.
pub fn slot_feature(slot: &str) -> String {
    use crate::model::{
        SLOT_ATTACH_MENU, SLOT_CHANNEL_MENU, SLOT_CHANNEL_TOOLBAR, SLOT_CHAT_BAR_BUTTON,
        SLOT_DM_LIST_BUTTON, SLOT_EXPRESSION_PICKER_TAB, SLOT_GUILD_LIST_BUTTON, SLOT_GUILD_MENU,
        SLOT_LINK_MENU, SLOT_MEDIA_MENU, SLOT_MEDIA_VIEWER_MENU, SLOT_MESSAGE_HOVER_BAR,
        SLOT_MESSAGE_MENU, SLOT_PROFILE_SECTION, SLOT_ROLE_MENU, SLOT_SELECTION_MENU,
        SLOT_SETTINGS_COG_MENU, SLOT_THREAD_MENU, SLOT_USER_AREA_BUTTON, SLOT_USER_MENU,
        SLOT_VOICE_PANEL_BUTTON, SLOT_VOICE_PANEL_STATUS,
    };
    let known = [
        (SLOT_MESSAGE_MENU, "items in the message menu"),
        (SLOT_USER_MENU, "items in the user menu"),
        (SLOT_CHANNEL_MENU, "items in the channel menu"),
        (SLOT_THREAD_MENU, "items in the thread menu"),
        (SLOT_GUILD_MENU, "items in the server menu"),
        (SLOT_ROLE_MENU, "items in the role menu"),
        (SLOT_MEDIA_MENU, "items in the image menu"),
        (SLOT_LINK_MENU, "items in the link menu"),
        (SLOT_SELECTION_MENU, "items in the text selection menu"),
        (SLOT_ATTACH_MENU, "items in the attach menu"),
        (SLOT_SETTINGS_COG_MENU, "items in the settings menu"),
        (SLOT_MESSAGE_HOVER_BAR, "message hover buttons"),
        (SLOT_CHAT_BAR_BUTTON, "chat bar buttons"),
        (SLOT_CHANNEL_TOOLBAR, "channel toolbar buttons"),
        (SLOT_USER_AREA_BUTTON, "buttons by your name"),
        (SLOT_VOICE_PANEL_BUTTON, "voice panel buttons"),
        (SLOT_VOICE_PANEL_STATUS, "voice panel status"),
        (SLOT_GUILD_LIST_BUTTON, "server list buttons"),
        (SLOT_DM_LIST_BUTTON, "DM list buttons"),
        (SLOT_PROFILE_SECTION, "profile sections"),
        (SLOT_MEDIA_VIEWER_MENU, "items in the image viewer menu"),
        (SLOT_EXPRESSION_PICKER_TAB, "tabs in the emoji picker"),
    ];
    known
        .iter()
        .find(|(s, _)| *s == slot)
        .map_or_else(|| slot.to_string(), |(_, f)| f.to_string())
}

impl Manager {
    pub fn new(home: Home) -> Self {
        let mut m = Self {
            home,
            view: View::Grid,
            tab: Tab::Installed,
            list: None,
            notice: None,
            field: 0,
            typed: String::new(),
            reviews: Vec::new(),
            missing: Vec::new(),
            approximated: Vec::new(),
            logs: Vec::new(),
            console_filter: None,
            console_input: String::new(),
            quick: None,
            console_result: None,
            health: None,
            import_text: String::new(),
            import_report: None,
            editor: None,
            inspect_supported: false,
            client_tokens: std::collections::BTreeMap::new(),
            from_catalog: false,
            from_store: false,
            link: String::new(),
            login: false,
        };
        m.refresh_reviews();
        m
    }

    /// The home this panel manages.
    pub fn home(&self) -> &Home {
        &self.home
    }

    /// Re-read which downloaded updates are waiting (after an update check).
    pub fn refresh_reviews(&mut self) {
        let installed = self.home.installed().unwrap_or_default();
        self.reviews = installed
            .into_iter()
            .filter_map(|i| match self.home.pending_review(&i.id) {
                Ok(Some(w)) => Some((i.id, w.manifest.version)),
                _ => None,
            })
            .collect();
    }

    /// Which running plugins have features this client build can't show:
    /// (id, slots), as the runtime reports them (`PluginInfo::missing_slots`).
    pub fn set_missing(&mut self, missing: Vec<(String, Vec<String>)>) {
        self.missing = missing
            .into_iter()
            .filter(|(_, slots)| !slots.is_empty())
            .collect();
    }

    /// What this client draws approximately of each running plugin's style
    /// rules: (id, lines), as the runtime reports them
    /// (`PluginInfo::approximated`).
    pub fn set_approximated(&mut self, approximated: Vec<(String, Vec<String>)>) {
        self.approximated = approximated
            .into_iter()
            .filter(|(_, lines)| !lines.is_empty())
            .collect();
    }

    fn approximated_of(&self, id: &str) -> &[String] {
        self.approximated
            .iter()
            .find(|(m, _)| m == id)
            .map_or(&[], |(_, lines)| lines.as_slice())
    }

    /// What the platform found of the client build it runs in. If a
    /// critical integration point is missing and the panel shows its grid,
    /// the page offering a newer rekindle opens.
    pub fn set_health(&mut self, health: Health) {
        let critical = !health.critical_missing().is_empty();
        self.health = Some(health);
        if critical && matches!(self.view, View::Grid) {
            self.view = View::Outdated;
        }
    }

    /// The platform can start the client with rekindle when the user signs
    /// in: the first-run page and the menu offer it.
    pub fn offer_start_on_login(&mut self) {
        self.login = true;
    }

    /// Show the first-run page, unless the user has closed it before.
    /// Returns whether it is shown.
    pub fn first_run(&mut self) -> bool {
        if self.home.config().is_ok_and(|c| c.welcomed) {
            return false;
        }
        self.view = View::Welcome;
        true
    }

    /// Whether the first-run page is what the panel shows.
    pub fn showing_welcome(&self) -> bool {
        matches!(self.view, View::Welcome)
    }

    /// The platform drew the first-run page: kept in the home's config.
    pub fn welcome_drawn(&self) {
        let now = crate::updates::now();
        let _ = self.home.update_config(|c| c.welcome_drawn = Some(now));
    }

    /// Whether the panel shows the page offering a newer rekindle or the
    /// first-run page, which a platform shows over the client as a dialog.
    pub fn wants_attention(&self) -> bool {
        matches!(self.view, View::Outdated | View::Welcome)
    }

    /// The result of an [`Effect::UpdateRekindle`]: the version downloaded,
    /// or `None` when the channel has nothing newer.
    pub fn rekindle_checked(&mut self, result: Result<Option<String>>) {
        self.notice = Some(match result {
            Ok(Some(v)) => format!("rekindle {v} is downloaded. Restart the client to use it."),
            Ok(None) => "The release channel has no newer rekindle.".into(),
            Err(e) => format!("Couldn't check for a newer rekindle: {e:#}"),
        });
    }

    /// The client's recent plugin log records, oldest first, for the
    /// Developer tab.
    pub fn set_logs(&mut self, logs: Vec<LogRecord>) {
        self.logs = logs;
    }

    /// The result of an [`Effect::Eval`], shown under the console.
    pub fn set_console_result(&mut self, result: impl Into<String>) {
        self.console_result = Some(result.into());
    }

    /// Whether the Developer tab is showing, so the client can refresh it
    /// as logs arrive.
    pub fn console_open(&self) -> bool {
        matches!(self.view, View::Grid)
            && self.tab == Tab::Developer
            && self.home.developer_mode().unwrap_or(false)
    }

    /// The tabs shown now.
    fn tabs(&self) -> Vec<(Tab, &'static str)> {
        let mut tabs = TABS.to_vec();
        if self.home.developer_mode().unwrap_or(false) {
            tabs.insert(3, (Tab::Developer, "Developer"));
        }
        tabs
    }

    /// Show a line at the top of the panel (until the next interaction).
    pub fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// The panel as it stands.
    pub fn panel(&self, dev: &[DevPlugin]) -> Panel {
        let mut el = Vec::new();
        if let Some(n) = &self.notice {
            el.push(text(n.clone()));
        }
        match &self.view {
            View::Grid => {
                let tabs = self.tabs();
                let tab = if tabs.iter().any(|(t, _)| *t == self.tab) {
                    self.tab
                } else {
                    Tab::Installed
                };
                let selected = tabs.iter().position(|(t, _)| *t == tab).unwrap_or(0) as u32;
                el.push(Element::Tabs {
                    id: "tab".into(),
                    tabs: tabs.iter().map(|(_, name)| name.to_string()).collect(),
                    selected,
                });
                match tab {
                    Tab::Installed => self.installed(dev, &mut el),
                    Tab::Rekindle => self.rekindle(&mut el),
                    Tab::Community => self.community(&mut el),
                    Tab::Developer => self.developer(dev, &mut el),
                    Tab::Settings => self.settings(&mut el),
                }
            }
            View::List(list) => self.list_view(*list, &mut el),
            View::Detail(id) => self.detail(id, dev, &mut el),
            View::DeveloperMode => {
                el.push(Element::Heading {
                    text: "Turn on developer mode?".into(),
                });
                el.extend(
                    DEVELOPER_MODE_WARNING
                        .split("\n\n")
                        .map(|p| text(p.replace('\n', " "))),
                );
                el.push(Element::TextInput {
                    id: format!("confirm-{}", self.field),
                    label: format!("Type \"{CONFIRM_PHRASE}\" to turn it on"),
                    value: String::new(),
                    placeholder: CONFIRM_PHRASE.into(),
                    multiline: false,
                });
                el.push(button(
                    "developer-mode-confirm",
                    "Turn on developer mode",
                    true,
                ));
                el.push(button("cancel", "Cancel", false));
            }
            View::Health => self.health_page(&mut el),
            View::Outdated => self.outdated(&mut el),
            View::Welcome => self.welcome(&mut el),
            View::Review(p) => {
                review_elements(&p.screen, &mut el);
                if let Some(url) = &p.from {
                    el.insert(1, text(format!("Downloaded from {url}")));
                }
            }
            View::Catalog => self.catalog_view(&mut el),
            View::Store => self.store_view(&mut el),
            View::Import => self.import_view(&mut el),
            View::Editor => self.editor_view(&mut el),
            View::Remove { name, .. } => {
                el.push(Element::Heading {
                    text: format!("Remove {name}?"),
                });
                el.push(text("Its settings and saved data are kept, so reinstalling it brings them back, unless you remove them too."));
                el.push(button("remove-confirm", "Remove", true));
                el.push(button("remove-purge", "Remove it and its saved data", true));
                el.push(button("cancel", "Cancel", false));
            }
        }
        Panel {
            id: PANEL.into(),
            title: "rekindle".into(),
            elements: el,
        }
    }

    /// The top of the panel, for a client that shows the panel a page at a
    /// time: a card for each [`List`], saying how many of its plugins are
    /// installed and on, and the developer-mode switch. A card's id is
    /// `list:<id>`, which opens the list, and the switch is
    /// `developer-mode`. Pages opened from here are [`Manager::panel`]'s.
    pub fn menu(&self) -> Panel {
        let installed = self.home.installed().unwrap_or_default();
        let mut cards: Vec<Card> = List::ALL
            .into_iter()
            .map(|list| {
                let of: Vec<&Installed> =
                    installed.iter().filter(|i| List::of(i) == list).collect();
                let on = of.iter().filter(|i| i.is_ready()).count();
                Card {
                    id: format!("list:{}", list.id()),
                    title: list.title().into(),
                    meta: format!("{} installed, {on} on", of.len()),
                    text: String::new(),
                    state: String::new(),
                    action: None,
                }
            })
            .collect();
        if let Some(h) = &self.health {
            cards.push(Card {
                id: "health".into(),
                title: "Client build".into(),
                meta: self.health_summary(h),
                text: String::new(),
                state: String::new(),
                action: None,
            });
        }
        let mut elements = vec![
            Element::Cards { cards },
            Element::Toggle {
                id: "developer-mode".into(),
                label: "Developer Mode".into(),
                value: self.home.developer_mode().unwrap_or(false),
            },
        ];
        if self.login {
            elements.push(Element::Toggle {
                id: "start-on-login".into(),
                label: "Open Discord with rekindle at sign-in".into(),
                value: self.starts_on_login(),
            });
        }
        Panel {
            id: PANEL.into(),
            title: "rekindle".into(),
            elements,
        }
    }

    /// The plugin whose page is open, if one is: the client draws that
    /// plugin's own panels under rekindle's.
    pub fn detail_of(&self) -> Option<&str> {
        match &self.view {
            View::Detail(id) => Some(id),
            _ => None,
        }
    }

    /// Handle an interaction with the panel. Errors are shown in the panel.
    pub fn handle(&mut self, ev: &UiEvent) -> Vec<Effect> {
        if ev.surface != PANEL {
            return Vec::new();
        }
        if ev.element.starts_with("confirm-")
            && let UiValue::Text(t) = &ev.value
        {
            self.typed.clone_from(t);
            return Vec::new();
        }
        match (ev.element.as_str(), &ev.value) {
            ("console-input", UiValue::Text(t)) => {
                self.console_input.clone_from(t);
                return Vec::new();
            }
            ("quick-theme", UiValue::Text(t)) => {
                self.quick = Some(t.clone());
                return Vec::new();
            }
            ("import-css", UiValue::Text(t)) => {
                self.import_text.clone_from(t);
                return Vec::new();
            }
            ("link", UiValue::Text(t)) => {
                self.link.clone_from(t);
                return Vec::new();
            }
            ("export-text", _) => return Vec::new(),
            (e, UiValue::Text(t))
                if e == "editor-name"
                    || ["tok:", "pal:", "sbg:", "srad:"]
                        .iter()
                        .any(|p| e.starts_with(p)) =>
            {
                let r = self.editor_input(e, t);
                return self.or_notice(r);
            }
            (e @ ("editor-mode" | "editor-group"), UiValue::Selected(i)) => {
                self.editor_select(e, *i);
                return Vec::new();
            }
            ("console-filter", UiValue::Selected(i)) => {
                self.console_filter = i
                    .checked_sub(1)
                    .and_then(|i| self.log_plugins().into_iter().nth(i as usize));
                return Vec::new();
            }
            _ => {}
        }
        self.notice = None;
        match self.act(&ev.element, &ev.value) {
            Ok(effects) => effects,
            Err(e) => {
                self.notice = Some(format!("{e:#}"));
                Vec::new()
            }
        }
    }

    /// The user picked a file to install (its signature, if any, is the
    /// `.sig` next to it). A first-party plugin installs at once (off). A
    /// community plugin goes to the review screen, and a third-party one
    /// does too if developer mode is on.
    pub fn open_file(&mut self, path: &Path) -> Vec<Effect> {
        self.notice = None;
        let result = (|| {
            let wasm =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let sig_path = signing::sig_path_for(path);
            let sig = sig_path
                .exists()
                .then(|| Signature::load(&sig_path))
                .transpose()?;
            let m = manifest::extract(&wasm)?.context("that file isn't a rekindle plugin")?;
            m.validate()?;
            match self.home.trust_of(&wasm, sig.as_ref())?.trust {
                Trust::FirstParty => return self.install_first_party(&m, &wasm, sig.as_ref()),
                Trust::Community => {}
                Trust::ThirdParty if self.home.developer_mode()? => {}
                Trust::ThirdParty => bail!(
                    "{} isn't part of rekindle or its community index. Installing it needs developer mode.",
                    m.name
                ),
            }
            self.start_review(wasm, sig, false)?;
            Ok(Vec::new())
        })();
        self.or_notice(result)
    }

    /// A download ([`Effect::Download`]) finished. One of rekindle's own
    /// plugins is installed, turned off. A community plugin gets its review
    /// screen. Anything else is refused: the channel lists no such file.
    pub fn downloaded(&mut self, id: &str, result: Result<store::Download>) -> Vec<Effect> {
        self.notice = None;
        let result = result.and_then(|(wasm, sig)| {
            let m = manifest::extract(&wasm)?.context("the download isn't a rekindle plugin")?;
            m.validate()?;
            if m.id != id {
                bail!("the download is {}, not {id}", m.id);
            }
            match self.home.trust_of(&wasm, sig.as_ref())?.trust {
                Trust::FirstParty => self.install_first_party(&m, &wasm, sig.as_ref()),
                Trust::Community => self.start_review(wasm, None, false).map(|()| Vec::new()),
                Trust::ThirdParty => {
                    bail!("the download of {id} isn't the file the community index lists")
                }
            }
        });
        self.or_notice(result)
    }

    /// A download from a link ([`Effect::FetchLink`]) finished. It goes
    /// through the trust rules of a file without a signature: a community
    /// plugin gets its review screen, and anything else is third-party,
    /// which needs developer mode and gets the review screen too.
    pub fn fetched_link(&mut self, url: &str, result: Result<Vec<u8>>) -> Vec<Effect> {
        self.notice = None;
        let result = result.and_then(|bytes| {
            let m = manifest::extract(&bytes)?
                .with_context(|| format!("{url} isn't a rekindle plugin or theme"))?;
            m.validate()?;
            match self.home.trust_of(&bytes, None)?.trust {
                Trust::FirstParty => return self.install_first_party(&m, &bytes, None),
                Trust::Community => {}
                Trust::ThirdParty if self.home.developer_mode()? => {}
                Trust::ThirdParty => bail!(
                    "{} isn't part of rekindle or its community index. Installing it needs developer mode.",
                    m.name
                ),
            }
            self.start_review(bytes, None, false)?;
            if let View::Review(p) = &mut self.view {
                p.from = Some(url.to_string());
            }
            self.link.clear();
            Ok(Vec::new())
        });
        self.or_notice(result)
    }

    /// The effects of `result`, or none with its error shown.
    fn or_notice(&mut self, result: Result<Vec<Effect>>) -> Vec<Effect> {
        result.unwrap_or_else(|e| {
            self.notice = Some(format!("{e:#}"));
            Vec::new()
        })
    }

    fn missing_of(&self, id: &str) -> Option<&[String]> {
        self.missing
            .iter()
            .find(|(m, _)| m == id)
            .map(|(_, slots)| slots.as_slice())
    }

    // ---- the grid ----

    fn installed(&self, dev: &[DevPlugin], el: &mut Vec<Element>) {
        let installed = self.home.installed().unwrap_or_default();
        if !self.missing.is_empty() {
            el.push(text("This version of Discord doesn't have every place rekindle can add to. The plugins marked below run without the features that need them."));
        }
        if installed.is_empty() && dev.is_empty() {
            el.push(text(
                "No plugins installed. The rekindle and Community tabs list what you can add.",
            ));
            return;
        }
        let mut cards: Vec<Card> = installed.iter().map(|i| self.installed_card(i)).collect();
        for d in dev {
            let (state, action) = if d.on {
                ("On", (format!("dev-off:{}", d.id), "Turn off"))
            } else {
                ("Off", (format!("dev-on:{}", d.id), "Turn on"))
            };
            let state = if self.missing_of(&d.id).is_some() {
                format!("{state} · some features unavailable")
            } else {
                state.to_string()
            };
            cards.push(card(
                &d.id,
                &d.name,
                "loaded from a file".into(),
                &d.path,
                &state,
                Some(action),
            ));
        }
        el.push(Element::Cards { cards });
    }

    /// An installed plugin's card: its state, and a button that turns it on
    /// or off when it can be.
    fn installed_card(&self, inst: &Installed) -> Card {
        let id = &inst.id;
        let version = inst.manifest.as_ref().map_or("?", |m| m.version.as_str());
        let description = inst
            .manifest
            .as_ref()
            .map_or("", |m| m.description.as_str());
        let (state, action) = match &inst.state {
            InstallState::Ready => ("On", Some((format!("disable:{id}"), "Turn off"))),
            InstallState::Off => ("Off", Some((format!("enable:{id}"), "Turn on"))),
            InstallState::NeedsReview(_) => ("Needs a review", None),
            InstallState::DeveloperModeOff => ("Off: developer mode is off", None),
            InstallState::Refused(_) => ("Can't be loaded", None),
            InstallState::Blocked(_) => ("Turned off by rekindle", None),
        };
        let mut state = state.to_string();
        if self.missing_of(id).is_some() {
            state.push_str(" · some features unavailable");
        }
        if self.reviews.iter().any(|(r, _)| r == id) {
            state.push_str(" · update to review");
        }
        let meta = format!("{version} · {}", tag(inst.trust.as_ref().map(|t| t.trust)));
        card(id, &name_of(inst), meta, description, &state, action)
    }

    /// One [`List`]: a header with a back button, then its plugins' cards.
    fn list_view(&self, list: List, el: &mut Vec<Element>) {
        let installed: Vec<Installed> = self
            .home
            .installed()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| List::of(i) == list)
            .collect();
        let on = installed.iter().filter(|i| i.is_ready()).count();
        el.push(header(
            list.title().into(),
            format!("{} installed, {on} on", installed.len()),
            None,
            None,
        ));
        if installed.is_empty() {
            el.push(text(match list {
                List::Plugins => "No plugins installed.",
                List::Themes => "No themes installed.",
            }));
        } else {
            let cards = installed.iter().map(|i| self.installed_card(i)).collect();
            el.push(Element::Cards { cards });
        }
        if list == List::Plugins {
            el.push(Element::Separator);
            el.push(button("plugins-browse", "Browse plugins", false));
        }
        if list == List::Themes {
            self.themes_page(el);
        }
        self.link_field(list, el);
        if list == List::Themes {
            self.quick_theme(el);
        }
    }

    /// The field that installs a plugin or a theme from a link.
    fn link_field(&self, list: List, el: &mut Vec<Element>) {
        el.push(Element::Separator);
        el.push(Element::Heading {
            text: "Install from a link".into(),
        });
        el.push(text(
            "A link to a .wasm plugin or a .theme.json theme. It gets the same review as a file.",
        ));
        el.push(Element::TextInput {
            id: "link".into(),
            label: "Link".into(),
            value: self.link.clone(),
            placeholder: match list {
                List::Plugins => "https://example.com/plugin.wasm",
                List::Themes => "https://example.com/midnight.theme.json",
            }
            .into(),
            multiline: false,
        });
        el.push(button("link-install", "Install", false));
    }

    /// The plugins the release channel lists, rekindle's and the community
    /// index's, newest version each, with the clients each works on.
    fn store_view(&self, el: &mut Vec<Element>) {
        let ours = store::first_party(&self.home);
        let theirs = store::list(&self.home);
        let is_plugin = |p: &ChannelPlugin| p.preview.is_none() && !p.url.ends_with(".theme.json");
        let ours: Vec<_> = ours.into_iter().filter(|(p, _)| is_plugin(p)).collect();
        let theirs: Vec<_> = theirs
            .into_iter()
            .filter(|i| is_plugin(&i.entry.plugin))
            .collect();
        el.push(header(
            "Browse plugins".into(),
            format!(
                "{} from rekindle and its community index",
                ours.len() + theirs.len()
            ),
            None,
            None,
        ));
        if ours.is_empty() && theirs.is_empty() {
            el.push(text(
                "Nothing to show yet. Check for updates in Settings to fetch the list.",
            ));
            return;
        }
        if !ours.is_empty() {
            el.push(Element::Heading {
                text: "rekindle".into(),
            });
            el.push(Element::Cards {
                cards: ours
                    .iter()
                    .map(|(p, installed)| self.first_party_card(p, installed.is_some()))
                    .collect(),
            });
        }
        if !theirs.is_empty() {
            el.push(Element::Heading {
                text: "Community".into(),
            });
            el.push(Element::Cards {
                cards: theirs.iter().map(|i| self.community_card(i)).collect(),
            });
        }
    }

    /// The meta line of a plugin the channel lists: its version, who it is
    /// by and the clients it works on.
    fn listed_meta(p: &ChannelPlugin, by: &str) -> String {
        let mut meta = format!("{} · {by}", p.version);
        if let Some(b) = crate::support::badges(&p.platforms) {
            meta.push_str(" · ");
            meta.push_str(&b);
        }
        meta
    }

    /// What a listed plugin's card says when the release channel says it
    /// doesn't work on the client rekindle runs in.
    fn not_here(&self, p: &ChannelPlugin) -> Option<&'static str> {
        let here = crate::support::of_build(&self.health.as_ref()?.platform)?;
        (p.platforms.get(here) == Some(&crate::support::Works::No)).then_some(match here {
            "android" => "Not for Android",
            "ios" => "Not for iOS",
            _ => "Not for desktop",
        })
    }

    fn first_party_card(&self, p: &ChannelPlugin, installed: bool) -> Card {
        let (state, action) = if installed {
            ("Installed", None)
        } else {
            (
                self.not_here(p).unwrap_or(""),
                Some((format!("add:{}", p.id), "Install")),
            )
        };
        card(
            &p.id,
            &p.name,
            Self::listed_meta(p, "rekindle"),
            &p.description,
            state,
            action,
        )
    }

    fn community_card(&self, item: &store::Item) -> Card {
        let p = &item.entry.plugin;
        let (state, action) = match &item.installed {
            Some(_) if item.is_update() => (
                "Update available",
                Some((format!("get:{}", p.id), "Update…")),
            ),
            Some(_) => ("Installed", None),
            None => (
                self.not_here(p).unwrap_or(""),
                Some((format!("get:{}", p.id), "Install…")),
            ),
        };
        card(
            &p.id,
            &p.name,
            Self::listed_meta(p, &format!("by {}", item.entry.author)),
            &p.description,
            state,
            action,
        )
    }

    /// The quick theme's editor: CSS as in a `.theme.css` file, without its
    /// header comment, shown over every other theme.
    fn quick_theme(&self, el: &mut Vec<Element>) {
        el.push(Element::Separator);
        el.push(Element::Heading {
            text: "Quick theme".into(),
        });
        el.push(text(
            "CSS written here is shown over every theme, in your client only. Write it as in a .theme.css file, without the header.",
        ));
        let value = self.quick.clone().unwrap_or_else(|| {
            std::fs::read_to_string(self.home.quick_theme_path()).unwrap_or_default()
        });
        el.push(Element::TextInput {
            id: "quick-theme".into(),
            label: "CSS".into(),
            value,
            placeholder: ":root { --palette-accent: #8a6dff; }".into(),
            multiline: true,
        });
        el.push(button("quick-theme-save", "Save", false));
    }

    /// Write the quick theme's file, which the client reloads, after
    /// checking it compiles.
    fn save_quick_theme(&mut self) -> Result<Vec<Effect>> {
        let css = self.quick.clone().unwrap_or_default();
        if let Some(bytes) = crate::theme::quick_theme(&css) {
            crate::theme::parse(&bytes).context("the quick theme")?;
        }
        let path = self.home.quick_theme_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, css)?;
        self.notice = Some("Quick theme saved.".into());
        Ok(Vec::new())
    }

    fn rekindle(&self, el: &mut Vec<Element>) {
        let items = store::first_party(&self.home);
        if items.is_empty() {
            el.push(text(
                "Nothing to show yet. Check for updates in Settings to fetch the list.",
            ));
            return;
        }
        el.push(text(
            "Written and signed by rekindle. They install turned off.",
        ));
        let cards = items
            .iter()
            .map(|(p, installed)| self.first_party_card(p, installed.is_some()))
            .collect();
        el.push(Element::Cards { cards });
    }

    fn community(&self, el: &mut Vec<Element>) {
        let items = store::list(&self.home);
        if items.is_empty() {
            el.push(text(
                "Nothing to show yet. Check for updates in Settings to fetch the index.",
            ));
            return;
        }
        el.push(text("Written by people outside rekindle and checked against the community index's rules. You see what each one can do before it's installed."));
        let cards = items.iter().map(|i| self.community_card(i)).collect();
        el.push(Element::Cards { cards });
    }

    fn settings(&self, el: &mut Vec<Element>) {
        let developer_mode = self.home.developer_mode().unwrap_or(false);
        el.push(Element::Heading {
            text: "Updates".into(),
        });
        let auto = !self.home.config().is_ok_and(|c| c.manual_updates);
        el.push(Element::Toggle {
            id: "auto-updates".into(),
            label: "Update plugins automatically".into(),
            value: auto,
        });
        if developer_mode {
            el.push(text("Plugins from outside rekindle are never updated automatically: you review each new version."));
        }
        el.push(button("check-updates", "Check for updates now", false));
        el.push(Element::Separator);
        if let Some(h) = &self.health {
            el.push(Element::Heading {
                text: "Client build".into(),
            });
            el.push(text(self.health_summary(h)));
            el.push(button("health", "Show what rekindle found", false));
            el.push(Element::Separator);
        }
        el.push(Element::Heading {
            text: "Install from a file".into(),
        });
        el.push(button("install", "Install a plugin from a file…", false));
        el.push(Element::Separator);
        el.push(Element::Heading {
            text: "Developer mode".into(),
        });
        if developer_mode {
            el.push(text(
                "On: plugins from outside rekindle can be installed and run.",
            ));
            el.push(button(
                "developer-mode-off",
                "Turn off developer mode",
                false,
            ));
        } else {
            el.push(text(
                "Off: only plugins from rekindle and its community index can be installed.",
            ));
            el.push(button(
                "developer-mode-on",
                "Turn on developer mode…",
                false,
            ));
        }
    }

    // ---- the client build ----

    /// One line about the build: whether it is supported, and how many
    /// integration points were found.
    fn health_summary(&self, h: &Health) -> String {
        let missing = h.missing().count();
        let points = if missing == 0 {
            format!("All {} integration points found", h.integrations.len())
        } else {
            format!(
                "{missing} of {} integration points not found",
                h.integrations.len()
            )
        };
        match self.supported(h) {
            Some(false) => format!("Not on the list of supported builds. {points}"),
            _ => points,
        }
    }

    /// Whether the cached channel lists the build. `None` when there is no
    /// channel or the build is unknown.
    fn supported(&self, h: &Health) -> Option<bool> {
        h.supported(&self.home.cached_channel()?.builds)
    }

    /// The Client build page.
    fn health_page(&self, el: &mut Vec<Element>) {
        let Some(h) = &self.health else {
            el.push(header("Client build".into(), String::new(), None, None));
            el.push(text("The client hasn't reported its build."));
            return;
        };
        let build = h.build.as_deref().unwrap_or("unknown");
        el.push(header(
            "Client build".into(),
            format!("{build} on {}", h.platform_name()),
            None,
            Some(("update-rekindle".into(), "Check for a newer rekindle")),
        ));
        match self.supported(h) {
            Some(true) => el.push(text("rekindle has been checked against this build.")),
            Some(false) => el.push(text(
                "rekindle hasn't been checked against this build. Features that need an integration point that wasn't found won't work.",
            )),
            None if h.build.is_none() => el.push(text("rekindle couldn't read the client's build.")),
            None => el.push(text(
                "The supported builds are listed in the release channel, which hasn't been read yet.",
            )),
        }
        let missing: Vec<_> = h.missing().collect();
        if !missing.is_empty() {
            el.push(Element::Heading {
                text: format!("Not found ({})", missing.len()),
            });
            for i in missing {
                let needed = if i.critical {
                    ", needed by rekindle"
                } else {
                    ""
                };
                let why = i.error.as_deref().unwrap_or_default();
                el.push(text(format!("{}{needed}: {why}", i.name)));
            }
        }
        let found: Vec<&str> = h
            .integrations
            .iter()
            .filter(|i| i.found())
            .map(|i| i.name.as_str())
            .collect();
        if !found.is_empty() {
            el.push(Element::Heading {
                text: format!("Found ({})", found.len()),
            });
            el.push(text(found.join(", ")));
        }
    }

    /// The page offering a newer rekindle.
    /// The first-run page: rekindle loaded, and starting with the client
    /// at sign-in where the platform offers it.
    fn welcome(&self, el: &mut Vec<Element>) {
        // No back element: the page draws no Back button, and the system
        // back reports `back`, which closes it as Done does.
        el.push(Element::Header {
            back: String::new(),
            title: "rekindle is running".into(),
            meta: String::new(),
            toggle: None,
            action: None,
        });
        el.push(text(
            "rekindle loaded into Discord. Your plugins and themes are on rekindle's page in Discord's settings.",
        ));
        if self.login {
            el.push(Element::Toggle {
                id: "start-on-login".into(),
                label: "Open Discord with rekindle when you sign in".into(),
                value: self.starts_on_login(),
            });
        }
        el.push(button("welcome-done", "Done", true));
    }

    /// The user's choice of starting at sign-in, off until they make one.
    fn starts_on_login(&self) -> bool {
        self.home
            .config()
            .is_ok_and(|c| c.start_on_login == Some(true))
    }

    /// Close the first-run page for good.
    fn welcomed(&mut self) -> Result<Vec<Effect>> {
        self.home.update_config(|c| c.welcomed = true)?;
        self.view = View::Grid;
        Ok(Vec::new())
    }

    fn outdated(&self, el: &mut Vec<Element>) {
        el.push(Element::Heading {
            text: "rekindle needs an update".into(),
        });
        let names: Vec<&str> = self
            .health
            .iter()
            .flat_map(Health::critical_missing)
            .map(|i| i.name.as_str())
            .collect();
        el.push(text(format!(
            "This build of the client changed, and rekindle couldn't find {}. A newer rekindle from the release channel may support it.",
            names.join(", ")
        )));
        el.push(button(
            "update-rekindle",
            "Check for a newer rekindle",
            false,
        ));
        el.push(button("health", "Show what rekindle found", false));
        el.push(button("cancel", "Not now", false));
    }

    // ---- a plugin's page ----

    /// One plugin's page: a header row (back, its name and who it is by,
    /// its switch, a button), then a line or two about it.
    fn detail(&self, id: &str, dev: &[DevPlugin], el: &mut Vec<Element>) {
        if let Some(d) = dev.iter().find(|d| d.id == id) {
            el.push(header(
                d.name.clone(),
                "Loaded from a file for this session".into(),
                Some(switch(format!("dev:{id}"), d.on)),
                None,
            ));
            el.push(text(d.path.clone()));
            if let Some(slots) = self.missing_of(id) {
                el.push(text(missing_line(slots, &d.name)));
            }
            return;
        }
        if let Some(t) = self.local_themes().into_iter().find(|t| t.id == id) {
            self.local_detail(&t, el);
            return;
        }
        let channel = self.home.cached_channel();
        let wit = manifest::rekindle_wit_version();
        let community = channel.as_ref().and_then(|c| c.latest_community(id, wit));
        if let Ok(Some(inst)) = self.home.get(id) {
            let author = community.map(|c| c.author.as_str());
            self.detail_installed(&inst, author, el);
            if inst.manifest.as_ref().is_some_and(|m| m.theme) {
                self.theme_extras(id, true, el);
            }
        } else if let Some(p) = channel.as_ref().and_then(|c| c.latest(id, wit)) {
            el.push(header(
                format!("{} {}", p.name, p.version),
                "Part of rekindle. It installs turned off".into(),
                None,
                Some((format!("add:{id}"), "Install")),
            ));
            if !p.description.is_empty() {
                el.push(text(p.description.clone()));
            }
            self.theme_extras(id, false, el);
        } else if let Some(c) = community {
            let p = &c.plugin;
            el.push(header(
                format!("{} {}", p.name, p.version),
                format!("By {}, from the community index", c.author),
                None,
                Some((format!("get:{id}"), "Install…")),
            ));
            if !p.description.is_empty() {
                el.push(text(p.description.clone()));
            }
            el.push(text("You see what it can do before it's installed."));
            self.theme_extras(id, false, el);
        } else {
            el.push(header(
                "Not found".into(),
                "That plugin isn't installed or listed any more".into(),
                None,
                None,
            ));
        }
    }

    /// An installed plugin's page. `author` is its author in the community
    /// index, if it is listed there.
    fn detail_installed(&self, inst: &Installed, author: Option<&str>, el: &mut Vec<Element>) {
        let id = &inst.id;
        let name = name_of(inst);
        let version = inst.manifest.as_ref().map_or("?", |m| m.version.as_str());
        let trust = inst.trust.as_ref().map(|t| t.trust);
        let meta = match (trust, author) {
            (Some(Trust::FirstParty), _) => "Part of rekindle".to_string(),
            (Some(Trust::Community), Some(author)) => {
                format!("By {author}, from the community index")
            }
            (Some(Trust::Community), None) => "From the community index".to_string(),
            _ => "Not part of rekindle or its community index".to_string(),
        };
        let toggle = matches!(inst.state, InstallState::Ready | InstallState::Off)
            .then(|| switch(format!("on:{id}"), inst.state == InstallState::Ready));
        el.push(header(
            format!("{name} {version}"),
            meta,
            toggle,
            Some((format!("remove:{id}"), "Remove")),
        ));
        if let Some(m) = inst.manifest.as_ref().filter(|m| !m.description.is_empty()) {
            el.push(text(m.description.clone()));
        }
        if let Some(slots) = self.missing_of(id) {
            el.push(text(missing_line(slots, &name)));
        }
        for line in self.approximated_of(id) {
            el.push(text(format!("On this device: {line}")));
        }
        match &inst.state {
            InstallState::Ready | InstallState::Off => {}
            InstallState::NeedsReview(why) => {
                el.push(text(format!("Off, {why}.")));
                if self.home.developer_mode().unwrap_or(false) || trust == Some(Trust::Community) {
                    el.push(button(
                        format!("review:{id}"),
                        format!("Review {name}"),
                        false,
                    ));
                }
            }
            InstallState::DeveloperModeOff => el.push(text("Off while developer mode is off.")),
            InstallState::Refused(why) => el.push(text(format!("Can't be loaded: {why}"))),
            InstallState::Blocked(why) => {
                el.push(text(format!("Turned off by rekindle: {why}")));
            }
        }
        if let Some((_, to)) = self.reviews.iter().find(|(r, _)| r == id) {
            el.push(button(
                format!("update:{id}"),
                format!("Review the update to {name} {to}"),
                false,
            ));
        }
        if let (Some(m), Some(t)) = (&inst.manifest, &inst.trust) {
            let abilities: Vec<&str> = review::screen(m, t, None)
                .abilities
                .into_iter()
                .map(|a| a.description)
                .collect();
            if !abilities.is_empty() {
                el.push(text(format!("It can: {}", abilities.join(" · "))));
            }
            el.extend(review::element_lines(&m.elements).into_iter().map(text));
        }
    }

    /// The Developer tab: a Reload button per plugin, the plugins' log, and
    /// the console.
    fn developer(&self, dev: &[DevPlugin], el: &mut Vec<Element>) {
        el.push(Element::Heading {
            text: "Reload".into(),
        });
        let installed = self.home.installed().unwrap_or_default();
        let plugins: Vec<(String, String)> = dev
            .iter()
            .map(|d| (d.id.clone(), d.name.clone()))
            .chain(installed.iter().map(|i| (i.id.clone(), name_of(i))))
            .collect();
        if plugins.is_empty() {
            el.push(text("No plugins are loaded."));
        }
        for (id, name) in plugins {
            el.push(button(
                format!("reload:{id}"),
                format!("Reload {name}"),
                false,
            ));
        }
        el.push(Element::Separator);

        el.push(Element::Heading { text: "Log".into() });
        let ids = self.log_plugins();
        let selected = self
            .console_filter
            .as_ref()
            .and_then(|f| ids.iter().position(|i| i == f))
            .map_or(0, |p| p as u32 + 1);
        let mut options = vec!["All plugins".to_string()];
        options.extend(ids);
        el.push(Element::Select {
            id: "console-filter".into(),
            label: "Show".into(),
            options,
            selected,
        });
        let rows = self
            .logs
            .iter()
            .rev()
            .filter(|r| self.console_filter.as_deref().is_none_or(|f| r.plugin == f))
            .take(CONSOLE_ROWS)
            .map(|r| {
                vec![
                    level_label(r.level).into(),
                    r.plugin.clone(),
                    r.message.clone(),
                ]
            })
            .collect();
        el.push(Element::Table {
            id: "console-log".into(),
            label: String::new(),
            columns: vec!["level".into(), "plugin".into(), "message".into()],
            rows,
        });
        el.push(button("console-clear", "Clear", false));
        el.push(Element::Separator);

        el.push(Element::Heading {
            text: "Console".into(),
        });
        el.push(text(console::HELP));
        el.push(Element::TextInput {
            id: "console-input".into(),
            label: "Action".into(),
            value: self.console_input.clone(),
            placeholder: r#"{"action":"plugins"}"#.into(),
            multiline: true,
        });
        el.push(button("console-run", "Run", false));
        if let Some(r) = &self.console_result {
            el.push(Element::Text { text: r.clone() });
        }
    }

    /// The console's Run and Clear buttons.
    fn console_control(&mut self, element: &str) -> Result<Vec<Effect>> {
        if !self.home.developer_mode()? {
            bail!("the console needs developer mode");
        }
        if element == "console-clear" {
            self.logs.clear();
            self.console_result = None;
            return Ok(Vec::new());
        }
        Ok(vec![Effect::Eval {
            command: self.console_input.clone(),
        }])
    }

    /// The plugins in the log, sorted.
    fn log_plugins(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.logs.iter().map(|r| r.plugin.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    // ---- interactions ----

    #[expect(
        clippy::too_many_lines,
        reason = "one arm per control of the panel that names no plugin"
    )]
    fn act(&mut self, element: &str, value: &UiValue) -> Result<Vec<Effect>> {
        let on = matches!(value, UiValue::Toggled(true));
        // The menu's switch does what the Settings tab's buttons do.
        let element = match element {
            "developer-mode" if on => "developer-mode-on",
            "developer-mode" => "developer-mode-off",
            e => e,
        };
        if let ("tab", UiValue::Selected(i)) = (element, value) {
            let (tab, _) = *self.tabs().get(*i as usize).context("no such tab")?;
            self.tab = tab;
            self.view = View::Grid;
            self.list = None;
            return Ok(Vec::new());
        }
        if let Some(surface) = element.strip_prefix("shide:") {
            return self.editor_toggle(surface, on);
        }
        // Plugin ids have no colon.
        if let Some((action, id)) = element.split_once(':') {
            return self.act_on(action, id, on);
        }
        match element {
            "install" => Ok(vec![Effect::PickFile]),
            "themes-browse" => {
                self.view = View::Catalog;
                Ok(Vec::new())
            }
            "welcome-done" => self.welcomed(),
            "start-on-login" => {
                self.home.update_config(|c| c.start_on_login = Some(on))?;
                Ok(vec![Effect::StartOnLogin { on }])
            }
            "plugins-browse" => {
                self.view = View::Store;
                Ok(Vec::new())
            }
            "link-install" => {
                let url = store::link(&self.link)?;
                self.notice = Some(format!("Downloading {url}…"));
                Ok(vec![Effect::FetchLink {
                    url: url.to_string(),
                }])
            }
            "themes-import" => {
                self.view = View::Import;
                Ok(Vec::new())
            }
            "themes-new" => self.new_theme(),
            "import-run" => {
                if self.import_text.trim().is_empty() {
                    bail!("Paste a theme's CSS or a link to it first.");
                }
                self.notice = Some("Importing…".into());
                Ok(vec![Effect::Import {
                    text: self.import_text.clone(),
                }])
            }
            "editor-inspect" => {
                self.notice = Some(
                    "Close settings if they are open, then click the part of the client you want to change."
                        .into(),
                );
                Ok(vec![Effect::Inspect { on: true }])
            }
            "editor-export-json" | "editor-export-css" => {
                let id = self
                    .editor
                    .as_ref()
                    .map(|e| e.id.clone())
                    .context("nothing is being edited")?;
                self.export(&id, element == "editor-export-css")
            }
            "quick-theme-save" => self.save_quick_theme(),
            "console-run" | "console-clear" => self.console_control(element),
            "back" if self.showing_welcome() => self.welcomed(),
            "back" => {
                self.back();
                Ok(Vec::new())
            }
            "check-updates" => {
                self.notice = Some("Checking for updates…".into());
                Ok(vec![Effect::CheckUpdates])
            }
            "health" | "update-rekindle" => Ok(self.act_on_build(element)),
            "auto-updates" => {
                self.home.set_manual_updates(!on)?;
                Ok(Vec::new())
            }
            "developer-mode-on" => {
                self.field += 1;
                self.typed.clear();
                self.view = View::DeveloperMode;
                Ok(Vec::new())
            }
            "developer-mode-confirm" => {
                if !matches!(self.view, View::DeveloperMode) {
                    bail!("developer mode isn't being turned on");
                }
                if !self.typed.trim().eq_ignore_ascii_case(CONFIRM_PHRASE) {
                    bail!("Type \"{CONFIRM_PHRASE}\" in the box to turn developer mode on.");
                }
                self.home.set_developer_mode(true)?;
                self.typed.clear();
                self.view = View::Grid;
                self.tab = Tab::Settings;
                self.notice = Some("Developer mode is on.".into());
                Ok(vec![Effect::SyncAll])
            }
            "developer-mode-off" => {
                self.home.set_developer_mode(false)?;
                self.notice = Some(
                    "Developer mode is off. Plugins from outside rekindle have stopped.".into(),
                );
                Ok(vec![Effect::SyncAll])
            }
            "install-reviewed" => {
                let View::Review(p) = std::mem::replace(&mut self.view, View::Grid) else {
                    bail!("nothing to install")
                };
                let (_, record) = self.home.install(&p.wasm, p.sig.as_ref())?;
                self.view = View::Detail(record.id.clone());
                if p.update {
                    self.home.discard_review(&record.id);
                    self.reviews.retain(|(id, _)| *id != record.id);
                }
                self.notice = Some(installed_notice(&p.screen.manifest.name, &record));
                Ok(sync_one(&record.id, true))
            }
            "remove-confirm" | "remove-purge" => {
                let View::Remove { id, name } = std::mem::replace(&mut self.view, View::Grid)
                else {
                    bail!("nothing to remove")
                };
                self.tab = Tab::Installed;
                self.view = self.list.map_or(View::Grid, View::List);
                self.home.uninstall(&id, element == "remove-purge")?;
                self.reviews.retain(|(r, _)| *r != id);
                self.notice = Some(format!("Removed {name}."));
                Ok(sync_one(&id, false))
            }
            "cancel" => {
                if let View::Review(p) = &self.view
                    && p.update
                {
                    self.home.discard_review(&p.screen.manifest.id);
                    self.reviews.retain(|(id, _)| *id != p.screen.manifest.id);
                }
                // Back to the plugin's page from its removal, else to the
                // list or the grid.
                self.view = match std::mem::replace(&mut self.view, View::Grid) {
                    View::Remove { id, .. } => View::Detail(id),
                    _ => self.list.map_or(View::Grid, View::List),
                };
                Ok(Vec::new())
            }
            other => bail!("unknown control `{other}`"),
        }
    }

    /// The Client build page's controls and the offer of a newer rekindle.
    fn act_on_build(&mut self, element: &str) -> Vec<Effect> {
        if element == "health" {
            self.view = View::Health;
            return Vec::new();
        }
        self.notice = Some("Checking for a newer rekindle…".into());
        if matches!(self.view, View::Outdated) {
            self.view = View::Health;
        }
        vec![Effect::UpdateRekindle]
    }

    /// From a plugin's page to the list it was opened from, else to the
    /// grid.
    fn back(&mut self) {
        if matches!(self.view, View::Detail(_)) && self.from_catalog {
            self.from_catalog = false;
            self.view = View::Catalog;
        } else if matches!(self.view, View::Detail(_)) && self.from_store {
            self.from_store = false;
            self.view = View::Store;
        } else if matches!(self.view, View::Store) {
            self.list = Some(List::Plugins);
            self.view = View::List(List::Plugins);
        } else if matches!(self.view, View::Catalog | View::Import | View::Editor) {
            self.list = Some(List::Themes);
            self.view = View::List(List::Themes);
        } else if let (View::Detail(_), Some(list)) = (&self.view, self.list) {
            self.view = View::List(list);
        } else {
            self.list = None;
            self.view = View::Grid;
        }
    }

    /// An interaction with one plugin: `<action>:<id>`. `on` is the value of
    /// a switch.
    fn act_on(&mut self, action: &str, id: &str, on: bool) -> Result<Vec<Effect>> {
        let dev = |on: bool| Ok(vec![Effect::Dev { id: id.into(), on }]);
        match action {
            "open" => {
                self.from_catalog = matches!(self.view, View::Catalog);
                self.from_store = matches!(self.view, View::Store);
                self.view = View::Detail(id.into());
                Ok(Vec::new())
            }
            "use" => {
                let fx = self.use_theme(id)?;
                self.notice = Some("Theme in use.".into());
                Ok(fx)
            }
            "edit" => self.edit(id),
            "export-json" => self.export(id, false),
            "export-css" => self.export(id, true),
            "delete-local" => self.delete_local(id),
            // A theme of the user's is turned on and off by its file; any
            // theme turned on puts the others out of use.
            "on" | "enable" | "disable" if self.is_theme(id) => {
                let on = match action {
                    "enable" => true,
                    "disable" => false,
                    _ => on,
                };
                if on {
                    self.use_theme(id)
                } else {
                    self.stop_theme(id)
                }
            }
            "list" => {
                let list = List::parse(id).with_context(|| format!("no list `{id}`"))?;
                self.list = Some(list);
                self.view = View::List(list);
                Ok(Vec::new())
            }
            // A card's buttons do what the switch on the plugin's page does.
            "on" | "enable" | "disable" => {
                let on = match action {
                    "enable" => true,
                    "disable" => false,
                    _ => on,
                };
                self.home.set_enabled(id, on)?;
                Ok(sync_one(id, false))
            }
            "reload" => {
                if !self.home.developer_mode()? {
                    bail!("reloading needs developer mode");
                }
                Ok(vec![Effect::Reload { id: id.into() }])
            }
            "dev" => dev(on),
            "dev-on" => dev(true),
            "dev-off" => dev(false),
            "review" => {
                let inst = self
                    .home
                    .get(id)?
                    .with_context(|| format!("{id} is not installed"))?;
                let wasm = inst.read_wasm()?;
                let sig = inst.sig.as_deref().map(Signature::load).transpose()?;
                self.start_review(wasm, sig, false)?;
                Ok(Vec::new())
            }
            "update" => {
                let w = self
                    .home
                    .pending_review(id)?
                    .context("that update is no longer available")?;
                self.start_review(w.wasm, w.sig, true)?;
                Ok(Vec::new())
            }
            // `add` is one of rekindle's own plugins and `get` a community
            // one. Both download from the channel; what was downloaded
            // decides the rest.
            "add" | "get" => {
                self.notice = Some("Downloading…".into());
                Ok(vec![Effect::Download { id: id.into() }])
            }
            "remove" => {
                let inst = self
                    .home
                    .get(id)?
                    .with_context(|| format!("{id} is not installed"))?;
                self.view = View::Remove {
                    id: id.into(),
                    name: name_of(&inst),
                };
                Ok(Vec::new())
            }
            _ => bail!("unknown control `{action}:{id}`"),
        }
    }

    /// Install one of rekindle's own plugins (no review) and open its page.
    fn install_first_party(
        &mut self,
        m: &Manifest,
        wasm: &[u8],
        sig: Option<&Signature>,
    ) -> Result<Vec<Effect>> {
        let (_, record) = self.home.install(wasm, sig)?;
        self.notice = Some(installed_notice(&m.name, &record));
        self.view = View::Detail(m.id.clone());
        Ok(sync_one(&m.id, true))
    }

    fn start_review(&mut self, wasm: Vec<u8>, sig: Option<Signature>, update: bool) -> Result<()> {
        let m = manifest::extract(&wasm)?.context("that file isn't a rekindle plugin")?;
        m.validate()?;
        let trust = self.home.trust_of(&wasm, sig.as_ref())?;
        let previous = self.home.record(&m.id)?;
        let screen = review::screen(&m, &trust, previous.as_ref());
        self.view = View::Review(Box::new(Pending {
            screen,
            wasm,
            sig,
            update,
            from: None,
        }));
        Ok(())
    }
}

/// Bring one plugin in the runtime in line with what's installed: start it
/// if it's on and not running, stop it if it's off, blocked, removed or
/// needs review, and with `reload`, swap a running one for the installed
/// file. A plugin that doesn't start is reported, not left half-loaded.
pub fn sync(home: &Home, rt: &mut Runtime, id: &str, reload: bool) -> Result<Synced> {
    let running = rt.plugin(id).is_some();
    match (home.get(id)?.filter(Installed::is_ready), running) {
        (Some(inst), false) => {
            let (wasm, trust) = inst.read_verified()?;
            rt.load(&wasm, trust)?;
            Ok(Synced::Started)
        }
        (Some(inst), true) if reload => {
            let (wasm, trust) = inst.read_verified()?;
            rt.reload(&wasm, trust)?;
            Ok(Synced::Restarted)
        }
        (None, true) => {
            rt.unload(id)?;
            Ok(Synced::Stopped)
        }
        _ => Ok(Synced::Unchanged),
    }
}

/// [`sync`] every installed plugin, and stop running ones no longer
/// installed (`loaded`: the ids the client loaded from the home).
pub fn sync_all(home: &Home, rt: &mut Runtime, loaded: &[String]) -> Vec<(String, Result<Synced>)> {
    let mut ids: Vec<String> = home
        .installed()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.id)
        .collect();
    for id in loaded {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    ids.into_iter()
        .map(|id| {
            let r = sync(home, rt, &id, false);
            (id, r)
        })
        .collect()
}

/// The review screen as panel elements (the GUI form of `review::render`).
fn review_elements(s: &Screen, el: &mut Vec<Element>) {
    let m = &s.manifest;
    el.push(Element::Heading {
        text: format!("Install {} {}?", m.name, m.version),
    });
    if !m.description.is_empty() {
        el.push(text(m.description.clone()));
    }
    if !m.authors.is_empty() {
        el.push(text(format!("By {}", m.authors.join(", "))));
    }
    el.push(text(review::header(&s.trust)));
    for h in &s.headline {
        el.push(text(format!("⚠ {h}")));
    }
    if s.theme {
        el.push(text(review::THEME_NOTE));
    }
    el.extend(s.update_lines().into_iter().map(text));
    let new = |new: bool| if new { "  NEW" } else { "" };
    if s.abilities.is_empty() {
        el.push(text("It can't do anything beyond running."));
    } else {
        el.push(Element::Heading {
            text: "It can".into(),
        });
        for a in &s.abilities {
            el.push(text(format!("• {}{}", a.description, new(a.new))));
        }
    }
    // A plugin that may reach any website says so in its abilities.
    if !s.hosts.is_empty() && !s.manifest.any_host() {
        el.push(Element::Heading {
            text: "It can contact".into(),
        });
        for h in &s.hosts {
            let warn = if h.discord {
                format!(" ({})", review::DISCORD_WARNING)
            } else {
                String::new()
            };
            el.push(text(format!("• {}{warn}{}", h.host, new(h.new))));
        }
    }
    el.extend(s.elements.iter().cloned().map(text));
    if let Some(from) = &s.updates_from {
        el.push(text(review::updates_line(from)));
    }
    el.push(text(format!("Trust: {}", s.trust.describe())));
    el.push(button("install-reviewed", "Install", true));
    el.push(button("cancel", "Cancel", false));
}

fn sync_one(id: &str, reload: bool) -> Vec<Effect> {
    vec![Effect::Sync {
        ids: vec![id.to_string()],
        reload,
    }]
}

/// The notice after an install.
fn installed_notice(name: &str, record: &InstallRecord) -> String {
    let state = if record.enabled {
        "It's on."
    } else {
        "It's off: turn it on below."
    };
    format!("Installed {name} {}. {state}", record.version)
}

/// What a plugin's page says about features this client build can't show.
fn missing_line(slots: &[String], name: &str) -> String {
    let features: Vec<String> = slots.iter().map(|s| slot_feature(s)).collect();
    format!(
        "This version of Discord has no {}, so {name} runs without them.",
        review::and_list(&features)
    )
}

fn level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Error => "error",
        LogLevel::Warn => "warn",
        LogLevel::Info => "info",
        LogLevel::Debug => "debug",
        LogLevel::Trace => "trace",
    }
}

fn name_of(inst: &Installed) -> String {
    inst.manifest
        .as_ref()
        .map_or_else(|| inst.id.clone(), |m| m.name.clone())
}

/// Where an installed plugin is from, for a card's second line.
fn tag(trust: Option<Trust>) -> &'static str {
    match trust {
        Some(Trust::FirstParty) => "rekindle",
        Some(Trust::Community) => "community",
        Some(Trust::ThirdParty) => "not part of rekindle",
        None => "unreadable",
    }
}

fn text(t: impl Into<String>) -> Element {
    Element::Text { text: t.into() }
}

fn button(id: impl Into<String>, label: impl Into<String>, danger: bool) -> Element {
    Element::Button {
        id: id.into(),
        label: label.into(),
        icon: None,
        danger,
    }
}

/// The row at the top of a plugin's page.
fn header(
    title: String,
    meta: String,
    toggle: Option<Switch>,
    action: Option<(String, &str)>,
) -> Element {
    Element::Header {
        back: "back".into(),
        title,
        meta,
        toggle,
        action: action.map(|(id, label)| CardAction {
            id,
            label: label.into(),
        }),
    }
}

fn switch(id: String, value: bool) -> Switch {
    Switch {
        id,
        label: "On".into(),
        value,
    }
}

/// Characters of a description a card shows.
const CARD_TEXT: usize = 90;

/// A card's text: the description's first [`CARD_TEXT`] characters.
fn brief(description: &str) -> String {
    let one_line = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= CARD_TEXT {
        return one_line;
    }
    let cut: String = one_line.chars().take(CARD_TEXT - 1).collect();
    format!("{}…", cut.trim_end())
}

fn card(
    id: &str,
    title: &str,
    meta: String,
    description: &str,
    state: &str,
    action: Option<(String, &str)>,
) -> Card {
    Card {
        id: format!("open:{id}"),
        title: title.into(),
        meta,
        text: brief(description),
        state: state.into(),
        action: action.map(|(id, label)| CardAction {
            id,
            label: label.into(),
        }),
    }
}
