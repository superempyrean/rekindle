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
/// records ([`LoadMode`]). `Ok(Some(why))` if the client opened without
/// plugins.
///
/// In shim mode the shim is already beside the client, so this is a plain
/// launch, and the shim records how it went. In inject mode the launcher
/// starts the client, loads the best installed host into it and waits for the
/// host's report ([`Install::report_path`]), which [`record_open`] records. A
/// host that won't load falls back to opening the client stock (no plugins),
/// so rekindle never keeps the client from starting.
pub fn open_client(install: &Install, client: &Path) -> anyhow::Result<Option<String>> {
    let state = install.state()?;
    match state.mode {
        LoadMode::Shim => launch::open(client).map(|()| None),
        LoadMode::Inject => {
            // Bad versions are already out of `candidates`; take the best one
            // whose host is on disk.
            let found = state
                .candidates()
                .into_iter()
                .find(|v| inject::host_in(&install.version_dir(v)).is_file());
            let Some(v) = found else {
                install.log("no installed version to load; opening the client without plugins");
                launch::open(client)?;
                return Ok(Some("no installed version of rekindle can load".into()));
            };
            let report = install.report_path();
            let _ = std::fs::remove_file(&report);
            install.log(&format!("opening {} with {v}", client.display()));
            match inject::open(client, &install.version_dir(&v), &report) {
                Ok(verdict) => Ok(record_open(install, &v, verdict)),
                Err(e) => {
                    install.log(&format!(
                        "the host didn't load ({e:#}); opening {} without plugins",
                        client.display()
                    ));
                    launch::open(client)?;
                    Ok(Some(format!("rekindle's host didn't load: {e:#}")))
                }
            }
        }
    }
}

/// Record what the host of `v` reported after [`open_client`] started the
/// client with it, and log it. Returns why rekindle didn't start, if it
/// reported that it couldn't. A version that has started before stays
/// ([`State::failed`]). No report at all (the client ended first, or the
/// wait timed out) is only logged: the user may have closed the client.
pub fn record_open(install: &Install, v: &str, verdict: Verdict) -> Option<String> {
    let mut state = match install.state() {
        Ok(s) => s,
        Err(e) => {
            install.log(&format!(
                "reading the state after opening the client: {e:#}"
            ));
            return None;
        }
    };
    let why = match verdict {
        Verdict::Up(report) => {
            install.log(&format!("{v} came up: {report}"));
            state.started(v);
            None
        }
        Verdict::Refused(why) => {
            let bad = state.failed(v);
            install.log(&format!(
                "{v} didn't start in the client{}: {why}",
                if bad { " (marked bad)" } else { "" }
            ));
            Some(why)
        }
        Verdict::NoReport(why) | Verdict::TimedOut(why) => {
            install.log(&format!("{v}: {why}"));
            return None;
        }
    };
    if let Err(e) = install.save(&state) {
        install.log(&format!("saving the state: {e:#}"));
    }
    why
}

