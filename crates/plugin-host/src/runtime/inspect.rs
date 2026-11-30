//! What a plugin file is, found without running it: its manifest, the
//! capabilities its imports need and the hooks it exports. Also the
//! process's wasmtime engine, which compiles it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use wasmtime::Engine;
use wasmtime::component::Component;

use super::compiled::CompileCache;
use crate::capability::{ALWAYS_IMPORTABLE, Capability};
use crate::manifest::{self, Manifest};
use crate::theme;

/// The hook exports (design doc §3.2).
pub const HOOKS: [&str; 10] = [
    "lifecycle",
    "event-handler",
    "ui-handler",
    "ui-tree-handler",
    "timer-handler",
    "compose-handler",
    "renderer",
    "notification-filter",
    "event-filter",
    "http-filter",
];

/// The capability a hook export needs before the host calls it.
pub fn hook_capability(hook: &str) -> Option<Capability> {
    match hook {
        "ui-tree-handler" => Some(Capability::Ui),
        "compose-handler" => Some(Capability::Compose),
        "renderer" => Some(Capability::RenderMessages),
        "notification-filter" => Some(Capability::Notifications),
        "event-filter" => Some(Capability::Intercept),
        "http-filter" => Some(Capability::InterceptHttp),
        _ => None,
    }
}

/// What static inspection of a component reveals, without running it.
#[derive(Debug, Clone, Serialize)]
pub struct Inspection {
    pub manifest: Manifest,
    /// Capabilities implied by the component's imports.
    pub imported: BTreeSet<Capability>,
    /// Raw import names, for display.
    pub imports: Vec<String>,
    /// Hook interfaces the component exports (`event-handler`, `renderer`,
    /// ...), whether or not their capability is requested.
    pub hooks: Vec<String>,
}

impl Inspection {
    /// Hooks the host will actually call, given the manifest's requests.
    pub fn effective_hooks(&self) -> Vec<&str> {
        self.hooks
            .iter()
            .map(String::as_str)
            .filter(|h| hook_capability(h).is_none_or(|c| self.manifest.requests(c)))
            .collect()
    }
}

/// The process's wasmtime engine and the thread that advances its epoch
/// while a call with a time limit runs ([`Timed`]).
struct Shared {
    engine: Engine,
    ticker: std::thread::JoinHandle<()>,
}

static ENGINE: std::sync::Mutex<Option<Shared>> = std::sync::Mutex::new(None);
static UNLOADABLE: AtomicBool = AtomicBool::new(false);
static STOP_TICKER: AtomicBool = AtomicBool::new(false);
/// The [`Timed`] calls running in the process.
static TIMED: AtomicUsize = AtomicUsize::new(0);
/// How often the epoch thread has advanced the epoch.
static TICKS: AtomicU64 = AtomicU64::new(0);

/// A call into a plugin with a time limit. The epoch thread advances the
/// epoch while one lives, which is when a store checks its limit, and is
/// parked the rest of the time.
pub(super) struct Timed(());

