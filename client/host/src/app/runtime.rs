//! The plugin runtime in the app: `rekindle-extension`'s `Driver` on a thread
//! of its own.
//!
//! The Driver starts from a profile with no addresses, so it installs no
//! detours. Its plugins come from the platform's home ([`super::Platform`]),
//! installed and signed as on the desktop, and run on Pulley
//! (`rekindle_plugin_host::runtime::engine`).
//! Their theme reaches the screen as recolours of the guest's cells, from the
//! palette in the config dir (`palette.json`, token to Phoenix's colour).
//!
//! With a look in the config dir (`panel.json`, [`Look`]), rekindle's menu
//! on the client's settings screen is rendered from the Manager: a row for
//! the plugins, one for the themes, and the developer-mode switch. Any other
//! view of the Manager's panel is a page over the screen, which the system
//! back closes as its back button does. On the first launch after rekindle
//! was installed, that page is the Manager's first-run page, drawn where
//! modals go so it covers whatever screen is up, with no back button, until
//! the user presses Done or the system back. Once its
//! root is in the tree the client was sent, the runtime is told, and the
//! home's config keeps the time (`welcome_drawn`). The plugins' chat-bar buttons are
//! mounted where the wire map (`wire.json`) puts the slot, and a plugin's
//! modal goes over the screen. The plugins' tabs go in the client's emoji
//! picker ([`crate::picker`]), and a tab the user picks shows its plugin's
//! panel there. A plugin's `ui-tree` popouts and modals, and a tree in its
//! picker tab, are drawn node by node in the guest's own element kinds
//! ([`crate::tree`]).
//!
//! A press on any of them reaches the runtime as the click the same control
//! reports on the desktop: a row of the menu or a page as an interaction
//! with the Manager's panel, a row of a plugin's own panel on its page as an
//! interaction with that panel, a chat-bar button as a click on it, a row of
//! a modal as an interaction with the plugin's panel. The Manager turns a
//! plugin on or off in the home and the runtime. [`press`] waits up to
//! [`ANSWER_WAIT`] for the runtime to finish, on the guest's thread inside
//! its dispatch. Whatever the runtime changes later is set on the engine at
//! once and flushed on the next dispatch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rekindle_extension::theme::ThemeProfile;
use rekindle_extension::{Driver, ExtArgs, RecoveredProfile};
use rekindle_plugin_host::api::{ChannelRef, CommandReply};
use rekindle_plugin_host::home::Home;
use rekindle_plugin_host::manager;
use rekindle_plugin_host::model::{
    RootKind, SLOT_CHANNEL_MENU, SLOT_CHAT_BAR_BUTTON, SLOT_EXPRESSION_PICKER_TAB, SLOT_GUILD_MENU,
    SLOT_MESSAGE_MENU, SLOT_USER_AREA_BUTTON, SLOT_USER_MENU,
};
use rekindle_ui_hook::panel::rows as model;
use rekindle_ui_hook::{Click, UiInput, Widget};
use rekindle_wire_inject::{Handler, Mount, PluginPress, PluginText, Recolor, Write};

use super::log;
use crate::gateway::{Decision, Passed};
use crate::messages::MessageMap;
use crate::pace::{Every, Pace};
use crate::rows::{self, Look, Press};
use crate::wire::{MenuMap, SlotMap};

/// The palette file in the config dir: the build's theme binding, or
/// Phoenix's colour for each token.
pub(crate) const PALETTE: &str = "palette.json";
/// The look of rekindle's rows, in the config dir.
const LOOK: &str = "panel.json";
/// The wire map, in the config dir: where the chat-bar slot is.
const WIRE_MAP: &str = "wire.json";
/// How often the home's developer mode is read again.
const DEVELOPER_MODE_EVERY: Duration = Duration::from_secs(1);
/// How long a press on one of rekindle's nodes waits for the runtime.
pub(crate) const ANSWER_WAIT: Duration = Duration::from_millis(50);
/// How long a press on rekindle's menu or a page waits. The Manager reads
/// every installed plugin's file and checks its signature to draw a list,
/// which took 170 to 490 ms for 38 plugins on the emulator, and an idle
/// client can go seven seconds without a dispatch to flush a late answer.
pub(crate) const PAGE_WAIT: Duration = Duration::from_millis(600);
/// How long a dispatch waits for the plugins' event filters before the
/// guest receives it unchanged. Filters run on the per-render budget, so
/// only a runtime busy with something else makes one wait this long.
const FILTER_WAIT: Duration = Duration::from_millis(250);
/// How many dispatches' events are logged by name, then one in this many.
const EVENTS_LOGGED: u64 = 64;

/// What the runtime last made of its plugins.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    /// The recolours for the plugins' theme.
    pub(crate) recolors: Vec<Recolor>,
    /// The plugins running, by id.
    pub(crate) running: BTreeSet<String>,
    /// rekindle's menu, the page and the modal shown, if any, and the
    /// plugins' chat-bar buttons.
    pub(crate) mounts: Vec<Mount>,
    /// What the system back does: close the modal or the page on top.
    pub(crate) back: Option<Handler>,
    /// The cells the plugins' message renderers write on the messages
    /// shown.
    pub(crate) cells: Vec<Write>,
    /// The plugins' slash commands, by name.
    pub(crate) commands: BTreeSet<String>,
    /// The rules that put the plugins' values of the theme's tokens that
    /// aren't colours on the guest's nodes, and the ones a plugin's tab in
    /// the emoji picker makes while it is shown.
    pub(crate) rows: Vec<rekindle_wire_inject::RowRule>,
    /// What happens to presses on the guest's nodes: its own tabs in the
    /// emoji picker while a plugin's tab is shown.
    pub(crate) presses: Vec<rekindle_wire_inject::PressRule>,
    /// The `wire-raw` plugins' own work.
    pub(crate) raw: rekindle_wire_inject::Work,
    /// The field of a plugin's tree that takes the keyboard focus, once,
    /// when its root opens.
    pub(crate) focus: Option<rekindle_wire::NodeId>,
    /// Every corner radius the guest draws, times this: the themes'
    /// `radius-scale`.
    pub(crate) radius_scale: Option<f32>,
}

/// What the guest's thread hands the runtime.
enum Request {
    /// One of rekindle's nodes was pressed: run the press, and say when
    /// done.
    Press {
        press: PluginPress,
        done: mpsc::SyncSender<()>,
    },
    /// The user edited one of rekindle's text fields: report its text, and
    /// say when done.
    Text {
        typed: PluginText,
        done: mpsc::SyncSender<()>,
    },
    /// Run a dispatch past the plugins' event filters, and send back its
    /// `d`, or `None` if a plugin dropped it.
    Filter {
        t: String,
        d: serde_json::Value,
        done: mpsc::SyncSender<Option<serde_json::Value>>,
    },
    /// The guest received these dispatches: deliver their events, then
    /// say so.
    Events(Vec<Passed>, mpsc::SyncSender<()>),
    /// The user sent this slash command from the composer: run it, and
    /// send back its reply.
    Slash {
        text: String,
        done: mpsc::SyncSender<CommandReply>,
    },
    /// A REST request or response for the plugins' `http-filter`s, from
    /// [`crate::http`] by the path desktop's hooks take.
    Net(crate::embedded::net::Request),
    /// Something the next tick reads changed ([`wake`]).
    Wake,
}

/// Asked for since the runtime's last tick.
static WOKEN: AtomicBool = AtomicBool::new(false);

/// Have the runtime tick soon: the guest sent a turn, or received an event.
/// Any thread.
pub(crate) fn wake() {
    if !WOKEN.swap(true, Ordering::SeqCst) {
        send(Request::Wake);
    }
}

/// The event kinds some plugin's event filter sees, as bits by
/// `EventKind as u8`. Read on the guest's thread for every dispatch.
static INTERCEPTED: AtomicU64 = AtomicU64::new(0);

static REQUESTS: Mutex<Option<mpsc::Sender<Request>>> = Mutex::new(None);

/// Whether the runtime runs: the config dir holds a palette.
pub(crate) fn wanted() -> bool {
    super::config_file(PALETTE).exists()
}