/// The Start Menu shortcut that opens the client through rekindle, placed
/// when rekindle loads by injection. `None` where there is no Start Menu,
/// and for an install `REKINDLE_INSTALL_ROOT` moves, which leaves the
/// usual install's shortcut alone.
pub fn shortcut_path() -> Option<PathBuf> {
    if std::env::var_os(rekindle_install::ROOT_ENV).is_some_and(|r| !r.is_empty()) {
        return None;
    }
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
/// report runs once more before it counts, unless it waited out its bound. Records each result in `state`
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
        let verdict = check_twice(check, |why| {
            install.log(&format!("{v}: no report ({why}); checking again"));
        });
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
            Verdict::NoReport(why) | Verdict::TimedOut(why) => {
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

/// Run `check`, and once more if it ended with no report before its wait
/// was up. `again` hears why the first one ended. A check that waited out its
/// whole bound runs once.
fn check_twice(mut check: impl FnMut() -> Verdict, again: impl FnOnce(&str)) -> Verdict {
    let verdict = check();
    if let Verdict::NoReport(why) = &verdict {
        again(why);
        return check();
    }
    verdict
}

/// Make the Add/Remove Programs entry at `key` show the install's current
/// version. The entry is written at install, and an update or a fallback
/// (the launcher's, or the host's inside the client) changes `current`
/// without it. A missing entry stays missing. Returns the version written,
/// if one was.
pub fn refresh_uninstall_entry(install: &Install, key: &str) -> anyhow::Result<Option<String>> {
    if !install.is_installed() {
        return Ok(None);
    }
    let current = install.state()?.current;
    let shown = win::uninstall_entry_version(key);
    let Some(v) = win::version_to_show(shown.as_deref(), current.as_deref()) else {
        return Ok(None);
    };
    win::set_uninstall_entry_version(key, v)?;
    Ok(Some(v.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Install {
        let dir = std::env::temp_dir().join(format!(
            "rekindle-launcher-open-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let install = Install::new(dir);
        install
            .save(&State {
                format: 1,
                current: Some("0.2.0".into()),
                mode: LoadMode::Inject,
                ..Default::default()
            })
            .unwrap();
        install
    }

    /// An entry written at 0.1.9 for an install now at 0.2.0 is rewritten
    /// once. The entry is a scratch key, never [`win::UNINSTALL_KEY`].
    #[cfg(windows)]
    #[test]
    fn the_uninstall_entry_follows_the_current_version() {
        let key = format!(r"Software\rekindle-launcher-test-{}", std::process::id());
        assert_ne!(key, win::UNINSTALL_KEY);
        let install = scratch("entry");
        let missing = refresh_uninstall_entry(&install, &key);
        let created = win::uninstall_entry_exists(&key);
        let exe = install.exe();
        let entry = win::UninstallEntry {
            version: "0.1.9",
            root: install.root(),
            exe: &exe,
            size_kb: 1,
        };
        let written = win::write_uninstall_entry(&key, &entry);
        let refreshed = refresh_uninstall_entry(&install, &key);
        let shown = win::uninstall_entry_version(&key);
        let again = refresh_uninstall_entry(&install, &key);
        win::remove_uninstall_entry(&key);
        let _ = std::fs::remove_dir_all(install.root());
        assert_eq!(missing.unwrap(), None);
        assert!(!created, "a missing entry stays missing");
        written.unwrap();
        assert_eq!(refreshed.unwrap().as_deref(), Some("0.2.0"));
        assert_eq!(shown.as_deref(), Some("0.2.0"));
        assert_eq!(again.unwrap(), None);
    }

    /// A variable a live test needs, named in its `#[ignore]`.
    fn var(name: &str) -> PathBuf {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| panic!("{name} is not set"))
            .into()
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_file() {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }

    /// [`open_client`], then end the client it started. The host's report
    /// names the client's pid.
    fn open_and_end(install: &Install, client: &Path) -> Option<String> {
        let why = open_client(install, client).unwrap();
        let report = std::fs::read_to_string(install.report_path()).unwrap_or_default();
        let pid = report
            .split_whitespace()
            .find_map(|t| t.strip_prefix("pid="))
            .expect("the host's report names the client's pid");
        let ended = std::process::Command::new("taskkill")
            .args(["/PID", pid, "/F"])
            .output()
            .unwrap();
        assert!(ended.status.success(), "ending pid {pid}");
        why
    }

    /// The launch for the user, against the disposable test client
    /// `REKINDLE_DESKTOP_EXE` with the host in the version folder
    /// `REKINDLE_DESKTOP_VERSION`, whose hooks `REKINDLE_DESKTOP_FAIL_HOOKS`
    /// fails. The client is ended as soon as the host has reported.
    #[test]
    #[ignore = "starts the test client named by REKINDLE_DESKTOP_EXE with the host in REKINDLE_DESKTOP_VERSION"]
    fn a_host_whose_hooks_fail_is_shown_and_only_a_new_version_is_marked_bad_live() {
        let client = var("REKINDLE_DESKTOP_EXE");
        let version = var("REKINDLE_DESKTOP_VERSION");
        // SAFETY: set before any client starts, and no other test reads it.
        unsafe { std::env::set_var("REKINDLE_DESKTOP_FAIL_HOOKS", "no hooks (test)") };
        let install = scratch("fail-hooks");
        copy_dir(&version, &install.version_dir("0.2.0"));
        let shown = "rekindle couldn't start inside the client: error=hooks:no hooks (test)";

        // Never started: marked bad, and the window says why.
        assert_eq!(open_and_end(&install, &client).as_deref(), Some(shown));
        assert!(install.state().unwrap().bad.contains("0.2.0"));
        let page = ui::Model::started_plain(shown.into());
        assert_eq!(page.primary_label().as_deref(), Some("Check for updates"));

        // Started on an earlier launch: kept.
        let mut s = install.state().unwrap();
        s.bad.clear();
        s.started("0.2.0");
        install.save(&s).unwrap();
        assert_eq!(open_and_end(&install, &client).as_deref(), Some(shown));
        let s = install.state().unwrap();
        assert!(s.bad.is_empty() && s.current.as_deref() == Some("0.2.0"));

        let log = std::fs::read_to_string(install.log_path()).unwrap();
        eprintln!("{log}");
        assert!(log.contains(&format!(
            "0.2.0 didn't start in the client (marked bad): {shown}"
        )));
        assert!(log.contains(&format!("0.2.0 didn't start in the client: {shown}")));
        let _ = std::fs::remove_dir_all(install.root());
    }

    /// Install the version folder `REKINDLE_DESKTOP_VERSION` as 0.1.0 with
    /// the launcher's own install, for the client `REKINDLE_DESKTOP_EXE`,
    /// into `REKINDLE_INSTALL_ROOT`, with the launcher `REKINDLE_LAUNCHER_EXE`
    /// as its `rekindle.exe`. The install is left there for the client's
    /// "Check for a newer rekindle" and the launcher's `--update` to run
    /// against.
    #[test]
    #[ignore = "installs into REKINDLE_INSTALL_ROOT for a live update check"]
    fn installs_a_scratch_copy_for_the_update_check_live() {
        let root = var(rekindle_install::ROOT_ENV);
        let client = var("REKINDLE_DESKTOP_EXE");
        let version = var("REKINDLE_DESKTOP_VERSION");
        let exe = std::fs::read(var("REKINDLE_LAUNCHER_EXE")).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let mut files = Vec::new();
        for e in std::fs::read_dir(&version).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_file() {
                let name = e.file_name().to_string_lossy().into_owned();
                files.push((name, std::fs::read(e.path()).unwrap()));
            }
        }
        let bundle = payload::Bundle {
            version: "0.1.0".into(),
            files,
        };
        let install = Install::new(&root);
        let state = install::install(&install::Setup {
            install: &install,
            exe: &exe,
            bundle: &bundle,
            client: &client,
            uninstall_key: win::uninstall_key(),
        })
        .unwrap();
        assert_eq!(state.current.as_deref(), Some("0.1.0"));
        assert_eq!(state.mode, LoadMode::Inject);
        assert_eq!(
            win::uninstall_key(),
            None,
            "a scratch install writes no entry"
        );
        assert_eq!(
            shortcut_path(),
            None,
            "a scratch install places no shortcut"
        );
        assert!(install.is_installed() && install.exe().is_file());
    }

    #[test]
    fn a_host_that_reports_it_cant_start_is_shown_and_recorded() {
        let install = scratch("refused");
        let why = "rekindle couldn't start inside the client: error=hooks:no anchor";

        // Never started before: marked bad, and the user is told why.
        assert_eq!(
            record_open(&install, "0.2.0", Verdict::Refused(why.into())).as_deref(),
            Some(why)
        );
        assert!(install.state().unwrap().bad.contains("0.2.0"));

        // Started on an earlier client: kept, and the user is told again.
        let mut s = install.state().unwrap();
        s.bad.clear();
        s.current = Some("0.2.0".into());
        s.started("0.2.0");
        install.save(&s).unwrap();
        assert_eq!(
            record_open(&install, "0.2.0", Verdict::Refused(why.into())).as_deref(),
            Some(why)
        );
        let s = install.state().unwrap();
        assert!(s.bad.is_empty() && s.current.as_deref() == Some("0.2.0"));

        let log = std::fs::read_to_string(install.log_path()).unwrap();
        assert!(
            log.contains("0.2.0 didn't start in the client (marked bad)"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(install.root());
    }

    #[test]
    fn a_check_that_timed_out_runs_once() {
        let mut runs = 0;
        let v = check_twice(
            || {
                runs += 1;
                Verdict::TimedOut("rekindle didn't report within 600s".into())
            },
            |_| {},
        );
        assert!(matches!(v, Verdict::TimedOut(_)));
        assert_eq!(runs, 1);

        let mut runs = 0;
        let mut heard = String::new();
        let v = check_twice(
            || {
                runs += 1;
                if runs == 1 {
                    Verdict::NoReport("the client ended before rekindle reported".into())
                } else {
                    Verdict::Up("host ready=true".into())
                }
            },
            |why| heard = why.to_owned(),
        );
        assert!(matches!(v, Verdict::Up(_)));
        assert_eq!(runs, 2);
        assert!(heard.contains("ended"), "{heard}");
    }

    #[test]
    fn a_host_that_comes_up_or_never_reports_shows_nothing() {
        let install = scratch("up");
        assert_eq!(
            record_open(&install, "0.2.0", Verdict::Up("host ready=true".into())),
            None
        );
        assert!(install.state().unwrap().healthy.contains("0.2.0"));
        let ended = "the client ended before rekindle reported (0.3 s)";
        assert_eq!(
            record_open(&install, "0.2.0", Verdict::NoReport(ended.into())),
            None
        );
        let log = std::fs::read_to_string(install.log_path()).unwrap();
        assert!(log.contains(ended), "the bare launch says why: {log}");
        let _ = std::fs::remove_dir_all(install.root());
    }
}
