//! The wire engine and the plugin runtime in a client that runs as a phone
//! app, whatever hooks reach them.
//!
//! The platform's hooks hand this module every turn the guest emits
//! ([`turn`]), every host call ([`host_call`]) and every event on its way
//! to the guest ([`dispatch`]). Each turn's op stream passes through
//! `rekindle_wire_inject::Engine`, configured by a `Work`: the file a test
//! run names in [`WORK_ENV`], or `work.json` in the config dir, with what
//! the switches and the plugin runtime add. Host calls always pass through.
//!
//! Every UI event and host frame passes `Engine::event` before the guest
//! receives it. A press on one of rekindle's own nodes is consumed there.
//! If it flips one of the work's [`Switches`], the new work is set and the
//! engine's flush goes out at once through [`Platform::emit`], before the
//! dispatch returns. A consumed event makes the guest render nothing, and
//! an idle guest sends no turns, so nothing else would carry the change.
//! Work set outside a dispatch, as when a plugin answers after the press
//! stopped waiting, goes out from [`woken`], which the platform calls on
//! the guest's thread once [`Platform::wake`] asks for it.
//!
//! With a palette in the config dir, the plugin runtime runs too
//! ([`runtime`]). The theme its plugins set becomes the engine's recolours
//! for the palette the guest names ([`theme`]), and rekindle's section on
//! the settings screen, the plugins' chat-bar buttons and a plugin's modal
//! become its mounts. A press on any of them goes to the runtime.
//!
//! Text a plugin puts in the composer with `insert-text` is appended to the
//! guest's text field the user last focused or typed in, as a `forceValue`
//! in the next turn rekindle flushes (`Engine::insert_text`). With no such
//! field on screen, the element `wire.json` names `composer` takes it.
//!
//! A plugin's slash command, typed in the composer and sent with the
//! element `wire.json` names `composer.send` or the field's own submit,
//! never reaches the guest. The runtime runs it, and its reply replaces the
//! composer's text. A reply only the user sees goes up as a toast.
//!
//! The plugins' tabs in the guest's emoji picker go beside its own, where
//! `wire.json`'s `expression-picker.*` elements put them, and a shown tab's
//! body is the plugin's panel with the tab's id (`picker`).
//!
//! What plugins do to the client's elements by name, through `elements`,
//! becomes rules and mounts on the nodes `wire.json`'s `elements` finds
//! (`crate::elements`).
//!
//! The plugins' context-menu rows go into the guest's own menu, as one
//! group where `wire.json`'s `menus` puts it ([`menus`]). A press on one
//! reaches the plugin with the menu's target: the id at the node or list
//! row whose event opened the menu. The guest then receives a `dismiss` on
//! the menu's sheet in place of the press, and the menu closes.
//!
//! Plugins' `client-state` queries read the guest's own store through
//! the platform's host calls ([`database`]).
//!
//! With the `silent-typing` tweak on, the guest's typing requests are
//! answered here and never made ([`typing`]).
//!
//! Android's hooks are `crate::android`. Another platform's hooks link this
//! crate as a library, call [`set_platform`] and then [`start`], and hand
//! over what the guest sends and receives.

mod database;
mod db_resolve;
pub(crate) mod fonts;
pub(crate) mod glass;
mod menus;
mod player;
mod runtime;
pub(crate) mod sounds;
mod theme;
mod typing;

use crate::gateway;
pub use crate::http::Call;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use rekindle_wire_inject::{
    Composer, Engine, Handler, PluginPress, Switches, Typed, Verdict, Work,
};

/// A test run names a JSON file of `Work` the engine runs on the turns.
const WORK_ENV: &str = "REKINDLE_HOST_WIRE_WORK";

/// What the platform's hooks give this module.
pub struct Platform {
    /// rekindle's config dir: `palette.json`, `panel.json`, `wire.json`,
    /// `work.json` and a test run's files.
    pub config_dir: PathBuf,
    /// The plugin home the runtime installs and loads plugins from.
    pub home: PathBuf,
    /// Write one line to the platform's log.
    pub log: fn(&str),
    /// Send a turn of rekindle's own, an op stream led by the wire version
    /// byte, through the guest's transport. Called on the guest's thread,
    /// inside its dispatch.
    pub emit: fn(&[u8]),
    /// Make a host call of rekindle's own, a CALL frame, through the
    /// guest's transport, and return the module's REPLY frame, if it
    /// replied. Called on the guest's thread.
    pub call: fn(&[u8]) -> Option<Vec<u8>>,
    /// Have [`woken`] called on the guest's thread soon, between its
    /// dispatches. Called from any thread when rekindle has a turn to send
    /// outside a dispatch: a plugin that answered after a press stopped
    /// waiting, or a test run's press. Without it the turn waits for the
    /// guest's next dispatch, which an idle client can take seconds to make.
    pub wake: Option<fn()>,
}

static PLATFORM: OnceLock<Platform> = OnceLock::new();

/// Set the platform, once. False if it was already set.
pub fn set_platform(p: Platform) -> bool {
    PLATFORM.set(p).is_ok()
}

fn platform() -> Option<&'static Platform> {
    PLATFORM.get()
}

pub use rekindle_plugin_host::health::Integration;

/// The integration points the platform's hooks found, until the runtime
/// reports them.
static INTEGRATIONS: Mutex<Option<Vec<Integration>>> = Mutex::new(None);

/// Report what the platform's hooks found of the client, once they are in
/// place: one point per hook rekindle needs, under the name rekindle's
/// settings show. The runtime adds the client's build and the platform,
/// and the Client build page lists them, as on desktop. Any thread.
pub fn report_integrations(points: Vec<Integration>) {
    *INTEGRATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(points);
}