/// Start the runtime's thread. It reports to logcat once it's up.
pub(crate) fn start() {
    let (tx, rx) = mpsc::channel();
    *requests() = Some(tx.clone());
    // The REST requests reach the runtime's loop as its own requests, so a
    // request wakes it as a press does.
    let net = crate::embedded::net::open();
    let forwarded = std::thread::Builder::new()
        .name("rekindle-net".into())
        .spawn(move || {
            while let Ok(r) = net.recv() {
                if tx.send(Request::Net(r)).is_err() {
                    return;
                }
            }
        });
    if let Err(e) = forwarded {
        log(&format!("runtime: no thread for REST requests: {e}"));
    }
    let spawned = std::thread::Builder::new()
        .name("rekindle-runtime".into())
        .spawn(move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&rx))).is_err() {
                log("runtime: panicked");
            }
            *requests() = None;
        });
    if let Err(e) = spawned {
        log(&format!("runtime: no thread: {e}"));
        *requests() = None;
    }
}

fn requests() -> std::sync::MutexGuard<'static, Option<mpsc::Sender<Request>>> {
    REQUESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a press is the runtime's: on a row of rekindle's section or of a
/// modal, or on a chat-bar button.
pub(crate) fn handles(p: &PluginPress) -> bool {
    [
        rows::SECTION,
        rows::PAGE,
        rows::PAGE_PANEL,
        rows::MODAL,
        rows::MODAL_SCRIM,
        rows::MODAL_CARD,
        SLOT_CHAT_BAR_BUTTON,
        SLOT_USER_AREA_BUTTON,
        crate::picker::TAB,
        crate::picker::BODY,
        crate::picker::GUEST_TAB,
        SLOT_MESSAGE_MENU,
        SLOT_USER_MENU,
        SLOT_CHANNEL_MENU,
        crate::elements::PRESS,
        rows::INSERT,
        rekindle_plugin_host::model::RAW_SURFACE,
        crate::tree::SURFACE,
    ]
    .contains(&p.surface.as_str())
}

/// What the next press on a plugin's menu row is about, as the guest's
/// thread read it off the tree before handing the press over.
static MENU_TARGET: Mutex<Option<rekindle_ui_hook::MenuTargetRef>> = Mutex::new(None);

/// Set what the next press on a menu row is about.
pub(crate) fn set_menu_target(target: Option<rekindle_ui_hook::MenuTargetRef>) {
    *MENU_TARGET
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = target;
}

/// Hand a press to the runtime, and wait up to [`ANSWER_WAIT`] for it, or
/// [`PAGE_WAIT`] on rekindle's menu and pages. True
/// if it answered in time; false if it didn't or isn't running.
pub(crate) fn press(p: &PluginPress) -> bool {
    let (done, answered) = mpsc::sync_channel(1);
    let sent = send(Request::Press {
        press: p.clone(),
        done,
    });
    let wait = if [rows::SECTION, rows::PAGE].contains(&p.surface.as_str()) {
        PAGE_WAIT
    } else {
        ANSWER_WAIT
    };
    sent && super::database::wait(&answered, wait).is_some()
}

/// Report the text the user typed in one of rekindle's fields, and wait
/// as [`press`] does.
pub(crate) fn text(typed: &PluginText) -> bool {
    let (done, answered) = mpsc::sync_channel(1);
    let sent = send(Request::Text {
        typed: typed.clone(),
        done,
    });
    sent && super::database::wait(&answered, ANSWER_WAIT).is_some()
}

/// Run the slash command `text` names, and wait up to [`PAGE_WAIT`] for
/// its reply. `None` if the runtime didn't answer in time or isn't running.
pub(crate) fn slash(text: &str) -> Option<CommandReply> {
    let (done, answered) = mpsc::sync_channel(1);
    let sent = send(Request::Slash {
        text: text.to_string(),
        done,
    });
    sent.then(|| super::database::wait(&answered, PAGE_WAIT))
        .flatten()
}

/// Whether the runtime's thread is up.
pub(crate) fn is_up() -> bool {
    requests().is_some()
}

fn send(r: Request) -> bool {
    requests().as_ref().is_some_and(|tx| tx.send(r).is_ok())
}

/// Whether some plugin's event filter sees the events dispatch `t` causes.
pub(crate) fn intercepts(t: &str) -> bool {
    rekindle_plugin_host::backend::gateway::dispatch_kind(t)
        .is_some_and(|k| INTERCEPTED.load(Ordering::Relaxed) & (1 << (k as u8)) != 0)
}

/// Run dispatch `t` past the plugins' event filters, and wait up to
/// [`FILTER_WAIT`] for them. On the guest's thread, before it receives the
/// dispatch.
pub(crate) fn filter(t: &str, d: &serde_json::Value) -> Decision {
    let (done, answer) = mpsc::sync_channel(1);
    let at = Instant::now();
    if !send(Request::Filter {
        t: t.to_string(),
        d: d.clone(),
        done,
    }) {
        return Decision::Pass;
    }
    let decision = match super::database::wait(&answer, FILTER_WAIT) {
        Some(None) => Decision::Drop,
        Some(Some(new)) if new != *d => Decision::Replace(new),
        Some(Some(_)) => Decision::Pass,
        None => {
            log(&format!(
                "gateway: {t} passed unfiltered after {} ms",
                at.elapsed().as_millis()
            ));
            return Decision::Pass;
        }
    };
    log(&format!(
        "gateway: filter {t} -> {} in {} us",
        match &decision {
            Decision::Pass => "pass",
            Decision::Drop => "drop",
            Decision::Replace(_) => "replace",
        },
        at.elapsed().as_micros()
    ));
    decision
}

/// How long the guest's thread waits for the plugins to handle the events
/// of the dispatches it received.
const EVENTS_WAIT: Duration = Duration::from_millis(100);

/// Hand the dispatches the guest received to the runtime, for their events,
/// and wait up to [`EVENTS_WAIT`] for the plugins to handle them. On the
/// guest's thread, which makes the plugins' reads of the guest's store
/// meanwhile: otherwise a read waits for the guest's next turn or call, and
/// a handler that reads the client runs past its time limit on an idle
/// guest.
pub(crate) fn received(passed: Vec<Passed>) {
    if passed.is_empty() {
        return;
    }
    let (done, handled) = mpsc::sync_channel(1);
    if send(Request::Events(passed, done)) {
        let _ = super::database::wait(&handled, EVENTS_WAIT);
    }
}

/// What the runtime draws with, and what it drew.
struct Surfaces {
    /// The look of rekindle's rows as the config dir has it, when it has
    /// one, and that look in the theme of the palette the guest named last.
    look_read: Option<Look>,
    look: Option<Look>,
    /// How many palettes the guest had named when `look` was painted.
    look_named: Option<u64>,
    /// The chat-bar slot, when the wire map has one.
    chat_bar: Option<SlotMap>,
    /// The user-area slot, when the wire map has one.
    user_area: Option<SlotMap>,
    /// Where the messages are, when the wire map says.
    messages: Option<MessageMap>,
    /// Where each menu is drawn, by slot, when the wire map says.
    menus: BTreeMap<String, MenuMap>,
    /// The rules for the theme's tokens that aren't colours.
    values: crate::wire::ValueMap,
    /// The client's emoji picker, when the wire map says where it is.
    picker: Option<crate::picker::PickerMap>,
    /// Where each decoration kind's nodes are, from the wire map.
    decorations: crate::decor::DecorMap,
    /// The presence dots of each status, and the nodes of other tokens the
    /// host draws, from the wire map.
    status_dots: crate::drawn::DotMap,
    token_cells: crate::drawn::TokenMap,
    /// The client's elements by name, from the wire map, and the ids of the
    /// plugins' inserts next to them.
    elements: BTreeMap<String, rekindle_wire_inject::Selector>,
    /// The client's named surfaces, from the wire map, for the plugins'
    /// styles of them.
    named: BTreeMap<String, rekindle_wire_inject::Selector>,
    /// What the themes' files made, kept while they stay the same.
    assets: crate::styles::Drawn,
    /// The theme's faces and how many font files were registered, as last
    /// set.
    fonts: Option<(super::fonts::Faces, usize)>,
    insert_slots: crate::elements::Slots,
    raw_slots: crate::elements::RawSlots,
    /// The plugin's tab shown in the picker, as (plugin, tab id).
    picker_shown: Option<(String, String)>,
    /// The picker as the guest's tree had it when last read, and the turns
    /// the guest had sent then.
    picker_colors: Option<crate::picker::Colors>,
    picker_read_at: Option<u64>,
    /// The body shown, and which block of ids it has.
    picker_body: Option<Mount>,
    picker_block: usize,
    /// The plugins' values of those tokens when last logged.
    values_seen: Vec<(String, rekindle_plugin_host::model::ThemeValue)>,
    /// The turns the guest had sent when the messages were last read, and
    /// the cells the renderers made of them.
    read_at: Option<u64>,
    message_cells: Vec<Write>,
    /// The recolours those cells took.
    message_recolors: Vec<Recolor>,
    home: Home,
    /// The home's developer mode, read every [`DEVELOPER_MODE_EVERY`] and
    /// after a press.
    developer_mode: bool,
    developer_mode_read: Every,
    /// When the messages are read again with no new turn, and the theme
    /// report is made again.
    messages_again: Every,
    theme_report_again: Every,
    /// What a press on each of rekindle's rows reports, by handler surface
    /// and element, from the last render.
    presses: BTreeMap<(String, String), Press>,
    /// The Manager's menu. Reading it reads every installed plugin, so it
    /// is read again only after a press and when developer mode changes.
    menu: Vec<Widget>,
    /// The page shown, and which block of ids it has.
    page: Option<Mount>,
    block: usize,
    /// The mount ids of the plugins' open tree roots.
    tree_ids: crate::tree::Ids,
    /// The toasts shown, by id, and how many sets of them were shown.
    toasts: Vec<u64>,
    toast_sets: u32,
    /// What the set is over.
    toasts_over: rows::Over,
    /// The palettes the guest had named when plugins' reads of the
    /// client's colours were last set.
    seeded: Option<u64>,
    /// The theme report last logged.
    theme_report: String,
    /// The message each ghost row follows, by (channel, id), with `None`
    /// for a ghost the store had no answer for, and the turns the guest
    /// had sent when the ghosts were last read.
    ghost_after: BTreeMap<(u64, u64), Option<u64>>,
    ghosts_read_at: Option<u64>,
    /// The channel open when the ghosts were last read.
    ghosts_channel: Option<u64>,
    /// The author of each message a decoration keyed by author was looked
    /// for on, `None` where the store had no answer, and the turns the
    /// guest had sent when they were last read.
    authors: BTreeMap<u64, Option<u64>>,
    authors_read_at: Option<(u64, std::time::Instant)>,
    /// The rules that give images a plugin's URL, and the turns the guest
    /// had sent when its images were last read.
    media: Vec<rekindle_wire_inject::RowRule>,
    media_read_at: Option<u64>,
    /// What the modals last drawn were over, and the closes of those that
    /// close with it.
    modals_over: rows::Over,
    modal_closes: Vec<rekindle_wire_inject::Handler>,
}

