//! rekindle's one program for users (`rekindle-setup.exe`, installed as
//! `rekindle.exe`).
//!
//! rekindle loads through the side-load shim: a `dwmapi.dll` placed beside the
//! client exe, which the client's own loader maps on every launch and which
//! loads the host. So this program is not a launcher and
//! sits in no launch path. It is an installer and a repair tool, the way
//! Vencord's installer is:
//!
//! - **The first time** (run from a download, with rekindle's files appended:
//!   [`payload`]) it asks once, installs per user ([`install`]), places the
//!   shim and the best version beside the client, registers an Add/Remove
//!   Programs entry, and offers to open the client.
//! - **Re-run** (or `--update`): it re-places the shim after a client update
//!   moved the exe, checks the release channel for a newer version of
//!   rekindle's own files ([`update`]), and keeps the best one that comes up.
//! - **Uninstall** removes the shim from the client's directory; the client is
//!   stock again.
//! - Everything else a user does (plugins, developer mode, reviews) is in
//!   rekindle's panel inside the client (`rekindle_plugin_host::manager`).
//!
//! Updates (rekindle's files and this program) happen when the setup,
//! `rekindle.exe` or `rekindle.exe --update` runs. No service, no
//! auto-start, no background process of our own.

pub mod inject;
pub mod install;
pub mod launch;
pub mod macos;
pub mod payload;
pub mod ui;
pub mod win;
#[cfg(windows)]
pub mod window;

/// The install's layout and version state (`rekindle-install`).
pub mod state {
    pub use rekindle_install::*;
}
pub use rekindle_release::update;

use std::path::{Path, PathBuf};

use launch::Verdict;
use state::{Install, LoadMode, State};

/// This program's version. The release channel's `launcher` listing names
/// a newer one to replace it with (`update::launcher`).
pub const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How rekindle should load into `client`: by injection if the client's own
/// loader resolves imports only from `System32` (so a shim beside it is never
/// mapped), else by the side-load shim. `REKINDLE_LOAD_MODE` (`inject` or
/// `shim`) overrides the detection, for tests.
pub fn mode_for(client: &Path) -> LoadMode {
    match std::env::var("REKINDLE_LOAD_MODE").as_deref() {
        Ok("inject") => return LoadMode::Inject,
        Ok("shim") => return LoadMode::Shim,
        _ => {}
    }
    if inject::prefers_system32_only(client) {
        LoadMode::Inject
    } else {
        LoadMode::Shim
    }
}

/// Open the client for the user, with rekindle loaded the way this install
/// records ([`LoadMode`]).
///
/// In shim mode the shim is already beside the client, so this is a plain
/// launch. In inject mode the launcher starts the client and loads the best
/// installed host into it; a host that won't load falls back to opening the
/// client stock (no plugins), so rekindle never keeps the client from
/// starting.
pub fn open_client(install: &Install, client: &Path) -> anyhow::Result<()> {
    let state = install.state()?;
    match state.mode {
        LoadMode::Shim => launch::open(client),
        LoadMode::Inject => {
            // Bad versions are already out of `candidates`; take the best one
            // whose host is on disk.
            let dir = state
                .candidates()
                .into_iter()
                .map(|v| install.version_dir(&v))
                .find(|d| inject::host_in(d).is_file());
            let Some(dir) = dir else {
                install.log("no installed version to load; opening the client without plugins");
                return launch::open(client);
            };
            match inject::open(client, &dir) {
                Ok(()) => Ok(()),
                Err(e) => {
                    install.log(&format!(
                        "the host didn't load ({e:#}); opening {} without plugins",
                        client.display()
                    ));
                    launch::open(client)
                }
            }
        }
    }
}

/// The Start Menu shortcut that opens the client through rekindle, placed
/// when rekindle loads by injection. `None` where there is no Start Menu.
pub fn shortcut_path() -> Option<PathBuf> {
    win::start_menu_programs().map(|p| p.join("rekindle.lnk"))
}

/// Put the Start Menu shortcut that opens the client through rekindle. The
/// shortcut runs the installed `rekindle.exe` with no arguments, which opens
/// the client with the host loaded. Its icon is the client's, so it looks
/// like the client it opens.
pub fn place_shortcut(install: &Install, client: &Path) -> anyhow::Result<()> {
    let Some(link) = shortcut_path() else {
        return Ok(());
    };
    win::create_shortcut(
        &link,
        &install.exe(),
        "",
        &format!("Open {} with rekindle", ui::CLIENT),
        client,
    )
}

/// Remove the Start Menu shortcut, if it is there.
pub fn remove_shortcut() {
    if let Some(link) = shortcut_path() {
        let _ = std::fs::remove_file(link);
    }
}

/// A version that didn't come up this time.
#[derive(Debug)]
pub struct Failure {
    pub version: String,
    pub why: String,
    /// Marked bad, so it's not tried again: it never came up before, and it
    /// reported that it can't, or its checks ended with no report
    /// [`state::NO_REPORT_LIMIT`] times in a row.
    pub marked_bad: bool,
}

/// What [`place_best`] did.
#[derive(Debug)]
pub struct Placed {
    /// The version placed and running the check, and its report; `None` if
    /// none came up (the shim was removed, so the client runs stock).
    pub placed: Option<(String, String)>,
    pub failures: Vec<Failure>,
}

/// Place the best version that comes up beside `client`, best first
/// ([`State::candidates`]), checking each off the desktop through the shim and
/// keeping the first whose host reports clean. A check that ends with no
/// report runs once more before it counts. Records each result in `state`
/// (the caller saves it). If none comes up, the shim is removed so the client
/// runs stock.
pub fn place_best(install: &Install, state: &mut State, client: &Path) -> Placed {
    let mut out = Placed {
        placed: None,
        failures: Vec::new(),
    };
    let mode = state.mode;
    for v in state.candidates() {
        let version_dir = install.version_dir(&v);
        // Shim: copy the shim beside the client, then run the client through
        // it. Inject: nothing is placed; the launcher starts the client and
        // loads the host into it.
        let check = || match mode {
            LoadMode::Shim => match launch::place(client, &version_dir) {
                Ok(()) => launch::check(client, &version_dir),
                Err(e) => Verdict::NoReport(format!("{e:#}")),
            },
            LoadMode::Inject => inject::check(client, &version_dir),
        };
        let mut verdict = check();
        if let Verdict::NoReport(why) = &verdict {
            install.log(&format!("{v}: no report ({why}); checking again"));
            verdict = check();
        }
        let (why, marked_bad) = match verdict {
            Verdict::Up(report) => {
                state.started(&v);
                install.log(&format!("placed {v}"));
                out.placed = Some((v, report));
                break;
            }
            Verdict::Refused(why) => {
                let bad = state.failed(&v);
                (why, bad)
            }
            Verdict::NoReport(why) => {
                let bad = state.unreported(&v);
                (why, bad)
            }
        };
        install.log(&format!(
            "{v} didn't come up{}: {why}",
            if marked_bad { " (marked bad)" } else { "" }
        ));
        out.failures.push(Failure {
            version: v,
            why,
            marked_bad,
        });
    }
    if out.placed.is_none() && mode == LoadMode::Shim {
        // Nothing came up: leave the client stock rather than a half-placed
        // shim (the shim would fail safe anyway, but a clean directory is
        // clearer). In inject mode nothing was placed beside the client.
        let _ = launch::unplace(client);
    }
    out
}