/// The points [`report_integrations`] last reported, once.
fn take_integrations() -> Option<Vec<Integration>> {
    INTEGRATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

/// A file in the config dir.
pub(crate) fn config_file(name: &str) -> PathBuf {
    platform().map_or_else(|| PathBuf::from(name), |p| p.config_dir.join(name))
}

/// The plugin home.
fn home() -> PathBuf {
    platform().map_or_else(PathBuf::new, |p| p.home.clone())
}

/// Write one line to the platform's log. Nothing is written before
/// [`set_platform`].
pub fn log(msg: &str) {
    if let Some(p) = platform() {
        (p.log)(msg);
    }
}

/// Make a host call of rekindle's own through the platform.
fn call(frame: &[u8]) -> Option<Vec<u8>> {
    (platform()?.call)(frame)
}

static TURNS: AtomicU64 = AtomicU64::new(0);
static REWRITTEN: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static DISPATCHES: AtomicU64 = AtomicU64::new(0);
static CONSUMED: AtomicU64 = AtomicU64::new(0);
static FLUSHED: AtomicU64 = AtomicU64::new(0);
/// Set when the engine's work changed outside a turn, so the next dispatch
/// flushes it.
static DIRTY: AtomicBool = AtomicBool::new(false);

/// The engine, once [`start`] built one. `None` leaves every turn
/// unchanged.
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

/// Build the engine and start the runtime, before the platform's hooks go
/// live: the guest names its palette in its first host calls, and the
/// engine has to see the first turn. Returns the report's fields, each
/// ` key=value`.
pub fn start() -> String {
    let mut out = String::new();
    if let Some(b) = theme::load() {
        crate::field(&mut out, "theme_binding", b.tokens.len());
    }
    match build_engine() {
        Ok(true) => {
            crate::field(&mut out, "wire_engine", "on");
            if runtime::wanted() {
                runtime::start();
                crate::field(&mut out, "runtime", "starting");
            }
        }
        Ok(false) => crate::field(&mut out, "wire_engine", "off"),
        Err(e) => crate::field(&mut out, "wire_engine", crate::err(&e)),
    }
    if start_capture() {
        crate::field(&mut out, "capture", CAPTURE_FILE);
    }
    out
}

/// A turn the guest emitted: its op stream, led by the wire version byte.
/// Returns the turn to send instead, or `None` to send it unchanged. On the
/// guest's thread.
pub fn turn(ops: &[u8]) -> Option<Vec<u8>> {
    let n = TURNS.fetch_add(1, Ordering::Relaxed);
    if n < 8 || n.is_multiple_of(256) {
        log(&format!(
            "turn #{n} len={} head={}",
            ops.len(),
            head_hex(ops)
        ));
    }
    capture(n, ops);
    // A panic can't unwind into the guest's frame.
    let _ = std::panic::catch_unwind(database::serve);
    let filtered = with_engine(|e| e.filter(ops));
    if with_engine(|e| menus::after_turn(e)).unwrap_or(false) {
        refresh_work();
    }
    match filtered {
        Some(Ok(Some(rewritten))) => {
            REWRITTEN.fetch_add(1, Ordering::Relaxed);
            Some(rewritten)
        }
        Some(Ok(None)) | None => None,
        Some(Err(_)) => {
            FAILED.fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

/// A host call the guest made. If it names a palette, the plugins' theme is
/// recoloured for it from the guest's next turn. An open or close of the
/// guest's store is noted for [`database`]. A REST request goes past the
/// plugins' `http-filter`s ([`crate::http`]). Returns what the platform
/// does with the call: make it, return without making it, as for none, or
/// make another. On the guest's thread.
#[must_use]
pub fn host_call(buf: &[u8]) -> Call {
    let n = CALLS.fetch_add(1, Ordering::Relaxed);
    if n < 8 {
        log(&format!(
            "host call #{n} len={} head={}",
            buf.len(),
            head_hex(buf)
        ));
    }
    if theme::on_call(buf) {
        retheme();
    }
    database::on_call(buf);
    // A panic can't unwind into the guest's frame.
    let _ = std::panic::catch_unwind(database::serve);
    if typing::drops(buf) {
        return Call::Drop;
    }
    if sounds::drops(buf, Some(player::play)) {
        return Call::Drop;
    }
    match crate::http::on_call(buf) {
        Call::Pass => crate::http::on_send(buf),
        call => call,
    }
}

/// The REPLY a host module gave to a call the guest made: the handle of
/// the guest's store, when it opens one. On the guest's thread.
pub fn host_reply(reply: &[u8]) {
    database::on_reply(reply);
}

/// An event on its way to the guest. `original(Some(bytes))` hands the
/// guest an event and returns what the guest returns; `original(None)`
/// returns what the guest returns for success, with nothing handed over.
/// On the thread the platform calls the guest on.
pub fn dispatch<R>(buf: &[u8], mut original: impl FnMut(Option<&[u8]>) -> R) -> R {
    let n = DISPATCHES.fetch_add(1, Ordering::Relaxed);
    if n < 4 {
        log(&format!("dispatch #{n} len={}", buf.len()));
    }
    let _ = std::panic::catch_unwind(database::serve);
    // A test run's press goes through the engine as the host's would, and
    // a menu's row closes the menu.
    if let Ok(Some(dismiss)) = std::panic::catch_unwind(dispatch_test_press) {
        lock_dismiss().push(dismiss);
    }
    for dismiss in std::mem::take(&mut *lock_dismiss()) {
        let _ = original(Some(&dismiss));
    }
    // A test run's dispatches reach the guest ahead of this event, as the
    // platform's own would.
    for queued in std::panic::catch_unwind(take_test_dispatches).unwrap_or_default() {
        let _ = deliver(&queued, &mut original);
    }
    // The answers to typing requests rekindle dropped go straight to the
    // guest, as the platform's would.
    for answer in typing::take_answers()
        .into_iter()
        .chain(crate::http::take_answers())
    {
        let _ = original(Some(&answer));
    }
    typing::on_event(buf);
    // The answer to a request a plugin filters, as the plugins read it.
    let answered = std::panic::catch_unwind(|| crate::http::on_event(buf))
        .ok()
        .flatten();
    let buf = answered.as_deref().unwrap_or(buf);
    let r = deliver(buf, &mut original);
    // What the runtime changed outside a turn, after the guest's own turns
    // for this event. A panic can't unwind into the host's frame.
    let _ = std::panic::catch_unwind(flush_pending);
    r
}

/// Asked for since the last [`woken`].
static WAKING: AtomicBool = AtomicBool::new(false);

/// Ask the platform for [`woken`], once until it comes.
pub(crate) fn wake() {
    if let Some(wake) = platform().and_then(|p| p.wake)
        && !WAKING.swap(true, Ordering::SeqCst)
    {
        wake();
    }
}

/// The platform's answer to [`Platform::wake`], on the guest's thread and
/// outside its dispatch: make the store reads the runtime is waiting on,
/// run a test run's press and send what changed since the guest's last
/// dispatch.
pub fn woken() {
    WAKING.store(false, Ordering::SeqCst);
    // A panic can't unwind into the platform's frame.
    let _ = std::panic::catch_unwind(database::serve);
    // The guest takes the event that closes a menu in its next dispatch.
    if let Ok(Some(dismiss)) = std::panic::catch_unwind(dispatch_test_press) {
        lock_dismiss().push(dismiss);
    }
    let flushed = std::panic::catch_unwind(flush_pending).unwrap_or(0);
    if flushed > 0 {
        log(&format!(
            "woken: flushed {flushed} bytes after dispatch #{}",
            DISPATCHES.load(Ordering::Relaxed)
        ));
    }
}

/// Read a test run's files: a press, and gateway dispatches. The platform
/// calls it every second.
pub fn poll() {
    glass::poll();
    poll_test_press();
    poll_test_gateway();
    poll_tree_dump();
    database::poll_req();
    poll_test_compose();
    poll_pick();
    poll_test_http();
}

/// A test run hands the plugins a REST request the client would send by
/// writing it to this file in the config dir, one `METHOD URL` a line with
/// its body after a tab. The host runs it past the plugins' `http-filter`s
/// and logs what they made of it. Nothing is sent: a run can check a
/// plugin that rewrites a message without sending one.
const TEST_HTTP: &str = "http.txt";

fn poll_test_http() {
    let path = config_file(TEST_HTTP);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    if text.trim().is_empty() {
        return;
    }
    // Written in place, as the app can't create files in the config dir.
    let _ = std::fs::write(&path, "");
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (head, body) = match line.split_once('\t') {
            Some((h, b)) => (h, Some(b)),
            None => (line, None),
        };
        let Some((method, url)) = head.trim().split_once(' ') else {
            log(&format!("test http {head:?}: want METHOD URL"));
            continue;
        };
        let (decision, _) = crate::embedded::net::http_request(method, url.trim(), body);
        log(&format!(
            "test http {method} {} -> {decision:?}",
            url.trim()
        ));
    }
}

/// A picker asks for the next press by leaving `press` in this file in the
/// config dir, or for one node by its number, and `cancel` stops waiting.
/// The host clears the file, and writes the pick to [`PICK_ANSWER`] as JSON
/// (`rekindle_wire_inject::Pick`) once the press arrives. The press never
/// reaches the guest.
const PICK_REQUEST: &str = "pick.req";
const PICK_ANSWER: &str = "pick.json";

fn poll_pick() {
    let path = config_file(PICK_REQUEST);
    if let Ok(req) = std::fs::read_to_string(&path)
        && !req.trim().is_empty()
    {
        // Written in place, as the app can't create files in the config dir.
        let _ = std::fs::write(&path, "");
        let _ = std::fs::write(config_file(PICK_ANSWER), "");
        let req = req.trim();
        if req == "cancel" {
            with_engine(Engine::cancel_pick);
            log("pick: cancelled");
        } else if let Ok(node) = req.parse::<u32>() {
            let picked = with_engine(|e| e.pick_node(node)).flatten();
            write_pick(
                picked.as_ref(),
                &format!("no node {node} in the guest's tree"),
            );
        } else if with_engine(Engine::pick).is_some() {
            log("pick: waiting for a press");
        } else {
            write_pick(None, "no engine");
        }
    }
    if let Some(p) = with_engine(Engine::take_pick).flatten() {
        write_pick(Some(&p), "");
    }
}

fn write_pick(p: Option<&rekindle_wire_inject::Pick>, error: &str) {
    let json = match p {
        Some(p) => {
            log(&format!(
                "pick: #{} {} ({:?})",
                p.node, p.name, p.best.basis
            ));
            serde_json::to_string_pretty(p).unwrap_or_default()
        }
        None => {
            log(&format!("pick: {error}"));
            serde_json::json!({ "error": error }).to_string()
        }
    };
    let _ = std::fs::write(config_file(PICK_ANSWER), json);
}

/// A test run sets the text of the field `insert-text` would use by
/// writing it to this file in the config dir, or empties the field by
/// writing [`TEST_EMPTY`]. The host reads it every second and clears it,
/// and the text goes out with the next dispatch.
const TEST_COMPOSE: &str = "compose.txt";
/// What [`TEST_COMPOSE`] holds to empty the field.
const TEST_EMPTY: &str = "@empty";

fn poll_test_compose() {
    let path = config_file(TEST_COMPOSE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let text = text.trim_end_matches(['\r', '\n']);
    if text.is_empty() {
        return;
    }
    let _ = std::fs::write(&path, "");
    let text = if text == TEST_EMPTY { "" } else { text };
    let set = with_engine(|e| {
        let (field, _) = e.text_field()?;
        e.set_text(field, text);
        Some(field)
    })
    .flatten();
    match set {
        Some(field) => {
            DIRTY.store(true, Ordering::SeqCst);
            wake();
            log(&format!("test compose {text:?} into #{field}"));
        }
        None => log(&format!("test compose {text:?}: no field")),
    }
}

/// A test run asks for the trees by leaving this file in the config dir:
/// the guest's tree goes to `guest.capture` and the host's, as rekindle's
/// turns left it, to `host.capture`, each one turn that creates the whole
/// tree, in `rekindle_wire::capture`'s format. Then the file is cleared.
const TREE_DUMP: &str = "tree.req";

fn poll_tree_dump() {
    let path = config_file(TREE_DUMP);
    if !std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
        return;
    }
    let _ = std::fs::write(&path, "");
    let turns = with_engine(|e| (whole(e.guest()), whole(e.mirror())));
    let Some((guest, host)) = turns else {
        log("tree dump: no engine");
        return;
    };
    for (name, turn) in [("guest.capture", guest), ("host.capture", host)] {
        let written = rekindle_wire::capture::Writer::create(config_file(name))
            .and_then(|mut w| w.record(0, &turn.to_bytes()));
        log(&format!(
            "tree dump: {name} {} ops {}",
            turn.ops.len(),
            written.map_or_else(|e| e.to_string(), |()| "written".into())
        ));
    }
}

/// One turn that creates `tree` as it stands.
fn whole(tree: &rekindle_wire::Tree) -> rekindle_wire::Turn {
    use rekindle_wire::NodeOp;
    let mut turn = rekindle_wire::Turn::new();
    for n in tree.nodes() {
        turn.push(NodeOp::Create {
            node: n.id,
            kind: n.kind.clone(),
            props: rekindle_wire::turn::create_props(
                tree.props()
                    .node_props(n.id)
                    .map(|(p, v)| (p, v.clone()))
                    .collect(),
            ),
        });
    }
    for n in tree.nodes().filter(|n| !n.children.is_empty()) {
        turn.push(NodeOp::Children {
            node: n.id,
            children: n.children.clone(),
        });
    }
    if let Some(node) = tree.root() {
        turn.push(NodeOp::Root { node });
    }
    if let Some(node) = tree.focus() {
        turn.push(NodeOp::Focus { node: Some(node) });
    }
    turn
}

/// Build the engine from the `Work` a test run names, if it names one, or
/// for the plugin runtime. True when an engine is in place.
fn build_engine() -> anyhow::Result<bool> {
    let path: std::path::PathBuf =
        std::env::var_os(WORK_ENV).map_or_else(|| config_file("work.json"), Into::into);
    let base = if path.exists() {
        let json = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("can't read {}: {e}", path.display()))?;
        Work::from_json(&json).map_err(|e| anyhow::anyhow!("{e}"))?
    } else {
        Work::default()
    };
    let panel = Panel::load(base)?;
    let work = panel.work();
    if work.is_empty() && !runtime::wanted() {
        return Ok(false);
    }
    let mut engine = Engine::new(work).map_err(|e| anyhow::anyhow!("{e}"))?;
    engine.set_composer(composer(std::collections::BTreeSet::new()));
    *lock() = Some(engine);
    *panel_lock() = Some(panel);
    Ok(true)
}

/// The file of [`Switches`] in the work's mounts, beside `work.json`.
const SWITCHES: &str = "switches.json";
/// Which switches are on, by element. Written in place, so on Android the
/// shell creates it.
const SWITCH_STATE: &str = "switch-state.json";

/// The work as `work.json` gives it, the switches in it with their state,
/// and what the plugin runtime adds.
struct Panel {
    base: Work,
    switches: Switches,
    on: std::collections::BTreeMap<String, bool>,
    /// What the runtime last made of its plugins, once it runs.
    plugins: Option<runtime::State>,
}

impl Panel {
    fn load(base: Work) -> anyhow::Result<Panel> {
        let switches = match std::fs::read_to_string(config_file(SWITCHES)) {
            Ok(json) => Switches::from_json(&json).map_err(|e| anyhow::anyhow!("{e}"))?,
            Err(_) => Switches::default(),
        };
        let on = std::fs::read(config_file(SWITCH_STATE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Ok(Panel {
            base,
            switches,
            on,
            plugins: None,
        })
    }

    /// The work for the switches' state, with the plugins' recolours after
    /// the base work's. A plugin's switch (`on:<id>`) is on while the
    /// plugin runs.
    fn work(&self) -> Work {
        let mut on = self.on.clone();
        if let Some(p) = &self.plugins {
            for s in &self.switches.switches {
                if let Some(id) = plugin_switch(&s.element) {
                    on.insert(s.element.clone(), p.running.contains(id));
                }
            }
        }
        let mut work = self.switches.apply(&self.base, &on);
        if let Some(p) = &self.plugins {
            work.recolors.extend(p.recolors.iter().copied());
            work.cells.extend(p.cells.iter().cloned());
            work.rows.extend(p.rows.iter().cloned());
            work.presses.extend(p.presses.iter().cloned());
            work.mounts
                .extend(p.mounts.iter().filter(|m| menus::shown(m.root)).cloned());
            work.back.clone_from(&p.back);
            work.radius_scale = p.radius_scale;
            let raw = p.raw.clone();
            work.mounts.extend(raw.mounts);
            work.cells.extend(raw.cells);
            work.rows.extend(raw.rows);
            work.presses.extend(raw.presses);
            work.labels.extend(raw.labels);
            work.recolors.extend(raw.recolors);
            work.prop_recolors.extend(raw.prop_recolors);
        }
        work
    }

    /// Flip the switch a press is for, and keep its state for the next
    /// launch. The new work, or `None` when the press isn't for a switch.
    fn press(&mut self, press: &PluginPress) -> Option<Work> {
        let s = self.switches.get(&press.element)?;
        let now = !self.on.get(&s.element).copied().unwrap_or(s.on);
        self.on.insert(s.element.clone(), now);
        log(&format!(
            "switch {} {}",
            s.element,
            if now { "on" } else { "off" }
        ));
        if let Ok(json) = serde_json::to_vec_pretty(&self.on)
            && let Err(e) = std::fs::write(config_file(SWITCH_STATE), json)
        {
            log(&format!("switch state not kept: {e}"));
        }
        Some(self.work())
    }
}

static PANEL: Mutex<Option<Panel>> = Mutex::new(None);

/// The plugin a switch element turns on and off: `on:<id>`, as the Manager
/// names its own switch for the plugin.
fn plugin_switch(element: &str) -> Option<&str> {
    element.strip_prefix("on:")
}

/// The runtime's new state: set the work it makes on the engine, to be
/// flushed on the next dispatch. Called on the runtime's thread.
fn set_plugins(state: runtime::State) {
    let work = {
        let mut panel = panel_lock();
        let Some(panel) = panel.as_mut() else {
            return;
        };
        if panel.plugins.as_ref() == Some(&state) {
            return;
        }
        if panel.plugins.as_ref().map(|p| &p.commands) != Some(&state.commands) {
            log(&format!("slash commands: {:?}", state.commands));
            let commands = state.commands.clone();
            with_engine(|e| e.set_composer(composer(commands)));
        }
        log(&format!(
            "plugins: running={:?} recolors={} value rules={}",
            state.running,
            state.recolors.len(),
            state.rows.len()
        ));
        let focus = state.focus;
        panel.plugins = Some(state);
        (panel.work(), focus)
    };
    let (work, focus) = work;
    set_work(work);
    // After the work that creates the field, so the focus follows it.
    if let Some(node) = focus {
        with_engine(|e| e.focus(node));
    }
}

/// The guest named a palette: recolour the plugins' theme for it, from
/// the guest's next turn. On the guest's thread, within its call.
fn retheme() {
    let work = {
        let mut panel = panel_lock();
        let Some(panel) = panel.as_mut() else {
            return;
        };
        let Some(plugins) = panel.plugins.as_mut() else {
            return;
        };
        let recolors = theme::recolors();
        if plugins.recolors == recolors {
            return;
        }
        log(&format!(
            "theme: {} recolours for the new palette",
            recolors.len()
        ));
        plugins.recolors = recolors;
        panel.work()
    };
    set_work(work);
}

/// Turns the guest has emitted.
pub(crate) fn turns() -> u64 {
    TURNS.load(Ordering::Relaxed)
}

/// Set `work` on the engine, for the next dispatch to flush.
/// Set the work again, after what it shows changed outside the runtime: a
/// menu opened or closed.
fn refresh_work() {
    let work = panel_lock().as_ref().map(Panel::work);
    if let Some(work) = work {
        set_work(work);
    }
}

fn set_work(work: Work) {
    match with_engine(|e| e.set_work(work)) {
        Some(Ok(())) => {
            DIRTY.store(true, Ordering::SeqCst);
            wake();
        }
        Some(Err(e)) => log(&format!("work refused: {e}")),
        None => {}
    }
}

fn panel_lock() -> std::sync::MutexGuard<'static, Option<Panel>> {
    PANEL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn lock() -> std::sync::MutexGuard<'static, Option<Engine>> {
    ENGINE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The report's counts: turns, turns rewritten, turns the engine failed on,
/// host calls passed through, events dispatched, events consumed, turns of
/// rekindle's own flushed, and the gateway's dispatches the guest received,
/// the plugins dropped and the plugins replaced.
pub fn counts() -> String {
    format!(
        "transport_turns={} transport_rewritten={} transport_failed={} transport_calls={} \
         dispatches={} consumed={} flushed={} gateway={} gateway_dropped={} gateway_replaced={}",
        TURNS.load(Ordering::Relaxed),
        REWRITTEN.load(Ordering::Relaxed),
        FAILED.load(Ordering::Relaxed),
        CALLS.load(Ordering::Relaxed),
        DISPATCHES.load(Ordering::Relaxed),
        CONSUMED.load(Ordering::Relaxed),
        FLUSHED.load(Ordering::Relaxed),
        GATEWAY.load(Ordering::Relaxed),
        GATEWAY_DROPPED.load(Ordering::Relaxed),
        GATEWAY_REPLACED.load(Ordering::Relaxed),
    )
}

/// Run `f` on the engine, catching a panic so it can't unwind into the
/// guest's frame. `None` when there is no engine or it panicked.
pub(crate) fn with_engine<T>(f: impl FnOnce(&mut Engine) -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lock().as_mut().map(f)))
        .ok()
        .flatten()
}

/// [`with_engine`], or None at once when another thread holds the engine:
/// for a read from a thread that may be inside a call that holds it.
pub(crate) fn try_with_engine<T>(f: impl FnOnce(&mut Engine) -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut guard = match ENGINE.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        guard.as_mut().map(f)
    }))
    .ok()
    .flatten()
}