impl Surfaces {
    fn load(home: Home) -> Surfaces {
        let look = std::fs::read_to_string(super::config_file(LOOK))
            .ok()
            .and_then(|json| {
                Look::from_json(&json)
                    .inspect_err(|e| log(&format!("runtime: {LOOK}: {}", crate::err(e))))
                    .ok()
            });
        let path = super::config_file(WIRE_MAP);
        let map = if path.exists() {
            crate::wire::read_wire_map(&path)
                .inspect_err(|e| log(&format!("runtime: {}", crate::err(e))))
                .ok()
        } else {
            None
        };
        let mut map = map.unwrap_or_default();
        let status_dots = std::mem::take(&mut map.status_dots);
        let named = std::mem::take(&mut map.surfaces);
        let token_cells = std::mem::take(&mut map.token_cells);
        let (chat_bar, messages, menus, values, picker, decorations, elements) = (
            map.slots.remove(SLOT_CHAT_BAR_BUTTON),
            map.messages.take(),
            std::mem::take(&mut map.menus),
            std::mem::take(&mut map.values),
            map.picker(),
            std::mem::take(&mut map.decorations),
            map.elements,
        );
        let user_area = map.slots.remove(SLOT_USER_AREA_BUTTON);
        let developer_mode = home.developer_mode().unwrap_or(false);
        Surfaces {
            look: look.clone(),
            look_read: look,
            look_named: None,
            chat_bar,
            user_area,
            messages,
            menus,
            values,
            picker,
            decorations,
            status_dots,
            token_cells,
            elements,
            named,
            assets: crate::styles::Drawn::default(),
            fonts: None,
            insert_slots: crate::elements::Slots::default(),
            raw_slots: crate::elements::RawSlots::default(),
            picker_shown: None,
            picker_colors: None,
            picker_read_at: None,
            picker_body: None,
            picker_block: 0,
            values_seen: Vec::new(),
            read_at: None,
            message_cells: Vec::new(),
            message_recolors: Vec::new(),
            home,
            developer_mode,
            developer_mode_read: Every::new(DEVELOPER_MODE_EVERY),
            messages_again: Every::new(MESSAGES_EVERY),
            theme_report_again: Every::new(THEME_REPORT_EVERY),
            presses: BTreeMap::new(),
            menu: Vec::new(),
            page: None,
            block: 0,
            tree_ids: crate::tree::Ids::default(),
            toasts: Vec::new(),
            toast_sets: 0,
            toasts_over: rows::Over::Screen,
            seeded: None,
            theme_report: String::new(),
            ghost_after: BTreeMap::new(),
            ghosts_read_at: None,
            ghosts_channel: None,
            authors: BTreeMap::new(),
            authors_read_at: None,
            media: Vec::new(),
            media_read_at: None,
            modals_over: rows::Over::Screen,
            modal_closes: Vec::new(),
        }
    }

    /// The click a press reports, if it reports one. `running` is the
    /// plugins running.
    fn click(&self, p: &PluginPress, running: &BTreeSet<String>) -> Option<Click> {
        if p.surface == SLOT_CHAT_BAR_BUTTON {
            return Some(Click::Button {
                plugin: p.plugin.clone(),
                item: p.element.clone(),
            });
        }
        if p.surface == SLOT_USER_AREA_BUTTON {
            return Some(Click::Slot {
                plugin: p.plugin.clone(),
                slot: SLOT_USER_AREA_BUTTON.into(),
                item: p.element.clone(),
            });
        }
        if p.surface == crate::picker::TAB {
            return Some(Click::Slot {
                plugin: p.plugin.clone(),
                slot: SLOT_EXPRESSION_PICKER_TAB.into(),
                item: p.element.clone(),
            });
        }
        if p.surface == crate::elements::PRESS {
            return Some(crate::elements::click(&p.plugin, &p.element));
        }
        if p.surface == rekindle_plugin_host::model::RAW_SURFACE {
            return Some(crate::elements::raw_click(&p.plugin, &p.element));
        }
        if self.menus.contains_key(&p.surface) {
            let target = MENU_TARGET
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()?;
            return Some(Click::Menu {
                plugin: p.plugin.clone(),
                item: p.element.clone(),
                target,
            });
        }
        let Some(press) = self.presses.get(&(p.surface.clone(), p.element.clone())) else {
            // A plugin's switch in a fixed section (`work.json`) is the
            // Manager's own switch for it, flipped from whether it runs.
            let id = p.element.strip_prefix("on:")?;
            return (p.surface == rows::SECTION).then(|| Click::Ui {
                plugin: manager::OWNER.into(),
                panel: manager::PANEL.into(),
                element: p.element.clone(),
                value: UiInput::Toggled(!running.contains(id)),
            });
        };
        Some(match press.clone() {
            Press::Ui {
                plugin,
                panel,
                element,
                value,
            } => Click::Ui {
                plugin,
                panel,
                element,
                value,
            },
            Press::Close { plugin } => Click::Modal { plugin },
        })
    }
}

