//! The copy of the client that loads rekindle on macOS.
//!
//! The client ships signed with the hardened runtime, under which dyld
//! ignores `DYLD_INSERT_LIBRARIES`, so the launcher's preload
//! ([`crate::inject`]) would never map the host. rekindle runs a copy of the
//! user's app instead, signed ad hoc and without the runtime. The original
//! stays as Discord installed it, and Discord's own updater keeps updating
//! it; [`prepare`] makes the copy again after an update.
//!
//! The steps use the tools every Mac has:
//!
//! ```text
//! ditto "/Applications/Discord Phoenix.app" "<copy>.app"
//! xattr -dr com.apple.quarantine "<copy>.app"
//! codesign --force --deep --sign - "<copy>.app"
//! codesign --force --sign - "<version>/librekindle_phoenix_host.dylib"
//! ```
//!
//! An ad hoc signature carries no entitlements and no team, so the copy
//! loses the Keychain items the original stored under Discord's team. The
//! user signs in again once in the copy. On Apple silicon every library
//! must be signed to load, which is why the host is signed too.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// The quarantine attribute a downloaded app carries. Gatekeeper refuses
/// a quarantined app whose signature isn't the one it was notarized with.
const QUARANTINE: &str = "com.apple.quarantine";

fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<std::process::Output> {
    let out = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("running {program}"))?;
    if !out.status.success() {
        bail!(
            "{program} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out)
}

/// The executable an app bundle starts, from its `Info.plist`.
pub fn executable(app: &Path) -> Result<PathBuf> {
    let plist = app.join("Contents/Info.plist");
    let out = run(
        "/usr/bin/plutil",
        &[
            "-extract".as_ref(),
            "CFBundleExecutable".as_ref(),
            "raw".as_ref(),
            "-o".as_ref(),
            "-".as_ref(),
            plist.as_os_str(),
        ],
    )?;
    let name = String::from_utf8(out.stdout).context("CFBundleExecutable")?;
    Ok(app.join("Contents/MacOS").join(name.trim()))
}

/// Whether `codesign -d`'s description of a signature has the hardened
/// runtime: its `flags=` names `runtime`.
#[must_use]
pub fn has_runtime(description: &str) -> bool {
    description
        .lines()
        .filter_map(|l| l.split_once("flags=").map(|(_, f)| f))
        .any(|flags| flags.contains("runtime"))
}

/// Make `copy`, an ad hoc signed copy of `app` without the hardened
/// runtime, replacing an earlier one. Returns the copy's executable, the
/// client the launcher starts.
pub fn prepare(app: &Path, copy: &Path) -> Result<PathBuf> {
    if copy.exists() {
        std::fs::remove_dir_all(copy).with_context(|| format!("removing {}", copy.display()))?;
    }
    run("/usr/bin/ditto", &[app.as_os_str(), copy.as_os_str()])?;
    // A copy that was never quarantined has nothing to remove.
    let _ = run(
        "/usr/bin/xattr",
        &["-dr".as_ref(), QUARANTINE.as_ref(), copy.as_os_str()],
    );
    run(
        "/usr/bin/codesign",
        &[
            "--force".as_ref(),
            "--deep".as_ref(),
            "--sign".as_ref(),
            "-".as_ref(),
            copy.as_os_str(),
        ],
    )?;
    let out = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=2"])
        .arg(copy)
        .output()
        .context("running codesign -d")?;
    if has_runtime(&String::from_utf8_lossy(&out.stderr)) {
        bail!("{} kept the hardened runtime", copy.display());
    }
    executable(copy)
}

/// Sign the host ad hoc, so dyld maps it on Apple silicon.
pub fn sign_host(host: &Path) -> Result<()> {
    run(
        "/usr/bin/codesign",
        &[
            "--force".as_ref(),
            "--sign".as_ref(),
            "-".as_ref(),
            host.as_os_str(),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_flag_in_a_signature() {
        let signed = "Executable=/Applications/X.app/Contents/MacOS/X\n\
                      CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+7\n";
        let adhoc = "CodeDirectory v=20400 size=1 flags=0x2(adhoc) hashes=1+3\n";
        assert!(has_runtime(signed));
        assert!(!has_runtime(adhoc));
    }
}