/// Hand `buf` to the guest: past the plugins' event filters, then the
/// engine. The dispatches the guest received go to the runtime for their
/// events.
fn deliver<R>(buf: &[u8], original: &mut impl FnMut(Option<&[u8]>) -> R) -> R {
    // A panic can't unwind into the host's frame.
    let filtered = std::panic::catch_unwind(|| gateway_filter(buf)).unwrap_or_default();
    let owned;
    let buf = match filtered.change {
        gateway::Change::Keep => buf,
        gateway::Change::Bytes(b) => {
            owned = b;
            owned.as_slice()
        }
        gateway::Change::Drop => {
            runtime::received(filtered.passed);
            // Success, and the guest never saw the event.
            return original(None);
        }
    };
    let focus_before = with_engine(|e| e.own_focus()).flatten();
    let verdict = with_engine(|e| e.event(buf));
    // A long press may have opened a menu: its rows go on it.
    if with_engine(|e| menus::opened(e)).unwrap_or(false) {
        refresh_work();
    }
    // A tooltip opened or closed.
    if with_engine(Engine::take_redraw).unwrap_or(false) {
        DIRTY.store(true, Ordering::SeqCst);
        wake();
    }
    let r = match verdict {
        Some(Ok(Verdict::Consume(_))) => {
            CONSUMED.fetch_add(1, Ordering::Relaxed);
            // A panic can't unwind into the host's frame.
            let instead = std::panic::catch_unwind(deliver_presses)
                .ok()
                .flatten()
                .or_else(|| with_engine(|e| picker_focus(e, focus_before)).flatten());
            match instead {
                // A menu's row closes the menu, and a field in a picker tab
                // focuses the picker's search.
                Some(instead) => original(Some(&instead)),
                // Success, and the guest never saw the event.
                None => original(None),
            }
        }
        Some(Ok(Verdict::Replace(ev))) => original(Some(&ev.to_bytes())),
        Some(Ok(Verdict::Pass)) => {
            // A press the guest receives may still be one the host is told
            // of. A panic can't unwind into the host's frame.
            let _ = std::panic::catch_unwind(deliver_presses);
            original(Some(buf))
        }
        Some(Ok(Verdict::Batch(b))) => {
            // A panic can't unwind into the host's frame.
            let _ = std::panic::catch_unwind(deliver_presses);
            original(Some(&b))
        }
        // The host's own event, or the one the filters left.
        _ => original(Some(buf)),
    };
    runtime::received(filtered.passed);
    r
}