/// Bring the runtime up and serve it until the process ends.
fn run(rx: &mpsc::Receiver<Request>) {
    let started = Instant::now();
    // The plugins load while the client starts, and compile when the cache
    // has no copy. At the background priority the client's threads come
    // first. The compiler's threads start from this one and keep the
    // background priority.
    #[cfg(target_os = "android")]
    crate::android::set_nice(crate::android::NICE_BACKGROUND);
    let up = up();
    #[cfg(target_os = "android")]
    crate::android::set_nice(crate::android::NICE_DEFAULT);
    let (mut driver, home) = match up {
        Ok(d) => d,
        Err(e) => {
            log(&format!("runtime: not started: {}", crate::err(&e)));
            return;
        }
    };
    let mut surfaces = Surfaces::load(home);
    // The first-run page, which the manager shows until the user closes
    // it once: on the first launch after rekindle was installed.
    rekindle_extension::welcome::offer();
    match surfaces.home.installed() {
        Ok(list) => log(&format!(
            "runtime: home {} has {} installed: {:?}",
            surfaces.home.root().display(),
            list.len(),
            list.iter()
                .map(|i| format!("{}:{:?}", i.id, i.state))
                .collect::<Vec<_>>(),
        )),
        Err(e) => log(&format!(
            "runtime: home installed() error: {}",
            crate::err(&e)
        )),
    }
    let engine = rekindle_plugin_host::runtime::engine().map(|e| e.is_pulley());
    let plugins: Vec<String> = driver
        .rekindle()
        .infos()
        .iter()
        .map(|p| {
            let caps: Vec<&str> = p.granted.iter().map(|c| c.as_str()).collect();
            format!(
                "{}@{}({},{:?},caps={})",
                p.id,
                p.version,
                p.trust.as_str(),
                p.status,
                caps.join("+")
            )
        })
        .collect();
    log(&format!(
        "runtime up in {} ms: pulley={} plugins=[{}] developer_mode={} section={} chat_bar={} picker={}",
        started.elapsed().as_millis(),
        engine.map_or_else(|e| crate::err(&e), |p| p.to_string()),
        plugins.join(" "),
        surfaces.developer_mode,
        surfaces.look.is_some(),
        surfaces.chat_bar.is_some(),
        surfaces.picker.is_some(),
    ));
    let mut logs = 0;
    report_health(&mut driver);
    surfaces.menu = driver.rekindle().menu();
    publish(&mut driver, &mut surfaces);
    let mut received = 0u64;
    let mut net = crate::embedded::net::Pending::default();
    let mut pace = Pace::new(Instant::now());
    loop {
        // Whether the tick follows a request, which may leave something for
        // the one after.
        let mut served = true;
        let wait = pace.wait(Instant::now(), driver.rekindle().next_watch());
        match rx.recv_timeout(wait) {
            Ok(Request::Wake) => {
                pace.woken();
                if !pace.due(Instant::now()) {
                    continue;
                }
                served = false;
            }
            Ok(Request::Text { typed, done }) => {
                // Only a tree's field reports its submit.
                if !typed.submit || typed.press.surface == crate::tree::SURFACE {
                    let text = (typed.text.as_str(), typed.submit);
                    serve(&mut driver, &mut surfaces, &typed.press, Some(text));
                }
                let _ = done.send(());
            }
            Ok(Request::Press { press, done }) => {
                serve(&mut driver, &mut surfaces, &press, None);
                // The press may have stopped waiting.
                let _ = done.send(());
                // The menu's counts, after the press is answered: reading
                // them reads every installed plugin.
                surfaces.menu = driver.rekindle().menu();
            }
            Ok(Request::Filter { t, d, done }) => {
                // The dispatch may have stopped waiting.
                let _ = done.send(driver.rekindle().gateway_filter(&t, d));
            }
            Ok(Request::Events(passed, done)) => {
                deliver_events(&mut driver, passed, &mut received);
                // The guest may have stopped waiting.
                let _ = done.try_send(());
            }
            Ok(Request::Net(r)) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                net.serve(driver.rekindle(), r, now, log);
            }
            Ok(Request::Slash { text, done }) => {
                // The command may have stopped waiting.
                let _ = done.send(run_slash(&mut driver, &text));
            }
            // Between ticks, only the home's folders are read.
            Err(mpsc::RecvTimeoutError::Timeout) => {
                served = driver.rekindle().watch();
                if !served && !pace.due(Instant::now()) {
                    continue;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        // Before the tick reads anything: a change it misses asks again.
        WOKEN.store(false, Ordering::SeqCst);
        driver.tick();
        crate::embedded::net::publish(driver.rekindle());
        let kinds = driver.rekindle().intercepted_kinds();
        let bits = kinds.iter().fold(0u64, |bits, k| bits | (1 << (*k as u8)));
        if INTERCEPTED.swap(bits, Ordering::Relaxed) != bits {
            log(&format!("gateway: intercepted kinds now {kinds:?}"));
        }
        if report_health(&mut driver) {
            surfaces.menu = driver.rekindle().menu();
        }
        if surfaces.developer_mode_read.due() {
            let now = surfaces.home.developer_mode().unwrap_or(false);
            if now != surfaces.developer_mode {
                surfaces.developer_mode = now;
                surfaces.menu = driver.rekindle().menu();
            }
        }
        let (_, changed) = publish(&mut driver, &mut surfaces);
        let (records, next) = driver.rekindle().logs_since(logs);
        logs = next;
        for r in records {
            log(&format!("plugin {} {:?}: {}", r.plugin, r.level, r.message));
        }
        // A page shows what other threads finish: downloads, thumbnails,
        // the console's lines. A toast goes when its time is up.
        let more = served || changed || surfaces.page.is_some() || !surfaces.toasts.is_empty();
        pace.ticked(Instant::now(), more, driver.rekindle().next_timer());
    }
}

/// Give rekindle's settings the client build and the points the platform's
/// hooks reported ([`super::report_integrations`]), once they have.
/// Whether there was a report.
fn report_health(driver: &mut Driver) -> bool {
    let Some(integrations) = super::take_integrations() else {
        return false;
    };
    let build = crate::client_build::running();
    log(&format!(
        "health: {} build {} with {} of {} points found",
        crate::client_build::PLATFORM,
        build.as_deref().unwrap_or("unknown"),
        integrations.iter().filter(|i| i.found()).count(),
        integrations.len(),
    ));
    driver
        .rekindle()
        .set_health(rekindle_plugin_host::health::Health {
            platform: crate::client_build::PLATFORM.into(),
            build,
            integrations,
        });
    true
}

/// The emoji fetched from the themes' pack URLs, kept in the config dir.
fn emoji_fetch() -> &'static rekindle_plugin_host::emoji_fetch::EmojiFetch {
    static FETCH: std::sync::OnceLock<rekindle_plugin_host::emoji_fetch::EmojiFetch> =
        std::sync::OnceLock::new();
    FETCH.get_or_init(|| {
        rekindle_plugin_host::emoji_fetch::EmojiFetch::new(
            super::config_file("emoji-cache"),
            Box::new(rekindle_plugin_host::net::UreqClient),
        )
    })
}

/// What drawing `roots` reads from the client: the keyboard's height, and
/// the avatars the guest shows when a root has one.
fn tree_context(roots: &[rekindle_extension::trees::Drawn]) -> crate::tree::Context {
    static KEYBOARD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let avatars = crate::tree::wants_avatars(roots);
    let keyboard = super::with_engine(|e| e.keyboard()).unwrap_or(0.0);
    if KEYBOARD.swap(keyboard.to_bits(), Ordering::Relaxed) != keyboard.to_bits() {
        log(&format!("tree: the keyboard is {keyboard} high"));
    }
    super::with_engine(|e| {
        let closing = super::menus::still_closing(e.guest());
        crate::tree::Context {
            keyboard: e.keyboard(),
            top: e.top_inset(),
            avatars: if avatars {
                crate::tree::avatars(e.guest())
            } else {
                Default::default()
            },
            guest_sheet: crate::tree::sheet_up(e.guest(), closing),
            sheet_stacks: crate::tree::sheet_stacks(e.guest(), closing),
            presented: crate::tree::presented(e.guest()),
        }
    })
    .unwrap_or_default()
}

/// Hand the dispatches the guest received to the plugins as events. The
/// first [`EVENTS_LOGGED`] are logged, then one in that many.
fn deliver_events(driver: &mut Driver, passed: Vec<Passed>, received: &mut u64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    for p in passed {
        let n = driver.rekindle().gateway_events(&p.t, p.d(), now);
        *received += 1;
        if *received <= EVENTS_LOGGED || received.is_multiple_of(EVENTS_LOGGED) {
            log(&format!("gateway #{received}: {} -> {n} event(s)", p.t));
        }
    }
}

/// Run one press: queue the click it reports, let the Driver take it, and
/// hand the engine what changed.
fn serve(
    driver: &mut Driver,
    surfaces: &mut Surfaces,
    p: &PluginPress,
    text: Option<(&str, bool)>,
) {
    let at = Instant::now();
    if p.surface == crate::tree::SURFACE {
        let line = crate::tree::deliver(&p.plugin, &p.element, text);
        driver.pump();
        publish(driver, surfaces);
        if !line.is_empty() {
            log(&format!("{line} in {} us", at.elapsed().as_micros()));
        }
        return;
    }
    let text = text.map(|(t, _)| t);
    let before = running(driver);
    match p.surface.as_str() {
        crate::picker::TAB => surfaces.picker_shown = Some((p.plugin.clone(), p.element.clone())),
        crate::picker::GUEST_TAB => surfaces.picker_shown = None,
        _ => {}
    }
    let mut click = surfaces.click(p, &before);
    // An edit of a text field reports the field's text.
    if let (Some(t), Some(Click::Ui { value, .. })) = (text, click.as_mut()) {
        *value = UiInput::Text(t.to_string());
    }
    let what = match &click {
        Some(Click::Ui {
            plugin,
            element,
            value,
            ..
        }) => format!("{plugin}:{element}={value:?}"),
        Some(Click::Button { plugin, item }) => format!("button {plugin}/{item}"),
        Some(Click::Modal { plugin }) => format!("close {plugin}"),
        Some(Click::Menu {
            plugin,
            item,
            target,
        }) => format!("menu {plugin}/{item} on {target:?}"),
        Some(Click::Slot { plugin, slot, item }) => format!("{slot} {plugin}/{item}"),
        _ if p.surface == crate::picker::GUEST_TAB => "picker: the client's own tab".into(),
        _ => "nothing".into(),
    };
    if let Some(click) = click {
        rekindle_ui_hook::queue_click(click);
    }
    driver.pump();
    surfaces.developer_mode = surfaces.home.developer_mode().unwrap_or(false);
    let (state, _) = publish(driver, surfaces);
    let load = driver.rekindle().last_load();
    let started: Vec<&String> = state.running.difference(&before).collect();
    let stopped: Vec<&String> = before.difference(&state.running).collect();
    log(&format!(
        "runtime: {}/{}/{} -> {what} in {} ms: started={started:?} stopped={stopped:?} \
         (last load: compile {} ms, instantiate {} ms, activate {} ms) running={:?} \
         recolors={} mounts={} page={} developer_mode={}",
        p.plugin,
        p.surface,
        p.element,
        at.elapsed().as_millis(),
        load.compile.as_millis(),
        load.instantiate.as_millis(),
        load.activate.as_millis(),
        state.running,
        state.recolors.len(),
        state.mounts.len(),
        page_title(&state),
        surfaces.developer_mode,
    ));
}

/// Run the slash command `text` names. A command no plugin has, or options
/// it can't read, reply as a message only the user sees.
fn run_slash(driver: &mut Driver, text: &str) -> CommandReply {
    let commands = driver.slash_commands();
    let Some((plugin, cmd)) = rekindle_extension::slash::find(&commands, text) else {
        return local(&format!("No plugin has {text:?}."));
    };
    // Which channel the composer is in isn't read off the wire yet.
    let channel = ChannelRef {
        id: 0,
        name: String::new(),
        guild: None,
        kind: 0,
    };
    match rekindle_extension::slash::invocation(cmd, text, channel) {
        Ok(inv) => driver.rekindle().slash_command(plugin, &inv),
        Err(e) => local(&e),
    }
}

/// A reply only the user sees, of plain text.
fn local(text: &str) -> CommandReply {
    CommandReply::Local(vec![rekindle_plugin_host::api::Span {
        text: text.to_string(),
        bold: false,
        italic: false,
        code: false,
        color: None,
        target: None,
    }])
}

/// The title of the page shown, for the log: the text of the page bar's
/// title, `-` for none.
fn page_title(state: &State) -> String {
    state
        .mounts
        .iter()
        .filter(|m| {
            m.nodes.iter().any(|n| {
                n.cells.iter().any(|c| {
                    c.prop == rekindle_wire::a11y::ids::ID
                        && c.value == rekindle_wire::Value::Str("rekindle.page".into())
                })
            })
        })
        .flat_map(|m| &m.nodes)
        // The bar's title is the page's last text.
        .rfind(|n| n.kind == rekindle_wire::ElementKind::TEXT)
        .and_then(|n| {
            n.cells
                .iter()
                .find(|c| c.prop == rekindle_wire_inject::TEXT)
        })
        .map_or_else(|| "-".into(), |c| format!("{:?}", c.value))
}

/// How often the messages are read again with no new turn: a renderer's
/// settings may have changed.
const MESSAGES_EVERY: Duration = Duration::from_secs(1);

/// The cells the plugins' message renderers write on the messages the
/// guest shows, in the theme's colours. The guest's tree is read only after
/// it sent a turn, when the theme changes, or every [`MESSAGES_EVERY`], and
/// only while a plugin renders messages.
fn message_cells(driver: &mut Driver, surfaces: &mut Surfaces, recolors: &[Recolor]) -> Vec<Write> {
    let Some(map) = surfaces.messages.clone() else {
        return Vec::new();
    };
    let renders = driver
        .rekindle()
        .infos()
        .iter()
        .any(|p| p.granted.iter().any(|c| c.as_str() == "render-messages"));
    if !renders {
        surfaces.read_at = None;
        surfaces.message_cells.clear();
        return Vec::new();
    }
    let turns = super::TURNS.load(Ordering::Relaxed);
    let same = surfaces.read_at == Some(turns) && surfaces.message_recolors == recolors;
    if same && !surfaces.messages_again.due() {
        return surfaces.message_cells.clone();
    }
    surfaces.read_at = Some(turns);
    surfaces.message_recolors = recolors.to_vec();
    let shown = super::with_engine(|e| crate::messages::shown(e.guest(), &map)).unwrap_or_default();
    let ids: Vec<(u64, String)> = shown.iter().map(|m| (m.id, m.content.clone())).collect();
    let looks = driver.render_messages(&ids);
    let cells: Vec<Write> = shown
        .iter()
        .zip(&looks)
        .flat_map(|(m, look)| crate::messages::writes(&map, m, look, recolors))
        .collect();
    if cells != surfaces.message_cells {
        log(&format!(
            "messages: {} shown, {} with a look",
            shown.len(),
            looks.iter().filter(|l| !l.is_empty()).count()
        ));
    }
    surfaces.message_cells.clone_from(&cells);
    cells
}

/// The plugins running, by id.
fn running(driver: &mut Driver) -> BTreeSet<String> {
    driver
        .rekindle()
        .infos()
        .into_iter()
        .map(|p| p.id)
        .collect()
}

/// Start the Driver on the app's home, with the palette's tokens as the
/// client's, and its theme and chat-bar buttons on the wire.
fn up() -> anyhow::Result<(Driver, Home)> {
    let home = super::home();
    std::fs::create_dir_all(&home)?;
    // A binding's tokens take their colours from the palette the guest
    // names. An older palette file lists the colours itself.
    let palettes = match super::theme::load() {
        Some(_) => vec![live_palette()],
        None => crate::layout::read_palette(&super::config_file(PALETTE)),
    };
    let names: BTreeSet<String> = match super::theme::load() {
        Some(b) => b.names().map(str::to_string).collect(),
        None => palettes
            .iter()
            .flat_map(|(_, t)| t.iter().map(|(name, _)| name.clone()))
            .collect(),
    };
    if names.is_empty() {
        anyhow::bail!("no palette in {}", super::config_file(PALETTE).display());
    }
    // A token's place in the client's theme value. With no theme function
    // to detour, only the names count: they are the tokens plugins can set.
    let tokens: Vec<&String> = names.iter().collect();
    let map = wire_map();
    let picker = map
        .as_ref()
        .and_then(crate::wire::WireMap::picker)
        .is_some();
    // The decorations and accessories the map has places for, before the
    // plugins start and ask.
    if let Some(m) = &map {
        crate::decor::offer(&m.decorations, m.messages.as_ref());
        rekindle_extension::draw_user_area(m.slots.contains_key(SLOT_USER_AREA_BUTTON));
        if let Some(messages) = &m.messages {
            crate::messages::read_from_screen(messages);
        }
        rekindle_ui_hook::set_platform_tokens(crate::drawn::tokens(&m.status_dots, &m.token_cells));
    }
    let profile = RecoveredProfile {
        theme: ThemeProfile {
            addr: None,
            return_size: tokens.len() * 16,
            offsets: tokens
                .iter()
                .enumerate()
                .map(|(i, t)| ((*t).clone(), i * 16))
                .collect(),
        },
        registry: None,
        compose: None,
        framework: None,
        // The named surfaces the wire map finds, for the plugins' styles.
        surfaces: map
            .as_ref()
            .map(|m| {
                m.surfaces
                    .keys()
                    .filter(|s| rekindle_plugin_host::model::SURFACES.contains(&s.as_str()))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default(),
        slash_commands: true,
        wire_menus: true,
        wire_picker_tabs: picker,
        elements: map
            .map(|m| {
                m.elements
                    .into_iter()
                    .map(|(name, sel)| (name, serde_json::to_string(&sel).unwrap_or_default()))
                    .collect()
            })
            .unwrap_or_default(),
        wire_values: true,
        // `super::typing` drops the guest's typing requests.
        tweaks: vec![rekindle_extension::tweaks::SILENT_TYPING.to_string()],
    };
    let args = ExtArgs {
        dev_paths: Vec::new(),
        load_installed: true,
        memory_storage: false,
        // Plugins reach the hosts their manifests list over rekindle's own
        // HTTPS client.
        allow_network: true,
        wait_for_client: false,
        home: Some(home.clone()),
    };
    // The plugins' popouts and modals are drawn as trees where the look has
    // a layer over the screen for them, before the plugins start and ask
    // what is drawn.
    let layer = std::fs::read_to_string(super::config_file(LOOK))
        .ok()
        .and_then(|json| Look::from_json(&json).ok())
        .is_some_and(|l| l.modal_under.is_some());
    rekindle_extension::trees::draw(layer.then(|| crate::tree::drawing(picker)));
    // SAFETY: the profile has no addresses, so the Driver installs nothing.
    let mut driver = unsafe { Driver::start(args, profile) }.map_err(|e| anyhow::anyhow!(e))?;
    driver.set_style_platform(crate::styles::PLATFORM);
    driver.use_framework_theme(palettes);
    driver.use_wire_theme();
    driver.use_wire_chat_bar();
    // Plugins read the client from the guest's own store, also while a
    // hook on the guest's thread waits on them.
    crate::embedded::net::serve_while_waiting(super::database::serve);
    rekindle_extension::read_cache(rekindle_plugin_host::backend::cache::CacheStore::new(
        Box::new(super::database::GuestStore),
    ));
    Ok((driver, Home::new(home)))
}

/// The client's colour for each token, as a palette for the Driver: the
/// palette the guest named last, by its theme.
fn live_palette() -> (String, Vec<(String, u32)>) {
    let values = super::theme::values()
        .into_iter()
        .map(|b| (b.token, b.value))
        .collect();
    (super::theme::shown(), values)
}

/// The wire map in the config dir, if it has one it can read.
fn wire_map() -> Option<crate::wire::WireMap> {
    let path = super::config_file(WIRE_MAP);
    path.exists()
        .then(|| crate::wire::read_wire_map(&path).ok())
        .flatten()
}

/// The plugins' tabs in the emoji picker, with the one the user picked
/// shown while the picker is open. The guest's tree is read again only
/// after it sent a turn.
fn picker(driver: &mut Driver, surfaces: &mut Surfaces) -> crate::picker::Drawn {
    let Some(map) = surfaces.picker.clone() else {
        return crate::picker::Drawn::default();
    };
    let tabs: Vec<crate::picker::Tab> = driver
        .picker_tabs()
        .into_iter()
        .map(|t| crate::picker::Tab {
            plugin: t.plugin,
            id: t.id,
            title: t.title,
        })
        .collect();
    if tabs.is_empty() {
        surfaces.picker_shown = None;
        return crate::picker::Drawn::default();
    }
    let turns = super::TURNS.load(Ordering::Relaxed);
    if surfaces.picker_read_at != Some(turns) {
        surfaces.picker_read_at = Some(turns);
        let read =
            super::with_engine(|e| crate::picker::read(e.guest(), &map, |s| e.find(s))).flatten();
        // The guest animates its tabs' text from a worklet, and writes their
        // `color` cells only when it creates them, so the colours are the
        // ones read when the picker opened.
        match (read, &surfaces.picker_colors) {
            (None, Some(_)) => {
                log("picker: closed");
                surfaces.picker_colors = None;
            }
            (Some(read), None) => {
                log(&format!("picker: open {read:?}"));
                surfaces.picker_colors = Some(read);
            }
            _ => {}
        }
    }
    let Some(colors) = surfaces.picker_colors.clone() else {
        // The picker closing takes a plugin's tab down.
        surfaces.picker_shown = None;
        surfaces.picker_body = None;
        return crate::picker::Drawn::default();
    };
    let shown = surfaces
        .picker_shown
        .as_ref()
        .and_then(|(plugin, id)| tabs.iter().position(|t| &t.plugin == plugin && &t.id == id));
    if shown.is_none() {
        surfaces.picker_shown = None;
    }
    let panels = rekindle_ui_hook::panels();
    let panel = shown.and_then(|i| {
        panels
            .iter()
            .find(|p| p.plugin == tabs[i].plugin && p.id == tabs[i].id)
    });
    // A tab whose body is a tree of the plugin's is drawn from the tree, and
    // the engine changes it in place.
    let tree = shown.and_then(|i| {
        rekindle_extension::trees::roots().into_iter().find(|r| {
            r.plugin == tabs[i].plugin
                && matches!(&r.root.kind, RootKind::PickerTab { item } if *item == tabs[i].id)
        })
    });
    let body = match (&tree, &surfaces.look) {
        (Some(r), Some(look)) => {
            let cells = crate::picker::tree_body_cells(&map, &r.plugin, &r.root.surface);
            let ctx = tree_context(std::slice::from_ref(r));
            crate::tree::picker_body(look, r, &mut surfaces.tree_ids, cells, &ctx)
        }
        _ => {
            crate::tree::picker_closed(&mut surfaces.tree_ids);
            None
        }
    };
    if body.is_some() {
        let drawn = crate::picker::draw(&map, &colors, &tabs, shown.map(|i| (i, None)), body, 0);
        surfaces.picker_body = None;
        return drawn;
    }
    let draw =
        |block| crate::picker::draw(&map, &colors, &tabs, shown.map(|i| (i, panel)), None, block);
    let mut drawn = draw(surfaces.picker_block);
    // A body of another shape goes under the other block of ids, so the
    // old one is taken out before the new one is made.
    let body = |d: &crate::picker::Drawn| shown.and_then(|_| d.mounts.last().cloned());
    if let (Some(old), Some(new)) = (&surfaces.picker_body, body(&drawn))
        && !old.same_shape(&new)
    {
        surfaces.picker_block ^= 1;
        drawn = draw(surfaces.picker_block);
    }
    surfaces.picker_body = body(&drawn);
    drawn
}

/// How often the theme report is made.
const THEME_REPORT_EVERY: Duration = Duration::from_secs(2);

/// The recolours for the plugins' theme in the palette the guest named
/// last. Plugins' reads of a token follow that palette too.
fn live_recolors(driver: &mut Driver, surfaces: &mut Surfaces) -> Vec<Recolor> {
    let named = super::theme::named();
    if surfaces.seeded != Some(named) {
        surfaces.seeded = Some(named);
        driver.use_framework_theme(vec![live_palette()]);
    }
    super::theme::set_overrides(
        driver
            .theme_overrides()
            .into_iter()
            .map(|(t, hsla)| (t, crate::wire::rgba(hsla)))
            .collect(),
    );
    let recolors = super::theme::recolors();
    // The report walks the guest's tree under the engine's lock.
    if !recolors.is_empty()
        && surfaces.theme_report_again.due()
        && let Some(report) = super::with_engine(|e| super::theme::report(e))
        && report != surfaces.theme_report
    {
        log(&report);
        surfaces.theme_report = report;
    }
    recolors
}

/// The rules that put the plugins' values of the theme's tokens that aren't
/// colours on the guest's nodes. A change of values is logged.
fn value_rules(driver: &Driver, surfaces: &mut Surfaces) -> Vec<rekindle_wire_inject::RowRule> {
    let values = driver.theme_values();
    let rows = crate::wire::value_rules(&values, &surfaces.values);
    if values != surfaces.values_seen {
        log(&format!("theme values: {values:?} -> {} rules", rows.len()));
        surfaces.values_seen = values;
    }
    rows
}

/// The plugins' ghost rows, each with the message the client stores just
/// before it in its channel. A ghost with none isn't drawn. The store is
/// read for a ghost once, again for one it had no answer for after the
/// guest sent a turn, and again when the message it follows is deleted.
fn ghosts(surfaces: &mut Surfaces) -> Vec<(rekindle_ui_hook::decor::GhostItem, u64)> {
    let all = rekindle_ui_hook::decor::ghosts();
    let turns = super::TURNS.load(Ordering::Relaxed);
    let retry = surfaces.ghosts_read_at != Some(turns);
    surfaces.ghosts_read_at = Some(turns);
    // Only the open channel's ghosts can be drawn, and each lookup reads the
    // store, so a plugin's ghosts in other channels cost nothing.
    if retry && !all.is_empty() {
        surfaces.ghosts_channel = rekindle_plugin_host::backend::cache::CacheStore::new(Box::new(
            super::database::GuestStore,
        ))
        .selection()
        .and_then(|(_, channel)| channel);
    }
    let Some(open) = surfaces.ghosts_channel else {
        return Vec::new();
    };
    let all: Vec<_> = all.into_iter().filter(|g| g.channel == open).collect();
    surfaces
        .ghost_after
        .retain(|k, _| all.iter().any(|g| (g.channel, g.id) == *k));
    let deleted = rekindle_ui_hook::decor::deleted(&all);
    let mut out = Vec::new();
    for g in all {
        let key = (g.channel, g.id);
        let after = match surfaces.ghost_after.get(&key) {
            Some(Some(after)) if !deleted.contains(after) => Some(*after),
            Some(None) if !retry => None,
            _ => {
                let after = previous(g.channel, g.id, &deleted);
                if after.is_none() {
                    log(&format!(
                        "decor: ghost {} has no earlier message in the store to follow",
                        g.id
                    ));
                }
                surfaces.ghost_after.insert(key, after);
                after
            }
        };
        out.extend(after.map(|a| (g, a)));
    }
    out
}

/// The rules that give the guest's images a plugin's URL. The hosts the
/// active plugins declare are published for them first. The guest's tree
/// is read again only after it sent a turn.
fn media_rules(driver: &mut Driver, surfaces: &mut Surfaces) -> Vec<rekindle_wire_inject::RowRule> {
    crate::embedded::net::set_media_hosts(
        driver
            .rekindle()
            .infos()
            .iter()
            .filter(|p| matches!(p.status, rekindle_plugin_host::runtime::Status::Active))
            .flat_map(|p| p.network_allowlist.iter().cloned())
            .collect(),
    );
    let turns = super::TURNS.load(Ordering::Relaxed);
    if surfaces.media_read_at != Some(turns) {
        surfaces.media_read_at = Some(turns);
        let rules =
            super::with_engine(|e| crate::media::rules(e.guest(), crate::embedded::net::media_url))
                .unwrap_or_default();
        if rules != surfaces.media {
            log(&format!(
                "media: {} image(s) from a plugin's URL",
                rules.len()
            ));
        }
        surfaces.media = rules;
    }
    surfaces.media.clone()
}

/// The id of the message the guest's store holds just before message
/// `id` in `channel`.
/// How long an author the store had no answer for waits to be asked again
/// while the guest sends no turn.
const AUTHORS_RETRY: std::time::Duration = std::time::Duration::from_secs(1);
/// How many of the open channel's newest messages are read for their
/// authors.
const AUTHORS_READ: u32 = 100;

/// The authors of the shown messages a decoration keyed by author goes
/// on, by message, while a plugin has such a decoration. A message the
/// store had no author for is asked again after the guest's next turn.
fn authors(surfaces: &mut Surfaces) -> BTreeMap<u64, u64> {
    let prefixes = crate::decor::author_prefixes(&surfaces.decorations);
    let wanted = rekindle_ui_hook::decor::decorations().iter().any(|d| {
        surfaces
            .decorations
            .get(&d.kind)
            .is_some_and(|k| k.by_author)
    });
    if prefixes.is_empty() || !wanted {
        return BTreeMap::new();
    }
    // The store answers through the guest's thread, and a read it doesn't
    // answer in time is asked again after the guest's next turn, or a
    // second later while the guest sends none.
    let turns = super::TURNS.load(Ordering::Relaxed);
    let unknown = surfaces.authors.values().any(Option::is_none);
    let stale = surfaces
        .authors_read_at
        .is_none_or(|(t, at)| t != turns || (unknown && at.elapsed() > AUTHORS_RETRY));
    if stale {
        surfaces.authors_read_at = Some((turns, std::time::Instant::now()));
        let shown: Vec<u64> = super::with_engine(|e| {
            let tree = e.guest();
            tree.nodes()
                .filter_map(
                    |n| match tree.props().get(n.id, rekindle_wire::a11y::ids::ID) {
                        Some(rekindle_wire::Value::Str(s)) => prefixes
                            .iter()
                            .find_map(|p| s.strip_prefix(p.as_str()))
                            .and_then(|id| id.parse().ok()),
                        _ => None,
                    },
                )
                .collect()
        })
        .unwrap_or_default();
        surfaces.authors.retain(|m, _| shown.contains(m));
        let before = surfaces.authors.clone();
        if shown
            .iter()
            .any(|m| !matches!(surfaces.authors.get(m), Some(Some(_))))
        {
            // One read of the open channel's newest messages answers them
            // all: each store read waits for the guest's thread.
            let store = rekindle_plugin_host::backend::cache::CacheStore::new(Box::new(
                super::database::GuestStore,
            ));
            let loaded: BTreeMap<u64, u64> = store
                .selection()
                .and_then(|(_, channel)| channel)
                .map(|c| store.loaded_messages(c, None, AUTHORS_READ))
                .unwrap_or_default()
                .into_iter()
                .map(|m| (m.id, m.author.id))
                .collect();
            for m in shown {
                let known = surfaces.authors.get(&m).copied().flatten();
                surfaces
                    .authors
                    .insert(m, known.or_else(|| loaded.get(&m).copied()));
            }
        }
        if surfaces.authors != before {
            log(&format!(
                "decor: authors of {} shown messages, {} known",
                surfaces.authors.len(),
                surfaces.authors.values().filter(|a| a.is_some()).count()
            ));
        }
    }
    surfaces
        .authors
        .iter()
        .filter_map(|(m, a)| Some((*m, (*a)?)))
        .collect()
}

/// The message the client stores in `channel` that the ghost row of message
/// `id` follows.
fn previous(channel: u64, id: u64, deleted: &BTreeSet<u64>) -> Option<u64> {
    use rekindle_plugin_host::backend::cache::StoreReader;
    let keys = super::database::GuestStore.keys("messages", &format!("{channel:020}:"));
    let stored: Vec<u64> = keys
        .iter()
        .filter_map(|k| k.split_once(':')?.1.parse().ok())
        .collect();
    rekindle_ui_hook::decor::followed(id, deleted, |m| {
        stored.iter().copied().filter(|s| *s < m).max()
    })
}

/// Follow the palette the guest named last with the look.
fn paint_look(surfaces: &mut Surfaces) {
    let named = super::theme::named();
    if surfaces.look_named == Some(named) {
        return;
    }
    surfaces.look_named = Some(named);
    surfaces.look = surfaces.look_read.as_ref().map(super::theme::painted);
}

/// Hand the engine what the plugins make now, if it changed. Returns that,
/// and whether it did.
fn publish(driver: &mut Driver, surfaces: &mut Surfaces) -> (State, bool) {
    paint_look(surfaces);
    let running = running(driver);
    let recolors = if super::theme::binding().is_some() {
        live_recolors(driver, surfaces)
    } else {
        let palettes = driver.recolors();
        // Reading which palette the guest shows walks its whole tree under
        // the engine's lock, which the guest's emit waits on. One palette
        // needs no reading.
        let shown = if palettes.len() > 1 {
            super::with_engine(|e| crate::wire::shown_palette(e.guest(), &palettes)).flatten()
        } else {
            None
        };
        crate::wire::palette_recolors(&palettes, shown)
    };
    let mut mounts = Vec::new();
    let mut back = None;
    let mut focus = None;
    if let Some(look) = &surfaces.look {
        let panels = rekindle_ui_hook::panels();
        let widgets = panels
            .iter()
            .find(|p| p.plugin == manager::OWNER)
            .map(|p| p.widgets.clone())
            .unwrap_or_default();
        let menu = rows::section(look, &model::menu_items(&surfaces.menu));
        let shown = driver.rekindle().detail_of();
        // A tab's body in the emoji picker isn't one of the plugin's
        // panels on its page.
        let tabs = driver.picker_tabs();
        let own: Vec<_> = panels
            .iter()
            .filter(|p| shown.as_deref() == Some(p.plugin.as_str()))
            .filter(|p| !tabs.iter().any(|t| t.plugin == p.plugin && t.id == p.id))
            .cloned()
            .collect();
        // The menu stays on the settings screen, and a page goes over it.
        let page = match model::shown(&surfaces.menu, &widgets, &own) {
            model::Shown::Menu(_) => None,
            model::Shown::Page(p) => {
                // The first-run page goes over whatever screen is up, where
                // modals go, not only over the settings screen.
                let welcome = driver.rekindle().showing_welcome();
                let over_screen;
                let page_look = if welcome {
                    over_screen = Look {
                        page_under: None,
                        ..look.clone()
                    };
                    &over_screen
                } else {
                    look
                };
                let mut page = rows::page(page_look, &p, surfaces.block);
                // A page of another shape goes under the other block of ids,
                // so the old one is taken out before the new one is made.
                if let (Some(old), Some(new)) = (&surfaces.page, page.mounts.first())
                    && !old.same_shape(new)
                {
                    surfaces.block ^= 1;
                    page = rows::page(page_look, &p, surfaces.block);
                }
                if welcome && let Some(m) = page.mounts.first() {
                    super::welcome_shown(m.root);
                }
                Some(page)
            }
        };
        surfaces.page = page.as_ref().and_then(|p| p.mounts.first().cloned());
        let modal = rekindle_ui_hook::modal_plugin().zip(rekindle_ui_hook::modal_panel());
        back = match (&modal, &surfaces.page) {
            (Some((plugin, _)), _) => Some(rows::modal_back(plugin)),
            (None, Some(_)) => Some(rows::page_back()),
            (None, None) => None,
        };
        // The plugins' trees go over the rest, and the back dismisses the
        // one on top first.
        let roots = rekindle_extension::trees::roots();
        let ctx = tree_context(&roots);
        let modal = modal.map(|(plugin, panel)| rows::modal(look, &plugin, &panel, ctx.over(look)));
        let trees = crate::tree::draw(look, &roots, &mut surfaces.tree_ids, &ctx);
        // The sheet or the screen a modal was drawn in went away, as the
        // system back takes it: the modal closes with it.
        if !ctx.up(surfaces.modals_over) {
            for close in std::mem::take(&mut surfaces.modal_closes) {
                if let rekindle_wire_inject::Handler::Plugin {
                    plugin, element, ..
                } = close
                {
                    let line = crate::tree::deliver(&plugin, &element, None);
                    let over = surfaces.modals_over;
                    log(&format!("tree: the sheet went ({over:?}), {line}"));
                }
            }
        }
        surfaces.modals_over = trees.over;
        surfaces.modal_closes.clone_from(&trees.closes);
        // The trees of the plugin whose page is shown, on that page.
        let page_trees = match (&surfaces.page, shown.as_deref()) {
            (Some(_), Some(plugin)) => {
                crate::tree::page_trees(look, &roots, plugin, &mut surfaces.tree_ids, &ctx)
            }
            _ => None,
        };
        if trees.back.is_some() {
            back.clone_from(&trees.back);
        }
        focus = trees.focus;
        let up = rekindle_ui_hook::live_toasts();
        let ids: Vec<u64> = up.iter().map(|t| t.id).collect();
        let over = crate::tree::toasts_over(look, &roots, &ctx);
        // Another place is another set, so its nodes are new ones.
        let moved = !up.is_empty() && over != surfaces.toasts_over;
        if ids != surfaces.toasts || moved {
            surfaces.toasts = ids;
            surfaces.toasts_over = over;
            surfaces.toast_sets = surfaces.toast_sets.wrapping_add(1);
            log(&format!(
                "toasts: {} up (set {}, {over:?})",
                up.len(),
                surfaces.toast_sets
            ));
        }
        let fill = driver
            .theme_overrides()
            .get("toast-background")
            .map(|hsla| crate::wire::rgba(*hsla))
            .or_else(|| rows::raised(look, &recolors));
        let toasts = rows::toasts(look, &up, surfaces.toast_sets, fill, over);
        let rendered = rows::join(
            std::iter::once(menu)
                .chain(page)
                .chain(modal)
                .chain(std::iter::once(toasts)),
        );
        mounts = rendered.mounts;
        mounts.extend(page_trees);
        mounts.extend(trees.mounts);
        surfaces.presses = rendered.presses;
    }
    if let Some(slot) = &surfaces.chat_bar {
        mounts.extend(crate::wire::button_mounts(&driver.chat_bar_buttons(), slot));
    }
    if let Some(slot) = &surfaces.user_area {
        mounts.extend(crate::wire::slot_button_mounts(
            &driver.user_area_buttons(),
            slot,
            SLOT_USER_AREA_BUTTON,
        ));
    }
    let drawn = picker(driver, surfaces);
    mounts.extend(drawn.mounts);
    if surfaces.look.is_none() {
        surfaces.presses.clear();
    }
    surfaces.presses.extend(drawn.clicks);
    let elements = driver.named_elements();
    let raw = crate::elements::raw(&elements, &mut surfaces.raw_slots);
    let named = crate::elements::draw(
        &elements,
        &surfaces.elements,
        surfaces.look.as_ref(),
        rekindle_extension::widgets_of,
        &mut surfaces.insert_slots,
    );
    mounts.extend(named.mounts);
    surfaces.presses.extend(named.clicks);
    let ghosts = ghosts(surfaces);
    let authors = authors(surfaces);
    mounts.extend(crate::decor::mounts(
        &surfaces.decorations,
        surfaces.messages.as_ref(),
        &rekindle_ui_hook::decor::decorations(),
        (
            &rekindle_ui_hook::decor::accessories(),
            driver.theme_colour(rekindle_ui_hook::decor::ACCESSORY_TOKEN),
        ),
        &ghosts,
        &authors,
    ));
    let rows = driver.menu_items();
    for (nth, (slot, map)) in (0u32..).zip(&surfaces.menus) {
        let kind = match slot.as_str() {
            SLOT_MESSAGE_MENU => rekindle_ui_hook::MenuKind::Message,
            SLOT_USER_MENU => rekindle_ui_hook::MenuKind::User,
            SLOT_CHANNEL_MENU => rekindle_ui_hook::MenuKind::Channel,
            SLOT_GUILD_MENU => rekindle_ui_hook::MenuKind::Guild,
            _ => continue,
        };
        let items: Vec<_> = rows.iter().filter(|r| r.kind == kind).cloned().collect();
        mounts.extend(crate::wire::menu_mount(
            &items,
            slot,
            nth,
            map,
            (
                driver.theme_colour("text-default"),
                driver.theme_colour("status-danger"),
            ),
        ));
    }
    let cells = message_cells(driver, surfaces, &recolors);
    let commands = driver
        .slash_commands()
        .into_iter()
        .map(|(_, c)| c.name)
        .collect();
    let mut rows = value_rules(driver, surfaces);
    let overrides = driver.theme_overrides();
    rows.extend(crate::drawn::rules(
        &surfaces.status_dots,
        &surfaces.token_cells,
        |t| overrides.get(t).map(|hsla| crate::wire::rgba(*hsla)),
    ));
    rows.extend(media_rules(driver, surfaces));
    rows.extend(drawn.rows);
    rows.extend(named.rows);
    let mut theme_assets = driver.theme_assets();
    if theme_assets.iter().any(|(_, a)| a.emoji_url.is_some()) {
        let fetch = emoji_fetch();
        let shown =
            super::with_engine(|e| crate::styles::shown_emoji(e.guest())).unwrap_or_default();
        fetch.want_for(&theme_assets, &shown);
        fetch.add_to(&mut theme_assets);
    }
    crate::styles::assets(
        &theme_assets,
        &surfaces.named,
        &super::config_file("theme-sounds"),
        &mut surfaces.assets,
        |pack| {
            super::sounds::set_pack(pack);
        },
    );
    let style_rules = driver.style_rules();
    let (glass, glassed) = super::glass::mounts(
        &crate::styles::blurs(&style_rules),
        &surfaces.named,
        surfaces.assets.picture.as_ref(),
    );
    mounts.extend(glass);
    rows.extend(crate::styles::rows(
        &driver.surface_styles(),
        &style_rules,
        &surfaces.named,
        &glassed,
    ));
    rows.extend(surfaces.assets.rows.iter().cloned());
    if cfg!(target_os = "android") && back.is_some() {
        rows.extend(super::with_engine(|e| crate::rows::navigators(e.guest())).unwrap_or_default());
    }
    // The client's mode for the themes' `dark` and `light` values and
    // `when` layers: the palette the guest named last.
    let shown = super::theme::shown();
    if shown != "none" {
        rekindle_ui_hook::set_shown_theme(Some(shown));
    }
    let faces = super::fonts::faces(
        &driver
            .theme_values()
            .into_iter()
            .filter_map(|(t, v)| match v {
                rekindle_plugin_host::model::ThemeValue::Font(f) => Some((t, f)),
                _ => None,
            })
            .collect(),
    );
    let files = driver.fonts();
    if surfaces.fonts.as_ref() != Some(&(faces.clone(), files.len())) {
        let drawn = super::fonts::set(&faces, &files);
        log(&format!(
            "fonts: {faces:?} files={} drawn={drawn}",
            files.len()
        ));
        surfaces.fonts = Some((faces, files.len()));
    }
    mounts.extend(surfaces.assets.mounts.iter().cloned());
    mounts.extend(crate::styles::effects(
        &driver.theme_effects(),
        &surfaces.named,
    ));
    let mut presses = drawn.presses;
    presses.extend(named.presses);
    let state = State {
        recolors,
        running,
        mounts,
        back,
        cells,
        commands,
        rows,
        presses,
        raw,
        focus,
        radius_scale: driver.radius_scale(),
    };
    let changed = super::set_plugins(state.clone());
    (state, changed)
}