impl Timed {
    pub(super) fn start() -> Self {
        // The epoch thread parks only after it reads a count of zero, and an
        // unpark before the park makes that park return, so the order of the
        // two can't leave it parked with a call running.
        if TIMED.fetch_add(1, Ordering::SeqCst) == 0
            && let Some(shared) = &*ENGINE.lock().unwrap()
        {
            shared.ticker.thread().unpark();
        }
        Timed(())
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        TIMED.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Build the engine without wasmtime's process-wide trap handler and
/// without its compiler's thread pool, whose threads never end, so that the
/// library it is linked into can be unloaded. Out-of-bounds accesses and
/// stack overflows are then checked in the compiled code, and a component
/// compiles on one thread. It applies to an engine built after the call.
pub fn unloadable() {
    UNLOADABLE.store(true, Ordering::Relaxed);
}

/// Stop the epoch thread and drop the process's engine. A runtime still
/// holding the engine keeps it alive, and runs without its epoch advancing.
/// The next [`engine`] builds a new one.
pub fn shutdown_engine() {
    let Some(shared) = ENGINE.lock().unwrap().take() else {
        return;
    };
    STOP_TICKER.store(true, Ordering::SeqCst);
    shared.ticker.thread().unpark();
    let _ = shared.ticker.join();
    STOP_TICKER.store(false, Ordering::SeqCst);
}

/// The process's wasmtime engine, shared by every runtime: a compiled
/// component belongs to the engine that compiled it, so one engine lets any
/// runtime use what another compiled. Fails if the engine can't be built or
/// the thread that advances its epoch can't start.
pub fn engine() -> Result<Engine> {
    let mut slot = ENGINE.lock().unwrap();
    if let Some(s) = &*slot {
        return Ok(s.engine.clone());
    }
    let mut config = wasmtime::Config::new();
    config.wasm_component_model(true);
    config.consume_fuel(true);
    // Running wasm checks the engine's epoch, which a thread advances every
    // EPOCH_TICK while a call with a time limit runs, so the limit is
    // enforced to about a tick.
    config.epoch_interruption(true);
    // Without the trap handler and the compiler's thread pool, nothing of
    // the engine's outlives it.
    if UNLOADABLE.load(Ordering::Relaxed) {
        config.signals_based_traps(false);
        config.parallel_compilation(false);
    }
    // Android and iOS run plugins on Pulley, wasmtime's interpreter. Its
    // code is bytecode in data pages, so the app never maps memory
    // executable, which SELinux may refuse an app and iOS refuses any app
    // without a JIT entitlement. Bounds are checked in the interpreter, so
    // no signal handler of wasmtime's sits beside the runtime's own.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        config.target("pulley64")?;
        config.signals_based_traps(false);
        // A plugin compiles on the runtime's thread alone. The compiler's
        // pool has a thread for every core, which on a phone took the CPU
        // and memory from the client while it started.
        config.parallel_compilation(false);
    }
    // An iOS app's address space is a fraction of Android's, and the
    // default 4 GiB reserved for each plugin's memory runs out of it after a
    // few plugins. The interpreter checks bounds itself, so a memory needs
    // no reservation or guard pages.
    #[cfg(target_os = "ios")]
    {
        config.memory_reservation(0);
        config.memory_guard_size(0);
        config.memory_reservation_for_growth(1 << 20);
    }
    let engine = Engine::new(&config)?;
    let ticker = engine.clone();
    let ticker = std::thread::Builder::new()
        .name("rekindle-epoch".into())
        .spawn(move || {
            while !STOP_TICKER.load(Ordering::SeqCst) {
                if TIMED.load(Ordering::SeqCst) == 0 {
                    std::thread::park();
                    continue;
                }
                std::thread::sleep(EPOCH_TICK);
                ticker.increment_epoch();
                TICKS.fetch_add(1, Ordering::Relaxed);
            }
        })
        .context("starting the epoch thread")?;
    *slot = Some(Shared {
        engine: engine.clone(),
        ticker,
    });
    Ok(engine)
}

const EPOCH_TICK: std::time::Duration = std::time::Duration::from_millis(5);

/// Inspect a component's manifest, imports and hook exports without
/// instantiating it.
pub fn inspect(engine: &Engine, bytes: &[u8]) -> Result<(Inspection, Component)> {
    inspect_cached(engine, None, bytes)
}

/// [`inspect`], compiling through `cache` when there is one.
pub fn inspect_cached(
    engine: &Engine,
    cache: Option<&CompileCache>,
    bytes: &[u8],
) -> Result<(Inspection, Component)> {
    if theme::is_theme(bytes) {
        bail!("this is a theme file, not a component (use `inspect_artifact`)");
    }
    let manifest = manifest::extract(bytes)?
        .context("no rekindle:manifest section (build it with `rekindle build`)")?;
    manifest.validate()?;
    let component = match cache {
        Some(c) => c.component(engine, bytes),
        None => Component::new(engine, bytes).map_err(anyhow::Error::from),
    }
    .context("not a valid component")?;
    let ty = component.component_type();
    let mut imported = BTreeSet::new();
    let mut imports = Vec::new();
    for (name, _) in ty.imports(engine) {
        imports.push(name.to_string());
        let iface = interface_of(name)?;
        if ALWAYS_IMPORTABLE.contains(&iface) {
            continue;
        }
        match Capability::for_interface(iface) {
            Some(cap) => {
                imported.insert(cap);
            }
            None => bail!("component imports unknown interface `{name}`"),
        }
    }
    let mut hooks = Vec::new();
    for (name, _) in ty.exports(engine) {
        let Ok(iface) = interface_of(name) else {
            continue;
        };
        if HOOKS.contains(&iface) {
            hooks.push(iface.to_string());
        }
    }
    Ok((
        Inspection {
            manifest,
            imported,
            imports,
            hooks,
        },
        component,
    ))
}

/// [`inspect`] for anything that installs: a component, or a theme file
/// (which imports nothing but `theming` and exports no hooks).
pub fn inspect_artifact(engine: &Engine, bytes: &[u8]) -> Result<Inspection> {
    inspect_artifact_cached(engine, None, bytes)
}

/// [`inspect_artifact`], compiling through `cache` when there is one.
pub fn inspect_artifact_cached(
    engine: &Engine,
    cache: Option<&CompileCache>,
    bytes: &[u8],
) -> Result<Inspection> {
    if theme::is_theme(bytes) {
        let manifest = theme::parse(bytes)?.manifest();
        return Ok(Inspection {
            manifest,
            imported: BTreeSet::from([Capability::Theming]),
            imports: Vec::new(),
            hooks: Vec::new(),
        });
    }
    inspect_cached(engine, cache, bytes).map(|(insp, _)| insp)
}

fn interface_of(name: &str) -> Result<&str> {
    let (pkg_iface, version) = name.split_once('@').unwrap_or((name, ""));
    let Some(iface) = pkg_iface.strip_prefix("rekindle:plugin/") else {
        bail!(
            "component imports `{name}`, which this host does not provide (plugins get no WASI or other ambient imports)"
        );
    };
    if version != manifest::rekindle_wit_version() {
        bail!(
            "component was built against rekindle:plugin@{version}; this host implements @{}. Rebuild it with this \
             rekindle (`rekindle build`)",
            manifest::rekindle_wit_version()
        );
    }
    Ok(iface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// How often the epoch advanced while `d` passed.
    fn ticks_in(d: Duration) -> u64 {
        let before = TICKS.load(Ordering::Relaxed);
        std::thread::sleep(d);
        TICKS.load(Ordering::Relaxed) - before
    }

    /// No other unit test of this crate makes a call with a time limit.
    #[test]
    fn the_epoch_advances_only_while_a_timed_call_runs() {
        engine().unwrap();
        for _ in 0..2 {
            let call = Timed::start();
            let nested = Timed::start();
            assert!(ticks_in(Duration::from_millis(200)) > 2);
            drop(nested);
            assert!(ticks_in(Duration::from_millis(200)) > 2);
            drop(call);
            // The tick under way when the last call ended.
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(ticks_in(Duration::from_millis(100)), 0);
        }
    }
}