/// The gateway's dispatches in `buf`, past the plugins' event filters. While
/// the runtime isn't up, nothing is read.
fn gateway_filter(buf: &[u8]) -> gateway::Filtered {
    if !runtime::is_up() {
        return gateway::Filtered::default();
    }
    let f = gateway::filter(buf, &runtime::intercepts, &mut runtime::filter);
    let seen = GATEWAY.fetch_add(f.passed.len() as u64, Ordering::Relaxed);
    if seen < 8 {
        for p in &f.passed {
            log(&format!("gateway: {} ({} bytes)", p.t, p.message.len()));
        }
    }
    for (event, len) in &f.unread {
        if UNREAD.fetch_add(1, Ordering::Relaxed) < 8 {
            log(&format!(
                "gateway: a {event} socket message of {len} bytes isn't JSON"
            ));
        }
    }
    if !f.dropped.is_empty() {
        GATEWAY_DROPPED.fetch_add(f.dropped.len() as u64, Ordering::Relaxed);
        log(&format!("gateway: dropped {:?}", f.dropped));
    }
    GATEWAY_REPLACED.fetch_add(f.replaced as u64, Ordering::Relaxed);
    if let Some(s) = f.socket.as_ref().filter(|s| **s != gateway::TEST_SOCKET) {
        *lock_socket() = Some(s.clone());
    }
    f
}

static GATEWAY: AtomicU64 = AtomicU64::new(0);
static GATEWAY_DROPPED: AtomicU64 = AtomicU64::new(0);
static GATEWAY_REPLACED: AtomicU64 = AtomicU64::new(0);
static UNREAD: AtomicU64 = AtomicU64::new(0);
/// The socket the gateway's dispatches last arrived on.
static SOCKET: Mutex<Option<gateway::Socket>> = Mutex::new(None);

fn lock_socket() -> std::sync::MutexGuard<'static, Option<gateway::Socket>> {
    SOCKET
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Hand the presses the engine kept to the switches and the runtime, and
/// flush the work they make. On the guest's thread, inside its dispatch,
/// where the guest itself emits.
fn deliver_presses() -> Option<Vec<u8>> {
    for typed in with_engine(Engine::take_typed).unwrap_or_default() {
        run_typed(&typed);
    }
    for typed in with_engine(Engine::take_texts).unwrap_or_default() {
        let answered = runtime::handles(&typed.press) && runtime::text(&typed);
        let flushed = flush_pending();
        log(&format!(
            "text {}/{}/{}: {} chars, submit={} answered={answered} flushed={flushed} bytes",
            typed.press.plugin,
            typed.press.surface,
            typed.press.element,
            typed.text.chars().count(),
            typed.submit,
        ));
    }
    let presses = with_engine(Engine::take_presses).unwrap_or_default();
    let mut instead = None;
    for p in &presses {
        let at = Instant::now();
        // A switch of `switches.json` flips here, unless it is a plugin's.
        let work = if plugin_switch(&p.element).is_none() {
            panel_lock().as_mut().and_then(|panel| panel.press(p))
        } else {
            None
        };
        if let Some(work) = work {
            set_work(work);
            flush_pending();
            continue;
        }
        if !runtime::handles(p) {
            log(&format!("press {}/{}/{}", p.plugin, p.surface, p.element));
            continue;
        }
        let up = panel_lock()
            .as_ref()
            .is_some_and(|panel| panel.plugins.is_some());
        if !up {
            log(&format!("press {}: the runtime isn't up", p.element));
            continue;
        }
        let menu = wire_map().and_then(|m| m.menus.get(&p.surface));
        if let Some(map) = menu {
            let target = menus::target(&p.surface);
            log(&format!("menu {}: target {target:?}", p.surface));
            runtime::set_menu_target(target);
            instead = with_engine(|e| dismiss(e, map)).flatten();
        }
        // No lock is held while the runtime works, since it sets the
        // plugins' work itself.
        let answered = runtime::press(p);
        let waited = at.elapsed();
        let flushed = flush_pending();
        log(&format!(
            "press {}/{}/{}: answered={answered} wait={} us flushed={flushed} bytes total={} us",
            p.plugin,
            p.surface,
            p.element,
            waited.as_micros(),
            at.elapsed().as_micros(),
        ));
    }
    instead
}

/// The guest raises its emoji picker over the keyboard while the picker's
/// own search field has the focus. While a field in a plugin's picker tab
/// has it, the guest receives that field's `focus` and `blur` as its search
/// field's, so the picker rises and falls for the plugin's field too. The
/// event for the guest, when the field with the focus changed from `before`.
fn picker_focus(e: &Engine, before: Option<rekindle_wire::NodeId>) -> Option<Vec<u8>> {
    use rekindle_wire::event::names::{BLUR, FOCUS};
    let after = e.own_focus();
    if after == before {
        return None;
    }
    let map = wire_map()?.picker()?;
    let in_picker = |n: rekindle_wire::NodeId| {
        e.work()
            .mounts
            .iter()
            .any(|m| m.under == map.content && m.nodes.iter().any(|x| x.id == n))
    };
    let name = match (before, after) {
        (_, Some(n)) if in_picker(n) => FOCUS,
        (Some(n), _) if in_picker(n) => BLUR,
        _ => return None,
    };
    let search = e.find(&rekindle_wire_inject::Selector::All(vec![
        rekindle_wire_inject::Selector::Kind(rekindle_wire::ElementKind::INPUT),
        map.content.within(),
    ]))?;
    log(&format!(
        "picker: the guest's search #{search} receives {}",
        if name == FOCUS { "focus" } else { "blur" }
    ));
    Some(
        rekindle_wire::event::Event {
            node: search,
            name,
            value: rekindle_wire::Value::Null,
        }
        .to_bytes(),
    )
}

/// The `dismiss` the guest receives on the menu's sheet, in place of the
/// press on a plugin's row, so the menu closes as when the user swipes it
/// away.
fn dismiss(e: &Engine, map: &crate::wire::MenuMap) -> Option<Vec<u8>> {
    let node = e.find(&map.sheet)?;
    Some(
        rekindle_wire::event::Event {
            node,
            name: rekindle_wire::PropId::from_name("dismiss")?,
            value: rekindle_wire::Value::Null,
        }
        .to_bytes(),
    )
}

/// Run a slash command the user sent from a field, and put what it replies
/// in the field: the text to insert or send, or nothing. A reply only the
/// user sees goes up as a toast, and the command stays in the field.
fn run_typed(typed: &Typed) {
    use rekindle_plugin_host::api::CommandReply;
    let at = Instant::now();
    let Some(reply) = runtime::slash(&typed.text) else {
        log(&format!(
            "slash {:?}: the runtime didn't answer",
            typed.text
        ));
        return;
    };
    let (text, what) = match &reply {
        CommandReply::None => (Some(String::new()), "none".to_string()),
        CommandReply::Insert(t) => (Some(t.clone()), format!("insert {t:?}")),
        // Sending goes through the guest's own send, which nothing here
        // reaches yet: the text waits in the composer for the user's send.
        CommandReply::Send(t) => (Some(t.clone()), format!("send {t:?}, left in the composer")),
        CommandReply::Local(spans) => {
            let text: String = spans.iter().map(|s| s.text.as_str()).collect();
            rekindle_ui_hook::push_toast(&text, rekindle_ui_hook::ToastStyle::Info);
            (None, format!("local {text:?}"))
        }
    };
    if let Some(text) = text {
        with_engine(|e| e.set_text(typed.field, &text));
        DIRTY.store(true, Ordering::SeqCst);
    }
    let flushed = flush_pending();
    log(&format!(
        "slash {:?} in #{} -> {what} in {} us, flushed={flushed} bytes",
        typed.text,
        typed.field,
        at.elapsed().as_micros()
    ));
}

/// Flush the engine's work if it changed outside a turn, with the text the
/// plugins put in the composer since. The length of the turn flushed, 0 for
/// none.
fn flush_pending() -> usize {
    insert_queued();
    if !DIRTY.swap(false, Ordering::SeqCst) {
        check_welcome();
        return 0;
    }
    let sent = match with_engine(Engine::flush).flatten() {
        Some(ops) => {
            match platform() {
                Some(p) => {
                    FLUSHED.fetch_add(1, Ordering::Relaxed);
                    (p.emit)(&ops);
                }
                None => log("flush: no platform"),
            }
            ops.len()
        }
        None => 0,
    };
    check_welcome();
    sent
}

/// The first-run page's root node while it waits to reach the client's
/// tree, or 0.
static WELCOME_ROOT: AtomicU32 = AtomicU32::new(0);
/// The first-run page reached the client's tree, and the runtime was told.
static WELCOME_SEEN: AtomicBool = AtomicBool::new(false);

/// The runtime shows the first-run page as the page mount whose root is
/// `root`.
pub(crate) fn welcome_shown(root: u32) {
    if !WELCOME_SEEN.load(Ordering::Relaxed) {
        WELCOME_ROOT.store(root, Ordering::Relaxed);
    }
}

/// Tell the runtime the first-run page drew, once its root is in the tree
/// the client was sent.
fn check_welcome() {
    let root = WELCOME_ROOT.load(Ordering::Relaxed);
    if root == 0 || with_engine(|e| e.mirror().node(root).is_some()) != Some(true) {
        return;
    }
    WELCOME_ROOT.store(0, Ordering::Relaxed);
    WELCOME_SEEN.store(true, Ordering::Relaxed);
    rekindle_extension::welcome::drawn();
    log("welcome: the first-run page is in the client's tree");
}

/// The wire map in the config dir, read once: the composer, its send
/// button and the menus.
fn wire_map() -> Option<&'static crate::wire::WireMap> {
    static MAP: OnceLock<Option<crate::wire::WireMap>> = OnceLock::new();
    MAP.get_or_init(|| {
        let path = config_file("wire.json");
        path.exists()
            .then(|| crate::wire::read_wire_map(&path).ok())
            .flatten()
    })
    .as_ref()
}

/// The composer for the engine, with the slash commands the plugins run.
fn composer(commands: std::collections::BTreeSet<String>) -> Composer {
    Composer {
        field: wire_map().and_then(|m| m.elements.get(crate::wire::COMPOSER).cloned()),
        send: wire_map().and_then(|m| m.elements.get(crate::wire::SEND).cloned()),
        commands,
    }
}

/// Put the text plugins queued with `insert-text` into the guest's text
/// field, as a `forceValue` in the next turn rekindle flushes.
fn insert_queued() {
    let text = rekindle_ui_hook::take_inserts().concat();
    if text.is_empty() {
        return;
    }
    let done = with_engine(|e| {
        if let Some(i) = e.insert_text(&text) {
            return Ok(format!(
                "compose: {text:?} into input #{} ({:?}) at {}, {} chars now, seq {:#x} eventCount {:?}",
                i.node,
                i.found,
                i.force.start,
                i.force.text.chars().count(),
                i.force.seq,
                i.force.event_count
            ));
        }
        let a11y = rekindle_wire::a11y::ids::ID;
        let fields: Vec<String> = e
            .fields()
            .keys()
            .map(|n| format!("#{n} {:?}", e.guest().props().get(*n, a11y)))
            .collect();
        Err(format!(
            "compose: no field for {text:?}; inputs: {}",
            fields.join(", ")
        ))
    });
    match done {
        Some(Ok(line)) => {
            DIRTY.store(true, Ordering::SeqCst);
            log(&line);
        }
        Some(Err(line)) => {
            rekindle_ui_hook::push_toast(
                "There's no text field to put that in.",
                rekindle_ui_hook::ToastStyle::Warning,
            );
            log(&line);
        }
        None => log("compose: no engine"),
    }
}

/// A test run presses one of rekindle's own nodes by writing the element of
/// its handler to this file in the config dir, which the shell creates, or
/// raises the system back by writing [`TEST_BACK`]. The host reads it every
/// second and clears it. The press reaches the engine in
/// the next dispatch, on the guest's thread, as a press the host raised on
/// that node would, so a run can check the press path without input on the
/// device. `@label <label>` presses the node with that accessibility label,
/// `@type <label>` and a tab before the text types in the field with that
/// label, and `@submit <label>` submits it.
///
/// `@tree <plugin> <node> <what> [<index>]` acts on a node of a plugin's
/// drawn `ui-tree` root, for the conformance suite: the `index`th handler
/// that does `what` for that tree node (`press`, `field`, `change`,
/// `slide`, `cell`, `add` or `close`; [`tree::tree_handler`]). With a tab
/// and a text after it, a field or a cell takes the text as typed and a
/// slider the number as its value. `@tree-submit` with the same words
/// submits the field.
const TEST_PRESS: &str = "press.txt";
/// What [`TEST_PRESS`] holds to raise the system back.
const TEST_BACK: &str = "@back";

/// The test run's press, as event bytes, until a dispatch takes it.
static PRESS: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// Take the test run's press from [`TEST_PRESS`], if it holds one. Called
/// by the worker every second.
fn poll_test_press() {
    let path = config_file(TEST_PRESS);
    let Ok(element) = std::fs::read_to_string(&path) else {
        return;
    };
    let element = element.trim();
    if element.is_empty() {
        return;
    }
    // Written in place, as the app can't create files in the config dir.
    let _ = std::fs::write(&path, "");
    if element == TEST_BACK {
        log("test back");
        let mut back = rekindle_wire::event::UI.to_le_bytes().to_vec();
        back.extend([
            rekindle_wire::event::VERSION,
            rekindle_wire::event::ops::BACK,
        ]);
        *lock_press() = Some(back);
        wake();
        return;
    }
    if let Some(rest) = element.strip_prefix("@tree") {
        test_tree_press(rest);
        return;
    }
    // `@type <label>\t<text>` types in a field, `@submit <label>` submits
    // it, and `@label <label>` presses a node, each found by its
    // accessibility label.
    let (verb, element) = match element.split_once(' ') {
        Some((v @ ("@type" | "@submit" | "@label"), rest)) => (v, rest),
        _ => ("", element),
    };
    let (element, typed) = match verb {
        "@type" => element.split_once('\t').unwrap_or((element, "")),
        _ => (element, ""),
    };
    let node = with_engine(|e| {
        let label = |n: &rekindle_wire_inject::MountNode| {
            n.cells.iter().any(|c| {
                c.prop == rekindle_wire::a11y::ids::LABEL
                    && c.value == rekindle_wire::Value::Str(element.into())
            })
        };
        e.work()
            .mounts
            .iter()
            .flat_map(|m| &m.nodes)
            .find(|n| match &n.on_press {
                Some(Handler::Plugin { element: el, .. }) if verb.is_empty() => el == element,
                Some(_) => !verb.is_empty() && label(n),
                None => false,
            })
            .map(|n| n.id)
    })
    .flatten();
    let Some(node) = node else {
        log(&format!("test press {element}: no node has that handler"));
        return;
    };
    let id = |n: &str| rekindle_wire::PropId::from_name(n).expect("a PropId of the table");
    let event = match verb {
        "@type" => rekindle_wire::event::Event {
            node,
            name: rekindle_wire_inject::CHANGE_TEXT,
            value: rekindle_wire::Value::Object(vec![(
                id("text"),
                rekindle_wire::Value::Str(typed.into()),
            )]),
        },
        "@submit" => rekindle_wire::event::Event {
            node,
            name: rekindle_wire::event::names::SUBMIT,
            value: rekindle_wire::Value::Null,
        },
        _ => rekindle_wire::event::Event::press(node),
    };
    log(&format!("test press {verb} {element} on node {node:#x}"));
    *lock_press() = Some(event.to_bytes());
    wake();
}

/// [`TEST_PRESS`]'s `@tree` and `@tree-submit`, after `@tree`.
fn test_tree_press(rest: &str) {
    let (submit, rest) = match rest.strip_prefix("-submit") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let (words, typed) = match rest.split_once('\t') {
        Some((w, t)) => (w, Some(t)),
        None => (rest, None),
    };
    let words: Vec<&str> = words.split_whitespace().collect();
    let (plugin, node, what, index) = match words[..] {
        [p, n, w] => (p, n.parse().ok(), w, Some(0)),
        [p, n, w, i] => (p, n.parse().ok(), w, i.parse().ok()),
        _ => ("", None, "", None),
    };
    let (Some(node), Some(index)) = (node, index) else {
        log(&format!(
            "test tree press {rest:?}: want <plugin> <node> <what> [<index>]"
        ));
        return;
    };
    let found = with_engine(|e| {
        let mounts = &e.work().mounts;
        let ours = mounts.iter().flat_map(|m| &m.nodes).filter(
            |n| matches!(&n.on_press, Some(Handler::Plugin { plugin: p, .. }) if p == plugin),
        );
        crate::tree::tree_handler(ours, node, what, index).map(|(n, el)| (n.id, el))
    })
    .flatten();
    let Some((id, element)) = found else {
        log(&format!(
            "test tree press {plugin} n{node} {what} {index}: no node has that handler"
        ));
        return;
    };
    let prop = |n: &str| rekindle_wire::PropId::from_name(n).expect("a PropId of the table");
    let event = match (submit, typed) {
        (true, _) => rekindle_wire::event::Event {
            node: id,
            name: rekindle_wire::event::names::SUBMIT,
            value: rekindle_wire::Value::Null,
        },
        (false, Some(t)) if what == "slide" => rekindle_wire::event::Event {
            node: id,
            name: rekindle_wire::event::names::CHANGE,
            value: rekindle_wire::Value::F64(t.trim().parse().unwrap_or(0.0)),
        },
        (false, Some(t)) => rekindle_wire::event::Event {
            node: id,
            name: rekindle_wire_inject::CHANGE_TEXT,
            value: rekindle_wire::Value::Object(vec![(
                prop("text"),
                rekindle_wire::Value::Str(t.into()),
            )]),
        },
        (false, None) => rekindle_wire::event::Event::press(id),
    };
    log(&format!("test tree press {element} on node {id:#x}"));
    *lock_press() = Some(event.to_bytes());
    wake();
}

/// The events that close the menus test presses were on, for the guest's
/// next dispatch.
static DISMISS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

fn lock_dismiss() -> std::sync::MutexGuard<'static, Vec<Vec<u8>>> {
    DISMISS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn lock_press() -> std::sync::MutexGuard<'static, Option<Vec<u8>>> {
    PRESS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Run the test run's press through the engine, if one waits. The event
/// that closes the menu the press was on, if it was on one.
fn dispatch_test_press() -> Option<Vec<u8>> {
    let bytes = lock_press().take()?;
    match with_engine(|e| e.event(&bytes)) {
        Some(Ok(Verdict::Consume(_))) => {
            CONSUMED.fetch_add(1, Ordering::Relaxed);
            deliver_presses()
        }
        other => {
            log(&format!("test press passed to nobody: {other:?}"));
            None
        }
    }
}

/// A test run hands the guest gateway dispatches by writing them to this
/// file in the config dir, one JSON object `{"t": ..., "d": ...}` a line.
/// The host reads it every second and clears it. Each reaches the guest in
/// the next dispatch, on the socket and with the sequence number of the
/// gateway's last dispatch, through the plugins' event filters as the
/// gateway's own would. Before login they go on [`gateway::TEST_SOCKET`].
/// A run can check the event and intercept path with nothing sent to
/// Discord.
const TEST_GATEWAY: &str = "gateway.txt";

/// The test run's dispatches, until a dispatch takes them.
static TEST_DISPATCHES: Mutex<Vec<(String, serde_json::Value)>> = Mutex::new(Vec::new());

/// Take the test run's dispatches from [`TEST_GATEWAY`]. Called by the
/// worker every second.
fn poll_test_gateway() {
    #[derive(serde::Deserialize)]
    struct Line {
        t: String,
        d: serde_json::Value,
    }
    let path = config_file(TEST_GATEWAY);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    if text.trim().is_empty() {
        return;
    }
    // Written in place, as the app can't create files in the config dir.
    let _ = std::fs::write(&path, "");
    let mut queued = TEST_DISPATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<Line>(line) {
            Ok(l) => {
                log(&format!("test dispatch {} queued", l.t));
                queued.push((l.t, l.d));
            }
            Err(e) => log(&format!("test dispatch unreadable: {e}")),
        }
    }
}

/// The test run's dispatches as the platform's `@ws` events, on the
/// gateway's socket. Before the gateway has opened one, as before login,
/// they go on [`gateway::TEST_SOCKET`], and the plugins receive them all
/// the same.
fn take_test_dispatches() -> Vec<Vec<u8>> {
    let mut queued = TEST_DISPATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if queued.is_empty() {
        return Vec::new();
    }
    let socket = lock_socket().clone().unwrap_or(gateway::TEST_SOCKET);
    queued
        .drain(..)
        .map(|(t, d)| {
            if socket == gateway::TEST_SOCKET {
                log(&format!(
                    "test dispatch {t} on a test socket, as the gateway has none"
                ));
            } else {
                log(&format!("test dispatch {t} on socket {:?}", socket.id));
            }
            gateway::socket_event(&socket, &gateway::dispatch_message(&t, &d, socket.seq))
        })
        .collect()
}

/// How many of the first turns [`CAPTURE`] records.
const CAPTURE_TURNS: u64 = 512;

/// The capture the first turns are recorded in, when a test run asks for
/// one by leaving a file named [`CAPTURE_FILE`] in the config dir. It is
/// `rekindle_wire::capture`'s format, which the wire inspector reads.
static CAPTURE: Mutex<Option<rekindle_wire::capture::Writer<std::fs::File>>> = Mutex::new(None);
const CAPTURE_FILE: &str = "wire.capture";

/// Start the capture if the config dir asks for one. True if it started.
fn start_capture() -> bool {
    let path = config_file(CAPTURE_FILE);
    if !path.exists() {
        return false;
    }
    let Ok(w) = rekindle_wire::capture::Writer::create(&path) else {
        return false;
    };
    *CAPTURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(w);
    true
}

/// Record turn `n`'s op stream in the capture, if one is running.
fn capture(n: u64, ops: &[u8]) {
    if n >= CAPTURE_TURNS {
        return;
    }
    let mut c = CAPTURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(w) = c.as_mut()
        && w.record(n, ops).is_err()
    {
        *c = None;
    }
}

/// The first bytes of a buffer, as hex, for a log line.
fn head_hex(buf: &[u8]) -> String {
    crate::hex(&buf[..buf.len().min(24)])
}
